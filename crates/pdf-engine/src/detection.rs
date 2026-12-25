//! Offline field recognition. Only owned pixels/text leave the coordinator.
use mupdf::{Colorspace, Matrix, TextPageFlags, drawing::DrawingItem, pdf::PdfDocument};
use std::{
    collections::{HashMap, HashSet, VecDeque},
    fs::{self, File, OpenOptions},
    io::Read,
    path::PathBuf,
    process::{Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};
use viewer_core::{DetectedField, DetectionConfidence, FieldKind, FieldSpec, TextRect};

type Result<T> = std::result::Result<T, String>;
fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}
struct OcrRuntime {
    executable: PathBuf,
    tessdata: Option<PathBuf>,
    code: &'static str,
}

fn ocr_runtime(language: &str) -> Result<OcrRuntime> {
    let executable_dir = std::env::current_exe()
        .map_err(err)?
        .parent()
        .ok_or("Missing executable folder")?
        .join("ocr");
    let configured_dir = std::env::var_os("PDFREE_OCR_DIR").map(PathBuf::from);

    #[cfg(windows)]
    {
        let dir = configured_dir.unwrap_or(executable_dir);
        let executable = dir.join("tesseract.exe");
        let tessdata = dir.join("tessdata");
        let (name, code, model) = ocr_model(&dir, language)?;
        if !executable.is_file() || !model.is_file() {
            return Err(format!(
                "Offline {name} OCR is unavailable. Use the complete portable package, or place fields manually."
            ));
        }
        Ok(OcrRuntime {
            executable,
            tessdata: Some(tessdata),
            code,
        })
    }

    #[cfg(not(windows))]
    {
        let dir = configured_dir.unwrap_or(executable_dir);
        let (_, code, model) = ocr_model(&dir, language)?;
        let tessdata = model.is_file().then(|| dir.join("tessdata"));
        let packaged_executable = dir.join("tesseract");
        let executable = if packaged_executable.is_file() {
            packaged_executable
        } else {
            PathBuf::from("tesseract")
        };
        Ok(OcrRuntime {
            executable,
            tessdata,
            code,
        })
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Word {
    pub text: String,
    pub rect: TextRect,
    confidence: f32,
}
pub(crate) struct PageInput {
    page: usize,
    width: u32,
    height: u32,
    gray: Vec<u8>,
    scale: f32,
    words: Vec<Word>,
    vectors: Vec<TextRect>,
    // Underscore runs printed as text (flat print-to-PDF forms). Each rect is
    // the baseline of one run; candidates expand it into a field above it.
    blanks: Vec<TextRect>,
    circles: Vec<TextRect>,
    blocked: Vec<TextRect>,
    name_prefix: String,
    supplement_ocr: bool,
    // A page-covering scan image means any text layer is OCR output whose
    // word boxes are estimates, so the text-ink mask must not run: it would
    // erase the scanned strokes the raster pass exists to measure.
    scan_dominated: bool,
}
fn language_model(language: &str) -> Option<(&'static str, &'static str)> {
    match language {
        "eng" => Some(("English", "eng")),
        "spa" => Some(("Spanish", "spa")),
        _ => None,
    }
}
fn ocr_model(
    dir: &std::path::Path,
    language: &str,
) -> Result<(&'static str, &'static str, PathBuf)> {
    let (name, code) = language_model(language).ok_or("Unknown OCR language.")?;
    Ok((name, code, dir.join(format!("tessdata/{code}.traineddata"))))
}
struct ActiveWorker {
    page: usize,
    receiver: Receiver<Result<RecognizedPage>>,
    handle: JoinHandle<()>,
}
struct RecognizedPage {
    fields: Vec<DetectedField>,
    // False when an optional OCR pass failed and these fields are only the
    // native-text fallback for this operation.
    cacheable: bool,
}
pub(crate) struct Detection {
    language: String,
    processed: usize,
    cached_pages: usize,
    fresh: HashMap<usize, Vec<DetectedField>>,
    pages: VecDeque<usize>,
    cached: HashMap<usize, Vec<DetectedField>>,
    name_seed: u128,
    active: Vec<ActiveWorker>,
    cancel: Arc<AtomicBool>,
    found: Vec<DetectedField>,
    uncacheable: HashSet<usize>,
}
impl Drop for Detection {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Release);
        for worker in self.active.drain(..) {
            let _ = worker.handle.join();
        }
    }
}
impl Detection {
    pub fn new(pages: Vec<usize>, language: String) -> Result<Self> {
        if pages.is_empty() || pages.len() > crate::constants::DETECTION_CHUNK_PAGES {
            return Err("A detection chunk must contain 1–100 pages.".into());
        }
        if language_model(&language).is_none() {
            return Err("Unknown OCR language.".into());
        }
        Ok(Self {
            language,
            processed: 0,
            cached_pages: 0,
            fresh: HashMap::new(),
            pages: pages.into(),
            cached: HashMap::new(),
            // The seed only separates names within a run. A clock before the
            // UNIX epoch must not block detection.
            name_seed: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |duration| duration.as_nanos()),
            active: Vec::new(),
            cancel: Arc::new(AtomicBool::new(false)),
            found: vec![],
            uncacheable: HashSet::new(),
        })
    }
    /// Page results from an earlier unchanged source file. The coordinator
    /// supplies only results for revision 0, so edits cannot reuse them.
    pub fn with_cache(mut self, cache: HashMap<usize, Vec<DetectedField>>) -> Self {
        self.cached = cache;
        self
    }
    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Release);
    }
    pub fn advance(&mut self, doc: &PdfDocument) -> Result<bool> {
        if self.cancel.load(Ordering::Acquire) {
            // Keep pages that finished before the cancel arrived; the
            // coordinator stores them for a later unchanged-file run.
            let _ = self.drain();
            return Err("Field detection cancelled; no fields were created.".into());
        }
        self.drain()?;
        // Cached pages can be reused out of order. Start with them so a
        // repeated run reaches empty pages without spawning OCR workers.
        let mut index = 0;
        while index < self.pages.len() {
            let page = self.pages[index];
            if let Some(fields) = self.cached.remove(&page) {
                self.pages.remove(index);
                self.processed += 1;
                self.cached_pages += 1;
                self.found.extend(fields);
                self.check_field_limit()?;
            } else {
                index += 1;
            }
        }
        while self.active.len() < crate::constants::DETECTION_PARALLEL_PAGES
            && let Some(page) = self.pages.pop_front()
        {
            let input = snapshot(
                doc,
                page,
                format!("PDFree_Detected_{}_{}", self.name_seed, page + 1),
            )?;
            let (sender, receiver) = mpsc::sync_channel(1);
            let cancel = self.cancel.clone();
            let language = self.language.clone();
            let handle = thread::Builder::new()
                .name(format!("pdf-form-recognition-{page}"))
                .spawn(move || {
                    let result = recognize(input, &cancel, &language);
                    let _ = sender.send(result);
                })
                .map_err(err)?;
            self.active.push(ActiveWorker {
                page,
                receiver,
                handle,
            });
        }
        Ok(self.active.is_empty() && self.pages.is_empty())
    }
    fn drain(&mut self) -> Result<()> {
        let mut first_error = None;
        let mut index = 0;
        while index < self.active.len() {
            match self.active[index].receiver.try_recv() {
                Ok(result) => {
                    let worker = self.active.remove(index);
                    let _ = worker.handle.join();
                    match result {
                        Ok(page) => {
                            self.processed += 1;
                            if !page.cacheable {
                                self.uncacheable.insert(worker.page);
                            }
                            self.fresh.insert(worker.page, page.fields.clone());
                            self.found.extend(page.fields);
                            if let Err(error) = self.check_field_limit() {
                                first_error.get_or_insert(error);
                                break;
                            }
                        }
                        Err(error) => {
                            first_error.get_or_insert(error);
                        }
                    }
                }
                Err(mpsc::TryRecvError::Empty) => index += 1,
                Err(mpsc::TryRecvError::Disconnected) => {
                    let worker = self.active.remove(index);
                    let _ = worker.handle.join();
                    first_error.get_or_insert_with(|| "OCR worker stopped unexpectedly.".into());
                }
            }
        }
        // After an error or cancellation, cache any workers that completed in
        // the meantime. On the success path, leave them active so the next
        // call collects them through the normal candidate/limit bookkeeping.
        if first_error.is_some() || self.cancel.load(Ordering::Acquire) {
            let mut index = 0;
            while index < self.active.len() {
                match self.active[index].receiver.try_recv() {
                    Ok(Ok(page)) => {
                        let worker = self.active.remove(index);
                        let _ = worker.handle.join();
                        if !page.cacheable {
                            self.uncacheable.insert(worker.page);
                        }
                        self.fresh.insert(worker.page, page.fields);
                    }
                    Ok(Err(error)) => {
                        let worker = self.active.remove(index);
                        let _ = worker.handle.join();
                        first_error.get_or_insert(error);
                    }
                    Err(mpsc::TryRecvError::Empty) => index += 1,
                    Err(mpsc::TryRecvError::Disconnected) => {
                        let worker = self.active.remove(index);
                        let _ = worker.handle.join();
                        first_error
                            .get_or_insert_with(|| "OCR worker stopped unexpectedly.".into());
                    }
                }
            }
        }
        if let Some(error) = first_error {
            Err(error)
        } else {
            Ok(())
        }
    }
    fn check_field_limit(&self) -> Result<()> {
        if self.found.len() > crate::constants::MAX_DETECTION_FIELDS {
            Err("Detection exceeded 2,000 fields; narrow the page range.".into())
        } else {
            Ok(())
        }
    }
}

/// A detection request for any number of pages. The pages are recognized in
/// chunks so each batch of workers and page results stays bounded, but the
/// caller gets one result set, one review flow, and one edit. A cancelled or
/// failed chunk still leaves the PDF unchanged.
pub(crate) struct DetectionRun {
    pub document: u64,
    pub language: String,
    pub revision: u64,
    pub operation: u64,
    pub generation: u64,
    pub total: usize,
    pub found: Vec<DetectedField>,
    pub fresh: HashMap<usize, Vec<DetectedField>>,
    uncacheable: HashSet<usize>,
    pub cached_pages: usize,
    pages: Vec<usize>,
    next_page: usize,
    cached: HashMap<usize, Vec<DetectedField>>,
    current: Option<Detection>,
    processed: usize,
    cancelled: bool,
}
impl DetectionRun {
    pub fn new(
        document: u64,
        revision: u64,
        operation: u64,
        generation: u64,
        pages: Vec<usize>,
        language: String,
    ) -> Result<Self> {
        if pages.is_empty() {
            return Err("Select at least one page to detect fields.".into());
        }
        if language_model(&language).is_none() {
            return Err("Unknown OCR language.".into());
        }
        Ok(Self {
            document,
            language,
            revision,
            operation,
            generation,
            total: pages.len(),
            found: vec![],
            fresh: HashMap::new(),
            uncacheable: HashSet::new(),
            cached_pages: 0,
            pages,
            next_page: 0,
            cached: HashMap::new(),
            current: None,
            processed: 0,
            cancelled: false,
        })
    }
    /// Page results from an earlier unchanged source file. The coordinator
    /// supplies only results for revision 0, so edits cannot reuse them.
    pub fn with_cache(mut self, cache: HashMap<usize, Vec<DetectedField>>) -> Self {
        self.cached = cache;
        self
    }
    /// Page results that may be reused by a later scan. Pages whose optional
    /// OCR pass failed keep their fallback fields for this operation only.
    pub fn take_cacheable_fresh(&mut self) -> HashMap<usize, Vec<DetectedField>> {
        let fresh = std::mem::take(&mut self.fresh);
        fresh
            .into_iter()
            .filter(|(page, _)| !self.uncacheable.contains(page))
            .collect()
    }
    pub fn cacheable_fresh(&self) -> HashMap<usize, Vec<DetectedField>> {
        self.fresh
            .iter()
            .filter(|(page, _)| !self.uncacheable.contains(page))
            .map(|(page, fields)| (*page, fields.clone()))
            .collect()
    }
    pub fn cancel(&mut self) {
        self.cancelled = true;
        if let Some(job) = &self.current {
            job.cancel();
        }
    }
    pub fn processed(&self) -> usize {
        self.processed + self.current.as_ref().map_or(0, |job| job.processed)
    }
    /// Advance the current chunk. Returns true after the last chunk is done
    /// and all fields are combined. On error, completed page results stay in
    /// `fresh` for the cache, but no fields are installed.
    pub fn advance(&mut self, doc: &PdfDocument) -> Result<bool> {
        if self.cancelled {
            // A page can finish after cancel is set but before this call.
            // Drain it into `fresh` so the coordinator can cache the work.
            if let Some(mut job) = self.current.take() {
                let _ = job.drain();
                self.processed += job.processed;
                self.fresh.extend(std::mem::take(&mut job.fresh));
                self.uncacheable
                    .extend(std::mem::take(&mut job.uncacheable));
            }
            return Err("Field detection cancelled; no fields were created.".into());
        }
        loop {
            if self.current.is_none() && !self.start_next()? {
                self.name_and_sort(doc)?;
                return Ok(true);
            }
            let job = self.current.as_mut().expect("a detection chunk is active");
            match job.advance(doc) {
                Ok(false) => return Ok(false),
                Ok(true) => {
                    let mut job = self.current.take().expect("the chunk is active");
                    self.processed += job.processed;
                    self.cached_pages += job.cached_pages;
                    self.fresh.extend(std::mem::take(&mut job.fresh));
                    self.uncacheable
                        .extend(std::mem::take(&mut job.uncacheable));
                    self.found.extend(std::mem::take(&mut job.found));
                    if self.found.len() > crate::constants::MAX_DETECTION_FIELDS {
                        return Err(
                            "Detection exceeded 2,000 fields; narrow the page range.".into()
                        );
                    }
                }
                Err(message) => {
                    let mut job = self.current.take().expect("the chunk is active");
                    self.processed += job.processed;
                    self.fresh.extend(std::mem::take(&mut job.fresh));
                    self.uncacheable
                        .extend(std::mem::take(&mut job.uncacheable));
                    return Err(message);
                }
            }
        }
    }
    /// Assign clear names against the fields already in the document, then
    /// sort the combined chunks. One pass covers the whole run, so naming does
    /// not rescan the document once per chunk.
    fn name_and_sort(&mut self, doc: &PdfDocument) -> Result<()> {
        if self.found.is_empty() {
            return Ok(());
        }
        let mut used = crate::forms::existing_names(doc)?;
        // Recheck may have improved labels after the candidate pass.
        // Regenerate names from final labels before enforcing uniqueness.
        for field in &mut self.found {
            field.spec.name =
                viewer_core::names::for_field(field.spec.page, &field.spec.label, &used);
        }
        clear_names(&mut self.found, &mut used);
        self.found.sort_by(|a, b| {
            a.spec
                .page
                .cmp(&b.spec.page)
                .then(a.spec.rect.top.total_cmp(&b.spec.rect.top))
                .then(a.spec.rect.left.total_cmp(&b.spec.rect.left))
        });
        Ok(())
    }
    fn start_next(&mut self) -> Result<bool> {
        if self.next_page >= self.pages.len() {
            return Ok(false);
        }
        let end = (self.next_page + crate::constants::DETECTION_CHUNK_PAGES).min(self.pages.len());
        let chunk = self.pages[self.next_page..end].to_vec();
        self.next_page = end;
        let mut cached = HashMap::new();
        for page in &chunk {
            if let Some(fields) = self.cached.remove(page) {
                cached.insert(*page, fields);
            }
        }
        self.current = Some(Detection::new(chunk, self.language.clone())?.with_cache(cached));
        Ok(true)
    }
}
pub(crate) fn snapshot(doc: &PdfDocument, page: usize, name_prefix: String) -> Result<PageInput> {
    let native = doc.load_page(page as i32).map_err(err)?;
    let bounds = native.bounds().map_err(err)?;
    let scale = (crate::constants::OCR_SOURCE_DPI / crate::constants::PDF_STANDARD_DPI)
        .min(
            (crate::constants::DETECTION_MAX_PIXELS / (bounds.width() * bounds.height()) as f64)
                .sqrt() as f32,
        )
        .min(crate::constants::DETECTION_MAX_DIMENSION / bounds.width().max(bounds.height()));
    if !scale.is_finite() || scale < crate::constants::DETECTION_MIN_SCALE {
        return Err("Page dimensions exceed field-detection limits.".into());
    }
    let pix = native
        .to_pixmap(
            &Matrix::new_scale(scale, scale),
            &Colorspace::device_gray(),
            false,
            false,
        )
        .map_err(err)?;
    let (width, height) = (pix.width(), pix.height());
    let mut gray = Vec::with_capacity(width as usize * height as usize);
    for y in 0..height as usize {
        gray.extend_from_slice(&pix.samples()[y * pix.stride() as usize..][..width as usize]);
    }
    let mut words = vec![];
    let mut vectors = vec![];
    let mut blanks = vec![];
    let mut images = vec![];
    let text = native
        .to_text_page(TextPageFlags::PRESERVE_IMAGES)
        .map_err(err)?;
    for block in text.blocks() {
        if block.image().is_some() {
            let b = block.bounds();
            images.push(TextRect {
                left: b.x0 - bounds.x0,
                top: b.y0 - bounds.y0,
                right: b.x1 - bounds.x0,
                bottom: b.y1 - bounds.y0,
            });
            continue;
        }
        for line in block.lines() {
            if words.len() > crate::constants::MAX_WORDS {
                break;
            }
            let chars = line
                .chars()
                .filter_map(|ch| {
                    let c = ch.char()?;
                    let q = ch.quad();
                    Some((
                        c,
                        TextRect {
                            left: q.ul.x.min(q.ll.x) - bounds.x0,
                            top: q.ul.y.min(q.ur.y) - bounds.y0,
                            right: q.ur.x.max(q.lr.x) - bounds.x0,
                            bottom: q.ll.y.max(q.lr.y) - bounds.y0,
                        },
                    ))
                })
                .collect::<Vec<_>>();
            collect_text_line(chars, &mut words, &mut blanks, &mut vectors);
        }
    }
    let mut circles = vec![];
    for drawing in native
        .drawings()
        .map_err(err)?
        .into_iter()
        .take(crate::constants::MAX_DRAWINGS)
    {
        if drawing
            .items
            .iter()
            .filter(|i| matches!(i, DrawingItem::Curve(..)))
            .count()
            >= crate::constants::MIN_CURVE_COUNT
        {
            let r = drawing.rect;
            if r.width() >= crate::constants::CIRCLE_WIDTH_RANGE.0
                && r.width() <= crate::constants::CIRCLE_WIDTH_RANGE.1
                && (r.width() - r.height()).abs() < crate::constants::MAX_CIRCLE_DIFF
            {
                circles.push(TextRect {
                    left: r.x0 - bounds.x0,
                    top: r.y0 - bounds.y0,
                    right: r.x1 - bounds.x0,
                    bottom: r.y1 - bounds.y0,
                });
            }
        }
        for item in drawing
            .items
            .into_iter()
            .take(crate::constants::MAX_ITEMS_PER_DRAWING)
        {
            match item {
                DrawingItem::Rect { rect, .. } => vectors.push(TextRect {
                    left: rect.x0 - bounds.x0,
                    top: rect.y0 - bounds.y0,
                    right: rect.x1 - bounds.x0,
                    bottom: rect.y1 - bounds.y0,
                }),
                DrawingItem::Line(a, b)
                    if (a.y - b.y).abs() < 1.
                        && (a.x - b.x).abs() > crate::constants::MIN_LINE_LENGTH =>
                {
                    vectors.push(TextRect {
                        left: a.x.min(b.x) - bounds.x0,
                        top: a.y.min(b.y) - bounds.y0,
                        right: a.x.max(b.x) - bounds.x0,
                        bottom: a.y.max(b.y) - bounds.y0,
                    })
                }
                _ => {}
            }
        }
    }
    let mut blocked = vec![];
    for f in crate::forms::page(doc, page)? {
        blocked.push(f.spec.rect);
        if let Some(c) = f.detection {
            blocked.push(c.origin);
        }
    }
    blocked.extend(crate::forms::suppressed(doc, page)?);
    // Raster analysis turns artwork inside embedded images (seal
    // checkerboards, photo edges) into convincing little boxes. Exclude
    // small images from detection; supplement sparse native text when a scan
    // image covers nearly the full page.
    let page_area = bounds.width() * bounds.height();
    let native_chars = words
        .iter()
        .map(|word| word.text.chars().filter(|ch| ch.is_alphanumeric()).count())
        .sum::<usize>();
    // Some scanners and PDF optimizers store one scanned page as several
    // image tiles or strips, so no image alone covers the page. Scan pieces
    // are structural: they span the full width or height of the page, or
    // they are large enough to be a scan tile rather than an overlaid
    // figure. The seal and signature graphics a born-digital certificate
    // pastes over its background are neither, which keeps them out of both
    // the coverage measure and the scan-piece protection below. Treat the
    // page as a scan when scan pieces together cover it the way one scan
    // image would: most of the area, spanning the full page. Coverage is
    // the exact union — overlapping pieces must not count twice, and strips
    // too small for any per-image size cutoff still add up.
    let scan_piece = |r: &TextRect| {
        let width = (r.right - r.left).max(0.);
        let height = (r.bottom - r.top).max(0.);
        width >= 0.95 * bounds.width()
            || height >= 0.95 * bounds.height()
            || width * height >= 0.20 * page_area
    };
    // Clamping an off-page image can invert its rectangle; the empty
    // intersection must be dropped or the union would measure coverage that
    // does not exist.
    let pieces = images
        .iter()
        .enumerate()
        .map(|(index, r)| {
            (
                index,
                TextRect {
                    left: r.left.max(0.),
                    top: r.top.max(0.),
                    right: r.right.min(bounds.width()),
                    bottom: r.bottom.min(bounds.height()),
                },
            )
        })
        .filter(|(_, r)| r.left < r.right && r.top < r.bottom)
        .filter(|(_, r)| scan_piece(r))
        .collect::<Vec<_>>();
    let rects = pieces.iter().map(|(_, r)| *r).collect::<Vec<_>>();
    let coverage = union_area(&rects) / page_area.max(1.);
    let (mut span_left, mut span_top) = (f32::MAX, f32::MAX);
    let (mut span_right, mut span_bottom) = (f32::NEG_INFINITY, f32::NEG_INFINITY);
    for r in &rects {
        span_left = span_left.min(r.left);
        span_top = span_top.min(r.top);
        span_right = span_right.max(r.right);
        span_bottom = span_bottom.max(r.bottom);
    }
    let scan_dominated = !rects.is_empty()
        && coverage >= 0.75
        && span_left <= 0.05 * bounds.width()
        && span_top <= 0.05 * bounds.height()
        && span_right >= 0.95 * bounds.width()
        && span_bottom >= 0.95 * bounds.height();
    let supplement_ocr = scan_dominated && words.len() <= 5 && native_chars <= 24;
    // An overlay stamp is structurally identical to a scan strip — full
    // width, thin — but it adds no coverage the genuine pieces do not already
    // have, and its artwork is not scan content.
    let redundant = redundant_pieces(&rects);
    let scan_content = pieces
        .iter()
        .zip(&redundant)
        .filter(|(_, repeat)| !**repeat)
        .map(|((index, _), _)| *index)
        .collect::<std::collections::HashSet<_>>();
    let kept_scan_rects = pieces
        .iter()
        .zip(&redundant)
        .filter(|(_, repeat)| !**repeat)
        .map(|((_, rect), _)| *rect)
        .collect::<Vec<_>>();
    // A control-sized bitmap is exempt from the artwork block only when its
    // interior is mostly white. Hollow and checkmarked checkbox bitmaps are;
    // a solid bitmap is a bullet or ornament whose solid fill the raster pass
    // would otherwise pair with a side caption as a marked checkbox.
    let interior_dark = |r: &TextRect| {
        let inset_x = (r.right - r.left) * 0.2;
        let inset_y = (r.bottom - r.top) * 0.2;
        let x0 = ((r.left + inset_x) * scale).max(0.) as usize;
        let y0 = ((r.top + inset_y) * scale).max(0.) as usize;
        let x1 = (((r.right - inset_x) * scale) as usize).min(width as usize);
        let y1 = (((r.bottom - inset_y) * scale) as usize).min(height as usize);
        if x0 >= x1 || y0 >= y1 {
            return 0.;
        }
        let mut dark = 0usize;
        let mut total = 0usize;
        for y in y0..y1 {
            for x in x0..x1 {
                total += 1;
                if gray[y * width as usize + x] < 128 {
                    dark += 1;
                }
            }
        }
        dark as f32 / total as f32
    };
    blocked.extend(
        images
            .into_iter()
            .enumerate()
            .filter(|(index, r)| {
                // Scan pieces are the document content itself: strip and
                // tile scans are cut into pieces small enough for the
                // artwork filter, so blocking them would suppress every
                // control the scan contains. Overlaid artwork — a seal,
                // signature, or watermark stamp pasted over the scan — adds
                // no coverage of its own and stays blocked, as does every
                // image on a page that is not scan-dominated at all.
                if scan_dominated && scan_content.contains(index) {
                    return false;
                }
                // A duplicated scan strip, or one image that reprints
                // several kept strips, is the same content as the kept
                // copies. Blocking that reprint would suppress every
                // control in the reprinted region.
                if scan_dominated {
                    let clamped = TextRect {
                        left: r.left.max(0.),
                        top: r.top.max(0.),
                        right: r.right.min(bounds.width()),
                        bottom: r.bottom.min(bounds.height()),
                    };
                    if reprints_kept_scan(clamped, &kept_scan_rects) {
                        return false;
                    }
                }
                let (width, height) = (r.right - r.left, r.bottom - r.top);
                let area = width.max(0.) * height.max(0.);
                // A checkbox can be a tiny bitmap in a born-digital page. An image no
                // larger than a control in either dimension keeps its chance at
                // detection; bigger artwork (seals, photos, logos) only produces
                // convincing noise boxes under raster analysis.
                let control_sized = width <= crate::constants::MAX_CHECKBOX_SIZE
                    && height <= crate::constants::MAX_CHECKBOX_SIZE;
                let exempt =
                    control_sized && interior_dark(r) < crate::constants::MAX_BOX_INTERIOR_DARK;
                area > 0. && area <= 0.20 * page_area && !exempt
            })
            .map(|(_, r)| r),
    );
    Ok(PageInput {
        page,
        width,
        height,
        gray,
        scale,
        words,
        vectors,
        blanks,
        circles,
        blocked,
        name_prefix,
        supplement_ocr,
        scan_dominated,
    })
}

/// Split one extracted text line into words, underscore blanks, and checkbox
/// glyphs. Merging a whole line into one word made its rect span every blank
/// on the line, so occupancy checks discarded those fields; printed forms
/// (Word "Print to PDF") have no vectors for the detector to fall back on.
fn collect_text_line(
    chars: Vec<(char, TextRect)>,
    words: &mut Vec<Word>,
    blanks: &mut Vec<TextRect>,
    vectors: &mut Vec<TextRect>,
) {
    fn flush_word(words: &mut Vec<Word>, value: &mut String, rect: &mut Option<TextRect>) {
        if let Some(rect) = rect.take()
            && !value.trim().is_empty()
            && words.len() <= crate::constants::MAX_WORDS
        {
            words.push(Word {
                text: std::mem::take(value).trim().into(),
                rect,
                confidence: 1.,
            });
        } else {
            value.clear();
        }
    }
    fn flush_blank(blanks: &mut Vec<TextRect>, run: &mut Option<TextRect>) {
        if let Some(rect) = run.take()
            && rect.right - rect.left >= 15.
        {
            blanks.push(TextRect {
                left: rect.left,
                top: rect.bottom,
                right: rect.right,
                bottom: rect.bottom,
            });
        }
    }
    // Wingdings/ZapfDingbats ballot boxes and Unicode empty squares.
    const CHECKBOX_GLYPHS: &[char] = &['\u{f0a8}', '\u{f071}', '☐', '□', '▢'];
    let mut value = String::new();
    let mut word_rect: Option<TextRect> = None;
    let mut run: Option<TextRect> = None;
    for (c, rect) in chars {
        if c == '_' {
            flush_word(words, &mut value, &mut word_rect);
            run = Some(run.map_or(rect, |r| r.union(rect)));
            continue;
        }
        flush_blank(blanks, &mut run);
        if CHECKBOX_GLYPHS.contains(&c) {
            flush_word(words, &mut value, &mut word_rect);
            vectors.push(rect);
        } else if c.is_whitespace() {
            flush_word(words, &mut value, &mut word_rect);
        } else {
            if value.len() > crate::constants::MAX_VALUE_LEN {
                flush_word(words, &mut value, &mut word_rect);
            }
            value.push(c);
            word_rect = Some(word_rect.map_or(rect, |r| r.union(rect)));
        }
    }
    flush_blank(blanks, &mut run);
    flush_word(words, &mut value, &mut word_rect);
}
struct Scratch(PathBuf);
impl Scratch {
    fn new() -> Result<Self> {
        for n in 0..crate::constants::MAX_SCRATCH_ATTEMPTS {
            let path = std::env::temp_dir().join(format!(
                "pdfree-ocr-{}-{}-{n}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_or(0, |elapsed| elapsed.as_nanos())
            ));
            let builder = fs::DirBuilder::new();
            #[cfg(unix)]
            let builder = {
                use std::os::unix::fs::DirBuilderExt;
                let mut builder = builder;
                builder.mode(0o700);
                builder
            };
            match builder.create(&path) {
                Ok(()) => return Ok(Self(path)),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(err(e)),
            }
        }
        Err("Could not reserve OCR scratch space.".into())
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
#[cfg(all(test, unix))]
#[test]
fn ocr_scratch_directories_are_private_at_creation() {
    use std::os::unix::fs::PermissionsExt;

    let scratch = Scratch::new().unwrap();
    let mode = fs::metadata(&scratch.0).unwrap().permissions().mode();
    assert_eq!(mode & 0o077, 0);
}

pub(crate) fn ocr(
    input: &PageInput,
    factor: u32,
    psm: &str,
    language: &str,
    cancel: &AtomicBool,
) -> Result<Vec<Word>> {
    let runtime = ocr_runtime(language)?;
    let scratch = Scratch::new()?;
    let image = scratch.0.join("page.png");
    let output = scratch.0.join("result");
    let w = input.width / factor;
    let h = input.height / factor;
    let mut pixels = Vec::with_capacity((w * h) as usize);
    for y in 0..h {
        for x in 0..w {
            pixels.push(input.gray[((y * factor) * input.width + x * factor) as usize]);
        }
    }
    {
        let f = OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(&image)
            .map_err(err)?;
        let mut encoder = png::Encoder::new(f, w, h);
        encoder.set_color(png::ColorType::Grayscale);
        encoder.set_depth(png::BitDepth::Eight);
        encoder
            .write_header()
            .map_err(err)?
            .write_image_data(&pixels)
            .map_err(err)?;
    }
    let stdout = File::create(scratch.0.join("stdout")).map_err(err)?;
    let stderr = File::create(scratch.0.join("stderr")).map_err(err)?;
    let mut cmd = Command::new(runtime.executable);
    cmd.arg(&image)
        .arg(&output)
        .args([
            "-l",
            runtime.code,
            "--psm",
            psm,
            "--dpi",
            &((input.scale * 72. / factor as f32).round() as u32).to_string(),
        ])
        .env("OMP_THREAD_LIMIT", "1")
        .stdin(Stdio::null())
        .stdout(stdout)
        .stderr(stderr);
    if let Some(tessdata) = runtime.tessdata {
        cmd.arg("--tessdata-dir").arg(tessdata);
    }
    cmd.arg("tsv");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    let mut child = cmd.spawn().map_err(err)?;
    let started = Instant::now();
    loop {
        if cancel.load(Ordering::Acquire)
            || started.elapsed() > Duration::from_secs(crate::constants::OCR_TIMEOUT_SECS)
        {
            let _ = child.kill();
            let _ = child.wait();
            return Err("OCR cancelled or exceeded its 30-second page limit.".into());
        }
        if let Some(status) = child.try_wait().map_err(err)? {
            if !status.success() {
                return Err(
                    "Offline OCR could not recognize this page. Manual fields remain available."
                        .into(),
                );
            }
            break;
        }
        thread::sleep(Duration::from_millis(crate::constants::OCR_POLL_MILLIS));
    }
    let mut text = String::new();
    File::open(output.with_extension("tsv"))
        .map_err(err)?
        .take(crate::constants::OCR_OUTPUT_LIMIT as u64)
        .read_to_string(&mut text)
        .map_err(err)?;
    if text.len() > crate::constants::OCR_OUTPUT_LIMIT - 1 {
        return Err("OCR output exceeded the safe page limit.".into());
    }
    parse_tsv(&text, input.scale / factor as f32)
}
fn parse_tsv(text: &str, scale: f32) -> Result<Vec<Word>> {
    let mut words = vec![];
    for line in text.lines().skip(1).take(crate::constants::MAX_TSV_LINES) {
        let p = line.splitn(12, '\t').collect::<Vec<_>>();
        if p.len() != 12
            || p[0] != "5"
            || p[11].trim().is_empty()
            || p[11].chars().all(|c| matches!(c, '_' | '-' | '|'))
        {
            continue;
        }
        let n = |i: usize| {
            p[i].parse::<f32>()
                .map_err(|_| "Invalid OCR geometry".to_string())
        };
        let (x, y, w, h) = (n(6)? / scale, n(7)? / scale, n(8)? / scale, n(9)? / scale);
        let confidence = n(10)? / 100.;
        if ![x, y, w, h, confidence].iter().all(|v| v.is_finite()) || w <= 0. || h <= 0. {
            continue;
        }
        words.push(Word {
            text: p[11].into(),
            rect: TextRect {
                left: x,
                top: y,
                right: x + w,
                bottom: y + h,
            },
            confidence,
        });
    }
    if words.len() > crate::constants::MAX_OCR_WORDS {
        return Err("OCR page exceeds 10,000 words.".into());
    }
    Ok(words)
}
fn overlap(a: TextRect, b: TextRect) -> f32 {
    let intersection = (a.right.min(b.right) - a.left.max(b.left)).max(0.)
        * (a.bottom.min(b.bottom) - a.top.max(b.top)).max(0.);
    intersection / ((a.right - a.left) * (a.bottom - a.top)).max(1.)
}
/// Exact union area of axis-aligned rectangles by an x-edge sweep. Scan
/// coverage needs the union, not the sum: overlapping images must not count
/// twice, and strip pieces too small for any per-image cutoff still add up.
/// Degenerate rectangles — including inverted ones, which clamping an
/// off-page image can produce — contribute nothing.
fn union_area(rects: &[TextRect]) -> f32 {
    let rects = rects
        .iter()
        .filter(|r| r.left < r.right && r.top < r.bottom)
        .copied()
        .collect::<Vec<_>>();
    let mut xs = rects
        .iter()
        .flat_map(|r| [r.left, r.right])
        .collect::<Vec<_>>();
    xs.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    xs.dedup();
    let mut area = 0f32;
    for strip in xs.windows(2) {
        let (x0, x1) = (strip[0], strip[1]);
        if x1 <= x0 {
            continue;
        }
        let mut spans = rects
            .iter()
            .filter(|r| r.left <= x0 && r.right >= x1)
            .map(|r| (r.top.min(r.bottom), r.top.max(r.bottom)))
            .collect::<Vec<_>>();
        spans.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
        let mut covered = 0f32;
        let mut open: Option<(f32, f32)> = None;
        for (top, bottom) in spans {
            open = Some(match open {
                Some((start, end)) if top <= end => (start, end.max(bottom)),
                Some((start, end)) => {
                    covered += end - start;
                    (top, bottom)
                }
                None => (top, bottom),
            });
        }
        if let Some((start, end)) = open {
            covered += end - start;
        }
        area += (x1 - x0) * covered;
    }
    area
}
fn piece_area(r: TextRect) -> f32 {
    (r.right - r.left).max(0.) * (r.bottom - r.top).max(0.)
}
fn nearly_same_rect(a: TextRect, b: TextRect) -> bool {
    overlap(a, b) >= 0.99 && overlap(b, a) >= 0.99
}
/// A redundant image is still scan content when it reprints one kept scan
/// piece, or when kept pieces that sit inside it reconstruct the same
/// rectangle. An overlay is covered by the scan without containing those
/// pieces, so it stays blocked.
fn reprints_kept_scan(piece: TextRect, kept: &[TextRect]) -> bool {
    if kept.iter().any(|other| nearly_same_rect(piece, *other)) {
        return true;
    }
    let contained = kept
        .iter()
        .copied()
        .filter(|other| overlap(*other, piece) >= 0.99)
        .collect::<Vec<_>>();
    contained.len() >= 2
        && piece_area(piece) > 0.
        && union_area(&contained) >= 0.99 * piece_area(piece)
}
/// A piece is redundant when it contributes almost none of its own area.
/// Unique coverage, including a thin strip, is kept; a duplicate or an
/// overlay already covered by other pieces is not.
fn adds_coverage(gain: f32, piece: TextRect) -> bool {
    let area = piece_area(piece);
    area > 0. && gain >= 0.01 * area
}
fn coverage_gain(kept: &[TextRect], piece: TextRect) -> f32 {
    let mut candidate = kept.to_vec();
    candidate.push(piece);
    union_area(&candidate) - union_area(kept)
}
/// Which scan pieces add no coverage of their own. A piece already covered
/// by the other kept pieces is an overlay — a stamp or watermark pasted over
/// the scan — not scan content, so the artwork block still applies to it.
/// The first pass is greedy in stream order so a duplicated strip keeps its
/// first copy. A second pass then flags any kept piece the remaining kept
/// pieces already cover, which catches an overlay painted before the scan.
fn redundant_pieces(rects: &[TextRect]) -> Vec<bool> {
    let mut kept: Vec<TextRect> = Vec::new();
    let mut flags = rects
        .iter()
        .map(|r| {
            if adds_coverage(coverage_gain(&kept, *r), *r) {
                kept.push(*r);
                false
            } else {
                true
            }
        })
        .collect::<Vec<_>>();
    let kept_indices = flags
        .iter()
        .enumerate()
        .filter(|(_, redundant)| !**redundant)
        .map(|(index, _)| index)
        .collect::<Vec<_>>();
    for &index in &kept_indices {
        let others = kept_indices
            .iter()
            .filter(|&&other| other != index)
            .map(|&other| rects[other])
            .collect::<Vec<_>>();
        if !adds_coverage(coverage_gain(&others, rects[index]), rects[index]) {
            flags[index] = true;
        }
    }
    flags
}
fn duplicate_ocr(native: &Word, ocr: &Word) -> bool {
    overlap(native.rect, ocr.rect) > 0.5 || overlap(ocr.rect, native.rect) > 0.5
}
fn rotate_rect(r: TextRect, angle: f32, cx: f32, cy: f32) -> TextRect {
    let (s, c) = angle.sin_cos();
    let mut out = TextRect {
        left: f32::INFINITY,
        top: f32::INFINITY,
        right: f32::NEG_INFINITY,
        bottom: f32::NEG_INFINITY,
    };
    for (x, y) in [
        (r.left, r.top),
        (r.right, r.top),
        (r.right, r.bottom),
        (r.left, r.bottom),
    ] {
        let (x, y) = (x - cx, y - cy);
        let (x, y) = (c * x + s * y + cx, -s * x + c * y + cy);
        out.left = out.left.min(x);
        out.top = out.top.min(y);
        out.right = out.right.max(x);
        out.bottom = out.bottom.max(y);
    }
    out
}
fn deskew(input: &mut PageInput, cancel: &AtomicBool) -> Result<f32> {
    if !input.vectors.is_empty() {
        return Ok(0.);
    }
    let step = (input.width / 700).max(2) as usize;
    let w = input.width as usize;
    let h = input.height as usize;
    let mut points = vec![];
    for y in (0..h).step_by(step) {
        for x in (0..w).step_by(step) {
            let dark = (y..(y + step).min(h)).any(|yy| {
                (x..(x + step).min(w))
                    .any(|xx| input.gray[yy * w + xx] < crate::constants::DARK_PIXEL_THRESHOLD)
            });
            if dark {
                points.push((x as f32 / step as f32, y as f32 / step as f32));
            }
        }
    }
    if points.len() < crate::constants::MIN_POINTS_FOR_DESKEW {
        return Ok(0.);
    }
    let mut best = (0_f32, 0_f64);
    for degree in
        -crate::constants::DESKEW_ANGLE_MAX_DEGREES..=crate::constants::DESKEW_ANGLE_MAX_DEGREES
    {
        let angle = (degree as f32 * crate::constants::DESKEW_ANGLE_STEP_DEGREES).to_radians();
        let (s, c) = angle.sin_cos();
        let mut rows = vec![0_u32; h / step + w / step + 256];
        for (x, y) in &points {
            let row = (y * c - x * s + (w / step) as f32 + 64.).round() as usize;
            if row < rows.len() {
                rows[row] += 1;
            }
        }
        let score = rows.iter().map(|n| f64::from(*n).powi(2)).sum::<f64>();
        if score > best.1 {
            best = (angle, score);
        }
    }
    let angle = best.0;
    if angle.abs() < crate::constants::DESKEW_MIN_ANGLE_RADIANS {
        return Ok(0.);
    }
    let (s, c) = angle.sin_cos();
    let (cx, cy) = (w as f32 / 2., h as f32 / 2.);
    let mut gray = vec![255; input.gray.len()];
    for y in 0..h {
        if cancel.load(Ordering::Acquire) {
            return Err("Field detection cancelled.".into());
        }
        for x in 0..w {
            let (dx, dy) = (x as f32 - cx, y as f32 - cy);
            let sx = (c * dx - s * dy + cx).round() as i32;
            let sy = (s * dx + c * dy + cy).round() as i32;
            if sx >= 0 && sy >= 0 && (sx as usize) < w && (sy as usize) < h {
                gray[y * w + x] = input.gray[sy as usize * w + sx as usize];
            }
        }
    }
    input.gray = gray;
    let (cx, cy) = (cx / input.scale, cy / input.scale);
    for word in &mut input.words {
        word.rect = rotate_rect(word.rect, angle, cx, cy);
    }
    for r in &mut input.vectors {
        *r = rotate_rect(*r, angle, cx, cy);
    }
    for r in &mut input.blanks {
        *r = rotate_rect(*r, angle, cx, cy);
    }
    for r in &mut input.circles {
        *r = rotate_rect(*r, angle, cx, cy);
    }
    for r in &mut input.blocked {
        *r = rotate_rect(*r, angle, cx, cy);
    }
    Ok(angle)
}
fn label_distance(w: &Word, r: TextRect, checkbox: bool, line: bool) -> Option<f32> {
    let vertical = (w.rect.top - r.top).abs();
    let left = r.left - w.rect.right;
    let above = r.top - w.rect.bottom;
    let right = w.rect.left - r.right;
    let reaches_line =
        !line || w.rect.bottom >= r.bottom - crate::constants::OPEN_LINE_LABEL_OVERLAP;
    // A caption overlapping the box's own line is a same-line caption; only
    // vertical separation penalizes it, so it beats a heading one line over.
    // Only small controls read this way: a tall field overlaps every row it
    // spans, so zeroing there would let a lower row's word outscore the real
    // caption beside the field's top line.
    let aligned = checkbox && w.rect.top < r.bottom && w.rect.bottom > r.top;
    let penalty = if aligned { 0. } else { vertical * 2. };
    if checkbox
        && (-2. ..=crate::constants::CHECKBOX_RIGHT_MAX).contains(&right)
        && vertical < crate::constants::CHECKBOX_VERTICAL_TOLERANCE
    {
        Some(right + penalty)
    } else if (-3. ..=crate::constants::CHECKBOX_LEFT_MAX).contains(&left)
        && vertical < crate::constants::CHECKBOX_ABOVE_MAX
        && reaches_line
    {
        Some(left + penalty)
    } else if (-3. ..=crate::constants::CHECKBOX_ABOVE_MAX_ALT).contains(&above)
        && w.rect.left < r.right
        && w.rect.right > r.left - crate::constants::CHECKBOX_LEFT_MIN
        && reaches_line
    {
        Some(above * 2. + (w.rect.left - r.left).abs() * 0.2)
    } else {
        None
    }
}

fn has_useful_label(label: &str) -> bool {
    let lower = label.to_ascii_lowercase();
    [
        "name",
        "address",
        "email",
        "phone",
        "date",
        "dob",
        "signature",
        "signed by",
        "taken",
        "amount",
        "quantity",
        "price",
        "total",
        "number of",
        "age",
        "notes",
        "comment",
        "description",
        "city",
        "state",
        "postal",
        "zip",
        "country",
        "account",
        "code",
        "company",
        "title",
        "first",
        "last",
        "birth",
        "gender",
        "reason",
        "response",
        "answer",
        "question",
        "other",
    ]
    .iter()
    .any(|term| lower.contains(term))
}

fn nearby_useful_word(
    words: &[Word],
    r: TextRect,
    checkbox: bool,
    line: bool,
) -> Option<(String, f32)> {
    // `label()` already owns the nearest line's contiguous segment. A useful
    // word on that line but outside the segment belongs to a neighboring field,
    // so only consider useful words on a different line.
    let nearest_line = words
        .iter()
        .filter_map(|word| label_distance(word, r, checkbox, line).map(|distance| (distance, word)))
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, word)| word.rect.top);
    words
        .iter()
        .filter(|word| has_useful_label(&word.text))
        .filter(|word| {
            nearest_line.is_none_or(|line| {
                (word.rect.top - line).abs() >= crate::constants::SAME_LINE_TOLERANCE
            })
        })
        .filter_map(|word| label_distance(word, r, checkbox, line).map(|distance| (distance, word)))
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, word)| {
            (
                word.text.trim().trim_end_matches(':').to_string(),
                word.confidence,
            )
        })
}
/// The certification line splits one date into three blanks:
/// "as of this ___ day of ______, 20__." Label each part clearly so the
/// sentence above the line does not become its caption.
fn certification_date_label(
    words: &[Word],
    r: TextRect,
    baseline: f32,
    blanks: &[TextRect],
) -> Option<&'static str> {
    let mut row = blanks
        .iter()
        .filter(|b| {
            (b.top - baseline).abs() < crate::constants::DATE_PART_ROW_TOLERANCE
                // Keep the current blank'"'"'s own local row; another date
                // field on the same line must not change its label.
                && (b.left - r.left).abs() < 400.
        })
        .collect::<Vec<_>>();
    row.sort_by(|a, b| a.left.total_cmp(&b.left));
    // Keep only the contiguous group around the current blank. Separate
    // date rows can share a baseline in different columns.
    let current = row.iter().position(|b| {
        (b.left - r.left).abs() < crate::constants::DATE_PART_ROW_TOLERANCE
            && (b.right - r.right).abs() < crate::constants::DATE_PART_ROW_TOLERANCE
    })?;
    let width = (r.right - r.left).max(10.);
    let gap_limit = (width * 4.).max(40.);
    let mut start = current;
    while start > 0 && row[start].left - row[start - 1].right <= gap_limit {
        start -= 1;
    }
    let mut end = current + 1;
    while end < row.len() && row[end].left - row[end - 1].right <= gap_limit {
        end += 1;
    }
    let group = &row[start..end];
    let index = current - start;
    if group.len() != 3 {
        return None;
    }
    let on_line =
        |w: &Word| (w.rect.top - baseline).abs() < crate::constants::DATE_PART_LINE_TOLERANCE;
    let word_after = |text: &str, x: f32, gap: f32| {
        words.iter().any(|w| {
            on_line(w) && w.text.eq_ignore_ascii_case(text) && (w.rect.left - x).abs() < gap
        })
    };
    let word_before = |text: &str, x: f32, gap: f32| {
        words.iter().any(|w| {
            on_line(w) && w.text.eq_ignore_ascii_case(text) && (w.rect.right - x).abs() < gap
        })
    };
    let day = word_after("day", group[0].right, crate::constants::DATE_PART_DAY_GAP);
    let of = word_before("of", group[1].left, crate::constants::DATE_PART_OF_GAP);
    let year = word_before("20", group[2].left, crate::constants::DATE_PART_YEAR_GAP)
        || word_before("19", group[2].left, crate::constants::DATE_PART_YEAR_GAP);
    (day && of && year).then_some(["Date (day)", "Date (month)", "Date (year)"][index])
}
/// The printed caption directly below a blank, if one starts under its left
/// edge. A form usually prints the caption under the blank, while the line
/// above may belong to the previous field.
fn caption_below(words: &[Word], r: TextRect) -> Option<(String, f32)> {
    let first = words
        .iter()
        .filter(|w| {
            let gap = w.rect.top - r.bottom;
            (0. ..=crate::constants::BELOW_LABEL_GAP).contains(&gap)
                && (w.rect.left - r.left).abs() <= crate::constants::BELOW_CAPTION_START_TOLERANCE
        })
        .min_by(|a, b| {
            a.rect
                .top
                .total_cmp(&b.rect.top)
                .then(a.rect.left.total_cmp(&b.rect.left))
        })?;
    let line_y = first.rect.top;
    let mut same = words
        .iter()
        .filter(|w| (w.rect.top - line_y).abs() < crate::constants::SAME_LINE_TOLERANCE)
        .collect::<Vec<_>>();
    same.sort_by(|a, b| a.rect.left.total_cmp(&b.rect.left));
    let start = same
        .iter()
        .position(|w| w.rect.left >= first.rect.left - 1.)?;
    let mut caption = vec![same[start]];
    for word in &same[start + 1..] {
        if word.rect.left - caption.last().unwrap().rect.right >= 12. {
            break;
        }
        caption.push(word);
    }
    let text = caption
        .iter()
        .map(|w| w.text.as_str())
        .collect::<Vec<_>>()
        .join(" ");
    let width = caption.last().unwrap().rect.right - caption[0].rect.left;
    Some((text, width))
}
/// A short caption printed on the blank's own line, to its right, such as
/// "________ Address". A printed blank after the words means they name the
/// next field on the row, not this one.
fn right_caption(words: &[Word], r: TextRect, blanks: &[TextRect]) -> Option<String> {
    right_caption_with_lines(words, r, blanks, &[])
}
/// A right caption must stop when any later answer area starts, including a
/// vector underline that is not stored as an underscore blank.
fn right_caption_with_lines(
    words: &[Word],
    r: TextRect,
    blanks: &[TextRect],
    open_lines: &[TextRect],
) -> Option<String> {
    let mut same = words
        .iter()
        .filter(|w| {
            (w.rect.top - r.top).abs() < crate::constants::DIRECT_LABEL_VERTICAL_TOLERANCE
                && w.rect.bottom >= r.bottom - 4.
                && w.rect.left >= r.right - 1.
        })
        .collect::<Vec<_>>();
    same.sort_by(|a, b| a.rect.left.total_cmp(&b.rect.left));
    let first = *same.first()?;
    if first.rect.left - r.right > crate::constants::RIGHT_CAPTION_MAX_GAP {
        return None;
    }
    // Underscore runs are stored separately from words. A following blank
    // on this line means the caption belongs to the next field.
    let next_blank = blanks.iter().chain(open_lines.iter()).any(|blank| {
        (blank.top - r.top).abs() < crate::constants::DIRECT_LABEL_VERTICAL_TOLERANCE
            && blank.left >= r.right - 1.
            && blank.left - r.left > crate::constants::DIRECT_LABEL_VERTICAL_TOLERANCE
    });
    if next_blank {
        return None;
    }
    // A printed underscore after the words is another blank, so the words
    // name that blank. "Date ____ Taken by ____" must not label the date
    // blank "Taken by".
    let blank = |w: &Word| !w.text.is_empty() && w.text.chars().all(|c| c == '_');
    if same.iter().skip(1).any(|w| blank(w)) {
        return None;
    }
    let mut text = first.text.clone();
    let mut right = first.rect.right;
    for word in same.iter().skip(1) {
        if text.split_whitespace().count() >= crate::constants::RIGHT_CAPTION_MAX_WORDS
            || word.rect.left - right >= crate::constants::RIGHT_CAPTION_MAX_GAP
        {
            break;
        }
        text.push(' ');
        text.push_str(&word.text);
        right = word.rect.right;
    }
    if caption_fragment(&text) || viewer_core::label::is_weak(&text) {
        return None;
    }
    Some(text)
}
fn signature_label(
    words: &[Word],
    r: TextRect,
    blanks: &[TextRect],
    open_lines: &[TextRect],
) -> Option<(String, f32)> {
    // The line above a signature blank may be an unrelated date sentence.
    // Only a caption that says "Signature" names the blank. "Date of
    // signature" and "Signature date" name a date, not a signature.
    let named = signature_caption;
    caption_below(words, r)
        .filter(|(text, _)| named(text))
        .map(|(text, _)| (text, 1.))
        .or_else(|| {
            right_caption_with_lines(words, r, blanks, open_lines)
                .filter(|text| named(text))
                .map(|text| (text, 1.))
        })
        .or_else(|| label(words, r, false, true).filter(|(text, _)| named(text)))
}

fn signature_caption(text: &str) -> bool {
    let words = text
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_ascii_lowercase)
        .collect::<Vec<_>>();
    words.iter().any(|word| word == "signature")
        && !words
            .iter()
            .any(|word| matches!(word.as_str(), "date" | "dated"))
}
/// A caption made only of function words ("FOR") or ending in a form of
/// "be" or "have" ("cash is") is a sentence fragment, not a field name.
/// Printed blanks inside prose can pick up such fragments from the sentence
/// around them.
fn caption_fragment(label: &str) -> bool {
    const FUNCTION_WORDS: &[&str] = &[
        "a", "an", "and", "as", "at", "by", "for", "from", "in", "of", "on", "or", "the", "to",
        "with",
    ];
    const BE_HAVE_WORDS: &[&str] = &[
        "am", "are", "be", "been", "being", "had", "has", "have", "is", "was", "were",
    ];
    let words = label
        .split_whitespace()
        .map(|word| word.trim_matches(|c: char| !c.is_ascii_alphanumeric()))
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>();
    let listed =
        |word: &str, list: &[&str]| list.iter().any(|item| word.eq_ignore_ascii_case(item));
    !words.is_empty()
        && (words.iter().all(|word| listed(word, FUNCTION_WORDS))
            || words.last().is_some_and(|word| listed(word, BE_HAVE_WORDS)))
}
/// A footer line must not label a field. It is a URL or a page number such
/// as "Page 1 of 7", not a normal caption that happens to contain "page".
/// Find the nearest short section heading above a field. A marker such as
/// ARTICLE or SECTION wins over an uppercase or title-case line. The field's
/// own caption is closer than the minimum gap, so it is not a heading.
fn nearest_heading(
    words: &[Word],
    r: TextRect,
    page_height: f32,
    allow_bare_marker: bool,
) -> Option<String> {
    let mut above = words
        .iter()
        .filter(|w| {
            w.rect.bottom <= r.top - crate::constants::HEADING_STRONG_MIN_GAP
                && w.rect.top >= 0.
                && w.rect.top < page_height - crate::constants::FOOTER_MARGIN
        })
        .collect::<Vec<_>>();
    above.sort_by(|a, b| {
        a.rect
            .top
            .total_cmp(&b.rect.top)
            .then(a.rect.left.total_cmp(&b.rect.left))
    });
    let mut lines: Vec<Vec<&Word>> = vec![];
    for word in above {
        if let Some(line) = lines.last_mut()
            && (line[0].rect.top - word.rect.top).abs() < crate::constants::SAME_LINE_TOLERANCE
        {
            line.push(word);
        } else {
            lines.push(vec![word]);
        }
    }
    let mut best: Option<(f32, String)> = None;
    for mut line in lines {
        line.sort_by(|a, b| a.rect.left.total_cmp(&b.rect.left));
        let top = line
            .iter()
            .map(|w| w.rect.top)
            .fold(f32::INFINITY, f32::min);
        let bottom = line
            .iter()
            .map(|w| w.rect.bottom)
            .fold(f32::NEG_INFINITY, f32::max);
        let gap = r.top - bottom;
        if gap < 0. || top >= page_height - crate::constants::FOOTER_MARGIN {
            continue;
        }
        let text = heading_text(&line);
        if text.is_empty()
            || text.chars().count() > crate::constants::HEADING_MAX_CHARS
            || viewer_core::label::is_weak(&text)
        {
            continue;
        }
        let rank = heading_rank(&text);
        // A bare marker is useful only when the weak label supplies an amount.
        // Keep long prose lines and other bare markers out here.
        if rank > 2 && !(allow_bare_marker && viewer_core::label::heading_is_bare_marker(&text)) {
            continue;
        }
        // The minimum gap keeps a field's own weak caption prose from naming
        // it. A strong uppercase or section-marker line always names its
        // section well even when it sits close above the first control.
        let min_gap = if rank <= 1 {
            crate::constants::HEADING_STRONG_MIN_GAP
        } else {
            crate::constants::HEADING_MIN_GAP
        };
        if !(min_gap..=crate::constants::HEADING_MAX_GAP).contains(&gap) {
            continue;
        }
        // Nearby text is more useful than a far section marker; rank is only
        // a small preference.
        let score = gap + f32::from(rank) * crate::constants::HEADING_RANK_BONUS;
        if best
            .as_ref()
            .is_none_or(|(best_score, _)| score < *best_score)
        {
            best = Some((score, text));
        }
    }
    best.map(|(_, text)| text)
}

fn heading_text(line: &[&Word]) -> String {
    let mut text = String::new();
    let mut right = f32::NEG_INFINITY;
    for word in line {
        if !text.is_empty() && word.rect.left - right > crate::constants::HEADING_JOIN_GAP {
            break;
        }
        if !text.is_empty() {
            text.push(' ');
        }
        text.push_str(word.text.trim());
        right = word.rect.right;
    }
    text.trim().trim_end_matches(':').trim().to_string()
}

fn heading_rank(text: &str) -> u8 {
    if viewer_core::label::has_section_marker(text) {
        // A topic after the marker names the section. A bare marker such as
        // "EXHIBIT 1" is not a field name by itself.
        return if viewer_core::label::heading_is_bare_marker(text) {
            3
        } else {
            0
        };
    }
    let letters = text.chars().filter(|c| c.is_alphabetic()).count();
    if letters >= 3
        && text
            .chars()
            .filter(|c| c.is_alphabetic())
            .all(char::is_uppercase)
    {
        return 1;
    }
    if text.split_whitespace().count() <= crate::constants::HEADING_MAX_WORDS
        && !text.trim_end().ends_with('.')
    {
        return 2;
    }
    3
}

fn footer_label(label: &str) -> bool {
    label.contains("http")
        || label.split("page ").skip(1).any(|rest| {
            rest.chars().next().is_some_and(|c| c.is_ascii_digit()) && rest.contains(" of ")
        })
}
fn label(words: &[Word], r: TextRect, checkbox: bool, line: bool) -> Option<(String, f32)> {
    let mut near = words
        .iter()
        .filter_map(|w| label_distance(w, r, checkbox, line).map(|distance| (distance, w)))
        .collect::<Vec<_>>();
    near.sort_by(|a, b| a.0.total_cmp(&b.0));
    let (_, first) = near.first()?;
    let line_y = first.rect.top;
    let mut same = near
        .iter()
        .filter(|(_, w)| (w.rect.top - line_y).abs() < crate::constants::SAME_LINE_TOLERANCE)
        .map(|(_, w)| *w)
        .collect::<Vec<_>>();
    same.sort_by(|a, b| a.rect.left.total_cmp(&b.rect.left));
    // On lines with several fields ("Date: ____  Taken by: ____"), only the
    // contiguous words ending nearest this field are its label; a wide gap
    // is where the previous field sits.
    if let Some(anchor) = same
        .iter()
        .rposition(|w| w.rect.right <= r.left + 3. && (w.rect.top - r.top).abs() < 22.)
    {
        let mut start = anchor;
        while start > 0 && same[start].rect.left - same[start - 1].rect.right < 18. {
            start -= 1;
        }
        same = same[start..=anchor].to_vec();
    }
    let text = same
        .iter()
        .map(|w| w.text.as_str())
        .collect::<Vec<_>>()
        .join(" ");
    let confidence = same.iter().map(|w| w.confidence).fold(1_f32, f32::min);
    Some((text.trim().trim_end_matches(':').to_string(), confidence))
}
/// The nearest short text line above a table cell, inside its column.
fn column_header(words: &[Word], r: TextRect) -> Option<String> {
    let nearest = words
        .iter()
        .filter(|word| {
            let gap = r.top - word.rect.bottom;
            (crate::constants::TABLE_HEADER_MIN_GAP..=crate::constants::TABLE_HEADER_MAX_GAP)
                .contains(&gap)
                && (word.rect.left + word.rect.right) / 2. >= r.left - 8.
                && (word.rect.left + word.rect.right) / 2. <= r.right + 8.
                && !footer_label(&word.text.to_ascii_lowercase())
        })
        .min_by(|a, b| (r.top - a.rect.bottom).total_cmp(&(r.top - b.rect.bottom)))?;
    let line_top = nearest.rect.top;
    let mut header = words
        .iter()
        .filter(|word| {
            (word.rect.top - line_top).abs() < crate::constants::SAME_LINE_TOLERANCE
                && (word.rect.left + word.rect.right) / 2. >= r.left - 8.
                && (word.rect.left + word.rect.right) / 2. <= r.right + 8.
                && word.rect.bottom <= r.top
        })
        .collect::<Vec<_>>();
    header.sort_by(|a, b| a.rect.left.total_cmp(&b.rect.left));
    header.truncate(crate::constants::TABLE_HEADER_MAX_WORDS);
    let text = header
        .iter()
        .map(|word| word.text.trim())
        .collect::<Vec<_>>()
        .join(" ");
    let text = text.trim().trim_end_matches(':').trim();
    let prose = text.to_ascii_lowercase().split_whitespace().any(|word| {
        [
            "of", "this", "as", "follows", "the", "and", "to", "for", "in", "on",
        ]
        .contains(&word)
    });
    if text.is_empty() || heading_rank(text) == 0 || text.ends_with('.') || prose {
        None
    } else {
        Some(text.to_string())
    }
}

/// The words on the cell's line, left of it, that name its row.
fn row_header(words: &[Word], r: TextRect) -> Option<String> {
    let nearest = words
        .iter()
        .filter(|word| {
            let gap = r.left - word.rect.right;
            (crate::constants::TABLE_ROW_HEADER_MIN_GAP
                ..=crate::constants::TABLE_ROW_HEADER_MAX_GAP)
                .contains(&gap)
                && word.rect.bottom > r.top + 1.
                && word.rect.top < r.bottom
                && (r.bottom - r.top < crate::constants::MULTILINE_MIN_HEIGHT
                    || (word.rect.top + word.rect.bottom - r.top - r.bottom).abs()
                        <= 2. * crate::constants::TABLE_ROW_LABEL_CENTER_TOLERANCE)
        })
        .max_by(|a, b| a.rect.right.total_cmp(&b.rect.right))?;
    let line_top = nearest.rect.top;
    // A closer word on the same line is a field caption beside the cell, not
    // a row label in a separate left column.
    if words.iter().any(|word| {
        (word.rect.top - line_top).abs() < crate::constants::SAME_LINE_TOLERANCE
            && word.rect.right > nearest.rect.right
            && word.rect.right <= r.left + 3.
            && r.left - word.rect.right < crate::constants::TABLE_ROW_HEADER_MIN_GAP
    }) {
        return None;
    }
    let mut row = words
        .iter()
        .filter(|word| {
            (word.rect.top - line_top).abs() < crate::constants::SAME_LINE_TOLERANCE
                && word.rect.right <= r.left + 3.
                && word.rect.left
                    >= nearest.rect.left - crate::constants::TABLE_ROW_HEADER_MAX_GAP * 2.
        })
        .collect::<Vec<_>>();
    row.sort_by(|a, b| a.rect.left.total_cmp(&b.rect.left));
    row.truncate(crate::constants::TABLE_ROW_HEADER_MAX_WORDS);
    let text = row
        .iter()
        .map(|word| word.text.trim())
        .collect::<Vec<_>>()
        .join(" ");
    let text = text.trim().trim_end_matches(':').trim();
    if text.is_empty() || text.ends_with('.') {
        None
    } else {
        Some(text.to_string())
    }
}

/// True when a currency mark starts the blank, as in "$____________".
fn currency_before(words: &[Word], r: TextRect) -> bool {
    words.iter().any(|word| {
        (word.rect.top - r.top).abs() < crate::constants::DIRECT_LABEL_VERTICAL_TOLERANCE
            && word.rect.left < r.left + 2.
            && word.rect.right >= r.left - crate::constants::CURRENCY_MARK_MAX_GAP
            && ['$', '€', '£'].iter().any(|mark| word.text.contains(*mark))
    })
}

/// True when a printed word on the blank's own line, to its left, is a real
/// caption such as "Name:". A currency mark is not a caption.
fn row_caption_before(words: &[Word], r: TextRect) -> bool {
    words.iter().any(|word| {
        let gap = r.left - word.rect.right;
        (-3. ..=crate::constants::DIRECT_LABEL_LEFT_MAX).contains(&gap)
            && (word.rect.top - r.top).abs() < crate::constants::DIRECT_LABEL_VERTICAL_TOLERANCE
            && word.text.chars().any(char::is_alphabetic)
    })
}

/// Duplicate outlines of one cell must not count as extra table rows.
fn dedup_rects(mut rects: Vec<TextRect>) -> Vec<TextRect> {
    rects.sort_by(|a, b| a.top.total_cmp(&b.top).then(a.left.total_cmp(&b.left)));
    let mut unique: Vec<TextRect> = Vec::new();
    for rect in rects {
        let area = (rect.right - rect.left).max(0.) * (rect.bottom - rect.top).max(0.);
        if !unique.iter().any(|other| {
            let width = (other.right.min(rect.right) - other.left.max(rect.left)).max(0.);
            let height = (other.bottom.min(rect.bottom) - other.top.max(rect.top)).max(0.);
            let other_area =
                (other.right - other.left).max(0.) * (other.bottom - other.top).max(0.);
            width * height > area.min(other_area) * 0.5
        }) {
            unique.push(rect);
        }
    }
    unique
}

/// True when another cell starts on the same line. A stack of single-column
/// blanks is an answer block, not a table row.
fn row_has_sibling(rects: &[Shape], r: TextRect) -> bool {
    rects.iter().any(|other| {
        (other.rect.top - r.top).abs() < crate::constants::GRID_TOLERANCE
            && (other.rect.left - r.left).abs() >= crate::constants::GRID_TOLERANCE
    })
}

/// The sentence that introduces a table above its first row, when it ends
/// with "as follows". Printed blank rows often share such a lead-in, for
/// example "The description ... is as follows:".
fn lead_in_sentence(
    words: &[Word],
    table_top: f32,
    table_left: f32,
    table_right: f32,
) -> Option<String> {
    let follows = words
        .iter()
        .filter(|word| {
            let text = word.text.trim_matches(|c: char| !c.is_alphabetic());
            text.eq_ignore_ascii_case("follows")
                && word.rect.bottom <= table_top + 4.
                && table_top - word.rect.bottom <= crate::constants::TABLE_LEAD_IN_MAX_GAP
                && word.rect.right >= table_left
                && word.rect.left <= table_right
        })
        .max_by(|a, b| a.rect.bottom.total_cmp(&b.rect.bottom))?;
    let line_top = follows.rect.top;
    // The phrase must be "as follows" at the end of its line, not a word in
    // the middle of a sentence.
    let mut same_line = words
        .iter()
        .filter(|word| (word.rect.top - line_top).abs() < crate::constants::SAME_LINE_TOLERANCE)
        .collect::<Vec<_>>();
    same_line.sort_by(|a, b| a.rect.left.total_cmp(&b.rect.left));
    let index = same_line
        .iter()
        .position(|word| std::ptr::eq(*word, follows))?;
    if index == 0 || !same_line[index - 1].text.eq_ignore_ascii_case("as") {
        return None;
    }
    if same_line[index + 1..]
        .iter()
        .any(|word| word.text.chars().any(char::is_alphabetic))
    {
        return None;
    }
    let mut line = words
        .iter()
        .filter(|word| {
            word.rect.top >= line_top - crate::constants::TABLE_LEAD_IN_LINE_REACH
                && word.rect.top <= line_top + 14.
                && word.rect.left >= table_left - 2.
                && word.rect.right <= table_right + 2.
        })
        .collect::<Vec<_>>();
    line.sort_by(|a, b| {
        a.rect
            .top
            .total_cmp(&b.rect.top)
            .then(a.rect.left.total_cmp(&b.rect.left))
    });
    let text = line
        .iter()
        .map(|word| word.text.as_str())
        .collect::<Vec<_>>()
        .join(" ");
    let sentence = text
        .rsplit_once(". ")
        .map_or(text.as_str(), |(_, after)| after);
    let sentence = sentence.trim();
    (!sentence.is_empty()).then(|| sentence.to_string())
}

/// Name a table column from its lead-in sentence. A currency mark names an
/// amount column; other columns take a clear noun from the sentence.
fn table_column_name(
    words: &[Word],
    table_top: f32,
    r: TextRect,
    table_left: f32,
    table_right: f32,
) -> Option<String> {
    if currency_before(words, r) {
        return Some("Amount".into());
    }
    let sentence = lead_in_sentence(words, table_top, table_left, table_right)?;
    let named = viewer_core::label::lead_in_column(&sentence)?;
    // A sentence names the column it mentions; do not copy it to every
    // column in the table. With several unnamed columns only the first
    // text column receives it.
    let first_text_column = r.left <= table_left + crate::constants::GRID_TOLERANCE;
    if !first_text_column && !named.eq_ignore_ascii_case("Amount") {
        None
    } else {
        Some(named)
    }
}

/// A table cell label groups its row with the column header. The caller
/// confirms a repeated grid, and a row label is required. A column header
/// alone is often the field's own caption, not a table header.
fn table_label(words: &[Word], r: TextRect) -> Option<String> {
    let column = column_header(words, r)?;
    let row = row_header(words, r).filter(|row| !row.eq_ignore_ascii_case(&column))?;
    Some(viewer_core::sections::label(&row, &column))
}

/// A sibling cell on the same row, with a similar height and a real width.
/// A thin rule or an unrelated control is not enough evidence for a table.
fn table_row_has_peer(rects: &[Shape], r: TextRect) -> bool {
    let height = r.bottom - r.top;
    rects.iter().any(|other| {
        (other.rect.top - r.top).abs() < crate::constants::GRID_TOLERANCE
            && (other.rect.left - r.left).abs() >= crate::constants::GRID_TOLERANCE
            && (other.rect.bottom - other.rect.top - height).abs()
                < crate::constants::GRID_HEIGHT_TOLERANCE
            && other.rect.right - other.rect.left >= 18.
    })
}

fn row_number(label: &str) -> Option<u32> {
    label
        .split_whitespace()
        .last()?
        .trim_matches(|c: char| !c.is_ascii_digit())
        .parse()
        .ok()
}

/// A two-row table needs more evidence than a longer grid. Both rows must
/// share the same useful column header and different printed row labels. A
/// second cell is preferred; a one-column table also groups when its row
/// labels are a clear numbered run such as Member 1 and Member 2. A stack of
/// ordinary labelled blanks or a decorative grid stays out.
fn two_row_table(words: &[Word], rects: &[Shape], r: TextRect, peers: &[TextRect]) -> bool {
    let [other] = peers else {
        return false;
    };
    let Some(first) = table_label(words, r) else {
        return false;
    };
    let Some(second) = table_label(words, *other) else {
        return false;
    };
    let Some((first_row, first_column)) = viewer_core::sections::split(&first) else {
        return false;
    };
    let Some((second_row, second_column)) = viewer_core::sections::split(&second) else {
        return false;
    };
    let siblings = table_row_has_peer(rects, r) && table_row_has_peer(rects, *other);
    let numbered = row_number(first_row)
        .zip(row_number(second_row))
        .is_some_and(|(first, second)| first.abs_diff(second) == 1);
    (siblings || numbered)
        && first_row != second_row
        && first_column.eq_ignore_ascii_case(second_column)
        && useful_label_text(first_column)
        && !viewer_core::label::is_weak(first_row)
        && !viewer_core::label::is_weak(second_row)
}

fn useful_label_text(label: &str) -> bool {
    let lower = label.to_ascii_lowercase();
    [
        "name",
        "address",
        "email",
        "phone",
        "date",
        "signature",
        "signed by",
        "amount",
        "quantity",
        "price",
        "total",
        "number of",
        "age",
        "notes",
        "comment",
        "description",
        "city",
        "state",
        "postal",
        "zip",
        "country",
        "account",
        "code",
        "company",
        "title",
        "first",
        "last",
        "birth",
        "gender",
        "reason",
        "response",
        "answer",
        "question",
        "other",
    ]
    .iter()
    .any(|word| lower.contains(word))
}

/// A tall answer area must be empty. A small caption may sit at its top,
/// but words in the body mean the shape is a page frame or a filled cell.
fn has_body_text(words: &[Word], r: TextRect) -> bool {
    let content_top = r.top + crate::constants::MULTILINE_CONTENT_INSET;
    words.iter().any(|word| {
        let cx = (word.rect.left + word.rect.right) / 2.;
        let cy = (word.rect.top + word.rect.bottom) / 2.;
        cx > r.left + 2. && cx < r.right - 2. && cy > content_top && cy < r.bottom - 2.
    })
}

fn word_blocks(word: &Word, r: TextRect, ignore_ocr_noise: bool) -> bool {
    let touches = overlap(word.rect, r) > crate::constants::WORD_OVERLAP_THRESHOLD
        || overlap(r, word.rect) > crate::constants::WORD_OVERLAP_THRESHOLD;
    // An empty scanned checkbox often OCRs as a short token such as "[]_",
    // "(1)" or "to". Such a token is the box itself, not a value.
    let token_width = word.rect.right - word.rect.left;
    let shape_width = r.right - r.left;
    // OCR can merge a box and its option text into a wide, symbol-only token
    // such as "[_]". It is still scan noise, not a caption.
    let symbol_only = !word.text.chars().any(char::is_alphanumeric);
    let noise = ignore_ocr_noise
        && (symbol_only
            || (word.confidence < crate::constants::CHECKBOX_OCR_NOISE_CONFIDENCE
                && word.text.chars().filter(|c| c.is_alphanumeric()).count()
                    <= crate::constants::MAX_CHECKBOX_OCR_CHARS
                && token_width <= shape_width * crate::constants::CHECKBOX_OCR_WIDTH_FACTOR));
    touches && !noise
}
#[derive(Clone, Copy, Debug)]
struct Shape {
    rect: TextRect,
    closed: bool,
    round: bool,
    native: bool,
    // Baseline of a printed underscore blank, before the field rect expanded
    // upward. None means the shape is not a printed blank.
    blank: Option<f32>,
    // A filled raster mark has no separate edge runs. It still needs a label.
    filled: bool,
}
fn square_control(shape: Shape, w: f32, h: f32, min: f32, max: f32, tolerance: f32) -> bool {
    shape.blank.is_none()
        && (w - h).abs() < tolerance
        && (min..=max).contains(&w)
        && (min..=max).contains(&h)
}

fn checkbox_candidate(shape: Shape, w: f32, h: f32) -> bool {
    let min = if shape.native {
        5.
    } else {
        crate::constants::CHECKBOX_STANDARD_MIN_RASTER
    };
    square_control(
        shape,
        w,
        h,
        min,
        crate::constants::CHECKBOX_STANDARD_MAX,
        5.,
    )
}

/// A small or large box can be a real form control. It needs a clear label,
/// which the caller checks after it finds the caption.
fn checkbox_extended_candidate(shape: Shape, w: f32, h: f32) -> bool {
    let min = if shape.native {
        5.
    } else {
        crate::constants::MIN_RASTER_CHECKBOX_SIZE
    };
    square_control(
        shape,
        w,
        h,
        min,
        crate::constants::MAX_CHECKBOX_SIZE,
        crate::constants::CHECKBOX_SQUARE_TOLERANCE,
    )
}

fn raster_shape(rect: TextRect, closed: bool, round: bool, filled: bool) -> Shape {
    Shape {
        rect,
        closed,
        round,
        native: false,
        blank: None,
        filled,
    }
}
fn scan_control_size(w: f32, h: f32) -> bool {
    (crate::constants::MIN_RASTER_CHECKBOX_SIZE..=crate::constants::MAX_CHECKBOX_SIZE).contains(&w)
        && (crate::constants::MIN_RASTER_CHECKBOX_SIZE..=crate::constants::MAX_CHECKBOX_SIZE)
            .contains(&h)
}

/// Printed text is never a form control, but at scan resolution adjacent
/// letterforms merge into blobs that mimic small square outlines. Blank out
/// the ink covered by native glyph boxes so only non-text artwork (boxes,
/// rules, seals) reaches the shape passes. OCR words are not masked: their
/// boxes are estimates, and a scanned control often OCRs as a short token,
/// so masking them could erase the very fields the scan pass exists to find.
fn mask_text_ink(input: &PageInput) -> Vec<u8> {
    let mut gray = input.gray.clone();
    let (width, height) = (input.width as usize, input.height as usize);
    let pad = crate::constants::TEXT_INK_MASK_PAD * input.scale;
    for word in &input.words {
        // A symbol-only token is punctuation, a bullet, or OCR noise, never
        // the letterform ink the mask exists to erase. Its box often sits on
        // a control (a scanned box can read as "[]"), so blanking it could
        // erase the control instead.
        if !word.text.chars().any(char::is_alphanumeric) {
            continue;
        }
        let left = ((word.rect.left * input.scale - pad).max(0.) as usize).min(width);
        let top = ((word.rect.top * input.scale - pad).max(0.) as usize).min(height);
        let right = ((word.rect.right * input.scale + pad).max(0.) as usize).min(width);
        let bottom = ((word.rect.bottom * input.scale + pad).max(0.) as usize).min(height);
        if left >= right || top >= bottom {
            continue;
        }
        for y in top..bottom {
            gray[y * width + left..y * width + right].fill(255);
        }
    }
    gray
}

fn raster_shapes(input: &PageInput) -> Vec<Shape> {
    // Downsample to ~150 DPI. Group horizontal runs; pair box edges only when
    // both vertical sides are present, so letters and table text are excluded.
    let factor = crate::constants::RASTER_DOWNSCALE_FACTOR;
    let w = (input.width / factor) as usize;
    let h = (input.height / factor) as usize;
    let scale = input.scale / factor as f32;
    let masked;
    let gray: &[u8] = if input.words.is_empty() || input.scan_dominated {
        // A scan page never needed the mask: noise and blur keep its glyphs
        // from pairing into the crisp phantom boxes born-digital text forms,
        // and its text layer is OCR output whose estimated boxes would erase
        // scanned strokes — including the controls the pass exists to find.
        &input.gray
    } else {
        masked = mask_text_ink(input);
        &masked
    };
    let mut hist = [0usize; 256];
    for p in gray.iter().step_by(4) {
        hist[*p as usize] += 1;
    }
    let total = hist.iter().sum::<usize>() as f64;
    let sum = hist
        .iter()
        .enumerate()
        .map(|(i, n)| i as f64 * (*n as f64))
        .sum::<f64>();
    let (mut weight, mut sum_bg, mut best, mut threshold) =
        (0_f64, 0_f64, 0_f64, crate::constants::THRESHOLD_BASE);
    for (i, count) in hist.iter().enumerate() {
        weight += *count as f64;
        if weight == 0. || weight == total {
            continue;
        }
        sum_bg += i as f64 * (*count as f64);
        let variance = weight
            * (total - weight)
            * (sum_bg / weight - (sum - sum_bg) / (total - weight)).powi(2);
        if variance > best {
            best = variance;
            threshold = (i + crate::constants::THRESHOLD_OFFSET as usize).clamp(
                crate::constants::THRESHOLD_MIN as usize,
                crate::constants::THRESHOLD_MAX as usize,
            ) as u8;
        }
    }
    let dark = |x: usize, y: usize| {
        // Keep thin scan lines that fall between sampled pixels. Point
        // sampling at half resolution can erase a one-pixel pen stroke.
        let x0 = x * factor as usize;
        let y0 = y * factor as usize;
        let x1 = (x0 + factor as usize).min(input.width as usize);
        let y1 = (y0 + factor as usize).min(input.height as usize);
        (y0..y1).any(|yy| (x0..x1).any(|xx| gray[yy * input.width as usize + xx] < threshold))
    };
    let mut runs: Vec<(usize, usize, usize)> = vec![];
    for y in 1..h.saturating_sub(1) {
        let mut x = 1;
        while x < w.saturating_sub(1) {
            if !dark(x, y) {
                x += 1;
                continue;
            }
            let start = x;
            let mut end = x;
            let mut gap = 0;
            while x < w.saturating_sub(1) {
                if dark(x, y) {
                    end = x;
                    gap = 0;
                } else {
                    gap += 1;
                    if gap > 3 {
                        break;
                    }
                }
                x += 1;
            }
            if (end - start) as f32 / scale >= 5. {
                if let Some(last) = runs
                    .iter_mut()
                    .rev()
                    .take(crate::constants::MAX_RUNS_LOOKBACK)
                    .find(|(a, b, c)| {
                        y - *c <= 3 && start.abs_diff(*a) <= 3 && end.abs_diff(*b) <= 3
                    })
                {
                    last.2 = y;
                } else {
                    runs.push((start, end, y));
                }
            }
            x += 1;
        }
        if runs.len() > crate::constants::MAX_RUNS {
            break;
        }
    }
    let mut shapes = vec![];
    let mut paired = HashSetLocal::new();
    for (i, (x1, x2, y)) in runs.iter().copied().enumerate() {
        let width = (x2 - x1) as f32 / scale;
        let mut closed = false;
        for (j, (a, b, bottom)) in runs
            .iter()
            .copied()
            .enumerate()
            .skip(i + 1)
            .take(crate::constants::MAX_PAIR_LOOKAHEAD)
        {
            if bottom <= y {
                continue;
            }
            let height = (bottom - y) as f32 / scale;
            if height < crate::constants::MIN_SHAPE_HEIGHT {
                continue;
            }
            if height > crate::constants::MAX_SHAPE_HEIGHT {
                break;
            }
            if x1.abs_diff(a) > crate::constants::MAX_CORNER_DIFF
                || x2.abs_diff(b) > crate::constants::MAX_CORNER_DIFF
            {
                continue;
            }
            let sides = (y..=bottom)
                .filter(|yy| {
                    (x1.saturating_sub(2)..=(x1 + 2).min(w - 1)).any(|xx| dark(xx, *yy))
                        && (x2.saturating_sub(2)..=(x2 + 2).min(w - 1)).any(|xx| dark(xx, *yy))
                })
                .count() as f32
                / (bottom - y + 1) as f32;
            let compact_square = scan_control_size(width, height)
                && (width - height).abs() < crate::constants::CHECKBOX_SQUARE_TOLERANCE;
            // A control's interior is empty or carries only a thin check.
            // Paired edges around solid ink are ornament or letter fragments.
            // The margin skips the edge row and one bleed row: a stroke at
            // detection scale spans about two downsampled rows, so measuring
            // from y + 1 would count the box's own outline as interior ink.
            let interior_dark = if compact_square && bottom - y > 4 && x2 - x1 > 4 {
                let mut dark_n = 0usize;
                let mut total = 0usize;
                for yy in (y + 2)..bottom.saturating_sub(1) {
                    for xx in (x1 + 2)..x2.saturating_sub(2) {
                        total += 1;
                        if dark(xx, yy) {
                            dark_n += 1;
                        }
                    }
                }
                if total == 0 {
                    0.
                } else {
                    dark_n as f32 / total as f32
                }
            } else {
                0.
            };
            // A hand-drawn side is less continuous than a printed edge.
            let sides_min = if compact_square { 0.6 } else { 0.75 };
            if sides > sides_min
                && interior_dark < crate::constants::MAX_BOX_INTERIOR_DARK
                && ((width >= crate::constants::SHAPE_WIDTH_RANGE.0 && height >= 10.)
                    || compact_square)
            {
                shapes.push(raster_shape(
                    TextRect {
                        left: x1 as f32 / scale,
                        top: y as f32 / scale,
                        right: x2 as f32 / scale,
                        bottom: bottom as f32 / scale,
                    },
                    true,
                    false,
                    false,
                ));
                paired.insert(i);
                paired.insert(j);
                closed = true;
                break;
            }
        }
        if !closed
            && !paired.contains(&i)
            && width >= crate::constants::SHAPE_WIDTH_RANGE.0
            && width <= crate::constants::SHAPE_WIDTH_RANGE.1
        {
            shapes.push(raster_shape(
                TextRect {
                    left: x1 as f32 / scale,
                    top: (y as f32 / scale - 18.).max(0.),
                    right: x2 as f32 / scale,
                    bottom: (y as f32 / scale - 1.).max(3.),
                },
                false,
                false,
                false,
            ));
        }
    }
    // Round isolated outlines require explicit grouping text before becoming
    // radio fields. OCR occupancy rejects letters and existing printed marks.
    let mut visited = vec![false; w * h];
    for y in 1..h - 1 {
        for x in 1..w - 1 {
            let start = y * w + x;
            if visited[start] || !dark(x, y) {
                continue;
            }
            let mut queue = vec![(x, y)];
            visited[start] = true;
            let (mut l, mut t, mut r, mut b) = (x, y, x, y);
            let mut count = 0;
            while let Some((xx, yy)) = queue.pop() {
                count += 1;
                l = l.min(xx);
                t = t.min(yy);
                r = r.max(xx);
                b = b.max(yy);
                for (nx, ny) in [
                    (xx.saturating_sub(1), yy),
                    (xx + 1, yy),
                    (xx, yy.saturating_sub(1)),
                    (xx, yy + 1),
                ] {
                    if nx >= w || ny >= h {
                        continue;
                    }
                    let n = ny * w + nx;
                    if !visited[n] && dark(nx, ny) {
                        visited[n] = true;
                        queue.push((nx, ny));
                    }
                }
            }
            let (cw, ch) = (r - l + 1, b - t + 1);
            if cw.abs_diff(ch) > crate::constants::MAX_CORNER_DIFF {
                continue;
            }
            let corners = [(l, t), (r, t), (l, b), (r, b)]
                .iter()
                .filter(|(xx, yy)| dark(*xx, *yy))
                .count();
            let fill = count * 100 / (cw * ch);
            let point_width = cw as f32 / scale;
            let point_height = ch as f32 / scale;
            if !scan_control_size(point_width, point_height) {
                continue;
            }
            let centre_dark = dark((l + r) / 2, (t + b) / 2);
            let hollow = corners == 0 && !centre_dark && fill < crate::constants::MIN_FILL_RATIO;
            let filled = !hollow
                && (fill >= crate::constants::MIN_FILLED_CHECKBOX_FILL
                    || (centre_dark && fill >= crate::constants::MIN_MARKED_CHECKBOX_FILL));
            // A small dark blob is a bullet, glyph, or noise. A marked control
            // must be at least the normal scan size.
            if filled && point_width < crate::constants::CHECKBOX_STANDARD_MIN_RASTER {
                continue;
            }
            if hollow || filled {
                // A hollow circle or a filled/marked component is one connected
                // shape, so the edge-run pass cannot pair its sides.
                shapes.push(raster_shape(
                    TextRect {
                        left: l as f32 / scale,
                        top: t as f32 / scale,
                        right: (r + 1) as f32 / scale,
                        bottom: (b + 1) as f32 / scale,
                    },
                    true,
                    corners == 0,
                    filled,
                ));
            }
        }
    }
    shapes
}
type HashSetLocal = std::collections::HashSet<usize>;

/// A drawn control can appear as a vector outline and as a raster shape.
/// Treat similar controls with close centers as one.
fn duplicate_control(a: TextRect, b: TextRect) -> bool {
    let (aw, ah) = (a.right - a.left, a.bottom - a.top);
    let (bw, bh) = (b.right - b.left, b.bottom - b.top);
    let (acx, acy) = (a.left + aw / 2., a.top + ah / 2.);
    let (bcx, bcy) = (b.left + bw / 2., b.top + bh / 2.);
    (aw - bw).abs() < crate::constants::CHECKBOX_SQUARE_TOLERANCE
        && (ah - bh).abs() < crate::constants::CHECKBOX_SQUARE_TOLERANCE
        && (acx - bcx).abs() <= aw.min(bw) * 0.6
        && (acy - bcy).abs() <= ah.min(bh) * 0.6
}

/// The short option text to the right of a round control. A label must be
/// close and on the same line; a sentence or a far column is not an option.
fn option_label_right(words: &[Word], r: TextRect) -> Option<String> {
    let mut near = words
        .iter()
        .filter(|word| {
            // OCR can mistake a hollow radio circle for the letter "O" and
            // attach that glyph to the option text. Ignore it only when the
            // glyph overlaps the control itself; a real option label may be
            // a single letter too.
            let spurious_circle_glyph = (word.text.eq_ignore_ascii_case("o") || word.text == "0")
                && word.rect.left < r.right - 2.
                && word.rect.right > r.left + 2.
                && word.rect.top < r.bottom
                && word.rect.bottom > r.top;
            if spurious_circle_glyph {
                return false;
            }
            let right = word.rect.left - r.right;
            (-2. ..=crate::constants::RADIO_OPTION_LABEL_GAP).contains(&right)
                && (word.rect.top - r.top).abs() < crate::constants::RADIO_OPTION_LABEL_TOP
        })
        .collect::<Vec<_>>();
    near.sort_by(|a, b| a.rect.left.total_cmp(&b.rect.left));
    let first = *near.first()?;
    let line_top = first.rect.top;
    let mut line = near
        .into_iter()
        .filter(|word| (word.rect.top - line_top).abs() < crate::constants::SAME_LINE_TOLERANCE)
        .collect::<Vec<_>>();
    line.sort_by(|a, b| a.rect.left.total_cmp(&b.rect.left));
    let mut text = String::new();
    let mut right = f32::NEG_INFINITY;
    let mut words_seen = 0usize;
    for word in line {
        if !text.is_empty() && word.rect.left - right > crate::constants::RADIO_OPTION_LABEL_TOP {
            break;
        }
        if !text.is_empty() {
            text.push(' ');
        }
        text.push_str(word.text.trim());
        right = word.rect.right;
        words_seen += 1;
        if words_seen >= crate::constants::RADIO_OPTION_MAX_WORDS
            || text.chars().count() >= crate::constants::RADIO_OPTION_MAX_CHARS
        {
            break;
        }
    }
    let text = text.trim().trim_end_matches(':').trim().to_string();
    (!text.is_empty() && text.chars().any(char::is_alphabetic)).then_some(text)
}

fn option_label(words: &[Word], r: TextRect) -> Option<String> {
    if let Some(text) = option_label_right(words, r) {
        return Some(text);
    }
    // A form can print its option label on the left. Reuse the normal caption
    // reader for that case, with the same short-option limits.
    let (text, _) = label(words, r, true, false)?;
    let text = text.trim().trim_end_matches(':').trim().to_string();
    (!text.is_empty()
        && text.chars().any(char::is_alphabetic)
        && text.chars().count() <= crate::constants::RADIO_OPTION_MAX_CHARS
        && text.split_whitespace().count() <= crate::constants::RADIO_OPTION_MAX_WORDS)
        .then_some(text)
}

fn explicit_radio_group(words: &[Word], r: TextRect, prefix: &str) -> Option<String> {
    words
        .iter()
        .filter(|word| {
            radio_cue_is_single_choice(words, word)
                && word.rect.bottom <= r.top + crate::constants::RADIO_GROUP_TOP_DIFF
                && r.top - word.rect.bottom < crate::constants::RADIO_GROUP_TOP_MAX
                && radio_cue_right(words, word) > r.left - crate::constants::RADIO_GROUP_LEFT_MAX
                && word.rect.left < r.right + crate::constants::RADIO_GROUP_LEFT_MAX
        })
        .min_by(|a, b| (r.top - a.rect.bottom).total_cmp(&(r.top - b.rect.bottom)))
        // Two select-one cues can share a baseline over different columns.
        // The horizontal position keeps them distinct questions; wrapped
        // rows still resolve the same cue word and stay in one group.
        .map(|word| {
            format!(
                "{}_group_{}_{}",
                prefix,
                word.rect.top.round() as i32,
                word.rect.left.round() as i32
            )
        })
}

/// The right edge of a cue phrase, including a separate "one" word.
fn radio_cue_right(words: &[Word], word: &Word) -> f32 {
    let token = radio_cue_token(word);
    if matches!(token.as_str(), "select" | "choose")
        && let Some(one) = radio_cue_next(words, word)
        && radio_cue_token(one) == "one"
    {
        return word.rect.right.max(one.rect.right);
    }
    word.rect.right
}

fn radio_cue_token(word: &Word) -> String {
    word.text
        .trim_matches(|c: char| !c.is_alphanumeric())
        .to_ascii_lowercase()
}

/// The nearest word to the right on the same line.
fn radio_cue_next<'a>(words: &'a [Word], after: &Word) -> Option<&'a Word> {
    words
        .iter()
        .filter(|next| {
            (next.rect.top - after.rect.top).abs() < crate::constants::RADIO_GROUP_TOP_DIFF
                && next.rect.left >= after.rect.right
                && next.rect.left - after.rect.right < crate::constants::RADIO_GROUP_LEFT_MAX
        })
        .min_by(|a, b| a.rect.left.total_cmp(&b.rect.left))
}

/// A wrapped heading can put "or more" on the line below the cue. Only the
/// first words of a close next line count, so an option named "More" remains
/// a normal option.
fn radio_cue_has_wrapped_more(words: &[Word], word: &Word) -> bool {
    let max_top = word.rect.bottom + 24.;
    words.iter().any(|or| {
        radio_cue_token(or) == "or"
            && or.rect.top >= word.rect.bottom + 2.
            && or.rect.top <= max_top
            && or.rect.left >= word.rect.left - 4.
            && or.rect.left <= word.rect.right + 80.
            && radio_cue_next(words, or).is_some_and(|more| radio_cue_token(more) == "more")
    })
}

/// A select-one cue must not come from a multi-select heading such as
/// "Select one or more" or "Choose one or more". OCR can return that heading as
/// one word, as separate words, or wrapped onto two lines.
fn radio_cue_is_single_choice(words: &[Word], word: &Word) -> bool {
    let rejects_choice = |next: Option<&Word>| {
        next.is_some_and(|next| matches!(radio_cue_token(next).as_str(), "or" | "more" | "any"))
    };
    let token = radio_cue_token(word);
    let is_cue_start = matches!(
        token.as_str(),
        "select one" | "choose one" | "select" | "choose"
    );
    if !is_cue_start || radio_cue_has_wrapped_more(words, word) {
        return false;
    }
    match token.as_str() {
        "select one" | "choose one" => !rejects_choice(radio_cue_next(words, word)),
        "select" | "choose" => {
            let Some(one) = radio_cue_next(words, word) else {
                return false;
            };
            radio_cue_token(one) == "one" && !rejects_choice(radio_cue_next(words, one))
        }
        _ => false,
    }
}

/// Infer a radio group from aligned round controls with distinct option
/// labels. This covers forms that print "Yes  No" without a group heading.
fn inferred_radio_group(
    rects: &[Shape],
    words: &[Word],
    r: TextRect,
    prefix: &str,
) -> Option<(String, String)> {
    aligned_option_group(rects, words, r, prefix, true, false)
}

/// Square boxes are checkboxes unless a select-one heading and aligned option
/// labels prove that they are one choice. A pair of ordinary checkboxes must
/// stay independent, so this path requires the explicit heading.
fn inferred_square_option_group(
    rects: &[Shape],
    words: &[Word],
    r: TextRect,
    prefix: &str,
) -> Option<(String, String)> {
    aligned_option_group(rects, words, r, prefix, false, true)
}

/// The heading block above a control, used as a column signature. The whole
/// block is compared, including wrapped lines, so headings such as "Preferred
/// delivery method" and "Preferred billing method" stay distinct even though
/// both start with "Preferred" and may wrap at the same word.
fn heading_above(words: &[Word], r: TextRect) -> Option<String> {
    const HEADING_WORD_GAP: f32 = 24.;
    const HEADING_LINE_GAP: f32 = 12.;
    let band_left = r.left - 20.;
    let band_right = r.right + 20.;
    let mut lines: Vec<Vec<&Word>> = vec![];
    for word in words.iter().filter(|word| {
        word.rect.bottom <= r.top + crate::constants::RADIO_GROUP_TOP_DIFF
            && r.top - word.rect.bottom < crate::constants::RADIO_GROUP_TOP_MAX
    }) {
        let line = lines.iter_mut().find(|line| {
            line.iter().any(|other| {
                word.rect.top < other.rect.bottom + crate::constants::RADIO_GROUP_TOP_DIFF
                    && word.rect.bottom > other.rect.top - crate::constants::RADIO_GROUP_TOP_DIFF
            })
        });
        match line {
            Some(line) => line.push(word),
            None => lines.push(vec![word]),
        }
    }
    lines.sort_by(|a, b| {
        let bottom = |line: &[&Word]| {
            line.iter()
                .map(|word| word.rect.bottom)
                .fold(f32::NEG_INFINITY, f32::max)
        };
        bottom(b).total_cmp(&bottom(a))
    });
    let mut block: Vec<Vec<&Word>> = vec![];
    let mut last_top: Option<f32> = None;
    for line in lines {
        if !line
            .iter()
            .any(|word| word.rect.right > band_left && word.rect.left < band_right)
        {
            // A neighboring column's heading can wrap one line lower. Skip
            // that line instead of letting it hide this column's heading.
            continue;
        }
        let top = line
            .iter()
            .map(|word| word.rect.top)
            .fold(f32::INFINITY, f32::min);
        let bottom = line
            .iter()
            .map(|word| word.rect.bottom)
            .fold(f32::NEG_INFINITY, f32::max);
        if let Some(previous_top) = last_top
            && previous_top - bottom > HEADING_LINE_GAP
        {
            break;
        }
        last_top = Some(top);
        block.push(line);
    }
    if block.is_empty() {
        return None;
    }
    let mut parts = vec![];
    for mut line in block.into_iter().rev() {
        line.sort_by(|a, b| a.rect.left.total_cmp(&b.rect.left));
        let mut first = line
            .iter()
            .position(|word| word.rect.right > band_left && word.rect.left < band_right)?;
        let mut last = line
            .iter()
            .rposition(|word| word.rect.right > band_left && word.rect.left < band_right)?;
        // Expand across normal inter-word spacing, but stop at the gap that
        // separates side-by-side column headings.
        while first > 0 && line[first].rect.left - line[first - 1].rect.right <= HEADING_WORD_GAP {
            first -= 1;
        }
        while last + 1 < line.len()
            && line[last + 1].rect.left - line[last].rect.right <= HEADING_WORD_GAP
        {
            last += 1;
        }
        for word in &line[first..=last] {
            let text = word.text.trim();
            if !text.is_empty() {
                parts.push(text.to_string());
            }
        }
    }
    let text = parts.join(" ").to_ascii_lowercase();
    (!text.is_empty()).then_some(text)
}

/// A row whose columns have different headings spans two questions. In that
/// case the columns, not the row, are the radio groups. `columns` must hold
/// the top control of each column in the current grid, so the nearest words
/// above a lower row are the previous row's option labels, not headings.
fn row_spans_questions(words: &[Word], columns: &[TextRect]) -> bool {
    if columns.len() < 2 {
        return false;
    }
    let mut headings = std::collections::BTreeSet::new();
    for rect in columns {
        let Some(heading) = heading_above(words, *rect) else {
            return false;
        };
        headings.insert(heading);
    }
    headings.len() >= 2
}

/// True when every row in the current grid has the same number of controls.
/// A complete grid can group each row; a partial L shape cannot.
fn rows_are_uniform(column_runs: &[Vec<(TextRect, String)>], row_size: usize) -> bool {
    let mut rows: Vec<(f32, usize)> = vec![];
    for run in column_runs {
        for (rect, _) in run {
            if let Some((_, count)) = rows
                .iter_mut()
                .find(|(top, _)| (rect.top - *top).abs() < crate::constants::RADIO_OPTION_ALIGNMENT)
            {
                *count += 1;
            } else {
                rows.push((rect.top, 1));
            }
        }
    }
    rows.len() >= 2 && rows.iter().all(|(_, count)| *count == row_size)
}

/// The row tops in the current grid for one column run. A nearby earlier
/// grid can share the same vertical run; use the run's own row spacing to
/// stop at the gap between grids.
fn grid_window_tops(run: &[(TextRect, String)], row_top: f32) -> Option<Vec<f32>> {
    let mut tops = run.iter().map(|(rect, _)| rect.top).collect::<Vec<_>>();
    tops.sort_by(|a, b| a.total_cmp(b));
    tops.dedup_by(|a, b| (*a - *b).abs() < crate::constants::RADIO_OPTION_ALIGNMENT);
    let index = tops
        .iter()
        .position(|top| (row_top - *top).abs() < crate::constants::RADIO_OPTION_ALIGNMENT)?;
    let above = (index > 0).then(|| tops[index] - tops[index - 1]);
    let below = (index + 1 < tops.len()).then(|| tops[index + 1] - tops[index]);
    let spacing = match (above, below) {
        (Some(above), Some(below)) => above.min(below),
        (Some(gap), None) | (None, Some(gap)) => gap,
        (None, None) => f32::INFINITY,
    };
    let mut first = index;
    while first > 0 {
        let gap = tops[first] - tops[first - 1];
        if spacing.is_finite() && gap > spacing * 1.5 + 2. {
            break;
        }
        first -= 1;
    }
    let mut last = index;
    while last + 1 < tops.len() {
        let gap = tops[last + 1] - tops[last];
        if spacing.is_finite() && gap > spacing * 1.5 + 2. {
            break;
        }
        last += 1;
    }
    Some(tops[first..=last].to_vec())
}

/// Every row top belonging to the same grid window as `row_top`. Unequal row
/// spacing gives each target a different window, so merged grids derive
/// their bounds from the whole overlapping window component instead. The
/// component can include rows from a neighbouring question; the cue check
/// below keeps only the rows that share the target row's cue.
fn grid_component_tops(clusters: &[Vec<(TextRect, String)>], row_top: f32) -> Vec<f32> {
    let mut windows: Vec<Vec<f32>> = vec![];
    for cluster in clusters {
        let mut tops = cluster.iter().map(|(rect, _)| rect.top).collect::<Vec<_>>();
        tops.sort_by(|a, b| a.total_cmp(b));
        tops.dedup_by(|a, b| (*a - *b).abs() < crate::constants::RADIO_OPTION_ALIGNMENT);
        for top in tops {
            if let Some(window) = grid_window_tops(cluster, top) {
                windows.push(window);
            }
        }
    }
    let mut component: Vec<f32> = vec![];
    let mut queue = vec![row_top];
    while let Some(top) = queue.pop() {
        for window in &windows {
            if !window
                .iter()
                .any(|t| (t - top).abs() < crate::constants::RADIO_OPTION_ALIGNMENT)
            {
                continue;
            }
            for t in window {
                if !component
                    .iter()
                    .any(|c| (*t - *c).abs() < crate::constants::RADIO_OPTION_ALIGNMENT)
                {
                    component.push(*t);
                    queue.push(*t);
                }
            }
        }
    }
    component
}

/// Drop rows that are incomplete and resolve only cues foreign to the
/// complete rows. A separately cued question can extend a column
/// geometrically; without this it makes the grid look partial and rejects
/// every member. Returns `None` when nothing can be proven foreign.
fn cue_separated_partial_rows(
    column_runs: &[Vec<(TextRect, String)>],
    row_size: usize,
    words: &[Word],
    prefix: &str,
) -> Option<Vec<Vec<(TextRect, String)>>> {
    let row_cues = |top: f32| {
        let mut cues = std::collections::BTreeSet::new();
        for run in column_runs {
            for (rect, _) in run {
                if (rect.top - top).abs() < crate::constants::RADIO_OPTION_ALIGNMENT
                    && let Some(cue) = explicit_radio_group(words, *rect, prefix)
                {
                    cues.insert(cue);
                }
            }
        }
        cues
    };
    let mut rows: Vec<(f32, usize)> = vec![];
    for run in column_runs {
        for (rect, _) in run {
            if let Some((_, count)) = rows
                .iter_mut()
                .find(|(top, _)| (rect.top - *top).abs() < crate::constants::RADIO_OPTION_ALIGNMENT)
            {
                *count += 1;
            } else {
                rows.push((rect.top, 1));
            }
        }
    }
    let mut grid_cues = std::collections::BTreeSet::new();
    let mut complete = 0;
    for (top, count) in &rows {
        if *count == row_size {
            complete += 1;
            grid_cues.extend(row_cues(*top));
        }
    }
    if complete < 2 || grid_cues.is_empty() {
        return None;
    }
    let drop_tops = rows
        .iter()
        .filter(|(top, count)| {
            *count != row_size && {
                let cues = row_cues(*top);
                !cues.is_empty() && cues.is_disjoint(&grid_cues)
            }
        })
        .map(|(top, _)| *top)
        .collect::<Vec<_>>();
    if drop_tops.is_empty() {
        return None;
    }
    Some(
        column_runs
            .iter()
            .map(|run| {
                run.iter()
                    .filter(|(rect, _)| {
                        !drop_tops.iter().any(|top| {
                            (*top - rect.top).abs() < crate::constants::RADIO_OPTION_ALIGNMENT
                        })
                    })
                    .cloned()
                    .collect()
            })
            .collect(),
    )
}

fn option_run_bounds(run: &[(TextRect, String)]) -> TextRect {
    TextRect {
        left: run
            .iter()
            .map(|(rect, _)| rect.left)
            .fold(f32::INFINITY, f32::min),
        top: run
            .iter()
            .map(|(rect, _)| rect.top)
            .fold(f32::INFINITY, f32::min),
        right: run
            .iter()
            .map(|(rect, _)| rect.right)
            .fold(f32::NEG_INFINITY, f32::max),
        bottom: run
            .iter()
            .map(|(rect, _)| rect.bottom)
            .fold(f32::NEG_INFINITY, f32::max),
    }
}

/// Return one shared group name and this control's short option label.
fn aligned_option_group(
    rects: &[Shape],
    words: &[Word],
    r: TextRect,
    prefix: &str,
    round: bool,
    require_heading: bool,
) -> Option<(String, String)> {
    option_label(words, r)?;
    let mut controls: Vec<(TextRect, String)> = vec![];
    for shape in rects.iter().filter(|shape| {
        shape.closed
            && shape.round == round
            && shape.blank.is_none()
            && scan_control_size(
                shape.rect.right - shape.rect.left,
                shape.rect.bottom - shape.rect.top,
            )
            && (shape.rect.right - shape.rect.left - (shape.rect.bottom - shape.rect.top)).abs()
                < crate::constants::CHECKBOX_SQUARE_TOLERANCE
    }) {
        let Some(label) = option_label(words, shape.rect) else {
            continue;
        };
        if controls
            .iter()
            .any(|(other, _)| duplicate_control(*other, shape.rect))
        {
            continue;
        }
        controls.push((shape.rect, label));
    }
    if !controls
        .iter()
        .any(|(other, _)| duplicate_control(*other, r))
    {
        return None;
    }
    // `cues` resolves select-one headings so stacked questions split;
    // without it the cluster is pure geometry. Grid structure is always
    // decided geometrically so a cue boundary cannot fragment a column
    // and hide the grid; only the returned run is cue-scoped.
    let cluster = |vertical: bool, target: TextRect, cues: bool| {
        let aligned = |a: TextRect, b: TextRect| {
            if vertical {
                (a.left - b.left).abs() < crate::constants::RADIO_OPTION_ALIGNMENT
                    && ((a.right - a.left) - (b.right - b.left)).abs()
                        < crate::constants::RADIO_OPTION_ALIGNMENT
            } else {
                (a.top - b.top).abs() < crate::constants::RADIO_OPTION_ALIGNMENT
                    && ((a.bottom - a.top) - (b.bottom - b.top)).abs()
                        < crate::constants::RADIO_OPTION_ALIGNMENT
            }
        };
        let control_gap = |a: TextRect, b: TextRect| {
            if vertical {
                if a.top <= b.top {
                    b.top - a.bottom
                } else {
                    a.top - b.bottom
                }
            } else if a.left <= b.left {
                b.left - a.right
            } else {
                a.left - b.right
            }
        };
        let in_gap = |value: f32| {
            (crate::constants::RADIO_OPTION_MIN_GAP..=crate::constants::RADIO_OPTION_MAX_GAP)
                .contains(&value)
        };
        // Expand from the candidate through adjacent aligned options so a
        // shifted row has the same membership and segment bounds for each
        // control, rather than a different candidate-centred subset.
        let mut same = controls
            .iter()
            .filter(|(other, _)| duplicate_control(*other, target))
            .cloned()
            .collect::<Vec<_>>();
        let mut index = 0;
        while index < same.len() {
            let current = same[index].0;
            for candidate in &controls {
                if same
                    .iter()
                    .any(|(other, _)| duplicate_control(*other, candidate.0))
                {
                    continue;
                }
                if aligned(current, candidate.0) && in_gap(control_gap(current, candidate.0)) {
                    same.push(candidate.clone());
                }
            }
            index += 1;
        }
        same.sort_by(|a, b| {
            if vertical {
                a.0.top.total_cmp(&b.0.top)
            } else {
                a.0.left.total_cmp(&b.0.left)
            }
        });
        // A second question can sit close to the first. A repeated option
        // label starts a new cluster, an out-of-range gap also splits, and a
        // different select-one cue starts a new question. Round runs resolve
        // cues too: stacked questions with distinct cues must not merge, while
        // a control with no cue of its own still joins its aligned peers.
        let mut segments: Vec<Vec<(TextRect, String)>> = vec![];
        let mut current: Vec<(TextRect, String)> = vec![];
        let mut labels = std::collections::HashSet::new();
        let mut heading: Option<String> = None;
        for control in same {
            let label = control.1.to_ascii_lowercase();
            let control_heading = if cues {
                explicit_radio_group(words, control.0, prefix)
            } else {
                None
            };
            let heading_split = control_heading
                .as_ref()
                .is_some_and(|next| heading.as_ref().is_some_and(|old| old != next));
            let split = !current.is_empty()
                && (!in_gap(control_gap(current.last().unwrap().0, control.0))
                    || labels.contains(&label)
                    || heading_split);
            if split {
                segments.push(std::mem::take(&mut current));
                labels.clear();
                heading = None;
            }
            if heading.is_none() {
                heading = control_heading;
            }
            labels.insert(label);
            current.push(control);
        }
        if !current.is_empty() {
            segments.push(current);
        }
        let run = segments.into_iter().find(|run| {
            run.iter()
                .any(|(other, _)| duplicate_control(*other, target))
        })?;
        // The loop starts a new segment at a repeated label, so each segment
        // already has distinct option labels.
        (run.len() >= 2).then_some(run)
    };
    // Prefer a row of options. Two questions can align in both directions;
    // treating columns as the group joins answers from different questions.
    // If the row has different headings over its columns, the row spans two
    // questions and the columns are the groups.
    let horizontal = cluster(false, r, false);
    let vertical = cluster(true, r, false);
    // A square control is a checkbox unless a select-one cue belongs to its
    // whole row or column. Before expanding every column of a grid, reject
    // only controls with no cue above any member of their raw runs. This is
    // deliberately conservative: an earlier checklist can share a raw run and
    // make its aggregate bounds useless, so the authoritative cue check below
    // waits until grid scoping has chosen the real row or column.
    let cue_possible = !require_heading
        || [&horizontal, &vertical].into_iter().flatten().any(|run| {
            run.iter().any(|(control, _)| {
                words.iter().any(|word| {
                    radio_cue_is_single_choice(words, word)
                        && word.rect.bottom <= control.top + crate::constants::RADIO_GROUP_TOP_DIFF
                        && control.top - word.rect.bottom < crate::constants::RADIO_GROUP_TOP_MAX
                })
            })
        });
    if !cue_possible {
        return None;
    }
    // When grid structure does not apply, keep the cue-scoped row or
    // column run: rows are preferred, but a row that mixes cues can still
    // belong to a vertical question. With headings required, an uncued row
    // run would be rejected anyway, so prefer a cued column run over it to
    // keep every member of the column on the same orientation.
    let cue_fallback = || {
        let horizontal = cluster(false, r, true).map(|run| (false, run));
        let vertical_run = cluster(true, r, true).map(|run| (true, run));
        match (horizontal, vertical_run) {
            (Some(h), Some(v)) if require_heading => {
                let cued = |run: &[(TextRect, String)]| {
                    explicit_radio_group(words, option_run_bounds(run), prefix).is_some()
                };
                Some(if cued(&v.1) && !cued(&h.1) { v } else { h })
            }
            (Some(h), _) => Some(h),
            (None, v) => v,
        }
    };
    let (vertical, run) = match (horizontal, vertical) {
        (Some(row), Some(_)) => {
            // Inspect only this grid's rows. An earlier aligned grid can share
            // the same left coordinates but is not part of this question.
            let mut column_clusters: Vec<Vec<(TextRect, String)>> = vec![];
            let mut missing_column = false;
            for (member, _) in &row {
                let Some(column) = cluster(true, *member, false) else {
                    missing_column = true;
                    continue;
                };
                if !column_clusters.iter().any(|other| {
                    other.first().is_some_and(|(rect, _)| {
                        (rect.left - member.left).abs() < crate::constants::RADIO_OPTION_ALIGNMENT
                    })
                }) {
                    column_clusters.push(column);
                }
            }
            if missing_column || column_clusters.len() != row.len() {
                // A row member without a shared column is not part of this
                // grid; keep the cue-scoped run instead of rejecting it.
                cue_fallback()?
            } else {
                // Row windows chain by overlap, so every target derives the
                // same grid rows, column tops, and merged bounds.
                let component = grid_component_tops(&column_clusters, r.top);
                let in_grid = |rect: &TextRect| {
                    component.iter().any(|top| {
                        (rect.top - *top).abs() < crate::constants::RADIO_OPTION_ALIGNMENT
                    })
                };
                let column_runs = column_clusters
                    .iter()
                    .map(|column| {
                        column
                            .iter()
                            .filter(|(rect, _)| in_grid(rect))
                            .cloned()
                            .collect::<Vec<_>>()
                    })
                    .collect::<Vec<_>>();
                if column_runs.iter().any(|run| run.is_empty()) {
                    cue_fallback()?
                } else {
                    let tops = column_runs
                        .iter()
                        .map(|column_run| {
                            column_run
                                .iter()
                                .map(|(rect, _)| *rect)
                                .min_by(|a, b| a.top.total_cmp(&b.top))
                                .expect("a grid column has controls")
                        })
                        .collect::<Vec<_>>();
                    if row_spans_questions(words, &tops) {
                        match cluster(true, r, true) {
                            Some(run) => {
                                let run = run
                                    .into_iter()
                                    .filter(|(rect, _)| in_grid(rect))
                                    .collect::<Vec<_>>();
                                if run.len() >= 2 {
                                    (true, run)
                                } else {
                                    cue_fallback()?
                                }
                            }
                            None => cue_fallback()?,
                        }
                    } else {
                        let column_runs =
                            cue_separated_partial_rows(&column_runs, row.len(), words, prefix)
                                .unwrap_or(column_runs);
                        if !rows_are_uniform(&column_runs, row.len()) {
                            // A partial grid (an L shape) has no consistent
                            // grouping, so leave the controls separate instead
                            // of merging questions.
                            return None;
                        }
                        // Wrapped rows of one question resolve to the same
                        // select-one cue. Merge the rows that share the
                        // target row's single cue; a row with a different or
                        // missing cue (a neighbouring question the window
                        // component reached) stays independent and forms its
                        // own group from its own targets.
                        let mut cue_rows: Vec<(f32, std::collections::BTreeSet<String>)> = vec![];
                        for (rect, _) in column_runs.iter().flatten() {
                            let cue = explicit_radio_group(words, *rect, prefix);
                            match cue_rows.iter().position(|(top, _)| {
                                (rect.top - *top).abs() < crate::constants::RADIO_OPTION_ALIGNMENT
                            }) {
                                Some(index) => {
                                    if let Some(cue) = cue {
                                        cue_rows[index].1.insert(cue);
                                    }
                                }
                                None => cue_rows.push((rect.top, cue.into_iter().collect())),
                            }
                        }
                        let target_cue = cue_rows
                            .iter()
                            .find(|(top, _)| {
                                (*top - r.top).abs() < crate::constants::RADIO_OPTION_ALIGNMENT
                            })
                            .and_then(|(_, cues)| {
                                (cues.len() == 1).then(|| cues.iter().next().unwrap().clone())
                            });
                        match target_cue {
                            Some(cue) => {
                                let eligible = cue_rows
                                    .iter()
                                    .filter(|(_, cues)| cues.len() == 1 && cues.contains(&cue))
                                    .map(|(top, _)| *top)
                                    .collect::<Vec<_>>();
                                let merged = column_runs
                                    .iter()
                                    .flatten()
                                    .filter(|(rect, _)| {
                                        eligible.iter().any(|top| {
                                            (*top - rect.top).abs()
                                                < crate::constants::RADIO_OPTION_ALIGNMENT
                                        })
                                    })
                                    .cloned()
                                    .collect::<Vec<_>>();
                                (false, merged)
                            }
                            None => cue_fallback()?,
                        }
                    }
                }
            }
        }
        (Some(row), None)
            if row.iter().any(|(member, _)| {
                cluster(true, *member, true).is_some_and(|run| {
                    // A cross-orientation run under the same cue is the
                    // same question seen from the other axis (a ragged
                    // wrapped row), not an ambiguous second question.
                    !matches!(
                        (
                            explicit_radio_group(words, r, prefix),
                            explicit_radio_group(words, option_run_bounds(&run), prefix)
                        ),
                        (Some(target), Some(member)) if target == member
                    )
                })
            }) =>
        {
            return None;
        }
        (Some(_), None) => cue_fallback()?,
        (None, Some(column))
            if column.iter().any(|(member, _)| {
                cluster(false, *member, true).is_some_and(|run| {
                    !matches!(
                        (
                            explicit_radio_group(words, r, prefix),
                            explicit_radio_group(words, option_run_bounds(&run), prefix)
                        ),
                        (Some(target), Some(member)) if target == member
                    )
                })
            }) =>
        {
            return None;
        }
        (None, Some(_)) => match cluster(true, r, true) {
            Some(run) => (true, run),
            None => cluster(false, r, true).map(|run| (false, run))?,
        },
        (None, None) => return None,
    };
    // Wrapped questions can print ragged rows, so each target derives a
    // different column inventory and the run above can miss options that
    // have no column peer. Expand the run to every control that resolves
    // the same select-one cue across the connected row windows. Run
    // members always stay, so an uncued member keeps its place in the
    // group, and rows under a different cue stay independent.
    let run_cue = explicit_radio_group(words, option_run_bounds(&run), prefix);
    let run = match &run_cue {
        Some(cue) => {
            let mut clusters: Vec<Vec<(TextRect, String)>> = vec![];
            for (member, _) in &run {
                let Some(perpendicular) = cluster(!vertical, *member, false) else {
                    continue;
                };
                if !clusters.iter().any(|other| {
                    other.first().is_some_and(|(rect, _)| {
                        (rect.left - member.left).abs() < crate::constants::RADIO_OPTION_ALIGNMENT
                    })
                }) {
                    clusters.push(perpendicular);
                }
            }
            let mut seeds = run.iter().map(|(rect, _)| rect.top).collect::<Vec<_>>();
            seeds.sort_by(|a, b| a.total_cmp(b));
            seeds.dedup_by(|a, b| (*a - *b).abs() < crate::constants::RADIO_OPTION_ALIGNMENT);
            let mut tops: Vec<f32> = vec![];
            for seed in seeds {
                for top in grid_component_tops(&clusters, seed) {
                    if !tops
                        .iter()
                        .any(|t| (*t - top).abs() < crate::constants::RADIO_OPTION_ALIGNMENT)
                    {
                        tops.push(top);
                    }
                }
            }
            let mut merged = run;
            for (rect, label) in &controls {
                if tops
                    .iter()
                    .any(|top| (*top - rect.top).abs() < crate::constants::RADIO_OPTION_ALIGNMENT)
                    && explicit_radio_group(words, *rect, prefix).as_deref() == Some(cue.as_str())
                    && !merged
                        .iter()
                        .any(|(other, _)| duplicate_control(*other, *rect))
                {
                    merged.push((*rect, label.clone()));
                }
            }
            merged
        }
        None => run,
    };
    let anchor = option_run_bounds(&run);
    // A cue-closed run can merge members that arrived through different match
    // arms, so the arm's orientation no longer describes the whole set. Derive
    // the marker from the merged bounds instead: identical option sets must
    // produce identical keys.
    let vertical = if run_cue.is_some() {
        anchor.right - anchor.left >= anchor.bottom - anchor.top
    } else {
        vertical
    };
    let (left, top, right, bottom) = (anchor.left, anchor.top, anchor.right, anchor.bottom);
    let heading_group = explicit_radio_group(words, anchor, prefix);
    if require_heading && heading_group.is_none() {
        return None;
    }
    let label = run
        .iter()
        .find(|(other, _)| duplicate_control(*other, r))?
        .1
        .clone();
    // Orientation is part of the identity. Without it, a horizontal group at
    // (left, top) and a vertical group at (top, left) can share a key.
    let suffix = format!(
        "radio_{}_{}_{}_{}_{}",
        if vertical { 'v' } else { 'h' },
        left.round() as i32,
        top.round() as i32,
        right.round() as i32,
        bottom.round() as i32
    );
    let group = heading_group
        .map(|heading| format!("{heading}_{suffix}"))
        .unwrap_or_else(|| format!("{prefix}_{suffix}"));
    Some((group, label))
}

fn ambiguous_radio_control(rects: &[Shape], words: &[Word], r: TextRect) -> bool {
    let mut controls: Vec<(TextRect, String)> = Vec::new();
    for shape in rects.iter().filter(|shape| {
        shape.closed
            && shape.round
            && shape.blank.is_none()
            && scan_control_size(
                shape.rect.right - shape.rect.left,
                shape.rect.bottom - shape.rect.top,
            )
            && (shape.rect.right - shape.rect.left - (shape.rect.bottom - shape.rect.top)).abs()
                < crate::constants::CHECKBOX_SQUARE_TOLERANCE
    }) {
        let Some(label) = option_label(words, shape.rect) else {
            continue;
        };
        if controls
            .iter()
            .any(|(other, _)| duplicate_control(*other, shape.rect))
        {
            continue;
        }
        controls.push((shape.rect, label));
    }
    if !controls
        .iter()
        .any(|(other, _)| duplicate_control(*other, r))
    {
        return false;
    }
    let cluster = |vertical: bool, target: TextRect| {
        let mut same = controls
            .iter()
            .filter(|(other, _)| {
                if vertical {
                    (other.left - target.left).abs() < crate::constants::RADIO_OPTION_ALIGNMENT
                        && (other.right - other.left - (target.right - target.left)).abs()
                            < crate::constants::RADIO_OPTION_ALIGNMENT
                } else {
                    (other.top - target.top).abs() < crate::constants::RADIO_OPTION_ALIGNMENT
                        && (other.bottom - other.top - (target.bottom - target.top)).abs()
                            < crate::constants::RADIO_OPTION_ALIGNMENT
                }
            })
            .cloned()
            .collect::<Vec<_>>();
        same.sort_by(|a, b| {
            if vertical {
                a.0.top.total_cmp(&b.0.top)
            } else {
                a.0.left.total_cmp(&b.0.left)
            }
        });
        let gap = |a: &(TextRect, String), b: &(TextRect, String)| {
            if vertical {
                b.0.top - a.0.bottom
            } else {
                b.0.left - a.0.right
            }
        };
        let in_gap = |value: f32| {
            (crate::constants::RADIO_OPTION_MIN_GAP..=crate::constants::RADIO_OPTION_MAX_GAP)
                .contains(&value)
        };
        let mut segments: Vec<Vec<(TextRect, String)>> = vec![];
        let mut current: Vec<(TextRect, String)> = vec![];
        let mut labels = std::collections::HashSet::new();
        for control in same {
            let label = control.1.to_ascii_lowercase();
            let split = !current.is_empty()
                && (!in_gap(gap(current.last().unwrap(), &control)) || labels.contains(&label));
            if split {
                segments.push(std::mem::take(&mut current));
                labels.clear();
            }
            labels.insert(label);
            current.push(control);
        }
        if !current.is_empty() {
            segments.push(current);
        }
        segments.into_iter().find(|run| {
            run.len() >= 2
                && run
                    .iter()
                    .any(|(other, _)| duplicate_control(*other, target))
        })
    };
    let horizontal = cluster(false, r);
    let vertical = cluster(true, r);
    horizontal.as_ref().is_some_and(|run| {
        run.iter()
            .any(|(member, _)| cluster(true, *member).is_some())
    }) || vertical.as_ref().is_some_and(|run| {
        run.iter()
            .any(|(member, _)| cluster(false, *member).is_some())
    })
}

fn candidates(input: &PageInput, words: &[Word]) -> Vec<DetectedField> {
    let mut rects = input
        .vectors
        .iter()
        .copied()
        .map(|mut r| {
            let closed = r.bottom - r.top >= 3.;
            if !closed {
                r.top = (r.top - 18.).max(0.);
                r.bottom -= 1.;
            }
            Shape {
                rect: r,
                closed,
                round: false,
                native: true,
                blank: None,
                filled: false,
            }
        })
        .collect::<Vec<_>>();
    rects.extend(input.blanks.iter().map(|r| Shape {
        rect: TextRect {
            left: r.left,
            top: (r.top - 18.).max(0.),
            right: r.right,
            bottom: (r.bottom - 1.).max(3.),
        },
        closed: false,
        round: false,
        native: true,
        blank: Some(r.top),
        filled: false,
    }));
    rects.extend(input.circles.iter().map(|r| Shape {
        rect: *r,
        closed: true,
        round: true,
        native: true,
        blank: None,
        filled: false,
    }));
    rects.extend(raster_shapes(input));
    // Printed blanks are explicit field evidence, so test them before the
    // vector and raster shapes that may be the same blank or its box.
    rects.sort_by(|a, b| {
        b.blank
            .is_some()
            .cmp(&a.blank.is_some())
            .then(a.rect.top.total_cmp(&b.rect.top))
            .then(a.rect.left.total_cmp(&b.rect.left))
    });
    let mut found: Vec<DetectedField> = vec![];
    let page_height = input.height as f32 / input.scale;
    for shape in rects.iter().copied() {
        let r = shape.rect;
        let (w, h) = (r.right - r.left, r.bottom - r.top);
        // A printed underscore blank is field evidence, even when it is
        // small like the year in "20___." It is not a checkbox glyph.
        let standard_check = checkbox_candidate(shape, w, h);
        let extended_check = !standard_check && checkbox_extended_candidate(shape, w, h);
        let check = standard_check || extended_check;
        let min_width = if shape.blank.is_some() { 18. } else { 35. };
        let sized = (min_width..=500.).contains(&w)
            && (9. ..=crate::constants::MAX_FIELD_HEIGHT).contains(&h);
        if !check && !sized {
            continue;
        }
        if input.blocked.iter().any(|b| {
            overlap(r, *b) > crate::constants::BLOCKED_OVERLAP_THRESHOLD
                || overlap(*b, r) > crate::constants::BLOCKED_OVERLAP_REVERSE_THRESHOLD
        }) || found.iter().any(|f| {
            overlap(r, f.spec.rect) > crate::constants::FOUND_OVERLAP_THRESHOLD
                || overlap(f.spec.rect, r) > crate::constants::FOUND_OVERLAP_THRESHOLD
                || (check
                    && matches!(f.spec.kind, FieldKind::Checkbox | FieldKind::Radio)
                    && duplicate_control(r, f.spec.rect))
        }) {
            continue;
        }
        if words
            .iter()
            .any(|word| word_blocks(word, r, check && !shape.native))
        {
            continue;
        }
        let same_rows = rects
            .iter()
            .map(|s| s.rect)
            .filter(|other| {
                (other.left - r.left).abs() < crate::constants::GRID_TOLERANCE
                    && (other.right - r.right).abs() < crate::constants::GRID_TOLERANCE
                    && (other.bottom - other.top - h).abs()
                        < crate::constants::GRID_HEIGHT_TOLERANCE
                    && (other.top - r.top).abs() > crate::constants::GRID_TOLERANCE
                    && (other.top - r.top).abs() < crate::constants::GRID_TOP_RANGE.1
            })
            .collect::<Vec<_>>();
        let grid = same_rows.len() >= crate::constants::GRID_MIN_ROWS
            && same_rows.iter().any(|other| {
                (other.top - r.top).abs()
                    < h * crate::constants::GRID_HEIGHT_FACTOR + crate::constants::GRID_TOLERANCE
            });
        // Table rows can be farther apart than the nearby grid check allows.
        // Count aligned cells in the whole column, not only the next 100 points.
        let stacked = rects
            .iter()
            .map(|other| other.rect)
            .filter(|other| {
                (other.left - r.left).abs() < crate::constants::GRID_TOLERANCE
                    && (other.right - r.right).abs() < crate::constants::GRID_TOLERANCE
                    && (other.bottom - other.top - h).abs()
                        < crate::constants::GRID_HEIGHT_TOLERANCE
                    && (other.top - r.top).abs() > crate::constants::GRID_TOLERANCE
                    && (other.top - r.top).abs() <= crate::constants::TABLE_ROW_MAX_SPAN
            })
            .collect::<Vec<_>>();
        let stacked = dedup_rects(stacked);
        let table_rows = stacked.len();
        let table_top = stacked.iter().map(|other| other.top).fold(r.top, f32::min);
        // Rows in one table share a column header. Counting a nearby table or
        // an ordinary answer block in the same column would make a false table.
        let column_above = column_header(words, r);
        let same_column = |other: &TextRect| {
            column_above
                .as_ref()
                .is_some_and(|header| column_header(words, *other).as_ref() == Some(header))
        };
        let table_rows_same = stacked.iter().filter(|other| same_column(other)).count();
        // A two-row table can have unequal row heights. Find its one aligned
        // row by column position and header, then let the stricter two-row
        // guard decide.
        let table_peers = if table_rows_same < crate::constants::GRID_MIN_ROWS {
            rects
                .iter()
                .map(|other| other.rect)
                .filter(|other| {
                    (other.left - r.left).abs() < crate::constants::GRID_TOLERANCE
                        && (other.right - r.right).abs() < crate::constants::GRID_TOLERANCE
                        && (other.top - r.top).abs() > crate::constants::GRID_TOLERANCE
                        && (other.top - r.top).abs() <= crate::constants::TABLE_ROW_MAX_SPAN
                        && same_column(other)
                })
                .collect::<Vec<_>>()
        } else {
            Vec::new()
        };
        let table_peers = dedup_rects(table_peers);
        // Normal table cells need repeated aligned rows. A tall cell can stand
        // alone, because its height marks it as an answer area rather than a
        // layout line.
        let table = if table_rows_same >= crate::constants::GRID_MIN_ROWS
            || (table_rows_same < crate::constants::GRID_MIN_ROWS
                && table_peers.len() == 1
                && two_row_table(words, &rects, r, &table_peers))
            || h >= crate::constants::MULTILINE_MIN_HEIGHT
        {
            table_label(words, r)
        } else {
            None
        };
        let line = !shape.closed && shape.blank.is_none();
        let nearest_label = label(words, r, check, line);
        let nearby = if check && shape.round {
            // Use the same short, right-side option caption for the radio's
            // visible label and its inferred group. General checkbox caption
            // matching can include an OCR "O" substituted for the circle.
            let confidence = nearest_label
                .as_ref()
                .map(|(_, confidence)| *confidence)
                .unwrap_or(1.);
            option_label(words, r)
                .map(|text| (text, confidence))
                .or(nearest_label)
        } else if line
            && nearest_label
                .as_ref()
                .is_none_or(|(label, _)| !has_useful_label(label))
        {
            nearby_useful_word(words, r, check, line).or(nearest_label)
        } else {
            nearest_label
        };
        // A repeated column of printed blanks can take a name from the
        // sentence that introduces the table, such as "The description ...
        // is as follows:". This keeps its rows distinct from the section.
        // A row with its own printed caption keeps that caption, and a
        // single-column stack is not a table.
        let column = if shape.blank.is_some()
            && table.is_none()
            && table_rows >= crate::constants::GRID_MIN_ROWS
            && !row_caption_before(words, r)
            && row_has_sibling(&rects, r)
        {
            let (row_left, row_right) = rects
                .iter()
                .filter(|other| {
                    other.rect.top.abs() >= 0.
                        && (other.rect.top - r.top).abs() < crate::constants::GRID_TOLERANCE
                        && (other.rect.bottom - other.rect.top - (r.bottom - r.top)).abs()
                            < crate::constants::GRID_HEIGHT_TOLERANCE
                })
                .fold((r.left, r.right), |(left, right), other| {
                    (left.min(other.rect.left), right.max(other.rect.right))
                });
            table_column_name(words, table_top, r, row_left, row_right)
        } else {
            None
        };
        // A word printed on the blank's own line, to its left, is its caption.
        // A caption below is only used when the line has none.
        let same_line_caption = words.iter().any(|word| {
            r.left - word.rect.right >= -3.
                && r.left - word.rect.right <= crate::constants::DIRECT_LABEL_LEFT_MAX
                // The caption must share the blank'"'"'s vertical band. A
                // preceding line can have nearly the same top after the
                // blank is expanded, but it does not overlap the baseline.
                && word.rect.bottom > r.top
                && word.rect.top < r.bottom
                && (word.rect.top - r.top).abs() < crate::constants::DIRECT_LABEL_VERTICAL_TOLERANCE
        });
        let side_caption = words.iter().any(|word| {
            (word.rect.top - r.top).abs() < crate::constants::CHECKBOX_VERTICAL_TOLERANCE
                && ((word.rect.left - r.right >= -2.
                    && word.rect.left - r.right <= crate::constants::CHECKBOX_RIGHT_MAX)
                    || (r.left - word.rect.right >= -3.
                        && r.left - word.rect.right <= crate::constants::CHECKBOX_LEFT_MAX))
        });
        // A signature caption names a printed blank or an open line. A closed
        // box is a normal box even when the word "Signature" sits near it.
        let signature = if shape.closed && shape.blank.is_none() {
            None
        } else {
            let open_lines = rects
                .iter()
                .filter(|shape| !shape.closed && shape.rect != r)
                .map(|shape| shape.rect)
                .collect::<Vec<_>>();
            signature_label(words, r, &input.blanks, &open_lines)
        };
        // A short caption under a printed blank names it. This keeps the
        // printed-name line under a signature caption from inheriting that
        // caption from the line above.
        // A line of underscores under a printed blank is the next blank in
        // the block, not its caption.
        let below = if shape.blank.is_some() && !same_line_caption {
            caption_below(words, r)
                .filter(|(text, width)| {
                    // A line of underscores is the next printed blank, not a
                    // caption. A real caption can also contain a blank.
                    let blank_line = text.contains('_') && !text.chars().any(char::is_alphabetic);
                    *width <= crate::constants::BELOW_CAPTION_MAX_WIDTH && !blank_line
                })
                .map(|(text, _)| (text, 1.))
        } else {
            None
        };
        // A caption printed to the right of a printed blank names it when
        // the line has no caption of its own. An address block prints
        // "Address" this way. Vector lines and boxes keep their old rules.
        let right = if shape.blank.is_some() && !same_line_caption {
            right_caption(words, r, &input.blanks)
        } else {
            None
        };
        // A certification date row can sit under a signature sentence. Its
        // explicit date parts take precedence over that sentence caption.
        let date_part = shape
            .blank
            .and_then(|baseline| certification_date_label(words, r, baseline, &input.blanks));
        let labeled = date_part.is_some()
            || table.is_some()
            || signature.is_some()
            || below.is_some()
            || right.is_some()
            || column.is_some()
            || nearby.is_some();
        let signature_label = date_part.is_none() && table.is_none() && signature.is_some();
        let (label, ocr_conf) = date_part
            .map(|label| (label.to_string(), 1.))
            .or_else(|| table.clone().map(|label| (label, 1.)))
            .or(signature.clone())
            .or(below.clone())
            .or_else(|| right.clone().map(|label| (label, 1.)))
            .or_else(|| column.clone().map(|label| (label, 1.)))
            .or_else(|| nearby.clone())
            .unwrap_or(("Field".into(), 0.4));
        // A grouped option keeps its short option caption. The general
        // checkbox caption can reach across a side-by-side row and collect the
        // next control's OCR token and label. The same grouping pass supplies
        // the label, so it is used by the weak and review decisions below.
        let aligned_option = if check {
            if shape.round {
                inferred_radio_group(&rects, words, r, &input.name_prefix)
            } else {
                inferred_square_option_group(&rects, words, r, &input.name_prefix)
            }
        } else {
            None
        };
        let group = if check && shape.round {
            aligned_option
                .as_ref()
                .map(|(group, _)| group.clone())
                .or_else(|| explicit_radio_group(words, r, &input.name_prefix))
        } else {
            aligned_option.as_ref().map(|(group, _)| group.clone())
        };
        let label = aligned_option
            .as_ref()
            .map(|(_, label)| label.clone())
            .unwrap_or(label);
        // A prose or generic caption needs a name from its section. Keep a
        // real blank even when its caption is prose if a heading can name it.
        // A table header and row already form a clear label.
        let weak = table.is_none() && viewer_core::label::is_weak(&label);
        // A currency mark is the only caption signal that sets Number. It
        // also lets a bare section marker such as "EXHIBIT 1" name an amount.
        let currency =
            currency_before(words, r) || ['$', '€', '£'].iter().any(|mark| label.contains(*mark));
        let radio_option = check && shape.round;
        let heading = if weak && !radio_option {
            nearest_heading(words, r, page_height, currency)
        } else {
            None
        };
        if !check
            && shape.blank.is_none()
            && w < crate::constants::MIN_OPEN_SHAPE_WIDTH
            && (!shape.closed || nearby.is_none())
        {
            continue;
        }

        // A weak raster caption is accepted only for a small box, and only
        // when it sits beside the box. This keeps a long consent sentence next
        // to a small checkbox, but rejects a heading over a decorative square.
        if check
            && weak
            && !shape.native
            && (!side_caption || w.max(h) >= crate::constants::CHECKBOX_WEAK_LABEL_MAX_SIZE)
        {
            continue;
        }
        // A filled mark needs a printed label on its own line. A solid square
        // alone can be a bullet, an icon, or scan noise; a heading above it is
        // not enough.
        if shape.filled && !side_caption {
            continue;
        }
        // A box outside the nominal size needs a clear name. This stops a
        // decorative square or a letter with no caption from becoming a field.
        if extended_check
            && !(labeled
                && !weak
                && !caption_fragment(&label)
                && !footer_label(&label.to_ascii_lowercase())
                && ocr_conf >= crate::constants::EXTENDED_CHECKBOX_LABEL_CONFIDENCE)
        {
            continue;
        }
        let lower = label.to_ascii_lowercase();
        // Prose around an inline printed blank can become a caption fragment
        // such as "FOR" or "cash is". It does not name the field.
        if shape.blank.is_some() && caption_fragment(&label) {
            continue;
        }
        // A page footer can sit next to a blank line. Do not make it a field.
        let footer = r.top > page_height - crate::constants::FOOTER_MARGIN;
        if footer && footer_label(&lower) {
            continue;
        }
        let useful_label = useful_label_text(&label) || has_useful_label(&lower);
        // A grouped table cell needs a real field column, not a repeated
        // decorative header such as "Item" over blank grid rows.
        let table_column = table
            .as_deref()
            .and_then(viewer_core::sections::split)
            .map(|(_, column)| column)
            .unwrap_or_default();
        // A repeated table cell with a real column name is already supported
        // by its row and column labels. A tall cell can put its row label
        // halfway down, so do not require the label top to match the cell top.
        let table_evidence = table.is_some() && useful_label_text(table_column);
        let evidence_ok = table_evidence
            || (same_line_caption
                && if table.is_some() {
                    useful_label_text(table_column)
                } else {
                    useful_label
                });
        if shape.blank.is_none()
            && ((grid && !check && !evidence_ok) || (!shape.closed && !useful_label))
        {
            continue;
        }
        let ambiguous_radio =
            check && shape.round && group.is_none() && ambiguous_radio_control(&rects, words, r);
        // An isolated round outline is not enough evidence for a form control.
        // In particular, letters in short words must not become checkboxes.
        // A control in an ambiguous L/grid stays a checkbox consistently
        // with every other control in that ambiguous set.
        if shape.round && group.is_none() && !ambiguous_radio {
            continue;
        }
        // A caption never chooses a type. Shapes set checkbox, radio, and
        // multi-line types. A currency mark is the only text signal that sets
        // Number; every other text field starts as Text and can be retyped in
        // review.
        let kind = if group.is_some() {
            FieldKind::Radio
        } else if check {
            FieldKind::Checkbox
        } else if currency {
            FieldKind::Number
        } else {
            FieldKind::Text
        };
        // A grouped option already owns its short option caption. A previous
        // option's label is not a section heading for the next option.
        let label = if weak && !radio_option && aligned_option.is_none() {
            viewer_core::label::suggestion(&label, heading.as_deref()).unwrap_or(label)
        } else {
            label
        };
        // A blank line stacked directly under one of the same width belongs
        // to the same answer block. The second and third address lines have
        // no caption of their own, so they take the caption of the first.
        let label = if right.is_none()
            && below.is_none()
            && signature.is_none()
            && !same_line_caption
            && shape.blank.is_some()
        {
            found
                .iter()
                .rev()
                .find(|f| {
                    (f.spec.rect.left - r.left).abs() < 2.
                        && (f.spec.rect.right - r.right).abs() < 2.
                        && r.top - f.spec.rect.top > 0.
                        && r.top - f.spec.rect.top <= crate::constants::STACKED_LINE_MAX_STEP
                        && f.spec.kind == FieldKind::Text
                        && !viewer_core::label::is_weak(&f.spec.label)
                })
                .map(|f| f.spec.label.clone())
                .unwrap_or(label)
        } else {
            label
        };
        // A tall closed box or table cell holds more than one line. A Number
        // set by a currency mark keeps its meaning; a text box becomes
        // Multi-line.
        let tall_box = !check
            && date_part.is_none()
            && shape.closed
            && shape.blank.is_none()
            && !shape.round
            && !shape.filled
            && h >= crate::constants::MULTILINE_MIN_HEIGHT;
        // A large area must have a caption and must be empty. A section frame
        // or a table cell with body text is not an answer area.
        if tall_box && (!labeled || has_body_text(words, r)) {
            continue;
        }
        let mut kind = if tall_box && kind == FieldKind::Text {
            FieldKind::Multiline
        } else {
            kind
        };
        if !shape.closed && signature_label {
            kind = FieldKind::VisualSignature;
        }
        let mut score = if labeled {
            crate::constants::SCORE_WITH_LABEL
                + crate::constants::SCORE_OCR_WEIGHT * ocr_conf.max(0.)
        } else {
            crate::constants::SCORE_WITHOUT_LABEL
        };
        if !shape.closed && shape.blank.is_none() && (!shape.native || w < 90.) {
            score = score.min(crate::constants::SCORE_MAX_UNCLOSED);
        }
        let used = found
            .iter()
            .map(|f| f.spec.name.clone())
            .collect::<Vec<_>>();
        let name = viewer_core::names::for_field(input.page, &label, &used);
        let square_group_review = check && !shape.round && group.is_some();
        let spec = FieldSpec {
            page: input.page,
            name,
            label,
            kind,
            rect: r,
            required: false,
            read_only: false,
            options: vec![],
            group: group.unwrap_or_default(),
            review: square_group_review || weak || score < crate::constants::REVIEW_THRESHOLD,
            date_format: crate::constants::DEFAULT_DATE_FORMAT.into(),
            number_format: "1,234.56".into(),
            currency: String::new(),
            decimals: crate::constants::DEFAULT_DECIMALS,
        };
        if spec.validate().is_ok() {
            found.push(DetectedField {
                spec,
                confidence: DetectionConfidence { score, origin: r },
            });
        }
        if found.len() >= crate::constants::MAX_CANDIDATE_FIELDS {
            break;
        }
    }
    // A cued option that forms no aligned run of its own (a staggered
    // choice under a shared cue) keeps the bare cue key, which singleton
    // cleanup would demote while its aligned siblings stay radio. When
    // an aligned group under the same cue exists, the option belongs to
    // that question: adopt the sibling group so every option stays
    // mutually exclusive.
    let cue_adoptions = found
        .iter()
        .enumerate()
        .filter(|(_, field)| {
            field.spec.kind == FieldKind::Radio
                && field.spec.group.contains("_group_")
                && !field.spec.group.contains("_radio_")
        })
        .filter_map(|(index, field)| {
            found
                .iter()
                .filter(|sibling| {
                    sibling
                        .spec
                        .group
                        .starts_with(&format!("{}_radio_", field.spec.group))
                })
                .min_by(|a, b| {
                    (a.spec.rect.top - field.spec.rect.top)
                        .abs()
                        .total_cmp(&(b.spec.rect.top - field.spec.rect.top).abs())
                })
                .map(|sibling| (index, sibling.spec.group.clone()))
        })
        .collect::<Vec<_>>();
    for (index, group) in cue_adoptions {
        found[index].spec.group = group;
    }
    let groups = found
        .iter()
        .filter(|f| f.spec.kind == FieldKind::Radio)
        .map(|f| f.spec.group.clone())
        .collect::<Vec<_>>();
    for field in &mut found {
        if field.spec.kind == FieldKind::Radio
            && groups.iter().filter(|g| **g == field.spec.group).count() < 2
        {
            field.spec.kind = FieldKind::Checkbox;
            field.spec.group.clear();
        }
    }
    group_capital_contribution_rows(&mut found, words);
    group_repeated_sections(&mut found, words);
    found
}

/// A capital-contribution table can have no printed row labels. Its lead-in
/// names the Description column, and a currency mark names the Amount column.
/// When three or more rows repeat that pair, give each pair a Contribution
/// number so every row stays distinct and can be copied. The heading, lead-in,
/// currency mark, exact pair, and aligned columns are required evidence.
fn group_capital_contribution_rows(found: &mut [DetectedField], words: &[Word]) {
    let mut descriptions = Vec::new();
    let mut amounts = Vec::new();
    for (index, field) in found.iter().enumerate() {
        if field.spec.label.eq_ignore_ascii_case("Description") {
            descriptions.push(index);
        } else if field.spec.label.eq_ignore_ascii_case("Amount") {
            amounts.push(index);
        }
    }
    if descriptions.len() < 3 {
        return;
    }
    descriptions.sort_by(|a, b| found[*a].spec.rect.top.total_cmp(&found[*b].spec.rect.top));
    let first_top = found[descriptions[0]].spec.rect.top;
    let lower = |word: &Word| word.text.to_ascii_lowercase();
    let heading = |needle: &str| {
        words.iter().any(|word| {
            lower(word).contains(needle)
                && word.rect.bottom <= first_top
                && first_top - word.rect.bottom <= crate::constants::TABLE_CAPITAL_HEADING_MAX_GAP
        })
    };
    let follows = words.iter().any(|word| {
        lower(word).starts_with("follows")
            && first_top - word.rect.bottom <= crate::constants::TABLE_LEAD_IN_MAX_GAP
            && word.rect.bottom <= first_top + 20.
    });
    if !heading("capital") || !heading("contribution") || !follows {
        return;
    }
    // Scope the table to the first description'"'"'s aligned column, not every
    // Description label on the page.
    let table_left = found[descriptions[0]].spec.rect.left;
    let first_height =
        found[descriptions[0]].spec.rect.bottom - found[descriptions[0]].spec.rect.top;
    let row_step = crate::constants::TABLE_ROW_MAX_SPAN.max(first_height * 6.);
    let table_bottom = descriptions
        .iter()
        .map(|index| found[*index].spec.rect.top)
        .fold(f32::INFINITY, f32::min);
    let mut previous = table_bottom;
    let mut in_table = true;
    descriptions.retain(|index| {
        let top = found[*index].spec.rect.top;
        if !in_table
            || (found[*index].spec.rect.left - table_left).abs() >= crate::constants::GRID_TOLERANCE
            || top - previous > row_step
        {
            in_table = false;
            return false;
        }
        previous = top;
        true
    });
    let table_top = descriptions
        .iter()
        .map(|index| found[*index].spec.rect.top)
        .fold(f32::INFINITY, f32::min);
    let table_bottom = descriptions
        .iter()
        .map(|index| found[*index].spec.rect.bottom)
        .fold(f32::NEG_INFINITY, f32::max);
    amounts.retain(|index| {
        let amount = &found[*index].spec.rect;
        found[*index].spec.page == found[descriptions[0]].spec.page
            && amount.top >= table_top - crate::constants::GRID_TOLERANCE
            && amount.top <= table_bottom + row_step
    });
    let mut used = vec![false; amounts.len()];
    let mut rows: Vec<(usize, usize, usize)> = Vec::new();
    for description in descriptions {
        let field = &found[description];
        let Some((position, _)) = amounts
            .iter()
            .enumerate()
            .filter(|(position, _)| !used[*position])
            .map(|(position, amount)| (position, &found[*amount]))
            .filter(|(_, amount)| {
                (amount.spec.rect.top - field.spec.rect.top).abs()
                    < crate::constants::GRID_TOLERANCE
                    && amount.spec.rect.left > field.spec.rect.right
            })
            .min_by(|a, b| a.1.spec.rect.left.total_cmp(&b.1.spec.rect.left))
        else {
            continue;
        };
        used[position] = true;
        rows.push((description, amounts[position], rows.len() + 1));
    }
    // One missed amount must not drop the whole table. Three pairs still
    // prove a repeated capital row, and the paired rows keep their order.
    if rows.len() < 3 {
        return;
    }
    let marked = rows
        .iter()
        .filter(|(_, amount, _)| currency_before(words, found[*amount].spec.rect))
        .count();
    if marked < 3 {
        return;
    }
    let left = rows
        .iter()
        .map(|(description, _, _)| found[*description].spec.rect.left)
        .fold(f32::INFINITY, f32::min);
    let right = rows
        .iter()
        .map(|(description, _, _)| found[*description].spec.rect.left)
        .fold(f32::NEG_INFINITY, f32::max);
    let amount_left = rows
        .iter()
        .map(|(_, amount, _)| found[*amount].spec.rect.left)
        .fold(f32::INFINITY, f32::min);
    let amount_right = rows
        .iter()
        .map(|(_, amount, _)| found[*amount].spec.rect.left)
        .fold(f32::NEG_INFINITY, f32::max);
    if right - left > crate::constants::GRID_TOLERANCE
        || amount_right - amount_left > crate::constants::GRID_TOLERANCE
    {
        return;
    }
    for (description, amount, row) in rows {
        for index in [description, amount] {
            let field = &mut found[index];
            field.spec.label =
                viewer_core::sections::label(&format!("Contribution {row}"), &field.spec.label);
        }
    }
    let mut used = Vec::new();
    for field in found.iter_mut() {
        field.spec.name = viewer_core::names::for_field(field.spec.page, &field.spec.label, &used);
        used.push(field.spec.name.clone());
    }
}

/// Repeated blocks such as four member rows often have no printed column
/// header. A row is credible only when two or more labels repeat at the same
/// tops; then every field near a row, including its address line, joins that
/// member or section. This does not touch fields already grouped by a table.
fn group_repeated_sections(found: &mut [DetectedField], words: &[Word]) {
    let mut groups: std::collections::BTreeMap<String, Vec<f32>> =
        std::collections::BTreeMap::new();
    for field in found.iter() {
        if viewer_core::sections::split(&field.spec.label).is_some() {
            continue;
        }
        let tops = groups.entry(field.spec.label.clone()).or_default();
        if !tops
            .iter()
            .any(|top| (top - field.spec.rect.top).abs() < crate::constants::GRID_TOLERANCE)
        {
            tops.push(field.spec.rect.top);
        }
    }
    let groups = groups
        .into_iter()
        .filter(|(_, tops)| tops.len() >= 3)
        .collect::<Vec<_>>();
    if groups.len() < 2 {
        return;
    }
    // A row anchor needs support from a second repeating label.
    let mut best: Option<Vec<f32>> = None;
    for (label, tops) in &groups {
        let shared = tops
            .iter()
            .copied()
            .filter(|top| {
                // Three labels on one row make a block. Two labels are often
                // one repeating table row, such as a caption and an amount.
                groups
                    .iter()
                    .filter(|(other, other_tops)| {
                        other != label
                            && other_tops
                                .iter()
                                .any(|other| (other - top).abs() < crate::constants::GRID_TOLERANCE)
                    })
                    .count()
                    >= 2
            })
            .collect::<Vec<_>>();
        if shared.len() >= 3
            && best
                .as_ref()
                .is_none_or(|anchors| shared.len() > anchors.len())
        {
            best = Some(shared);
        }
    }
    let Some(mut anchors) = best else {
        return;
    };
    anchors.sort_by(f32::total_cmp);
    anchors.dedup_by(|a, b| (*a - *b).abs() < crate::constants::GRID_TOLERANCE);
    if anchors.len() < 3 {
        return;
    }
    let pitch = anchors
        .windows(2)
        .map(|pair| pair[1] - pair[0])
        .fold(f32::INFINITY, f32::min);
    if !pitch.is_finite() || pitch <= 0. {
        return;
    }
    let noun = if words
        .iter()
        .any(|word| word.text.to_ascii_lowercase().contains("member"))
    {
        "Member"
    } else {
        "Section"
    };
    let mut changed = false;
    for field in found.iter_mut() {
        if viewer_core::sections::split(&field.spec.label).is_some() {
            continue;
        }
        let nearest = anchors
            .iter()
            .enumerate()
            .map(|(index, top)| (index, (field.spec.rect.top - top).abs()))
            .min_by(|a, b| a.1.total_cmp(&b.1));
        let Some((index, distance)) = nearest else {
            continue;
        };
        if distance > pitch / 2. {
            continue;
        }
        field.spec.label =
            viewer_core::sections::label(&format!("{noun} {}", index + 1), &field.spec.label);
        changed = true;
    }
    if changed {
        let mut used = Vec::new();
        for field in found.iter_mut() {
            field.spec.name =
                viewer_core::names::for_field(field.spec.page, &field.spec.label, &used);
            used.push(field.spec.name.clone());
        }
    }
}
/// Give detected radio groups clear names before member names, so every member
/// shares the group name and no name collides with a field already in the form.
fn clear_names(found: &mut [DetectedField], used: &mut Vec<String>) {
    let mut groups: std::collections::BTreeMap<String, String> = std::collections::BTreeMap::new();
    for field in found.iter_mut() {
        if field.spec.kind == FieldKind::Radio && !field.spec.group.is_empty() {
            let old = field.spec.group.clone();
            let name = if let Some(name) = groups.get(&old) {
                name.clone()
            } else {
                let name = viewer_core::names::for_field(field.spec.page, &field.spec.label, used);
                used.push(name.clone());
                groups.insert(old, name.clone());
                name
            };
            field.spec.group = name;
        }
    }
    for field in found.iter_mut() {
        let mut name = field.spec.name.clone();
        if used.contains(&name) {
            name = viewer_core::names::unique(&name, used);
        }
        field.spec.name = name.clone();
        used.push(name);
    }
}

fn refine_review_field(field: &mut DetectedField, rechecked: &DetectedField) {
    if field.spec.label == "Field" && rechecked.spec.label != "Field" {
        field.spec.label = rechecked.spec.label.clone();
    }
    match (field.spec.kind, rechecked.spec.kind) {
        (FieldKind::Radio, _) | (_, FieldKind::Radio) => {
            // Radio membership belongs to the whole group. A per-field
            // recheck cannot safely change its kind or move it to another group.
        }
        (_, kind) => {
            field.spec.kind = kind;
            field.spec.group.clear();
        }
    }
    field.confidence.score = rechecked.confidence.score;
    field.spec.review = field.spec.review || rechecked.spec.review;
}

fn recheck_crop(input: &PageInput, found: &[DetectedField]) -> (PageInput, (f32, f32)) {
    let uncertain = found
        .iter()
        .filter(|f| f.spec.review)
        .map(|f| f.spec.rect)
        .reduce(|a, b| a.union(b))
        .expect("uncertain candidate");
    let left = ((uncertain.left - crate::constants::CROP_LEFT_OFFSET).max(0.) * input.scale)
        .floor()
        .min(input.width.saturating_sub(1) as f32) as u32;
    let top = ((uncertain.top - crate::constants::CROP_TOP_PAD).max(0.) * input.scale)
        .floor()
        .min(input.height.saturating_sub(1) as f32) as u32;
    let right = ((uncertain.right + crate::constants::CROP_RIGHT_PAD) * input.scale)
        .ceil()
        .clamp((left + 1) as f32, input.width as f32) as u32;
    let bottom = ((uncertain.bottom + crate::constants::CROP_BOTTOM_PAD) * input.scale)
        .ceil()
        .clamp((top + 1) as f32, input.height as f32) as u32;
    let (width, height) = (right - left, bottom - top);
    let mut gray = Vec::with_capacity(width as usize * height as usize);
    for y in top..bottom {
        let begin = (y * input.width + left) as usize;
        gray.extend_from_slice(&input.gray[begin..begin + width as usize]);
    }
    (
        PageInput {
            page: input.page,
            width,
            height,
            gray,
            scale: input.scale,
            words: vec![],
            vectors: vec![],
            blanks: vec![],
            circles: vec![],
            blocked: vec![],
            name_prefix: input.name_prefix.clone(),
            supplement_ocr: false,
            scan_dominated: false,
        },
        (left as f32 / input.scale, top as f32 / input.scale),
    )
}
fn recognize(mut input: PageInput, cancel: &AtomicBool, language: &str) -> Result<RecognizedPage> {
    let angle = deskew(&mut input, cancel)?;
    let mut words = input.words.clone();
    let mut cacheable = true;
    if input.words.is_empty() || input.supplement_ocr {
        match ocr(
            &input,
            crate::constants::OCR_FACTOR_PRIMARY,
            crate::constants::OCR_PSM_PRIMARY,
            language,
            cancel,
        ) {
            Ok(ocr_words) => {
                for word in ocr_words {
                    if !words.iter().any(|native| duplicate_ocr(native, &word)) {
                        words.push(word);
                    }
                }
            }
            Err(error) if input.words.is_empty() || cancel.load(Ordering::Acquire) => {
                return Err(error);
            }
            Err(_) => cacheable = false,
        }
    }
    let mut found = candidates(&input, &words);
    // The OCR recheck only refines uncertain fields. When the page already
    // has digital text, unavailable OCR must not discard first-pass fields.
    let recheck = if found.iter().any(|f| f.spec.review) {
        let (crop, offset) = recheck_crop(&input, &found);
        match ocr(
            &crop,
            crate::constants::OCR_FACTOR_SECONDARY,
            crate::constants::OCR_PSM_SECONDARY,
            language,
            cancel,
        ) {
            Ok(second) => Some((second, offset)),
            Err(error) if input.words.is_empty() || cancel.load(Ordering::Acquire) => {
                return Err(error);
            }
            Err(_) => {
                cacheable = false;
                None
            }
        }
    } else {
        None
    };
    if let Some((mut second, offset)) = recheck {
        // Second independent segmentation pass at the full raster resolution.
        // Existing digital text remains the authoritative label source.
        for word in &mut second {
            word.rect.left += offset.0;
            word.rect.right += offset.0;
            word.rect.top += offset.1;
            word.rect.bottom += offset.1;
        }
        let improved = candidates(&input, &second);
        found.retain(|f| {
            !f.spec.review
                || improved
                    .iter()
                    .any(|other| overlap(f.spec.rect, other.spec.rect) > 0.7)
                || !second
                    .iter()
                    .any(|word| word_blocks(word, f.spec.rect, f.spec.kind == FieldKind::Checkbox))
        });
        for field in &mut found {
            if !field.spec.review {
                continue;
            }
            if let Some(rechecked) = improved
                .iter()
                .filter(|f| overlap(field.spec.rect, f.spec.rect) > 0.7)
                .max_by(|a, b| a.confidence.score.total_cmp(&b.confidence.score))
                && rechecked.confidence.score > field.confidence.score
            {
                // Preserve the pre-recheck label: the second OCR pass is
                // only a confidence check, not a source for naming. Keep a
                // better name only when the original was a bare fallback.
                refine_review_field(field, rechecked);
            }
        }
    }
    if angle != 0. {
        let (cx, cy) = (
            input.width as f32 / input.scale / 2.,
            input.height as f32 / input.scale / 2.,
        );
        for field in &mut found {
            let mut r = rotate_rect(field.spec.rect, -angle, cx, cy);
            r.left = r.left.max(0.);
            r.top = r.top.max(0.);
            r.right = r.right.min(input.width as f32 / input.scale);
            r.bottom = r.bottom.min(input.height as f32 / input.scale);
            field.spec.rect = r;
            field.confidence.origin = r;
        }
    }
    if cancel.load(Ordering::Acquire) {
        return Err("Field detection cancelled; no fields were created.".into());
    }
    Ok(RecognizedPage {
        fields: found,
        cacheable,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_word(text: &str, left: f32, top: f32, right: f32, bottom: f32) -> Word {
        Word {
            text: text.into(),
            rect: TextRect {
                left,
                top,
                right,
                bottom,
            },
            confidence: 1.,
        }
    }

    fn test_input(words: Vec<Word>, vectors: Vec<TextRect>) -> PageInput {
        PageInput {
            page: 0,
            width: 400,
            height: 360,
            gray: vec![255; 400 * 360],
            scale: 1.,
            words,
            vectors,
            blanks: vec![],
            circles: vec![],
            blocked: vec![],
            name_prefix: "test".into(),
            supplement_ocr: false,
            scan_dominated: false,
        }
    }

    #[test]
    fn recheck_preserves_radio_membership() {
        let detected = |kind, group: &str, score| DetectedField {
            spec: FieldSpec {
                page: 0,
                name: "answer".into(),
                label: "Answer".into(),
                kind,
                rect: TextRect {
                    left: 10.,
                    top: 10.,
                    right: 22.,
                    bottom: 22.,
                },
                required: false,
                read_only: false,
                options: vec![],
                group: group.into(),
                review: true,
                date_format: crate::constants::DEFAULT_DATE_FORMAT.into(),
                number_format: "1,234.56".into(),
                currency: String::new(),
                decimals: crate::constants::DEFAULT_DECIMALS,
            },
            confidence: DetectionConfidence {
                score,
                origin: TextRect {
                    left: 10.,
                    top: 10.,
                    right: 22.,
                    bottom: 22.,
                },
            },
        };

        let mut checkbox = detected(FieldKind::Checkbox, "", 0.5);
        refine_review_field(&mut checkbox, &detected(FieldKind::Radio, "choices", 0.95));
        assert_eq!(checkbox.spec.kind, FieldKind::Checkbox);
        assert!(checkbox.spec.group.is_empty());
        assert!(checkbox.spec.validate().is_ok());

        let mut radio = detected(FieldKind::Radio, "original", 0.5);
        refine_review_field(&mut radio, &detected(FieldKind::Radio, "other", 0.95));
        assert_eq!(radio.spec.kind, FieldKind::Radio);
        assert_eq!(radio.spec.group, "original");
        refine_review_field(&mut radio, &detected(FieldKind::Checkbox, "", 0.99));
        assert_eq!(radio.spec.kind, FieldKind::Radio);
        assert_eq!(radio.spec.group, "original");
    }

    #[test]
    fn final_name_pass_does_not_preview_unselected_page_widgets() {
        let mut doc = PdfDocument::new();
        doc.new_page((400., 360.)).unwrap();
        doc.new_page((400., 360.)).unwrap();
        let specs = (0..513)
            .map(|index| FieldSpec {
                page: 1,
                name: format!("existing_{index}"),
                label: format!("Existing {index}"),
                kind: FieldKind::Text,
                rect: TextRect {
                    left: 10.,
                    top: 10.,
                    right: 100.,
                    bottom: 30.,
                },
                required: false,
                read_only: false,
                options: vec![],
                group: String::new(),
                review: false,
                date_format: crate::constants::DEFAULT_DATE_FORMAT.into(),
                number_format: "1,234.56".into(),
                currency: String::new(),
                decimals: crate::constants::DEFAULT_DECIMALS,
            })
            .collect();
        crate::forms::apply(&mut doc, &viewer_core::FormEdit::Create(specs)).unwrap();

        // The selected page is known empty. Naming must inspect the form tree
        // without trying to preview the 513 widgets on page 2.
        let mut detection = DetectionRun::new(1, 0, 1, 1, vec![0], "eng".into())
            .unwrap()
            .with_cache(HashMap::from([(0, vec![])]));
        assert!(detection.advance(&doc).unwrap());
        assert!(detection.found.is_empty());
    }

    #[test]
    fn failed_optional_ocr_pages_are_not_reused() {
        let mut run = DetectionRun::new(1, 0, 1, 1, vec![0, 1], "eng".into()).unwrap();
        run.fresh.insert(0, vec![]);
        run.fresh.insert(1, vec![]);
        run.uncacheable.insert(0);
        let fresh = run.take_cacheable_fresh();
        assert!(!fresh.contains_key(&0), "fallback page must not be cached");
        assert!(fresh.contains_key(&1));
    }

    #[test]
    fn supplementary_ocr_is_suppressed_by_overlapping_native_geometry() {
        let native = test_word("Name:", 10., 10., 50., 20.);
        let name = test_word("Name", 10., 10., 44., 20.);
        let colon = test_word(":", 45., 10., 50., 20.);
        assert!(duplicate_ocr(&native, &name));
        assert!(duplicate_ocr(&native, &colon));
        assert!(!duplicate_ocr(
            &native,
            &test_word("Other", 60., 10., 90., 20.)
        ));
    }

    #[test]
    fn ocr_model_selects_the_spanish_model() {
        let dir = std::path::Path::new("ocr-root");
        let (name, code, model) = ocr_model(dir, "spa").unwrap();
        assert_eq!(name, "Spanish");
        assert_eq!(code, "spa");
        assert_eq!(model, dir.join("tessdata/spa.traineddata"));
        assert!(ocr_model(dir, "deu").is_err());
    }
    #[test]
    fn detection_starts_a_bounded_batch_of_page_workers() {
        let mut doc = PdfDocument::new();
        for _ in 0..3 {
            doc.new_page((300., 300.)).unwrap();
        }
        let mut detection = Detection::new(vec![0, 1, 2], "eng".into()).unwrap();
        assert!(!detection.advance(&doc).unwrap());
        assert_eq!(
            detection.active.len(),
            crate::constants::DETECTION_PARALLEL_PAGES,
            "all selected pages should start together"
        );
        detection.cancel();
    }
    #[test]
    fn detection_run_combines_more_than_100_pages_in_one_result() {
        let mut doc = PdfDocument::new();
        for _ in 0..250 {
            doc.new_page((300., 300.)).unwrap();
        }
        let pages = (0..250).collect::<Vec<_>>();
        assert!(pages.len() > crate::constants::DETECTION_CHUNK_PAGES);
        // Every page is cached, so the test exercises the chunk loop without
        // running OCR. The fields on pages 100, 199, and 249 must all arrive.
        let mut cache = HashMap::new();
        for page in &pages {
            cache.insert(*page, Vec::new());
        }
        for page in [100, 199, 249] {
            let rect = TextRect {
                left: 40.,
                top: 40.,
                right: 160.,
                bottom: 56.,
            };
            cache.insert(
                page,
                vec![DetectedField {
                    spec: FieldSpec {
                        page,
                        name: format!("Detected_{page}"),
                        label: format!("Field {page}"),
                        kind: FieldKind::Text,
                        rect,
                        required: false,
                        read_only: false,
                        options: vec![],
                        group: String::new(),
                        review: page == 100 || page == 249,
                        date_format: "YYYY-MM-DD".into(),
                        number_format: "1,234.56".into(),
                        currency: String::new(),
                        decimals: 2,
                    },
                    confidence: DetectionConfidence {
                        score: 0.9,
                        origin: rect,
                    },
                }],
            );
        }
        let mut run = DetectionRun::new(1, 0, 1, 1, pages, "eng".into())
            .unwrap()
            .with_cache(cache);
        assert_eq!(run.total, 250);
        assert!(run.advance(&doc).unwrap());
        assert_eq!(run.processed(), 250);
        assert_eq!(run.cached_pages, 250);
        assert_eq!(
            run.found.iter().map(|f| f.spec.page).collect::<Vec<_>>(),
            vec![100, 199, 249]
        );
        let names = run
            .found
            .iter()
            .map(|f| f.spec.name.clone())
            .collect::<Vec<_>>();
        let unique = names.iter().collect::<std::collections::HashSet<_>>();
        assert_eq!(unique.len(), names.len(), "names must stay unique");
        let reviewed = run
            .found
            .iter()
            .filter(|f| f.spec.review)
            .map(|f| f.spec.page)
            .collect::<Vec<_>>();
        assert_eq!(
            reviewed,
            vec![100, 249],
            "review flags must survive the chunk boundary"
        );
    }
    #[test]
    fn detection_run_honors_a_cancel_before_its_first_chunk() {
        let mut doc = PdfDocument::new();
        doc.new_page((300., 300.)).unwrap();
        let mut run = DetectionRun::new(1, 0, 1, 1, vec![0], "eng".into()).unwrap();
        run.cancel();
        let error = run.advance(&doc).unwrap_err();
        assert!(error.contains("cancelled"));
        assert_eq!(run.processed(), 0);
    }
    #[test]
    fn a_cancelled_run_keeps_completed_page_results() {
        let mut doc = PdfDocument::new();
        doc.new_page((300., 300.)).unwrap();
        let mut run = DetectionRun::new(1, 0, 1, 1, vec![0], "eng".into()).unwrap();
        let mut job = Detection::new(vec![0], "eng".into()).unwrap();
        job.fresh.insert(0, vec![]);
        run.current = Some(job);
        run.cancel();
        assert!(run.advance(&doc).unwrap_err().contains("cancelled"));
        assert!(
            run.fresh.contains_key(&0),
            "a page that completed before cancel must stay cacheable"
        );
    }
    #[test]
    fn embedded_image_artwork_is_excluded_but_page_scans_are_not() {
        // The flat-form fixture embeds line-art squares (a stand-in for a
        // state seal) as an 80x80pt image at x 470..550, y 12..92.
        let seal = TextRect {
            left: 470.,
            top: 12.,
            right: 550.,
            bottom: 92.,
        };
        let doc = crate::files::open(
            &std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../tests/corpus/flat-form.pdf"),
            None,
        )
        .unwrap();
        let input = snapshot(&doc, 0, "test".into()).unwrap();
        assert!(
            input
                .blocked
                .iter()
                .any(|b| overlap(*b, seal) > 0.9 && overlap(seal, *b) > 0.9),
            "small embedded image must be blocked: {:?}",
            input.blocked
        );
        let found = candidates(&input, &input.words);
        assert!(
            found.iter().all(|f| overlap(f.spec.rect, seal) < 0.5),
            "no field may be detected inside image artwork: {:?}",
            found
                .iter()
                .filter(|f| overlap(f.spec.rect, seal) >= 0.5)
                .map(|f| &f.spec.label)
                .collect::<Vec<_>>()
        );
        // A scanned page is one large image; excluding it would erase
        // scanned-form detection, so it must stay unblocked.
        let scan = crate::files::open(
            &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/corpus/scan.pdf"),
            None,
        )
        .unwrap();
        let input = snapshot(&scan, 0, "test".into()).unwrap();
        let page_area = 612. * 792.;
        assert!(
            input
                .blocked
                .iter()
                .all(|b| { (b.right - b.left) * (b.bottom - b.top) <= 0.20 * page_area }),
            "full-page scan image must not be blocked: {:?}",
            input.blocked
        );
    }
    #[test]
    fn capital_contribution_rows_take_their_column_names() {
        let doc = crate::files::open(
            &std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../tests/corpus/operating-agreement-flat.pdf"),
            None,
        )
        .unwrap();
        let input = snapshot(&doc, 5, "test".into()).unwrap();
        let found = candidates(&input, &input.words);
        let rows = found
            .iter()
            .filter(|f| {
                viewer_core::sections::split(&f.spec.label).is_some_and(|(row, column)| {
                    row.starts_with("Contribution ") && matches!(column, "Description" | "Amount")
                })
            })
            .collect::<Vec<_>>();
        assert_eq!(rows.len(), 18, "{rows:#?}");
        assert_eq!(
            rows.iter()
                .filter(|f| f.spec.label.ends_with("· Description"))
                .count(),
            9
        );
        assert_eq!(
            rows.iter()
                .filter(|f| f.spec.label.ends_with("· Amount"))
                .count(),
            9
        );
        for row in 1..=9 {
            for column in ["Description", "Amount"] {
                let label = format!("Contribution {row} · {column}");
                assert!(
                    rows.iter().any(|f| f.spec.label == label),
                    "missing {label}: {rows:#?}"
                );
            }
        }
        assert!(
            rows.iter().all(|f| !f.spec.review),
            "a clear column name needs no review: {rows:#?}"
        );
        assert!(
            rows.iter()
                .filter(|f| f.spec.label.ends_with("· Amount"))
                .all(|f| f.spec.kind == FieldKind::Number),
            "amount rows keep their number type: {rows:#?}"
        );
        // The inline total before the table is not a repeated row. It keeps
        // the section name and its review mark.
        let inline = found
            .iter()
            .find(|f| (f.spec.rect.top - 110.39).abs() < 1.)
            .expect("inline total");
        assert_eq!(inline.spec.label, "CAPITAL CONTRIBUTIONS");
        assert_eq!(
            inline.spec.kind,
            FieldKind::Number,
            "a currency mark sets the number type"
        );
        assert!(
            inline.spec.review,
            "a generic section name must stay in review"
        );
    }
    #[test]
    fn capital_rows_need_the_capital_evidence_and_complete_pairs() {
        let field = |label: &str, left: f32, top: f32| DetectedField {
            spec: FieldSpec {
                page: 0,
                name: viewer_core::names::for_field(0, label, &[]),
                label: label.into(),
                kind: FieldKind::Text,
                rect: TextRect {
                    left,
                    top,
                    right: left + (if label == "Amount" { 80. } else { 100. }),
                    bottom: top + 18.,
                },
                required: false,
                read_only: false,
                options: vec![],
                group: String::new(),
                review: false,
                date_format: "YYYY-MM-DD".into(),
                number_format: "1,234.56".into(),
                currency: String::new(),
                decimals: 2,
            },
            confidence: DetectionConfidence {
                score: 1.,
                origin: TextRect {
                    left,
                    top,
                    right: left + 100.,
                    bottom: top + 18.,
                },
            },
        };
        let mut fields = Vec::new();
        for top in [100., 130., 160.] {
            fields.push(field("Description", 40., top));
            fields.push(field("Amount", 160., top));
        }
        // A generic repeated pair is not a capital-contribution table.
        group_capital_contribution_rows(&mut fields, &[]);
        assert!(
            fields
                .iter()
                .all(|field| matches!(field.spec.label.as_str(), "Description" | "Amount")),
            "{fields:#?}"
        );
        let word = |text: &str, left: f32, top: f32| Word {
            text: text.into(),
            rect: TextRect {
                left,
                top,
                right: left + 50.,
                bottom: top + 12.,
            },
            confidence: 1.,
        };
        let mut words = vec![
            word("Capital", 80., 60.),
            word("Contributions", 150., 60.),
            word("follows:", 80., 80.),
        ];
        for top in [100., 130., 160.] {
            words.push(word("$", 150., top));
        }
        group_capital_contribution_rows(&mut fields, &words);
        for row in 1..=3 {
            for column in ["Description", "Amount"] {
                let label = format!("Contribution {row} · {column}");
                assert!(
                    fields.iter().any(|field| field.spec.label == label),
                    "missing {label}: {fields:#?}"
                );
            }
        }
    }

    #[test]
    fn a_table_lead_in_names_its_column_or_keeps_the_section() {
        let word = |text: &str, left: f32, top: f32| Word {
            text: text.into(),
            rect: TextRect {
                left,
                top,
                right: left + 60.,
                bottom: top + 14.,
            },
            confidence: 1.,
        };
        let r = TextRect {
            left: 40.,
            top: 104.,
            right: 300.,
            bottom: 122.,
        };
        let lead_in = vec![
            word("The", 40., 70.),
            word("description", 62., 70.),
            word("is", 140., 70.),
            word("as", 40., 86.),
            word("follows:", 54., 86.),
        ];
        assert_eq!(
            table_column_name(&lead_in, 104., r, 40., 300.),
            Some("Description".into())
        );
        let second_column = TextRect {
            left: 320.,
            top: 104.,
            right: 400.,
            bottom: 122.,
        };
        assert_eq!(
            table_column_name(&lead_in, 104., second_column, 40., 400.),
            None,
            "a single-column lead-in must not label its sibling column"
        );
        let generic = vec![
            word("The", 40., 70.),
            word("initial", 62., 70.),
            word("contribution", 120., 70.),
            word("is", 200., 70.),
            word("as", 40., 86.),
            word("follows:", 54., 86.),
        ];
        assert_eq!(table_column_name(&generic, 104., r, 40., 300.), None);
        let mid_sentence = vec![
            word("as", 40., 86.),
            word("follows.", 54., 86.),
            word("The", 120., 86.),
        ];
        assert_eq!(table_column_name(&mid_sentence, 104., r, 40., 300.), None);
        let amount = vec![word("$____", 30., 100.)];
        assert_eq!(
            table_column_name(&amount, 104., r, 20., 280.),
            Some("Amount".into())
        );
        // A real left caption keeps its role; a currency mark is not one.
        assert!(row_caption_before(&[word("Name", -20., 100.)], r));
        assert!(!row_caption_before(&[word("$____", -20., 100.)], r));
    }
    #[test]
    fn right_caption_stops_at_another_blank() {
        let word = |text: &str, left: f32, right: f32| Word {
            text: text.into(),
            rect: TextRect {
                left,
                top: 100.,
                right,
                bottom: 112.,
            },
            confidence: 1.,
        };
        let blank = TextRect {
            left: 40.,
            top: 96.,
            right: 180.,
            bottom: 114.,
        };
        // "Date ____ Taken by ____" must not label the first blank.
        let words = [
            word("Taken", 184., 214.),
            word("by", 216., 226.),
            word("____", 230., 300.),
        ];
        assert_eq!(right_caption(&words, blank, &[]), None);
        // The same words alone on the row name the blank.
        assert_eq!(
            right_caption(&words[..2], blank, &[]),
            Some("Taken by".into())
        );
    }
    #[test]
    fn signature_captions_do_not_name_dates() {
        assert!(signature_caption("Signature"));
        assert!(signature_caption("Authorized Signature of Member"));
        assert!(!signature_caption("Date of signature"));
        assert!(!signature_caption("Signature date"));
        assert!(!signature_caption("Printed name and date"));
    }

    #[test]
    fn a_second_vector_line_prevents_a_signature_caption_from_moving_left() {
        let rect = |left, top, right, bottom| TextRect {
            left,
            top,
            right,
            bottom,
        };
        let word = |text: &str, left, right| Word {
            text: text.into(),
            rect: rect(left, 96., right, 108.),
            confidence: 1.,
        };
        let input = PageInput {
            page: 0,
            width: 800,
            height: 400,
            gray: vec![255; 800 * 400],
            scale: 2.,
            words: vec![word("Name", 5., 35.), word("Signature", 185., 245.)],
            vectors: vec![rect(40., 106., 180., 107.), rect(260., 106., 400., 107.)],
            blanks: vec![],
            circles: vec![],
            blocked: vec![],
            name_prefix: "signature-pair".into(),
            supplement_ocr: false,
            scan_dominated: false,
        };
        let found = candidates(&input, &input.words);
        assert_eq!(found.len(), 2, "{found:?}");
        assert_eq!(found[0].spec.label, "Name");
        assert_eq!(found[0].spec.kind, FieldKind::Text);
        assert_eq!(found[1].spec.label, "Signature");
        assert_eq!(found[1].spec.kind, FieldKind::VisualSignature);
    }

    #[test]
    fn stacked_address_lines_take_the_first_caption() {
        let doc = crate::files::open(
            &std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../tests/corpus/operating-agreement-flat.pdf"),
            None,
        )
        .unwrap();
        let input = snapshot(&doc, 6, "test".into()).unwrap();
        let found = candidates(&input, &input.words);
        let label_at = |top: f32| {
            found
                .iter()
                .find(|f| (f.spec.rect.top - top).abs() < 1.)
                .map(|f| f.spec.label.as_str())
        };
        // Both three-line address blocks name every line from the caption
        // printed beside the first line.
        for top in [246.29, 262.19, 418.09, 433.89] {
            assert_eq!(label_at(top), Some("Address"), "line at {top}");
        }
    }
    #[test]
    fn labeled_blank_box_is_detected_and_existing_fields_are_excluded() {
        let r = TextRect {
            left: 280.,
            top: 40.,
            right: 380.,
            bottom: 62.,
        };
        let mut input = PageInput {
            page: 0,
            width: 800,
            height: 400,
            gray: vec![255; 800 * 400],
            scale: 2.,
            words: vec![Word {
                text: "Date:".into(),
                rect: TextRect {
                    left: 30.,
                    top: 42.,
                    right: 80.,
                    bottom: 56.,
                },
                confidence: 1.,
            }],
            vectors: vec![r],
            blanks: vec![],
            circles: vec![],
            blocked: vec![],
            name_prefix: "test".into(),
            supplement_ocr: false,
            scan_dominated: false,
        };
        let result = candidates(&input, &input.words);
        assert_eq!(result.len(), 1);
        assert_eq!(result[0].spec.label, "Date");
        assert_eq!(result[0].spec.kind, FieldKind::Text);
        assert!(!result[0].spec.review);
        input.blocked.push(r);
        assert!(candidates(&input, &input.words).is_empty());
    }
    #[test]
    fn open_line_prefers_a_useful_label_over_a_nearer_table_header() {
        let input = PageInput {
            page: 0,
            width: 800,
            height: 1000,
            gray: vec![255; 800 * 1000],
            scale: 1.,
            words: vec![
                Word {
                    text: "Item".into(),
                    rect: TextRect {
                        left: 153.,
                        top: 404.,
                        right: 172.,
                        bottom: 418.,
                    },
                    confidence: 1.,
                },
                Word {
                    text: "Quantity:".into(),
                    rect: TextRect {
                        left: 20.,
                        top: 420.,
                        right: 64.,
                        bottom: 435.,
                    },
                    confidence: 0.95,
                },
            ],
            vectors: vec![TextRect {
                left: 250.,
                top: 433.,
                right: 390.,
                bottom: 433.,
            }],
            blanks: vec![],
            circles: vec![],
            blocked: vec![],
            name_prefix: "test".into(),
            supplement_ocr: false,
            scan_dominated: false,
        };

        let found = candidates(&input, &input.words);
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].spec.kind, FieldKind::Text);
    }
    #[test]
    fn printed_underscore_blanks_and_checkbox_glyphs_become_fields() {
        // Lay out "Taken by: ______  M <box>" as extracted chars, the way a
        // Word print-to-PDF represents it: no vectors, all text glyphs.
        let mut chars = vec![];
        let mut x = 30_f32;
        for c in "Taken by: ".chars() {
            chars.push((
                c,
                TextRect {
                    left: x,
                    top: 42.,
                    right: x + 6.,
                    bottom: 56.,
                },
            ));
            x += 6.;
        }
        for _ in 0..20 {
            chars.push((
                '_',
                TextRect {
                    left: x,
                    top: 54.,
                    right: x + 6.,
                    bottom: 56.,
                },
            ));
            x += 6.;
        }
        x += 12.;
        for c in "M ".chars() {
            chars.push((
                c,
                TextRect {
                    left: x,
                    top: 42.,
                    right: x + 6.,
                    bottom: 56.,
                },
            ));
            x += 6.;
        }
        chars.push((
            '\u{f0a8}',
            TextRect {
                left: x,
                top: 44.,
                right: x + 10.,
                bottom: 54.,
            },
        ));
        let (mut words, mut blanks, mut vectors) = (vec![], vec![], vec![]);
        collect_text_line(chars, &mut words, &mut blanks, &mut vectors);
        assert_eq!(blanks.len(), 1);
        assert_eq!(vectors.len(), 1, "checkbox glyph becomes a closed rect");
        assert!(words.iter().any(|w| w.text == "Taken"));
        assert!(
            words
                .iter()
                .all(|w| w.rect.right <= blanks[0].left || w.rect.left >= blanks[0].right),
            "no word rect may span the blank"
        );
        let input = PageInput {
            page: 0,
            width: 800,
            height: 400,
            gray: vec![255; 800 * 400],
            scale: 2.,
            words: words.clone(),
            vectors,
            blanks,
            circles: vec![],
            blocked: vec![],
            name_prefix: "flat".into(),
            supplement_ocr: false,
            scan_dominated: false,
        };
        let found = candidates(&input, &words);
        assert_eq!(found.len(), 2, "{found:?}");
        assert!(
            found
                .iter()
                .any(|f| f.spec.kind == FieldKind::Text && f.spec.label.contains("Taken"))
        );
        assert!(found.iter().any(|f| f.spec.kind == FieldKind::Checkbox));
    }
    #[test]
    fn prose_fragments_are_not_field_captions() {
        for label in [
            "FOR",
            "for",
            "FOR.",
            "cash is",
            "cash is.",
            "The amount is",
            "has",
        ] {
            assert!(caption_fragment(label), "{label} must be a fragment");
        }
        for label in [
            "Name",
            "cash",
            "as follows",
            "Pursuant to ARTICLE 2, the",
            "Signature of Member",
            "Date (day)",
            "X",
            "$",
        ] {
            assert!(!caption_fragment(label), "{label} must be a caption");
        }
    }
    #[test]
    fn footer_text_is_not_a_field_label() {
        assert!(footer_label(
            "multi-member-managed operating agreement – page 1 of 7"
        ));
        assert!(footer_label("https://example.com/form"));
        assert!(!footer_label("number of pages"));
        assert!(!footer_label("page of 7"));
        assert!(!footer_label("page 1 of"));
    }
    #[test]
    fn signature_label_below_a_blank_names_it() {
        let rect = |left, top, right, bottom| TextRect {
            left,
            top,
            right,
            bottom,
        };
        let word = |text: &str, left, top, right, bottom| Word {
            text: text.into(),
            rect: rect(left, top, right, bottom),
            confidence: 1.,
        };
        // A date sentence sits above the blank; the signature caption is
        // below it. The caption must win.
        let mut input = PageInput {
            page: 0,
            width: 800,
            height: 400,
            gray: vec![255; 800 * 400],
            scale: 2.,
            words: vec![
                word("Signed and Agreed this", 20., 164., 140., 178.),
                word("Signature", 150., 204., 214., 218.),
                word("of", 218., 204., 232., 218.),
                word("Member", 236., 204., 288., 218.),
            ],
            vectors: vec![],
            blanks: vec![rect(150., 200., 310., 202.)],
            circles: vec![],
            blocked: vec![],
            name_prefix: "sig".into(),
            supplement_ocr: false,
            scan_dominated: false,
        };
        let found = candidates(&input, &input.words);
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].spec.label, "Signature of Member");
        assert_eq!(
            found[0].spec.kind,
            FieldKind::VisualSignature,
            "a signature caption must make a visual slot"
        );
        assert!(!found[0].spec.review);

        // An open vector line with a signature label is also a visual slot.
        input.words = vec![word("Signature", 20., 188., 75., 202.)];
        input.blanks.clear();
        input.vectors = vec![rect(150., 200., 390., 200.)];
        let found = candidates(&input, &input.words);
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].spec.label, "Signature");
        assert_eq!(found[0].spec.kind, FieldKind::VisualSignature);

        // A closed box with the same caption is not a signature line.
        input.vectors = vec![rect(150., 180., 250., 203.)];
        let found = candidates(&input, &input.words);
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].spec.kind, FieldKind::Text);

        // A signature caption on the right also names the open line.
        input.words = vec![word("Signature", 396., 188., 451., 202.)];
        input.vectors = vec![rect(150., 200., 390., 200.)];
        let found = candidates(&input, &input.words);
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].spec.label, "Signature");
        assert_eq!(found[0].spec.kind, FieldKind::VisualSignature);
    }
    #[test]
    fn raster_square_options_group_under_a_select_one_cue() {
        let rect = |x, y, w, h| TextRect {
            left: x,
            top: y,
            right: x + w,
            bottom: y + h,
        };
        let word = |text: &str, left, top, right, bottom| Word {
            text: text.into(),
            rect: rect(left, top, right - left, bottom - top),
            confidence: 1.,
        };
        let shapes = [rect(100., 60., 12., 12.), rect(100., 95., 12., 12.)]
            .into_iter()
            .map(|rect| Shape {
                rect,
                closed: true,
                round: false,
                native: false,
                blank: None,
                filled: false,
            })
            .collect::<Vec<_>>();
        let words = vec![
            word("Select", 30., 20., 62., 32.),
            word("one:", 64., 20., 82., 32.),
            word("Yes", 120., 60., 150., 72.),
            word("No", 120., 95., 144., 107.),
        ];
        assert!(
            inferred_square_option_group(&shapes, &words, shapes[0].rect, "scan").is_some(),
            "raster square options need the same aligned-label grouping"
        );
    }
    #[test]
    fn square_option_group_needs_a_select_one_cue() {
        let rect = |x, y, w, h| TextRect {
            left: x,
            top: y,
            right: x + w,
            bottom: y + h,
        };
        let mut input = PageInput {
            page: 0,
            width: 800,
            height: 500,
            gray: vec![255; 800 * 500],
            scale: 2.,
            words: vec![
                Word {
                    text: "Select one".into(),
                    rect: rect(30., 20., 90., 12.),
                    confidence: 1.,
                },
                Word {
                    text: "Yes".into(),
                    rect: rect(120., 60., 30., 12.),
                    confidence: 1.,
                },
                Word {
                    text: "No".into(),
                    rect: rect(120., 95., 24., 12.),
                    confidence: 1.,
                },
            ],
            vectors: vec![rect(100., 60., 12., 12.), rect(100., 95., 12., 12.)],
            blanks: vec![],
            circles: vec![],
            blocked: vec![],
            name_prefix: "squares".into(),
            supplement_ocr: false,
            scan_dominated: false,
        };
        let found = candidates(&input, &input.words);
        assert_eq!(found.len(), 2, "{found:?}");
        assert!(
            found.iter().all(|f| f.spec.kind == FieldKind::Radio),
            "a select-one cue must group aligned squares"
        );
        assert_eq!(found[0].spec.group, found[1].spec.group);
        assert!(
            found.iter().all(|f| f.spec.review),
            "square option members must be marked for review"
        );
        assert_eq!(found[0].spec.label, "Yes");
        assert_eq!(found[1].spec.label, "No");

        // The same boxes without a select-one cue are ordinary checkboxes.
        let words = input
            .words
            .iter()
            .filter(|word| word.text != "Select one")
            .cloned()
            .collect::<Vec<_>>();
        let found = candidates(&input, &words);
        assert_eq!(found.len(), 2, "{found:?}");
        assert!(
            found.iter().all(|f| f.spec.kind == FieldKind::Checkbox),
            "alignment alone must not group square controls"
        );
        assert!(found.iter().all(|f| f.spec.group.is_empty()));

        // A multi-select cue must not turn aligned squares into one choice.
        // OCR returns the words separately on a real scan.
        input.words = vec![
            Word {
                text: "Select".into(),
                rect: rect(30., 20., 28., 12.),
                confidence: 1.,
            },
            Word {
                text: "one".into(),
                rect: rect(58., 20., 22., 12.),
                confidence: 1.,
            },
            Word {
                text: "or".into(),
                rect: rect(80., 20., 12., 12.),
                confidence: 1.,
            },
            Word {
                text: "more".into(),
                rect: rect(92., 20., 32., 12.),
                confidence: 1.,
            },
            Word {
                text: "Yes".into(),
                rect: rect(120., 60., 30., 12.),
                confidence: 1.,
            },
            Word {
                text: "No".into(),
                rect: rect(120., 95., 24., 12.),
                confidence: 1.,
            },
        ];
        let found = candidates(&input, &input.words);
        assert_eq!(found.len(), 2, "{found:?}");
        assert!(
            found.iter().all(|f| f.spec.kind == FieldKind::Checkbox),
            "a multi-select heading must keep independent checkboxes"
        );

        // A wrapped heading must not group the same squares either.
        input.words = vec![
            Word {
                text: "Select one".into(),
                rect: rect(30., 20., 90., 12.),
                confidence: 1.,
            },
            Word {
                text: "or".into(),
                rect: rect(30., 38., 12., 12.),
                confidence: 1.,
            },
            Word {
                text: "more".into(),
                rect: rect(44., 38., 32., 12.),
                confidence: 1.,
            },
            Word {
                text: "Yes".into(),
                rect: rect(120., 60., 30., 12.),
                confidence: 1.,
            },
            Word {
                text: "No".into(),
                rect: rect(120., 95., 24., 12.),
                confidence: 1.,
            },
        ];
        let found = candidates(&input, &input.words);
        assert_eq!(found.len(), 2, "{found:?}");
        assert!(
            found.iter().all(|f| f.spec.kind == FieldKind::Checkbox),
            "a wrapped multi-select heading must keep independent checkboxes"
        );

        // The same negative rules apply to one side-by-side row.
        input.words = vec![
            Word {
                text: "Select one".into(),
                rect: rect(30., 20., 90., 12.),
                confidence: 1.,
            },
            Word {
                text: "Yes".into(),
                rect: rect(120., 60., 30., 12.),
                confidence: 1.,
            },
            Word {
                text: "No".into(),
                rect: rect(240., 60., 24., 12.),
                confidence: 1.,
            },
        ];
        input.vectors = vec![rect(100., 60., 12., 12.), rect(220., 60., 12., 12.)];
        let found = candidates(&input, &input.words);
        assert_eq!(found.len(), 2, "{found:?}");
        assert!(
            found.iter().all(|f| f.spec.kind == FieldKind::Radio),
            "a select-one cue must group a side-by-side row"
        );
        assert_eq!(found[0].spec.group, found[1].spec.group);
        assert_eq!(found[0].spec.label, "Yes");
        assert_eq!(found[1].spec.label, "No");

        let words = input
            .words
            .iter()
            .filter(|word| word.text != "Select one")
            .cloned()
            .collect::<Vec<_>>();
        let found = candidates(&input, &words);
        assert_eq!(found.len(), 2, "{found:?}");
        assert!(
            found.iter().all(|f| f.spec.kind == FieldKind::Checkbox),
            "one side-by-side row without a cue must stay independent"
        );
        assert!(found.iter().all(|f| f.spec.group.is_empty()));

        input.words = vec![
            Word {
                text: "Select".into(),
                rect: rect(30., 20., 28., 12.),
                confidence: 1.,
            },
            Word {
                text: "one".into(),
                rect: rect(58., 20., 22., 12.),
                confidence: 1.,
            },
            Word {
                text: "or".into(),
                rect: rect(80., 20., 12., 12.),
                confidence: 1.,
            },
            Word {
                text: "more".into(),
                rect: rect(92., 20., 32., 12.),
                confidence: 1.,
            },
            Word {
                text: "Yes".into(),
                rect: rect(120., 60., 30., 12.),
                confidence: 1.,
            },
            Word {
                text: "No".into(),
                rect: rect(240., 60., 24., 12.),
                confidence: 1.,
            },
        ];
        let found = candidates(&input, &input.words);
        assert_eq!(found.len(), 2, "{found:?}");
        assert!(
            found.iter().all(|f| f.spec.kind == FieldKind::Checkbox),
            "a multi-select cue must keep a side-by-side row independent"
        );
    }

    #[test]
    fn cue_in_another_column_does_not_group_square_checkboxes() {
        let rect = |x, y, w, h| TextRect {
            left: x,
            top: y,
            right: x + w,
            bottom: y + h,
        };
        let input = PageInput {
            page: 0,
            width: 800,
            height: 500,
            gray: vec![255; 800 * 500],
            scale: 2.,
            words: vec![
                test_word("Select one", 30., 20., 90., 32.),
                test_word("Email", 250., 60., 285., 72.),
                test_word("Phone", 250., 95., 288., 107.),
            ],
            vectors: vec![rect(230., 60., 12., 12.), rect(230., 95., 12., 12.)],
            blanks: vec![],
            circles: vec![],
            blocked: vec![],
            name_prefix: "left-column-cue".into(),
            supplement_ocr: false,
            scan_dominated: false,
        };
        let found = candidates(&input, &input.words);
        assert_eq!(found.len(), 2, "{found:?}");
        assert!(
            found.iter().all(|f| f.spec.kind == FieldKind::Checkbox),
            "a cue over another column must not make this checklist exclusive"
        );
        assert!(found.iter().all(|f| f.spec.group.is_empty()));
    }

    #[test]
    fn shifted_square_row_shares_one_radio_group() {
        let rect = |x, y, w, h| TextRect {
            left: x,
            top: y,
            right: x + w,
            bottom: y + h,
        };
        let input = PageInput {
            page: 0,
            width: 800,
            height: 500,
            gray: vec![255; 800 * 500],
            scale: 2.,
            words: vec![
                test_word("Select one", 90., 20., 390., 32.),
                test_word("One", 120., 60., 150., 72.),
                test_word("Two", 220., 64., 250., 76.),
                test_word("Three", 320., 68., 360., 80.),
            ],
            vectors: vec![
                rect(100., 60., 12., 12.),
                rect(200., 64., 12., 12.),
                rect(300., 68., 12., 12.),
            ],
            blanks: vec![],
            circles: vec![],
            blocked: vec![],
            name_prefix: "shifted-row".into(),
            supplement_ocr: false,
            scan_dominated: false,
        };
        let found = candidates(&input, &input.words);
        assert_eq!(found.len(), 3, "{found:?}");
        assert!(found.iter().all(|f| f.spec.kind == FieldKind::Radio));
        let group = |label: &str| {
            found
                .iter()
                .find(|field| field.spec.label == label)
                .unwrap()
                .spec
                .group
                .clone()
        };
        assert_eq!(group("One"), group("Two"));
        assert_eq!(group("Two"), group("Three"));
    }

    #[test]
    fn square_segments_with_one_heading_get_distinct_radio_groups() {
        let rect = |x, y| TextRect {
            left: x,
            top: y,
            right: x + 12.,
            bottom: y + 12.,
        };
        let input = PageInput {
            page: 0,
            width: 800,
            height: 500,
            gray: vec![255; 800 * 500],
            scale: 2.,
            words: vec![
                test_word("Select one", 50., 20., 590., 32.),
                test_word("Yes", 120., 60., 150., 72.),
                test_word("No", 220., 60., 250., 72.),
                test_word("Email", 420., 60., 460., 72.),
                test_word("Phone", 520., 60., 560., 72.),
            ],
            vectors: [100., 200., 400., 500.]
                .into_iter()
                .map(|x| rect(x, 60.))
                .collect(),
            blanks: vec![],
            circles: vec![],
            blocked: vec![],
            name_prefix: "shared-heading-segments".into(),
            supplement_ocr: false,
            scan_dominated: false,
        };

        let found = candidates(&input, &input.words);
        assert_eq!(found.len(), 4, "{found:#?}");
        assert!(
            found
                .iter()
                .all(|field| field.spec.kind == FieldKind::Radio),
            "{found:#?}"
        );
        let group = |label: &str| {
            found
                .iter()
                .find(|field| field.spec.label == label)
                .unwrap()
                .spec
                .group
                .clone()
        };
        assert_eq!(group("Yes"), group("No"));
        assert_eq!(group("Email"), group("Phone"));
        assert_ne!(group("Yes"), group("Email"));
    }

    #[test]
    fn open_line_label_ignores_a_table_header_above_it() {
        let rect = |left, top, right, bottom| TextRect {
            left,
            top,
            right,
            bottom,
        };
        let word = |text: &str, left, top, right, bottom| Word {
            text: text.into(),
            rect: rect(left, top, right, bottom),
            confidence: 1.,
        };
        // A "Quantity" line with the table header word directly above it and
        // the real caption on the line, as in the held-out quality forms.
        let mut input = PageInput {
            page: 0,
            width: 800,
            height: 500,
            gray: vec![255; 800 * 500],
            scale: 2.,
            words: vec![
                word("Item", 160., 262., 180., 276.),
                word("Quantity:", 20., 288., 75., 302.),
            ],
            vectors: vec![rect(150., 300., 390., 300.)],
            blanks: vec![],
            circles: vec![],
            blocked: vec![],
            name_prefix: "line".into(),
            supplement_ocr: false,
            scan_dominated: false,
        };
        let found = candidates(&input, &input.words);
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].spec.label, "Quantity");
        assert_eq!(
            found[0].spec.kind,
            FieldKind::Text,
            "a quantity caption must not set the type"
        );

        input.words.retain(|w| w.text != "Quantity:");
        let found = candidates(&input, &input.words);
        assert!(
            found.is_empty(),
            "a header alone must not label a line: {found:?}"
        );
    }
    #[test]
    fn currency_symbol_in_the_caption_sets_number() {
        let input = PageInput {
            page: 0,
            width: 800,
            height: 500,
            gray: vec![255; 800 * 500],
            scale: 2.,
            words: vec![Word {
                text: "Amount ($):".into(),
                rect: TextRect {
                    left: 20.,
                    top: 288.,
                    right: 125.,
                    bottom: 302.,
                },
                confidence: 1.,
            }],
            vectors: vec![TextRect {
                left: 150.,
                top: 300.,
                right: 390.,
                bottom: 300.,
            }],
            blanks: vec![],
            circles: vec![],
            blocked: vec![],
            name_prefix: "currency".into(),
            supplement_ocr: false,
            scan_dominated: false,
        };
        let found = candidates(&input, &input.words);
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(
            found[0].spec.kind,
            FieldKind::Number,
            "a currency symbol in the caption sets number"
        );
    }
    #[test]
    fn a_tall_notes_box_keeps_its_own_caption() {
        let rect = |left, top, right, bottom| TextRect {
            left,
            top,
            right,
            bottom,
        };
        let word = |text: &str, left, top, right, bottom| Word {
            text: text.into(),
            rect: rect(left, top, right, bottom),
            confidence: 1.,
        };
        // A decorative table header above the box must not become its
        // column. The box's own caption sits at the box top, not at its
        // vertical center, so it is not a table row label.
        let input = PageInput {
            page: 0,
            width: 800,
            height: 500,
            gray: vec![255; 800 * 500],
            scale: 2.,
            words: vec![
                word("Item", 160., 200., 180., 214.),
                word("Notes", 20., 288., 75., 302.),
            ],
            vectors: vec![rect(150., 300., 390., 380.)],
            blanks: vec![],
            circles: vec![],
            blocked: vec![],
            name_prefix: "notes".into(),
            supplement_ocr: false,
            scan_dominated: false,
        };
        let found = candidates(&input, &input.words);
        assert_eq!(found.len(), 1, "{found:#?}");
        assert_eq!(found[0].spec.label, "Notes");
        assert_eq!(found[0].spec.kind, FieldKind::Multiline);
    }
    #[test]
    fn printed_blank_wins_when_a_vector_box_overlaps_it() {
        let rect = |left, top, right, bottom| TextRect {
            left,
            top,
            right,
            bottom,
        };
        // The box starts higher than the blank, so a plain top-to-bottom
        // sort would let the box claim the field first.
        let box_rect = rect(90., 180., 270., 203.);
        let mut input = PageInput {
            page: 0,
            width: 800,
            height: 600,
            gray: vec![255; 800 * 600],
            scale: 2.,
            words: vec![Word {
                text: "Name".into(),
                rect: rect(20., 186., 80., 200.),
                confidence: 1.,
            }],
            vectors: vec![box_rect],
            blanks: vec![],
            circles: vec![],
            blocked: vec![],
            name_prefix: "priority".into(),
            supplement_ocr: false,
            scan_dominated: false,
        };
        // The box alone is a real field, so a pass cannot come from it
        // being rejected for another reason.
        let found = candidates(&input, &input.words);
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].spec.rect, box_rect);

        // The blank expands 18pt above its underscore line; the box does not.
        input.blanks = vec![rect(100., 200., 260., 202.)];
        let found = candidates(&input, &input.words);
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].spec.label, "Name");
        assert_eq!(
            found[0].spec.rect,
            rect(100., 182., 260., 201.),
            "the printed blank must win over the vector box"
        );
    }
    #[test]
    fn radio_options_without_a_header_group_by_their_labels() {
        let rect = |x, y, w, h| TextRect {
            left: x,
            top: y,
            right: x + w,
            bottom: y + h,
        };
        let input = PageInput {
            page: 0,
            width: 800,
            height: 500,
            gray: vec![255; 800 * 500],
            scale: 2.,
            words: vec![
                Word {
                    text: "Yes".into(),
                    rect: rect(120., 60., 30., 12.),
                    confidence: 1.,
                },
                Word {
                    text: "No".into(),
                    rect: rect(120., 95., 24., 12.),
                    confidence: 1.,
                },
            ],
            vectors: vec![],
            blanks: vec![],
            circles: vec![rect(100., 60., 12., 12.), rect(100., 95., 12., 12.)],
            blocked: vec![],
            name_prefix: "choices".into(),
            supplement_ocr: false,
            scan_dominated: false,
        };
        assert_eq!(
            option_label(&input.words, rect(100., 60., 12., 12.)),
            Some("Yes".into())
        );
        let shapes = input
            .circles
            .iter()
            .map(|r| Shape {
                rect: *r,
                closed: true,
                round: true,
                native: true,
                blank: None,
                filled: false,
            })
            .collect::<Vec<_>>();
        assert!(
            inferred_radio_group(&shapes, &input.words, shapes[0].rect, "choices").is_some(),
            "aligned options with labels must form a radio group"
        );
        let found = candidates(&input, &input.words);
        assert_eq!(found.len(), 2, "{found:?}");
        assert!(found.iter().all(|f| f.spec.kind == FieldKind::Radio));
        assert_eq!(found[0].spec.group, found[1].spec.group);
        assert_eq!(found[0].spec.label, "Yes");
        assert_eq!(found[1].spec.label, "No");
    }

    #[test]
    fn ambiguous_l_shaped_radio_controls_stay_consistent() {
        let rect = |x, y, w, h| TextRect {
            left: x,
            top: y,
            right: x + w,
            bottom: y + h,
        };
        let words = vec![
            test_word("Yes", 120., 60., 140., 72.),
            test_word("No", 195., 60., 210., 72.),
            test_word("Maybe", 120., 95., 160., 107.),
        ];
        let mut input = test_input(words, vec![]);
        input.circles = vec![
            rect(100., 60., 12., 12.),
            rect(175., 60., 12., 12.),
            rect(100., 95., 12., 12.),
        ];

        let found = candidates(&input, &input.words);
        assert_eq!(found.len(), 3, "{found:?}");
        assert!(
            found
                .iter()
                .all(|field| field.spec.kind == FieldKind::Checkbox)
        );
    }

    #[test]
    fn radio_option_labels_can_sit_on_the_left() {
        let rect = |x, y, w, h| TextRect {
            left: x,
            top: y,
            right: x + w,
            bottom: y + h,
        };
        let input = PageInput {
            page: 0,
            width: 800,
            height: 500,
            gray: vec![255; 800 * 500],
            scale: 2.,
            words: vec![
                Word {
                    text: "Yes".into(),
                    rect: rect(66., 60., 30., 12.),
                    confidence: 1.,
                },
                Word {
                    text: "No".into(),
                    rect: rect(66., 95., 24., 12.),
                    confidence: 1.,
                },
            ],
            vectors: vec![],
            blanks: vec![],
            circles: vec![rect(100., 60., 12., 12.), rect(100., 95., 12., 12.)],
            blocked: vec![],
            name_prefix: "left-labels".into(),
            supplement_ocr: false,
            scan_dominated: false,
        };
        let found = candidates(&input, &input.words);
        assert_eq!(found.len(), 2, "{found:?}");
        assert!(found.iter().all(|f| f.spec.kind == FieldKind::Radio));
        assert_eq!(found[0].spec.group, found[1].spec.group);
    }

    #[test]
    fn two_stacked_radio_questions_stay_separate() {
        let rect = |x, y, w, h| TextRect {
            left: x,
            top: y,
            right: x + w,
            bottom: y + h,
        };
        let mut words = vec![];
        let mut circles = vec![];
        for top in [60., 95., 130., 165.] {
            words.push(Word {
                text: if top == 60. || top == 130. {
                    "Yes".into()
                } else {
                    "No".into()
                },
                rect: rect(120., top, 30., 12.),
                confidence: 1.,
            });
            circles.push(rect(100., top, 12., 12.));
        }
        let input = PageInput {
            page: 0,
            width: 800,
            height: 500,
            gray: vec![255; 800 * 500],
            scale: 2.,
            words,
            vectors: vec![],
            blanks: vec![],
            circles,
            blocked: vec![],
            name_prefix: "two-questions".into(),
            supplement_ocr: false,
            scan_dominated: false,
        };
        let found = candidates(&input, &input.words);
        assert_eq!(found.len(), 4, "{found:?}");
        assert_eq!(found[0].spec.group, found[1].spec.group);
        assert_eq!(found[2].spec.group, found[3].spec.group);
        assert_ne!(found[0].spec.group, found[2].spec.group);
    }

    #[test]
    fn stacked_radio_questions_with_different_cues_stay_separate() {
        let rect = |x, y, w, h| TextRect {
            left: x,
            top: y,
            right: x + w,
            bottom: y + h,
        };
        let word = |text: &str, x, y| Word {
            text: text.into(),
            rect: rect(x, y, 70., 12.),
            confidence: 1.,
        };
        let input = PageInput {
            page: 0,
            width: 800,
            height: 500,
            gray: vec![255; 800 * 500],
            scale: 2.,
            words: vec![
                word("Select one", 30., 20.),
                word("Yes", 120., 60.),
                word("No", 120., 95.),
                word("Choose one", 30., 118.),
                word("Email", 120., 150.),
                word("Phone", 120., 185.),
            ],
            vectors: vec![],
            blanks: vec![],
            circles: [60., 95., 150., 185.]
                .into_iter()
                .map(|top| rect(100., top, 12., 12.))
                .collect(),
            blocked: vec![],
            name_prefix: "two-cued-questions".into(),
            supplement_ocr: false,
            scan_dominated: false,
        };
        let found = candidates(&input, &input.words);
        assert_eq!(found.len(), 4, "{found:?}");
        assert!(found.iter().all(|f| f.spec.kind == FieldKind::Radio));
        assert_eq!(found[0].spec.group, found[1].spec.group);
        assert_eq!(found[2].spec.group, found[3].spec.group);
        assert_ne!(
            found[0].spec.group, found[2].spec.group,
            "stacked questions with different cues must not share a radio group"
        );
    }

    #[test]
    fn wrapped_radio_rows_with_one_cue_form_a_single_group() {
        let rect = |x, y, w, h| TextRect {
            left: x,
            top: y,
            right: x + w,
            bottom: y + h,
        };
        let input = PageInput {
            page: 0,
            width: 800,
            height: 500,
            gray: vec![255; 800 * 500],
            scale: 2.,
            words: vec![
                test_word("Select one", 80., 20., 150., 32.),
                test_word("Alpha", 120., 60., 160., 72.),
                test_word("Beta", 250., 60., 280., 72.),
                test_word("Gamma", 120., 95., 165., 107.),
                test_word("Delta", 250., 95., 285., 107.),
            ],
            vectors: vec![],
            blanks: vec![],
            circles: vec![
                rect(100., 60., 12., 12.),
                rect(230., 60., 12., 12.),
                rect(100., 95., 12., 12.),
                rect(230., 95., 12., 12.),
            ],
            blocked: vec![],
            name_prefix: "wrapped-one-cue".into(),
            supplement_ocr: false,
            scan_dominated: false,
        };
        let found = candidates(&input, &input.words);
        assert_eq!(found.len(), 4, "{found:?}");
        assert!(found.iter().all(|f| f.spec.kind == FieldKind::Radio));
        assert!(
            found.iter().all(|f| f.spec.group == found[0].spec.group),
            "wrapped rows under one cue must share a radio group: {found:?}"
        );
    }

    #[test]
    fn uncued_radio_row_below_a_cued_grid_stays_separate() {
        let rect = |x, y, w, h| TextRect {
            left: x,
            top: y,
            right: x + w,
            bottom: y + h,
        };
        let input = PageInput {
            page: 0,
            width: 800,
            height: 500,
            gray: vec![255; 800 * 500],
            scale: 2.,
            words: vec![
                test_word("Select one", 80., 48., 150., 60.),
                test_word("Alpha", 120., 160., 160., 172.),
                test_word("Beta", 250., 160., 280., 172.),
                test_word("Gamma", 120., 280., 165., 292.),
                test_word("Delta", 250., 280., 285., 292.),
            ],
            vectors: vec![],
            blanks: vec![],
            circles: vec![
                rect(100., 160., 12., 12.),
                rect(230., 160., 12., 12.),
                rect(100., 280., 12., 12.),
                rect(230., 280., 12., 12.),
            ],
            blocked: vec![],
            name_prefix: "uncued-bottom-row".into(),
            supplement_ocr: false,
            scan_dominated: false,
        };
        let found = candidates(&input, &input.words);
        assert_eq!(found.len(), 4, "{found:?}");
        assert!(found.iter().all(|f| f.spec.kind == FieldKind::Radio));
        assert_eq!(found[0].spec.group, found[1].spec.group);
        assert_eq!(found[2].spec.group, found[3].spec.group);
        assert_ne!(
            found[0].spec.group, found[2].spec.group,
            "a row outside the cue's reach must not join the cued group"
        );
    }

    #[test]
    fn radio_grid_rows_with_different_cues_stay_separate() {
        let rect = |x, y, w, h| TextRect {
            left: x,
            top: y,
            right: x + w,
            bottom: y + h,
        };
        let input = PageInput {
            page: 0,
            width: 800,
            height: 500,
            gray: vec![255; 800 * 500],
            scale: 2.,
            words: vec![
                test_word("Select one", 80., 20., 150., 32.),
                test_word("Alpha", 120., 60., 160., 72.),
                test_word("Beta", 250., 60., 280., 72.),
                test_word("Choose one", 80., 140., 150., 152.),
                test_word("Gamma", 120., 170., 165., 182.),
                test_word("Delta", 250., 170., 285., 182.),
            ],
            vectors: vec![],
            blanks: vec![],
            circles: vec![
                rect(100., 60., 12., 12.),
                rect(230., 60., 12., 12.),
                rect(100., 170., 12., 12.),
                rect(230., 170., 12., 12.),
            ],
            blocked: vec![],
            name_prefix: "two-cued-rows".into(),
            supplement_ocr: false,
            scan_dominated: false,
        };
        let found = candidates(&input, &input.words);
        assert_eq!(found.len(), 4, "{found:?}");
        assert!(found.iter().all(|f| f.spec.kind == FieldKind::Radio));
        assert_eq!(found[0].spec.group, found[1].spec.group);
        assert_eq!(found[2].spec.group, found[3].spec.group);
        assert_ne!(
            found[0].spec.group, found[2].spec.group,
            "grid rows with different cues must not share a radio group"
        );
    }

    #[test]
    fn staggered_cued_rows_keep_their_own_radio_groups() {
        let rect = |x, y, w, h| TextRect {
            left: x,
            top: y,
            right: x + w,
            bottom: y + h,
        };
        let input = PageInput {
            page: 0,
            width: 800,
            height: 500,
            gray: vec![255; 800 * 500],
            scale: 2.,
            words: vec![
                test_word("Select one", 80., 20., 280., 32.),
                test_word("Yes", 120., 60., 145., 72.),
                test_word("Maybe", 240., 60., 280., 72.),
                test_word("Choose one", 180., 70., 380., 82.),
                test_word("Email", 240., 95., 280., 107.),
                test_word("Phone", 360., 95., 400., 107.),
            ],
            vectors: vec![
                rect(100., 60., 12., 12.),
                rect(220., 60., 12., 12.),
                rect(220., 95., 12., 12.),
                rect(340., 95., 12., 12.),
            ],
            blanks: vec![],
            circles: vec![],
            blocked: vec![],
            name_prefix: "staggered-cued-rows".into(),
            supplement_ocr: false,
            scan_dominated: false,
        };
        let found = candidates(&input, &input.words);
        assert_eq!(found.len(), 4, "{found:?}");
        assert!(found.iter().all(|f| f.spec.kind == FieldKind::Radio));
        assert_eq!(found[0].spec.group, found[1].spec.group);
        assert_eq!(found[2].spec.group, found[3].spec.group);
        assert_ne!(
            found[0].spec.group, found[2].spec.group,
            "staggered rows under different cues must not share a radio group"
        );
    }

    #[test]
    fn cued_row_below_a_square_grid_does_not_reject_it() {
        let rect = |x, y, w, h| TextRect {
            left: x,
            top: y,
            right: x + w,
            bottom: y + h,
        };
        let input = PageInput {
            page: 0,
            width: 800,
            height: 500,
            gray: vec![255; 800 * 500],
            scale: 2.,
            words: vec![
                test_word("Select one", 80., 20., 280., 32.),
                test_word("Alpha", 120., 60., 160., 72.),
                test_word("Beta", 250., 60., 280., 72.),
                test_word("Gamma", 120., 95., 160., 107.),
                test_word("Delta", 250., 95., 280., 107.),
                test_word("Choose one", 80., 115., 180., 127.),
                test_word("Extra", 120., 140., 160., 152.),
            ],
            vectors: vec![
                rect(100., 60., 12., 12.),
                rect(230., 60., 12., 12.),
                rect(100., 95., 12., 12.),
                rect(230., 95., 12., 12.),
                rect(100., 140., 12., 12.),
            ],
            blanks: vec![],
            circles: vec![],
            blocked: vec![],
            name_prefix: "grid-with-cued-extra".into(),
            supplement_ocr: false,
            scan_dominated: false,
        };
        let found = candidates(&input, &input.words);
        assert_eq!(found.len(), 5, "{found:?}");
        assert!(
            found[..4].iter().all(|f| f.spec.kind == FieldKind::Radio),
            "{found:?}"
        );
        assert!(
            found[..4]
                .iter()
                .all(|f| f.spec.group == found[0].spec.group),
            "the cued grid must stay one radio group: {found:?}"
        );
        assert_eq!(
            found[4].spec.kind,
            FieldKind::Checkbox,
            "the separately cued single square stays a checkbox: {found:?}"
        );
    }

    #[test]
    fn side_by_side_vertical_questions_with_shifted_cues_stay_separate() {
        let rect = |x, y, w, h| TextRect {
            left: x,
            top: y,
            right: x + w,
            bottom: y + h,
        };
        let input = PageInput {
            page: 0,
            width: 800,
            height: 500,
            gray: vec![255; 800 * 500],
            scale: 2.,
            words: vec![
                test_word("Select one", 80., 20., 150., 32.),
                test_word("Yes", 120., 60., 145., 72.),
                test_word("No", 120., 95., 140., 107.),
                test_word("Select one", 210., 21., 290., 33.),
                test_word("Email", 250., 60., 290., 72.),
                test_word("Phone", 250., 95., 285., 107.),
            ],
            vectors: vec![
                rect(100., 60., 12., 12.),
                rect(230., 60., 12., 12.),
                rect(100., 95., 12., 12.),
                rect(230., 95., 12., 12.),
            ],
            blanks: vec![],
            circles: vec![],
            blocked: vec![],
            name_prefix: "shifted-cue-columns".into(),
            supplement_ocr: false,
            scan_dominated: false,
        };
        let found = candidates(&input, &input.words);
        assert_eq!(found.len(), 4, "{found:?}");
        assert!(found.iter().all(|f| f.spec.kind == FieldKind::Radio));
        assert_eq!(found[0].spec.group, found[2].spec.group);
        assert_eq!(found[1].spec.group, found[3].spec.group);
        assert_ne!(
            found[0].spec.group, found[1].spec.group,
            "side-by-side columns with different cue positions stay separate"
        );
    }

    #[test]
    fn unevenly_spaced_wrapped_rows_share_one_radio_group() {
        let rect = |x, y, w, h| TextRect {
            left: x,
            top: y,
            right: x + w,
            bottom: y + h,
        };
        let input = PageInput {
            page: 0,
            width: 800,
            height: 500,
            gray: vec![255; 800 * 500],
            scale: 2.,
            words: vec![
                test_word("Select one", 80., 20., 280., 32.),
                test_word("A1", 120., 60., 140., 72.),
                test_word("B1", 250., 60., 270., 72.),
                test_word("A2", 120., 120., 140., 132.),
                test_word("B2", 250., 120., 270., 132.),
                test_word("A3", 120., 145., 140., 157.),
                test_word("B3", 250., 145., 270., 157.),
            ],
            vectors: vec![],
            blanks: vec![],
            circles: vec![
                rect(100., 60., 12., 12.),
                rect(230., 60., 12., 12.),
                rect(100., 120., 12., 12.),
                rect(230., 120., 12., 12.),
                rect(100., 145., 12., 12.),
                rect(230., 145., 12., 12.),
            ],
            blocked: vec![],
            name_prefix: "uneven-wrapped-grid".into(),
            supplement_ocr: false,
            scan_dominated: false,
        };
        let found = candidates(&input, &input.words);
        assert_eq!(found.len(), 6, "{found:?}");
        assert!(found.iter().all(|f| f.spec.kind == FieldKind::Radio));
        assert!(
            found.iter().all(|f| f.spec.group == found[0].spec.group),
            "uneven row spacing must not split one cued grid: {found:?}"
        );
    }

    #[test]
    fn same_baseline_cues_over_columns_stay_separate() {
        let rect = |x, y, w, h| TextRect {
            left: x,
            top: y,
            right: x + w,
            bottom: y + h,
        };
        let input = PageInput {
            page: 0,
            width: 800,
            height: 500,
            gray: vec![255; 800 * 500],
            scale: 2.,
            words: vec![
                test_word("Select one", 80., 20., 150., 32.),
                test_word("Yes", 120., 60., 145., 72.),
                test_word("No", 120., 95., 140., 107.),
                test_word("Select one", 210., 20., 290., 32.),
                test_word("Email", 250., 60., 290., 72.),
                test_word("Phone", 250., 95., 285., 107.),
            ],
            vectors: vec![
                rect(100., 60., 12., 12.),
                rect(230., 60., 12., 12.),
                rect(100., 95., 12., 12.),
                rect(230., 95., 12., 12.),
            ],
            blanks: vec![],
            circles: vec![],
            blocked: vec![],
            name_prefix: "same-baseline-cue-columns".into(),
            supplement_ocr: false,
            scan_dominated: false,
        };
        let found = candidates(&input, &input.words);
        assert_eq!(found.len(), 4, "{found:?}");
        assert!(found.iter().all(|f| f.spec.kind == FieldKind::Radio));
        assert_eq!(found[0].spec.group, found[2].spec.group);
        assert_eq!(found[1].spec.group, found[3].spec.group);
        assert_ne!(
            found[0].spec.group, found[1].spec.group,
            "same-text cues at different horizontal positions stay separate"
        );
    }

    #[test]
    fn staggered_circle_joins_its_cued_row_group() {
        let rect = |x, y, w, h| TextRect {
            left: x,
            top: y,
            right: x + w,
            bottom: y + h,
        };
        let input = PageInput {
            page: 0,
            width: 800,
            height: 500,
            gray: vec![255; 800 * 500],
            scale: 2.,
            words: vec![
                test_word("Select one", 80., 20., 280., 32.),
                test_word("Alpha", 120., 60., 160., 72.),
                test_word("Beta", 250., 60., 280., 72.),
                test_word("Gamma", 185., 95., 225., 107.),
            ],
            vectors: vec![],
            blanks: vec![],
            circles: vec![
                rect(100., 60., 12., 12.),
                rect(230., 60., 12., 12.),
                rect(165., 95., 12., 12.),
            ],
            blocked: vec![],
            name_prefix: "staggered-circle".into(),
            supplement_ocr: false,
            scan_dominated: false,
        };
        let found = candidates(&input, &input.words);
        assert_eq!(found.len(), 3, "{found:?}");
        assert!(
            found.iter().all(|f| f.spec.kind == FieldKind::Radio),
            "the staggered option must stay radio, not demote to checkbox: {found:?}"
        );
        assert!(
            found.iter().all(|f| f.spec.group == found[0].spec.group),
            "the staggered option joins the cued row group: {found:?}"
        );
    }

    #[test]
    fn ragged_wrapped_rows_share_one_radio_group() {
        let rect = |x, y, w, h| TextRect {
            left: x,
            top: y,
            right: x + w,
            bottom: y + h,
        };
        let input = PageInput {
            page: 0,
            width: 800,
            height: 500,
            gray: vec![255; 800 * 500],
            scale: 2.,
            words: vec![
                test_word("Select one", 80., 20., 280., 32.),
                test_word("A1", 120., 60., 140., 72.),
                test_word("B1", 165., 60., 185., 72.),
                test_word("C1", 210., 60., 230., 72.),
                test_word("A2", 120., 95., 140., 107.),
                test_word("B2", 165., 95., 185., 107.),
            ],
            vectors: vec![
                rect(100., 60., 12., 12.),
                rect(145., 60., 12., 12.),
                rect(190., 60., 12., 12.),
                rect(100., 95., 12., 12.),
                rect(145., 95., 12., 12.),
            ],
            blanks: vec![],
            circles: vec![],
            blocked: vec![],
            name_prefix: "ragged-wrapped-rows".into(),
            supplement_ocr: false,
            scan_dominated: false,
        };
        let found = candidates(&input, &input.words);
        assert_eq!(found.len(), 5, "{found:?}");
        assert!(
            found.iter().all(|f| f.spec.kind == FieldKind::Radio),
            "every ragged-row option must stay radio: {found:?}"
        );
        assert!(
            found.iter().all(|f| f.spec.group == found[0].spec.group),
            "ragged wrapped rows under one cue form a single group: {found:?}"
        );
    }

    #[test]
    fn cued_l_shaped_options_keep_one_radio_group() {
        let rect = |x, y, w, h| TextRect {
            left: x,
            top: y,
            right: x + w,
            bottom: y + h,
        };
        let input = PageInput {
            page: 0,
            width: 800,
            height: 500,
            gray: vec![255; 800 * 500],
            scale: 2.,
            words: vec![
                test_word("Select one", 80., 20., 280., 32.),
                test_word("A1", 120., 60., 140., 72.),
                test_word("B1", 195., 60., 215., 72.),
                test_word("A2", 120., 95., 140., 107.),
            ],
            vectors: vec![],
            blanks: vec![],
            circles: vec![
                rect(100., 60., 12., 12.),
                rect(175., 60., 12., 12.),
                rect(100., 95., 12., 12.),
            ],
            blocked: vec![],
            name_prefix: "cued-l-shape".into(),
            supplement_ocr: false,
            scan_dominated: false,
        };
        let found = candidates(&input, &input.words);
        assert_eq!(found.len(), 3, "{found:?}");
        assert!(
            found.iter().all(|f| f.spec.kind == FieldKind::Radio),
            "every cued L-shape option must stay radio: {found:?}"
        );
        assert!(
            found.iter().all(|f| f.spec.group == found[0].spec.group),
            "the wrapped option joins the cued row's group: {found:?}"
        );
    }

    #[test]
    fn cued_row_below_a_grid_does_not_split_it() {
        let rect = |x, y, w, h| TextRect {
            left: x,
            top: y,
            right: x + w,
            bottom: y + h,
        };
        let input = PageInput {
            page: 0,
            width: 800,
            height: 500,
            gray: vec![255; 800 * 500],
            scale: 2.,
            words: vec![
                test_word("Select one", 80., 20., 280., 32.),
                test_word("A1", 120., 60., 140., 72.),
                test_word("B1", 250., 60., 270., 72.),
                test_word("A2", 120., 95., 140., 107.),
                test_word("B2", 250., 95., 270., 107.),
                test_word("Choose one", 80., 115., 380., 127.),
                test_word("A3", 120., 160., 140., 172.),
                test_word("B3", 250., 160., 270., 172.),
            ],
            vectors: vec![
                rect(100., 60., 12., 12.),
                rect(230., 60., 12., 12.),
                rect(100., 95., 12., 12.),
                rect(230., 95., 12., 12.),
                rect(100., 160., 12., 12.),
                rect(230., 160., 12., 12.),
            ],
            blanks: vec![],
            circles: vec![],
            blocked: vec![],
            name_prefix: "cued-row-below-grid".into(),
            supplement_ocr: false,
            scan_dominated: false,
        };
        let found = candidates(&input, &input.words);
        assert_eq!(found.len(), 6, "{found:?}");
        assert!(found.iter().all(|f| f.spec.kind == FieldKind::Radio));
        assert_eq!(found[0].spec.group, found[1].spec.group);
        assert_eq!(found[0].spec.group, found[2].spec.group);
        assert_eq!(found[0].spec.group, found[3].spec.group);
        assert_eq!(found[4].spec.group, found[5].spec.group);
        assert_ne!(
            found[0].spec.group, found[4].spec.group,
            "a differently cued row must not split the grid above it"
        );
    }

    #[test]
    fn uncued_bottom_row_of_a_cued_grid_stays_consistent() {
        let rect = |x, y, w, h| TextRect {
            left: x,
            top: y,
            right: x + w,
            bottom: y + h,
        };
        let input = PageInput {
            page: 0,
            width: 800,
            height: 500,
            gray: vec![255; 800 * 500],
            scale: 2.,
            words: vec![
                test_word("Select one", 80., 20., 380., 32.),
                test_word("A1", 120., 60., 140., 72.),
                test_word("B1", 250., 60., 270., 72.),
                test_word("A2", 120., 170., 140., 182.),
                test_word("B2", 250., 170., 270., 182.),
                test_word("A3", 120., 280., 140., 292.),
                test_word("B3", 250., 280., 270., 292.),
            ],
            vectors: vec![
                rect(100., 60., 12., 12.),
                rect(230., 60., 12., 12.),
                rect(100., 170., 12., 12.),
                rect(230., 170., 12., 12.),
                rect(100., 280., 12., 12.),
                rect(230., 280., 12., 12.),
            ],
            blanks: vec![],
            circles: vec![],
            blocked: vec![],
            name_prefix: "uncued-bottom-row-grid".into(),
            supplement_ocr: false,
            scan_dominated: false,
        };
        let found = candidates(&input, &input.words);
        assert_eq!(found.len(), 6, "{found:?}");
        assert!(
            found[..4].iter().all(|f| f.spec.kind == FieldKind::Radio),
            "the cued rows merge into one radio group: {found:?}"
        );
        assert!(
            found[..4]
                .iter()
                .all(|f| f.spec.group == found[0].spec.group),
            "cued rows share one group: {found:?}"
        );
        assert_eq!(
            found[4].spec.kind, found[5].spec.kind,
            "the uncued bottom row resolves the same way for both cells: {found:?}"
        );
        if found[4].spec.kind == FieldKind::Radio {
            assert_eq!(found[4].spec.group, found[5].spec.group);
        }
    }

    #[test]
    fn square_questions_split_when_the_heading_changes() {
        let rect = |x, y, w, h| TextRect {
            left: x,
            top: y,
            right: x + w,
            bottom: y + h,
        };
        let word = |text: &str, x, y| Word {
            text: text.into(),
            rect: rect(x, y, 70., 12.),
            confidence: 1.,
        };
        let input = PageInput {
            page: 0,
            width: 800,
            height: 500,
            gray: vec![255; 800 * 500],
            scale: 2.,
            words: vec![
                word("Select one", 30., 20.),
                word("Yes", 120., 60.),
                word("No", 120., 95.),
                word("Choose one", 30., 118.),
                word("Email", 120., 150.),
                word("Phone", 120., 185.),
            ],
            vectors: [60., 95., 150., 185.]
                .into_iter()
                .map(|top| rect(100., top, 12., 12.))
                .collect(),
            blanks: vec![],
            circles: vec![],
            blocked: vec![],
            name_prefix: "two-square-questions".into(),
            supplement_ocr: false,
            scan_dominated: false,
        };
        let found = candidates(&input, &input.words);
        assert_eq!(found.len(), 4, "{found:?}");
        assert!(found.iter().all(|f| f.spec.kind == FieldKind::Radio));
        assert_eq!(found[0].spec.group, found[1].spec.group);
        assert_eq!(found[2].spec.group, found[3].spec.group);
        assert_ne!(
            found[0].spec.group, found[2].spec.group,
            "a second select-one heading must start a new radio group"
        );
    }
    #[test]
    fn square_grid_scopes_its_cue_after_an_ordinary_checklist() {
        let rect = |x, y, w, h| TextRect {
            left: x,
            top: y,
            right: x + w,
            bottom: y + h,
        };
        let mut words = vec![
            test_word("Alpha", 120., 60., 160., 72.),
            test_word("Beta", 120., 95., 155., 107.),
            test_word("Contact method", 80., 150., 180., 162.),
            test_word("Billing method", 210., 150., 320., 162.),
            test_word("Select one", 80., 174., 160., 186.),
            test_word("Select one", 210., 174., 290., 186.),
        ];
        let mut vectors = vec![rect(100., 60., 12., 12.), rect(100., 95., 12., 12.)];
        for row in 0..5 {
            let top = 220. + row as f32 * 40.;
            words.push(test_word(
                &format!("A{}", row + 1),
                120.,
                top,
                155.,
                top + 12.,
            ));
            words.push(test_word(
                &format!("B{}", row + 1),
                240.,
                top,
                275.,
                top + 12.,
            ));
            vectors.push(rect(100., top, 12., 12.));
            vectors.push(rect(220., top, 12., 12.));
        }
        let input = PageInput {
            page: 0,
            width: 800,
            height: 500,
            gray: vec![255; 800 * 500],
            scale: 2.,
            words,
            vectors,
            blanks: vec![],
            circles: vec![],
            blocked: vec![],
            name_prefix: "stacked-square-grid".into(),
            supplement_ocr: false,
            scan_dominated: false,
        };

        let found = candidates(&input, &input.words);
        let ordinary = |label: &str| {
            found
                .iter()
                .find(|field| field.spec.label == label)
                .unwrap_or_else(|| panic!("missing {label}: {found:#?}"))
        };
        assert_eq!(ordinary("Alpha").spec.kind, FieldKind::Checkbox);
        assert_eq!(ordinary("Beta").spec.kind, FieldKind::Checkbox);
        for column in ["A", "B"] {
            let fields = (1..=5)
                .map(|row| {
                    let label = format!("{column}{row}");
                    found
                        .iter()
                        .find(|field| field.spec.label == label)
                        .unwrap_or_else(|| panic!("missing {label}: {found:#?}"))
                })
                .collect::<Vec<_>>();
            assert!(
                fields
                    .iter()
                    .all(|field| field.spec.kind == FieldKind::Radio),
                "grid scoping must not reject the lower rows as checkboxes: {found:#?}"
            );
            assert!(
                fields.iter().all(|field| !field.spec.group.is_empty()),
                "every grid member needs a radio group: {found:#?}"
            );
            assert!(
                fields
                    .iter()
                    .all(|field| field.spec.group == fields[0].spec.group),
                "one column must stay in one radio group: {found:#?}"
            );
        }
        assert_ne!(
            ordinary("A1").spec.group,
            ordinary("B1").spec.group,
            "side-by-side columns are separate questions"
        );
    }

    #[test]
    fn transposed_radio_groups_keep_separate_identity() {
        let rect = |x, y, w, h| TextRect {
            left: x,
            top: y,
            right: x + w,
            bottom: y + h,
        };
        let word = |text: &str, x, y| Word {
            text: text.into(),
            rect: rect(x, y, 60., 12.),
            confidence: 1.,
        };
        let input = PageInput {
            page: 0,
            width: 800,
            height: 500,
            gray: vec![255; 800 * 500],
            scale: 2.,
            words: vec![
                word("Left", 220., 100.),
                word("Right", 320., 100.),
                word("Top", 120., 200.),
                word("Bottom", 120., 260.),
            ],
            vectors: vec![],
            blanks: vec![],
            circles: vec![
                rect(200., 100., 12., 12.),
                rect(300., 100., 12., 12.),
                rect(100., 200., 12., 12.),
                rect(100., 260., 12., 12.),
            ],
            blocked: vec![],
            name_prefix: "transposed".into(),
            supplement_ocr: false,
            scan_dominated: false,
        };
        let found = candidates(&input, &input.words);
        assert_eq!(found.len(), 4, "{found:?}");
        assert_eq!(found[0].spec.group, found[1].spec.group);
        assert_eq!(found[2].spec.group, found[3].spec.group);
        assert_ne!(
            found[0].spec.group, found[2].spec.group,
            "a horizontal and a vertical group with swapped anchors must differ"
        );
    }
    #[test]
    fn horizontal_radio_options_without_a_header_group_by_label() {
        let rect = |x, y, w, h| TextRect {
            left: x,
            top: y,
            right: x + w,
            bottom: y + h,
        };
        let input = PageInput {
            page: 0,
            width: 800,
            height: 500,
            gray: vec![255; 800 * 500],
            scale: 2.,
            words: vec![
                Word {
                    text: "Yes".into(),
                    rect: rect(120., 60., 30., 12.),
                    confidence: 1.,
                },
                Word {
                    text: "No".into(),
                    rect: rect(250., 60., 24., 12.),
                    confidence: 1.,
                },
            ],
            vectors: vec![],
            blanks: vec![],
            circles: vec![rect(100., 60., 12., 12.), rect(230., 60., 12., 12.)],
            blocked: vec![],
            name_prefix: "horizontal".into(),
            supplement_ocr: false,
            scan_dominated: false,
        };
        let found = candidates(&input, &input.words);
        assert_eq!(found.len(), 2, "{found:?}");
        assert!(found.iter().all(|f| f.spec.kind == FieldKind::Radio));
        assert_eq!(found[0].spec.group, found[1].spec.group);
    }

    #[test]
    fn horizontal_radio_row_uses_one_cue_scoped_group() {
        let rect = |x, y, w, h| TextRect {
            left: x,
            top: y,
            right: x + w,
            bottom: y + h,
        };
        let input = PageInput {
            page: 0,
            width: 800,
            height: 500,
            gray: vec![255; 800 * 500],
            scale: 2.,
            words: vec![
                test_word("Select one", 50., 20., 115., 32.),
                test_word("Yes", 120., 60., 150., 72.),
                test_word("No", 240., 60., 264., 72.),
            ],
            vectors: vec![],
            blanks: vec![],
            circles: vec![rect(100., 60., 12., 12.), rect(220., 60., 12., 12.)],
            blocked: vec![],
            name_prefix: "horizontal-cue".into(),
            supplement_ocr: false,
            scan_dominated: false,
        };
        let found = candidates(&input, &input.words);
        assert_eq!(found.len(), 2, "{found:?}");
        assert!(found.iter().all(|f| f.spec.kind == FieldKind::Radio));
        assert!(!found[0].spec.group.is_empty());
        assert_eq!(
            found[0].spec.group, found[1].spec.group,
            "the row must resolve its select-one cue once for every member"
        );
    }

    #[test]
    fn side_by_side_vertical_radio_questions_stay_separate() {
        let rect = |x, y, w, h| TextRect {
            left: x,
            top: y,
            right: x + w,
            bottom: y + h,
        };
        let word = |text: &str, x, y| Word {
            text: text.into(),
            rect: rect(x, y, 60., 12.),
            confidence: 1.,
        };
        let input = PageInput {
            page: 0,
            width: 800,
            height: 500,
            gray: vec![255; 800 * 500],
            scale: 2.,
            words: vec![
                word("Delivery", 100., 20.),
                word("Billing", 230., 20.),
                word("Email", 120., 60.),
                word("Monthly", 250., 60.),
                word("Mail", 120., 95.),
                word("Annual", 250., 95.),
            ],
            vectors: vec![],
            blanks: vec![],
            circles: vec![
                rect(100., 60., 12., 12.),
                rect(230., 60., 12., 12.),
                rect(100., 95., 12., 12.),
                rect(230., 95., 12., 12.),
            ],
            blocked: vec![],
            name_prefix: "two-columns".into(),
            supplement_ocr: false,
            scan_dominated: false,
        };
        let found = candidates(&input, &input.words);
        assert_eq!(found.len(), 4, "{found:?}");
        let group = |label: &str| {
            found
                .iter()
                .find(|field| field.spec.label == label)
                .unwrap()
                .spec
                .group
                .clone()
        };
        assert_eq!(group("Email"), group("Mail"));
        assert_eq!(group("Monthly"), group("Annual"));
        assert_ne!(
            group("Email"),
            group("Monthly"),
            "side-by-side questions must not share one answer"
        );
    }
    #[test]
    fn wrapped_column_headings_keep_side_by_side_questions_separate() {
        let rect = |x, y, w, h| TextRect {
            left: x,
            top: y,
            right: x + w,
            bottom: y + h,
        };
        let input = PageInput {
            page: 0,
            width: 800,
            height: 500,
            gray: vec![255; 800 * 500],
            scale: 2.,
            words: vec![
                test_word("Preferred", 100., 20., 140., 32.),
                test_word("delivery", 144., 20., 170., 32.),
                test_word("method", 100., 36., 140., 48.),
                test_word("Preferred", 200., 20., 240., 32.),
                test_word("billing", 244., 20., 270., 32.),
                test_word("method", 200., 36., 240., 48.),
                test_word("Email", 120., 80., 155., 92.),
                test_word("Monthly", 220., 80., 267., 92.),
                test_word("Mail", 120., 115., 146., 127.),
                test_word("Annual", 220., 115., 261., 127.),
            ],
            vectors: vec![],
            blanks: vec![],
            circles: vec![
                rect(100., 80., 12., 12.),
                rect(200., 80., 12., 12.),
                rect(100., 115., 12., 12.),
                rect(200., 115., 12., 12.),
            ],
            blocked: vec![],
            name_prefix: "wrapped-headings".into(),
            supplement_ocr: false,
            scan_dominated: false,
        };
        let found = candidates(&input, &input.words);
        assert_eq!(found.len(), 4, "{found:?}");
        assert!(
            found
                .iter()
                .all(|field| field.spec.kind == FieldKind::Radio)
        );
        let group = |label: &str| {
            found
                .iter()
                .find(|field| field.spec.label == label)
                .unwrap()
                .spec
                .group
                .clone()
        };
        assert_eq!(group("Email"), group("Mail"));
        assert_eq!(group("Monthly"), group("Annual"));
        assert_ne!(
            group("Email"),
            group("Monthly"),
            "a wrapped heading block must still separate the questions"
        );
    }

    #[test]
    fn neighboring_wrapped_heading_does_not_hide_a_shorter_heading() {
        let rect = |x, y, w, h| TextRect {
            left: x,
            top: y,
            right: x + w,
            bottom: y + h,
        };
        let input = PageInput {
            page: 0,
            width: 800,
            height: 500,
            gray: vec![255; 800 * 500],
            scale: 2.,
            words: vec![
                test_word("Delivery", 100., 20., 140., 32.),
                test_word("method", 144., 20., 180., 32.),
                test_word("Billing", 210., 10., 270., 22.),
                test_word("method", 210., 34., 270., 46.),
                test_word("Email", 120., 80., 155., 92.),
                test_word("Monthly", 230., 80., 277., 92.),
                test_word("Mail", 120., 115., 146., 127.),
                test_word("Annual", 230., 115., 271., 127.),
            ],
            vectors: vec![],
            blanks: vec![],
            circles: vec![
                rect(100., 80., 12., 12.),
                rect(210., 80., 12., 12.),
                rect(100., 115., 12., 12.),
                rect(210., 115., 12., 12.),
            ],
            blocked: vec![],
            name_prefix: "neighbor-wrapped".into(),
            supplement_ocr: false,
            scan_dominated: false,
        };
        let found = candidates(&input, &input.words);
        assert_eq!(found.len(), 4, "{found:?}");
        assert!(
            found
                .iter()
                .all(|field| field.spec.kind == FieldKind::Radio)
        );
        let group = |label: &str| {
            found
                .iter()
                .find(|field| field.spec.label == label)
                .unwrap()
                .spec
                .group
                .clone()
        };
        assert_eq!(group("Email"), group("Mail"));
        assert_eq!(group("Monthly"), group("Annual"));
        assert_ne!(
            group("Email"),
            group("Monthly"),
            "a neighboring wrapped line must not hide this column's heading"
        );
    }

    #[test]
    fn earlier_aligned_grid_does_not_supply_headings_for_a_later_grid() {
        let rect = |x, y, w, h| TextRect {
            left: x,
            top: y,
            right: x + w,
            bottom: y + h,
        };
        let input = PageInput {
            page: 0,
            width: 800,
            height: 500,
            gray: vec![255; 800 * 500],
            scale: 2.,
            words: vec![
                test_word("A", 120., 40., 130., 52.),
                test_word("B", 250., 40., 260., 52.),
                test_word("C", 120., 60., 130., 72.),
                test_word("D", 250., 60., 260., 72.),
                test_word("Delivery", 100., 120., 160., 132.),
                test_word("Billing", 230., 120., 290., 132.),
                test_word("Email", 120., 150., 155., 162.),
                test_word("Monthly", 250., 150., 297., 162.),
                test_word("Mail", 120., 180., 146., 192.),
                test_word("Annual", 250., 180., 291., 192.),
            ],
            vectors: vec![],
            blanks: vec![],
            circles: vec![
                rect(100., 40., 12., 12.),
                rect(230., 40., 12., 12.),
                rect(100., 60., 12., 12.),
                rect(230., 60., 12., 12.),
                rect(100., 150., 12., 12.),
                rect(230., 150., 12., 12.),
                rect(100., 180., 12., 12.),
                rect(230., 180., 12., 12.),
            ],
            blocked: vec![],
            name_prefix: "two-grids".into(),
            supplement_ocr: false,
            scan_dominated: false,
        };
        let found = candidates(&input, &input.words);
        let group = |label: &str| {
            found
                .iter()
                .find(|field| field.spec.label == label)
                .unwrap()
                .spec
                .group
                .clone()
        };
        assert_eq!(group("Email"), group("Mail"));
        assert_eq!(group("Monthly"), group("Annual"));
        assert_ne!(
            group("Email"),
            group("Monthly"),
            "a later grid must use its own headings, not an earlier grid's top row"
        );
    }

    #[test]
    fn distant_control_does_not_disable_a_valid_radio_grid() {
        let rect = |x, y, w, h| TextRect {
            left: x,
            top: y,
            right: x + w,
            bottom: y + h,
        };
        let input = PageInput {
            page: 0,
            width: 800,
            height: 500,
            gray: vec![255; 800 * 500],
            scale: 2.,
            words: vec![
                test_word("Yes", 120., 60., 140., 72.),
                test_word("No", 250., 60., 266., 72.),
                test_word("Email", 120., 95., 155., 107.),
                test_word("Phone", 250., 95., 288., 107.),
                test_word("Stray", 120., 400., 160., 412.),
            ],
            vectors: vec![],
            blanks: vec![],
            circles: vec![
                rect(100., 60., 12., 12.),
                rect(230., 60., 12., 12.),
                rect(100., 95., 12., 12.),
                rect(230., 95., 12., 12.),
                rect(100., 400., 12., 12.),
            ],
            blocked: vec![],
            name_prefix: "distant-control".into(),
            supplement_ocr: false,
            scan_dominated: false,
        };
        let found = candidates(&input, &input.words);
        assert_eq!(found.len(), 4, "{found:?}");
        assert!(
            found
                .iter()
                .all(|field| field.spec.kind == FieldKind::Radio)
        );
        let group = |label: &str| {
            found
                .iter()
                .find(|field| field.spec.label == label)
                .unwrap()
                .spec
                .group
                .clone()
        };
        assert_eq!(group("Yes"), group("No"));
        assert_eq!(group("Email"), group("Phone"));
        assert_ne!(
            group("Yes"),
            group("Email"),
            "a distant control must not turn a valid grid into checkboxes"
        );
    }

    #[test]
    fn large_and_small_labelled_boxes_are_checkboxes() {
        let rect = |x, y, w, h| TextRect {
            left: x,
            top: y,
            right: x + w,
            bottom: y + h,
        };
        let input = PageInput {
            page: 0,
            width: 800,
            height: 500,
            gray: vec![255; 800 * 500],
            scale: 2.,
            words: vec![
                Word {
                    text: "Small".into(),
                    rect: rect(112., 100., 40., 12.),
                    confidence: 1.,
                },
                Word {
                    text: "Large".into(),
                    rect: rect(336., 100., 40., 12.),
                    confidence: 1.,
                },
            ],
            vectors: vec![rect(100., 100., 6., 6.), rect(300., 100., 30., 30.)],
            blanks: vec![],
            circles: vec![],
            blocked: vec![],
            name_prefix: "sizes".into(),
            supplement_ocr: false,
            scan_dominated: false,
        };
        let found = candidates(&input, &input.words);
        assert_eq!(found.len(), 2, "{found:?}");
        assert!(found.iter().all(|f| f.spec.kind == FieldKind::Checkbox));
    }

    #[test]
    fn an_unlabelled_large_box_is_not_a_checkbox() {
        let rect = |x, y, w, h| TextRect {
            left: x,
            top: y,
            right: x + w,
            bottom: y + h,
        };
        let input = PageInput {
            page: 0,
            width: 800,
            height: 500,
            gray: vec![255; 800 * 500],
            scale: 2.,
            words: vec![],
            vectors: vec![rect(300., 100., 30., 30.)],
            blanks: vec![],
            circles: vec![],
            blocked: vec![],
            name_prefix: "unlabelled".into(),
            supplement_ocr: false,
            scan_dominated: false,
        };
        assert!(candidates(&input, &input.words).is_empty());
    }

    #[test]
    fn duplicate_option_labels_do_not_make_a_radio_group() {
        let rect = |x, y, w, h| TextRect {
            left: x,
            top: y,
            right: x + w,
            bottom: y + h,
        };
        let word = |top| Word {
            text: "Yes".into(),
            rect: rect(120., top, 30., 12.),
            confidence: 1.,
        };
        let input = PageInput {
            page: 0,
            width: 800,
            height: 500,
            gray: vec![255; 800 * 500],
            scale: 2.,
            words: vec![word(60.), word(95.)],
            vectors: vec![],
            blanks: vec![],
            circles: vec![rect(100., 60., 12., 12.), rect(100., 95., 12., 12.)],
            blocked: vec![],
            name_prefix: "duplicate-labels".into(),
            supplement_ocr: false,
            scan_dominated: false,
        };
        assert!(candidates(&input, &input.words).is_empty());
    }

    #[test]
    fn a_filled_raster_box_with_a_label_is_a_checkbox() {
        let (width, height) = (400usize, 300usize);
        let mut gray = vec![255; width * height];
        // 12 PDF points at scale 2, after the 2x shape downsample.
        for y in 200..224 {
            for x in 200..224 {
                gray[y * width + x] = 0;
            }
        }
        let input = PageInput {
            page: 0,
            width: width as u32,
            height: height as u32,
            gray,
            scale: 2.,
            words: vec![Word {
                text: "Accept".into(),
                rect: TextRect {
                    left: 118.,
                    top: 100.,
                    right: 170.,
                    bottom: 112.,
                },
                confidence: 1.,
            }],
            vectors: vec![],
            blanks: vec![],
            circles: vec![],
            blocked: vec![],
            name_prefix: "filled".into(),
            supplement_ocr: false,
            scan_dominated: false,
        };
        let found = candidates(&input, &input.words);
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].spec.kind, FieldKind::Checkbox);
    }

    #[test]
    fn a_small_labelled_raster_box_is_a_checkbox() {
        let (width, height) = (400usize, 300usize);
        let mut gray = vec![255; width * height];
        // A 6 point box, the lower limit for a labelled scan control.
        for x in 200..212 {
            gray[200 * width + x] = 0;
            gray[212 * width + x] = 0;
        }
        for y in 200..=212 {
            gray[y * width + 200] = 0;
            gray[y * width + 212] = 0;
        }
        let input = PageInput {
            page: 0,
            width: width as u32,
            height: height as u32,
            gray,
            scale: 2.,
            words: vec![Word {
                text: "Small".into(),
                rect: TextRect {
                    left: 108.,
                    top: 100.,
                    right: 150.,
                    bottom: 112.,
                },
                confidence: 1.,
            }],
            vectors: vec![],
            blanks: vec![],
            circles: vec![],
            blocked: vec![],
            name_prefix: "small-scan".into(),
            supplement_ocr: false,
            scan_dominated: false,
        };
        let found = candidates(&input, &input.words);
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].spec.kind, FieldKind::Checkbox);
    }

    #[test]
    fn scan_checkbox_size_is_physical_at_a_higher_resolution() {
        let (width, height) = (800usize, 600usize);
        let mut gray = vec![255; width * height];
        // 6 PDF points at scale 4: 24 source pixels, 12 after the shape pass.
        for x in 400..=424 {
            gray[200 * width + x] = 0;
            gray[224 * width + x] = 0;
        }
        for y in 200..=224 {
            gray[y * width + 400] = 0;
            gray[y * width + 424] = 0;
        }
        let input = PageInput {
            page: 0,
            width: width as u32,
            height: height as u32,
            gray,
            scale: 4.,
            words: vec![Word {
                text: "Small".into(),
                rect: TextRect {
                    left: 108.,
                    top: 50.,
                    right: 150.,
                    bottom: 62.,
                },
                confidence: 1.,
            }],
            vectors: vec![],
            blanks: vec![],
            circles: vec![],
            blocked: vec![],
            name_prefix: "high-res-scan".into(),
            supplement_ocr: false,
            scan_dominated: false,
        };
        let found = candidates(&input, &input.words);
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].spec.kind, FieldKind::Checkbox);
    }

    #[test]
    fn a_marked_raster_box_with_a_label_is_a_checkbox() {
        let (width, height) = (400usize, 300usize);
        let mut gray = vec![255; width * height];
        for x in 200..224 {
            gray[200 * width + x] = 0;
            gray[224 * width + x] = 0;
        }
        for y in 200..=224 {
            gray[y * width + 200] = 0;
            gray[y * width + 224] = 0;
        }
        for step in 0..16 {
            gray[(206 + step) * width + 206 + step] = 0;
            gray[(206 + step) * width + 218 - step] = 0;
        }
        let input = PageInput {
            page: 0,
            width: width as u32,
            height: height as u32,
            gray,
            scale: 2.,
            words: vec![Word {
                text: "Agree".into(),
                rect: TextRect {
                    left: 118.,
                    top: 100.,
                    right: 158.,
                    bottom: 112.,
                },
                confidence: 1.,
            }],
            vectors: vec![],
            blanks: vec![],
            circles: vec![],
            blocked: vec![],
            name_prefix: "marked-scan".into(),
            supplement_ocr: false,
            scan_dominated: false,
        };
        let found = candidates(&input, &input.words);
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].spec.kind, FieldKind::Checkbox);
    }

    #[test]
    fn weak_prose_above_a_scan_box_does_not_make_a_checkbox() {
        let (width, height) = (400usize, 300usize);
        let mut gray = vec![255; width * height];
        // A 12 point box: the nominal range, so only the caption can reject it.
        for x in 200..224 {
            gray[200 * width + x] = 0;
            gray[224 * width + x] = 0;
        }
        for y in 200..=224 {
            gray[y * width + 200] = 0;
            gray[y * width + 224] = 0;
        }
        let input = PageInput {
            page: 0,
            width: width as u32,
            height: height as u32,
            gray,
            scale: 2.,
            words: vec![Word {
                text: "The following".into(),
                rect: TextRect {
                    left: 80.,
                    top: 62.,
                    right: 180.,
                    bottom: 74.,
                },
                confidence: 1.,
            }],
            vectors: vec![],
            blanks: vec![],
            circles: vec![],
            blocked: vec![],
            name_prefix: "weak-scan".into(),
            supplement_ocr: false,
            scan_dominated: false,
        };
        assert!(candidates(&input, &input.words).is_empty());
    }

    #[test]
    fn a_long_side_caption_keeps_a_scan_checkbox() {
        let (width, height) = (400usize, 300usize);
        let mut gray = vec![255; width * height];
        for x in 200..224 {
            gray[200 * width + x] = 0;
            gray[224 * width + x] = 0;
        }
        for y in 200..=224 {
            gray[y * width + 200] = 0;
            gray[y * width + 224] = 0;
        }
        let input = PageInput {
            page: 0,
            width: width as u32,
            height: height as u32,
            gray,
            scale: 2.,
            words: vec![Word {
                text: "I agree to the terms and conditions in this agreement".into(),
                rect: TextRect {
                    left: 118.,
                    top: 100.,
                    right: 390.,
                    bottom: 112.,
                },
                confidence: 1.,
            }],
            vectors: vec![],
            blanks: vec![],
            circles: vec![],
            blocked: vec![],
            name_prefix: "consent".into(),
            supplement_ocr: false,
            scan_dominated: false,
        };
        let found = candidates(&input, &input.words);
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].spec.kind, FieldKind::Checkbox);
        assert!(found[0].spec.review, "a weak side caption stays in review");
    }

    #[test]
    fn a_tiny_filled_mark_is_not_a_checkbox() {
        let (width, height) = (400usize, 300usize);
        let mut gray = vec![255; width * height];
        for y in 200..214 {
            for x in 200..214 {
                gray[y * width + x] = 0;
            }
        }
        let input = PageInput {
            page: 0,
            width: width as u32,
            height: height as u32,
            gray,
            scale: 2.,
            words: vec![Word {
                text: "Note".into(),
                rect: TextRect {
                    left: 112.,
                    top: 100.,
                    right: 150.,
                    bottom: 112.,
                },
                confidence: 1.,
            }],
            vectors: vec![],
            blanks: vec![],
            circles: vec![],
            blocked: vec![],
            name_prefix: "tiny-filled".into(),
            supplement_ocr: false,
            scan_dominated: false,
        };
        assert!(candidates(&input, &input.words).is_empty());
    }

    #[test]
    fn an_irregular_hand_drawn_box_with_a_label_is_a_checkbox() {
        let (width, height) = (400usize, 300usize);
        let mut gray = vec![255; width * height];
        for x in 200..224 {
            gray[200 * width + x] = 0;
            gray[223 * width + x] = 0;
        }
        for y in 200..=223 {
            gray[y * width + 200 + y % 3] = 0;
            gray[y * width + 223 - y % 2] = 0;
        }
        for step in 0..14 {
            gray[(205 + step) * width + 205 + step] = 0;
            gray[(205 + step) * width + 218 - step] = 0;
        }
        let input = PageInput {
            page: 0,
            width: width as u32,
            height: height as u32,
            gray,
            scale: 2.,
            words: vec![Word {
                text: "Agree".into(),
                rect: TextRect {
                    left: 118.,
                    top: 100.,
                    right: 158.,
                    bottom: 112.,
                },
                confidence: 1.,
            }],
            vectors: vec![],
            blanks: vec![],
            circles: vec![],
            blocked: vec![],
            name_prefix: "hand-drawn".into(),
            supplement_ocr: false,
            scan_dominated: false,
        };
        let found = candidates(&input, &input.words);
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].spec.kind, FieldKind::Checkbox);
    }

    #[test]
    fn duplicate_boxes_make_one_checkbox() {
        let r = TextRect {
            left: 100.,
            top: 100.,
            right: 112.,
            bottom: 112.,
        };
        // A thicker scan outline can add four points to each side. It is the
        // same control, not a second field.
        let larger = TextRect {
            left: 98.,
            top: 98.,
            right: 114.,
            bottom: 114.,
        };
        let input = PageInput {
            page: 0,
            width: 800,
            height: 500,
            gray: vec![255; 800 * 500],
            scale: 2.,
            words: vec![Word {
                text: "Accept".into(),
                rect: TextRect {
                    left: 118.,
                    top: 100.,
                    right: 170.,
                    bottom: 112.,
                },
                confidence: 1.,
            }],
            vectors: vec![r, larger],
            blanks: vec![],
            circles: vec![],
            blocked: vec![],
            name_prefix: "duplicate".into(),
            supplement_ocr: false,
            scan_dominated: false,
        };
        let found = candidates(&input, &input.words);
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].spec.kind, FieldKind::Checkbox);
    }

    #[test]
    fn radio_groups_use_a_header_or_aligned_option_labels() {
        let rect = |x, y, w, h| TextRect {
            left: x,
            top: y,
            right: x + w,
            bottom: y + h,
        };
        let input = PageInput {
            page: 0,
            width: 800,
            height: 500,
            gray: vec![255; 800 * 500],
            scale: 2.,
            words: vec![
                Word {
                    text: "Select one".into(),
                    rect: rect(30., 20., 90., 12.),
                    confidence: 1.,
                },
                Word {
                    text: "Yes".into(),
                    rect: rect(120., 60., 30., 12.),
                    confidence: 1.,
                },
                Word {
                    text: "No".into(),
                    rect: rect(120., 95., 30., 12.),
                    confidence: 1.,
                },
            ],
            vectors: vec![],
            blanks: vec![],
            circles: vec![rect(100., 60., 12., 12.), rect(100., 95., 12., 12.)],
            blocked: vec![],
            name_prefix: "radios".into(),
            supplement_ocr: false,
            scan_dominated: false,
        };
        let found = candidates(&input, &input.words);
        assert_eq!(found.len(), 2);
        assert!(found.iter().all(|f| f.spec.kind == FieldKind::Radio));
        assert_eq!(found[0].spec.group, found[1].spec.group);
        let words = input
            .words
            .iter()
            .filter(|w| w.text != "Select one")
            .cloned()
            .collect::<Vec<_>>();
        let without_header = candidates(&input, &words);
        assert_eq!(without_header.len(), 2, "{without_header:?}");
        assert!(
            without_header
                .iter()
                .all(|f| f.spec.kind == FieldKind::Radio),
            "option labels alone must group two radio controls"
        );
        let without_labels: Vec<Word> = vec![];
        assert!(candidates(&input, &without_labels).is_empty());
    }
    #[test]
    fn malformed_ocr_geometry_is_rejected() {
        assert!(parse_tsv("header\n5\t1\t1\t1\t1\t1\tbad\t1\t20\t10\t90\tName", 2.).is_err());
    }

    #[test]
    fn weak_prose_label_is_named_from_the_section_heading() {
        let r = TextRect {
            left: 120.,
            top: 160.,
            right: 280.,
            bottom: 182.,
        };
        let word = |text: &str, left: f32, top: f32, right: f32, bottom: f32| Word {
            text: text.into(),
            rect: TextRect {
                left,
                top,
                right,
                bottom,
            },
            confidence: 1.,
        };
        let input = PageInput {
            page: 0,
            width: 400,
            height: 300,
            gray: vec![255; 400 * 300],
            scale: 1.,
            words: vec![
                word("ARTICLE 2 — PARTIES", 40., 60., 240., 76.),
                word("Pursuant to ARTICLE 2, the", 40., 142., 240., 154.),
            ],
            vectors: vec![r],
            blanks: vec![],
            circles: vec![],
            blocked: vec![],
            name_prefix: "test".into(),
            supplement_ocr: false,
            scan_dominated: false,
        };
        let found = candidates(&input, &input.words);
        assert_eq!(found.len(), 1, "{found:#?}");
        assert_eq!(found[0].spec.label, "ARTICLE 2 — PARTIES");
        assert_eq!(found[0].spec.name, "p1_article_2_parties");
        assert!(
            found[0].spec.review,
            "a label taken from a weak caption must need review"
        );
    }
    #[test]
    fn nearest_heading_wins_over_a_far_section_marker() {
        let r = TextRect {
            left: 120.,
            top: 300.,
            right: 280.,
            bottom: 322.,
        };
        let word = |text: &str, left: f32, top: f32, right: f32, bottom: f32| Word {
            text: text.into(),
            rect: TextRect {
                left,
                top,
                right,
                bottom,
            },
            confidence: 1.,
        };
        let input = PageInput {
            page: 0,
            width: 400,
            height: 360,
            gray: vec![255; 400 * 360],
            scale: 1.,
            words: vec![
                word("ARTICLE 1 — PARTIES", 40., 50., 240., 66.),
                word("Payment details", 40., 250., 180., 264.),
                word("as follows", 40., 282., 240., 294.),
            ],
            vectors: vec![r],
            blanks: vec![],
            circles: vec![],
            blocked: vec![],
            name_prefix: "test".into(),
            supplement_ocr: false,
            scan_dominated: false,
        };
        let found = candidates(&input, &input.words);
        assert_eq!(found.len(), 1, "{found:#?}");
        assert_eq!(found[0].spec.label, "Payment details");
        assert_eq!(found[0].spec.name, "p1_payment_details");
    }
    #[test]
    fn certification_date_line_gets_part_labels() {
        let baseline = 100.;
        let blank = |left: f32, right: f32| TextRect {
            left,
            top: baseline,
            right,
            bottom: baseline,
        };
        let blanks = vec![blank(100., 130.), blank(160., 270.), blank(280., 300.)];
        let word = |text: &str, left: f32, right: f32| Word {
            text: text.into(),
            rect: TextRect {
                left,
                top: 88.,
                right,
                bottom: 100.,
            },
            confidence: 1.,
        };
        let words = vec![
            word("day", 133., 150.),
            word("of", 150., 157.),
            word("20", 270., 280.),
        ];
        for (i, expected) in ["Date (day)", "Date (month)", "Date (year)"]
            .into_iter()
            .enumerate()
        {
            let r = TextRect {
                left: blanks[i].left,
                top: baseline - 18.,
                right: blanks[i].right,
                bottom: baseline - 1.,
            };
            assert_eq!(
                certification_date_label(&words, r, baseline, &blanks),
                Some(expected)
            );
        }
        let r = TextRect {
            left: blanks[0].left,
            top: baseline - 18.,
            right: blanks[0].right,
            bottom: baseline - 1.,
        };
        // Without the year marker the row is not a certification date.
        assert_eq!(
            certification_date_label(&words[..2], r, baseline, &blanks),
            None
        );
        // A three-blank row with no date words keeps its normal caption.
        assert_eq!(certification_date_label(&[], r, baseline, &blanks), None);
    }
    #[test]
    fn signature_caption_below_a_date_part_keeps_it_text() {
        let baseline = 100.;
        let blank = |left: f32, right: f32| TextRect {
            left,
            top: baseline,
            right,
            bottom: baseline,
        };
        let mut input = test_input(
            vec![
                test_word("day", 133., 88., 150., 100.),
                test_word("of", 150., 88., 157., 100.),
                test_word("20", 270., 88., 280., 100.),
                test_word("Signature", 100., baseline + 2., 160., baseline + 14.),
            ],
            vec![],
        );
        input.blanks = vec![blank(100., 130.), blank(160., 270.), blank(280., 300.)];
        let found = candidates(&input, &input.words);
        let day = found
            .iter()
            .find(|field| field.spec.label == "Date (day)")
            .expect("the first date part must be detected");
        assert_eq!(
            day.spec.kind,
            FieldKind::Text,
            "a signature caption below the blank must not turn a date part into a signature"
        );
    }
    #[test]
    fn scanned_checkbox_needs_at_least_eight_points() {
        let shape = |w: f32, h: f32, native| Shape {
            rect: TextRect {
                left: 0.,
                top: 0.,
                right: w,
                bottom: h,
            },
            closed: true,
            round: false,
            native,
            blank: None,
            filled: false,
        };
        assert!(!checkbox_candidate(shape(6., 6., false), 6., 6.));
        assert!(!checkbox_candidate(shape(8., 5., false), 8., 5.));
        assert!(checkbox_candidate(shape(8., 8., false), 8., 8.));
        assert!(checkbox_candidate(shape(12., 12., false), 12., 12.));
        assert!(checkbox_candidate(shape(6., 6., true), 6., 6.));
        let blank = Shape {
            blank: Some(0.),
            ..shape(12., 12., true)
        };
        assert!(!checkbox_candidate(blank, 12., 12.));
        assert!(!checkbox_candidate(shape(23., 23., false), 23., 23.));
    }
    #[test]
    fn short_ocr_token_does_not_block_a_raster_checkbox() {
        let r = TextRect {
            left: 100.,
            top: 100.,
            right: 112.,
            bottom: 112.,
        };
        let short = Word {
            text: "[]_".into(),
            rect: r,
            confidence: 0.9,
        };
        assert!(!word_blocks(&short, r, true));
        let two = Word {
            text: "to".into(),
            rect: r,
            confidence: 0.9,
        };
        assert!(!word_blocks(&two, r, true));
        let wide = Word {
            text: "ME!".into(),
            rect: TextRect {
                left: 100.,
                right: 124.,
                ..r
            },
            confidence: 0.9,
        };
        assert!(
            word_blocks(&wide, r, true),
            "a short token that is wider than the box is heading text"
        );
        let merged = Word {
            text: "[_]".into(),
            rect: TextRect {
                left: 100.,
                right: 134.,
                ..r
            },
            confidence: 0.2,
        };
        assert!(
            !word_blocks(&merged, r, true),
            "a symbol-only token that merged a box and label is scan noise"
        );
        let confident = Word {
            confidence: 1.,
            ..merged
        };
        assert!(
            !word_blocks(&confident, r, true),
            "a symbol-only token is not a caption at any confidence"
        );
        let long = Word {
            text: "Yes".into(),
            rect: r,
            confidence: 0.9,
        };
        assert!(word_blocks(&long, r, true));
        assert!(word_blocks(&short, r, false));
        let native = Word {
            text: "M".into(),
            rect: r,
            confidence: 1.,
        };
        assert!(
            word_blocks(&native, r, true),
            "a full-confidence native word is not OCR noise"
        );
    }
    #[test]
    fn repeated_labels_get_unique_clear_names() {
        let word = |top: f32| Word {
            text: "Name".into(),
            rect: TextRect {
                left: 20.,
                top,
                right: 60.,
                bottom: top + 14.,
            },
            confidence: 1.,
        };
        let input = PageInput {
            page: 0,
            width: 300,
            height: 300,
            gray: vec![255; 300 * 300],
            scale: 1.,
            words: vec![word(80.), word(180.)],
            vectors: vec![
                TextRect {
                    left: 20.,
                    top: 100.,
                    right: 200.,
                    bottom: 122.,
                },
                TextRect {
                    left: 20.,
                    top: 200.,
                    right: 200.,
                    bottom: 222.,
                },
            ],
            blanks: vec![],
            circles: vec![],
            blocked: vec![],
            name_prefix: "test".into(),
            supplement_ocr: false,
            scan_dominated: false,
        };
        let found = candidates(&input, &input.words);
        assert_eq!(found.len(), 2, "{found:#?}");
        assert_eq!(found[0].spec.name, "p1_name");
        assert_eq!(found[1].spec.name, "p1_name_2");
    }
    #[test]
    fn table_cells_group_the_row_and_column() {
        let rect = |left, top, right, bottom| TextRect {
            left,
            top,
            right,
            bottom,
        };
        let word = |text: &str, left, top, right, bottom| Word {
            text: text.into(),
            rect: rect(left, top, right, bottom),
            confidence: 1.,
        };
        let input = PageInput {
            page: 0,
            width: 800,
            height: 800,
            gray: vec![255; 800 * 800],
            scale: 2.,
            words: vec![
                word("Name", 235., 98., 285., 112.),
                word("Amount", 415., 98., 475., 112.),
                word("Member", 30., 124., 82., 138.),
                word("1", 87., 124., 95., 138.),
                word("Member", 30., 204., 82., 218.),
                word("2", 87., 204., 95., 218.),
                word("Member", 30., 284., 82., 298.),
                word("3", 87., 284., 95., 298.),
            ],
            vectors: vec![
                rect(220., 120., 350., 142.),
                rect(400., 120., 530., 142.),
                rect(220., 200., 350., 222.),
                rect(400., 200., 530., 222.),
                rect(220., 280., 350., 302.),
                rect(400., 280., 530., 302.),
            ],
            blanks: vec![],
            circles: vec![],
            blocked: vec![],
            name_prefix: "table".into(),
            supplement_ocr: false,
            scan_dominated: false,
        };
        let found = candidates(&input, &input.words);
        assert_eq!(found.len(), 6, "{found:#?}");
        let labels = found
            .iter()
            .map(|f| f.spec.label.as_str())
            .collect::<Vec<_>>();
        for expected in [
            "Member 1 · Name",
            "Member 1 · Amount",
            "Member 2 · Name",
            "Member 2 · Amount",
            "Member 3 · Name",
            "Member 3 · Amount",
        ] {
            assert!(labels.contains(&expected), "missing {expected}: {labels:?}");
        }
        assert_eq!(found[0].spec.name, "p1_member_1_name");
        assert!(
            found.iter().all(|f| f.spec.kind == FieldKind::Text),
            "a table header word must not set a type: {found:#?}"
        );
    }
    #[test]
    fn large_closed_boxes_and_table_cells_are_multiline() {
        let rect = |left, top, right, bottom| TextRect {
            left,
            top,
            right,
            bottom,
        };
        let word = |text: &str, left, top, right, bottom| Word {
            text: text.into(),
            rect: rect(left, top, right, bottom),
            confidence: 1.,
        };
        let mut input = PageInput {
            page: 0,
            width: 800,
            height: 800,
            gray: vec![255; 800 * 800],
            scale: 1.,
            words: vec![word("Notes", 150., 80., 210., 94.)],
            vectors: vec![rect(100., 100., 340., 190.)],
            blanks: vec![],
            circles: vec![],
            blocked: vec![],
            name_prefix: "large-box".into(),
            supplement_ocr: false,
            scan_dominated: false,
        };
        let found = candidates(&input, &input.words);
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].spec.label, "Notes");
        assert_eq!(found[0].spec.kind, FieldKind::Multiline);

        // The same frame with body text is a page section, not an answer box.
        input.words = vec![
            word("Notes", 150., 80., 210., 94.),
            word("Body", 120., 130., 160., 144.),
        ];
        assert!(
            candidates(&input, &input.words).is_empty(),
            "a large frame with body text is not empty"
        );

        input.words = vec![
            word("Description", 235., 80., 320., 94.),
            word("Member", 30., 140., 82., 154.),
            word("1", 87., 140., 95., 154.),
            word("Member", 30., 230., 82., 244.),
            word("2", 87., 230., 95., 244.),
            word("Member", 30., 320., 82., 334.),
            word("3", 87., 320., 95., 334.),
        ];
        input.vectors = vec![
            rect(220., 120., 400., 170.),
            rect(220., 210., 400., 260.),
            rect(220., 300., 400., 350.),
        ];
        let found = candidates(&input, &input.words);
        assert_eq!(found.len(), 3, "{found:?}");
        assert!(found.iter().all(|f| f.spec.kind == FieldKind::Multiline));
        assert!(
            found
                .iter()
                .any(|f| f.spec.label == "Member 1 · Description")
        );
        assert!(
            found
                .iter()
                .any(|f| f.spec.label == "Member 3 · Description")
        );

        // A single tall cell can still be a field when the row label is
        // vertically centered and the table has no repeated row.
        input.words = vec![
            word("Description", 235., 80., 320., 94.),
            word("Member", 30., 140., 82., 154.),
            word("1", 87., 140., 95., 154.),
        ];
        input.vectors = vec![rect(220., 120., 400., 170.)];
        let found = candidates(&input, &input.words);
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].spec.kind, FieldKind::Multiline);
        assert_eq!(found[0].spec.label, "Member 1 · Description");

        input.words = vec![word("Date", 150., 80., 190., 94.)];
        input.vectors = vec![rect(100., 100., 340., 190.)];
        let found = candidates(&input, &input.words);
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(
            found[0].spec.kind,
            FieldKind::Multiline,
            "a tall box is multiline; its type comes from review"
        );

        input.words.clear();
        assert!(
            candidates(&input, &input.words).is_empty(),
            "an unlabelled large frame is not a field"
        );
    }

    #[test]
    fn a_large_raster_box_is_multiline() {
        let (width, height) = (600usize, 600usize);
        let mut gray = vec![255; width * height];
        for x in 200..=400 {
            gray[200 * width + x] = 0;
            gray[500 * width + x] = 0;
        }
        for y in 200..=500 {
            gray[y * width + 200] = 0;
            gray[y * width + 400] = 0;
        }
        let input = PageInput {
            page: 0,
            width: width as u32,
            height: height as u32,
            gray,
            scale: 2.,
            words: vec![Word {
                text: "Notes".into(),
                rect: TextRect {
                    left: 150.,
                    top: 80.,
                    right: 195.,
                    bottom: 94.,
                },
                confidence: 1.,
            }],
            vectors: vec![],
            blanks: vec![],
            circles: vec![],
            blocked: vec![],
            name_prefix: "large-scan".into(),
            supplement_ocr: false,
            scan_dominated: false,
        };
        let found = candidates(&input, &input.words);
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].spec.kind, FieldKind::Multiline);
        assert!((found[0].spec.rect.bottom - found[0].spec.rect.top) > 100.);
    }
    #[test]
    fn repeated_blocks_group_by_member_and_leave_unrelated_labels_alone() {
        let field = |label: &str, left: f32, top: f32, _widget: i32| DetectedField {
            spec: FieldSpec {
                page: 0,
                name: viewer_core::names::for_field(0, label, &[]),
                label: label.into(),
                kind: FieldKind::Text,
                rect: TextRect {
                    left,
                    top,
                    right: left + 100.,
                    bottom: top + 18.,
                },
                required: false,
                read_only: false,
                options: vec![],
                group: String::new(),
                review: false,
                date_format: "YYYY-MM-DD".into(),
                number_format: "1,234.56".into(),
                currency: String::new(),
                decimals: 2,
            },
            confidence: DetectionConfidence {
                score: 1.,
                origin: TextRect {
                    left,
                    top,
                    right: left + 100.,
                    bottom: top + 18.,
                },
            },
        };
        let mut found = Vec::new();
        for (index, top) in [100., 160., 220., 280.].into_iter().enumerate() {
            let widget = index as i32 * 4 + 1;
            found.push(field("Name", 80., top, widget));
            found.push(field("Percent", 300., top, widget + 1));
            found.push(field("X", 400., top, widget + 2));
            found.push(field("Address", 90., top + 20., widget + 3));
        }
        let member = Word {
            text: "Members".into(),
            rect: TextRect {
                left: 40.,
                top: 60.,
                right: 100.,
                bottom: 74.,
            },
            confidence: 1.,
        };
        group_repeated_sections(&mut found, &[member]);
        let labels = found
            .iter()
            .map(|f| f.spec.label.as_str())
            .collect::<Vec<_>>();
        for expected in [
            "Member 1 · Name",
            "Member 1 · Percent",
            "Member 1 · Address",
            "Member 4 · Percent",
        ] {
            assert!(labels.contains(&expected), "missing {expected}: {labels:?}");
        }
        assert_eq!(found[0].spec.name, "p1_member_1_name");

        // Four labels at unrelated heights are not a repeated member row.
        let mut unrelated = (0..4)
            .map(|index| field("Printed Name", 56., 200. + index as f32 * 20., index))
            .collect::<Vec<_>>();
        group_repeated_sections(&mut unrelated, &[]);
        assert!(
            unrelated.iter().all(|f| f.spec.label == "Printed Name"),
            "{unrelated:#?}"
        );
    }
    #[test]
    fn detected_names_avoid_existing_fields_and_clear_radio_groups() {
        let field = |name: &str, label: &str, kind: FieldKind, group: &str| DetectedField {
            spec: FieldSpec {
                page: 0,
                name: name.into(),
                label: label.into(),
                kind,
                rect: TextRect {
                    left: 0.,
                    top: 0.,
                    right: 10.,
                    bottom: 10.,
                },
                required: false,
                read_only: false,
                options: vec![],
                group: group.into(),
                review: false,
                date_format: "YYYY-MM-DD".into(),
                number_format: "1,234.56".into(),
                currency: String::new(),
                decimals: 2,
            },
            confidence: DetectionConfidence {
                score: 1.,
                origin: TextRect {
                    left: 0.,
                    top: 0.,
                    right: 10.,
                    bottom: 10.,
                },
            },
        };
        let mut found = vec![
            field("p1_name", "Name", FieldKind::Text, ""),
            field("p1_choice", "Male", FieldKind::Radio, "old_group"),
            field("p1_choice", "Female", FieldKind::Radio, "old_group"),
        ];
        let mut used = vec!["p1_name".to_string()];
        clear_names(&mut found, &mut used);
        assert_eq!(found[0].spec.name, "p1_name_2");
        assert_eq!(found[1].spec.group, "p1_male");
        assert_eq!(found[2].spec.group, "p1_male");
        assert_eq!(found[1].spec.name, "p1_choice");
        assert_eq!(found[2].spec.name, "p1_choice_2");
    }
    #[test]
    fn scan_checkbox_limits_extend_only_with_label_evidence() {
        let shape = |w: f32, h: f32, native| Shape {
            rect: TextRect {
                left: 0.,
                top: 0.,
                right: w,
                bottom: h,
            },
            closed: true,
            round: false,
            native,
            blank: None,
            filled: false,
        };
        assert!(!checkbox_candidate(shape(6., 6., false), 6., 6.));
        assert!(checkbox_extended_candidate(shape(6., 6., false), 6., 6.));
        assert!(!checkbox_candidate(shape(8., 5., false), 8., 5.));
        assert!(checkbox_candidate(shape(8., 8., false), 8., 8.));
        assert!(checkbox_candidate(shape(12., 12., false), 12., 12.));
        assert!(checkbox_candidate(shape(6., 6., true), 6., 6.));
        assert!(checkbox_extended_candidate(
            shape(23., 23., false),
            23.,
            23.
        ));
        assert!(checkbox_extended_candidate(
            shape(30., 30., false),
            30.,
            30.
        ));
        assert!(!checkbox_extended_candidate(
            shape(37., 37., false),
            37.,
            37.
        ));
        let blank = Shape {
            blank: Some(0.),
            ..shape(12., 12., true)
        };
        assert!(!checkbox_candidate(blank, 12., 12.));
        assert!(!checkbox_extended_candidate(blank, 12., 12.));
    }
    #[test]
    fn a_heading_never_sets_the_field_type() {
        let r = TextRect {
            left: 120.,
            top: 160.,
            right: 280.,
            bottom: 182.,
        };
        let word = |text: &str, left: f32, top: f32, right: f32, bottom: f32| Word {
            text: text.into(),
            rect: TextRect {
                left,
                top,
                right,
                bottom,
            },
            confidence: 1.,
        };
        let input = PageInput {
            page: 0,
            width: 400,
            height: 300,
            gray: vec![255; 400 * 300],
            scale: 1.,
            words: vec![
                word("Total amount due", 40., 60., 220., 76.),
                word("as follows", 40., 142., 130., 154.),
            ],
            vectors: vec![r],
            blanks: vec![],
            circles: vec![],
            blocked: vec![],
            name_prefix: "test".into(),
            supplement_ocr: false,
            scan_dominated: false,
        };
        let found = candidates(&input, &input.words);
        assert_eq!(found.len(), 1, "{found:#?}");
        assert_eq!(found[0].spec.label, "Total amount due");
        assert_eq!(
            found[0].spec.kind,
            FieldKind::Text,
            "a heading must not set the type"
        );
        assert!(found[0].spec.review, "a weak caption still needs review");
    }

    #[test]
    fn a_bare_section_marker_names_an_amount_blank() {
        let word = |text: &str, left: f32, top: f32, right: f32, bottom: f32| Word {
            text: text.into(),
            rect: TextRect {
                left,
                top,
                right,
                bottom,
            },
            confidence: 1.,
        };
        let input = PageInput {
            page: 0,
            width: 400,
            height: 300,
            gray: vec![255; 400 * 300],
            scale: 1.,
            words: vec![
                word("EXHIBIT 1", 40., 60., 140., 76.),
                word("$", 40., 146., 50., 158.),
            ],
            vectors: vec![TextRect {
                left: 120.,
                top: 160.,
                right: 280.,
                bottom: 182.,
            }],
            blanks: vec![],
            circles: vec![],
            blocked: vec![],
            name_prefix: "test".into(),
            supplement_ocr: false,
            scan_dominated: false,
        };
        let found = candidates(&input, &input.words);
        assert_eq!(found.len(), 1, "{found:#?}");
        assert_eq!(found[0].spec.label, "EXHIBIT 1 — Amount");
        assert_eq!(found[0].spec.kind, FieldKind::Number);
        assert!(found[0].spec.review, "a bare section marker needs review");
    }

    #[test]
    fn a_bare_marker_does_not_hide_a_descriptive_heading() {
        let field = TextRect {
            left: 120.,
            top: 300.,
            right: 280.,
            bottom: 322.,
        };
        let input = test_input(
            vec![
                test_word("Payment details", 40., 50., 180., 64.),
                test_word("EXHIBIT XI", 40., 250., 140., 266.),
                test_word("as follows", 40., 282., 130., 294.),
            ],
            vec![field],
        );
        let found = candidates(&input, &input.words);
        assert_eq!(found.len(), 1, "{found:#?}");
        assert_eq!(found[0].spec.label, "Payment details");
        assert_eq!(found[0].spec.kind, FieldKind::Text);
        assert!(found[0].spec.review);
    }

    #[test]
    fn a_long_roman_bare_marker_is_not_a_field_name() {
        let field = TextRect {
            left: 120.,
            top: 300.,
            right: 280.,
            bottom: 322.,
        };
        let input = test_input(
            vec![
                test_word("EXHIBIT XIII", 40., 250., 140., 266.),
                test_word("as follows", 40., 282., 130., 294.),
            ],
            vec![field],
        );
        let found = candidates(&input, &input.words);
        assert_eq!(found.len(), 1, "{found:#?}");
        assert_eq!(found[0].spec.label, "as follows");
        assert!(found[0].spec.review);
    }

    #[test]
    fn two_row_tables_need_two_columns_and_distinct_row_labels() {
        let rect = |left, top, right, bottom| TextRect {
            left,
            top,
            right,
            bottom,
        };
        let word = |text: &str, left, top, right, bottom| Word {
            text: text.into(),
            rect: rect(left, top, right, bottom),
            confidence: 1.,
        };
        let mut input = PageInput {
            page: 0,
            width: 800,
            height: 800,
            gray: vec![255; 800 * 800],
            scale: 2.,
            words: vec![
                word("Name", 235., 98., 285., 112.),
                word("Notes", 415., 98., 475., 112.),
                word("Member", 30., 124., 82., 138.),
                word("1", 87., 124., 95., 138.),
                word("Member", 30., 204., 82., 218.),
                word("2", 87., 204., 95., 218.),
            ],
            vectors: vec![
                rect(220., 120., 350., 142.),
                rect(400., 120., 530., 142.),
                rect(220., 200., 350., 222.),
                rect(400., 200., 530., 222.),
            ],
            blanks: vec![],
            circles: vec![],
            blocked: vec![],
            name_prefix: "two-row".into(),
            supplement_ocr: false,
            scan_dominated: false,
        };
        let found = candidates(&input, &input.words);
        assert_eq!(found.len(), 4, "{found:#?}");
        for expected in [
            "Member 1 · Name",
            "Member 1 · Notes",
            "Member 2 · Name",
            "Member 2 · Notes",
        ] {
            assert!(
                found.iter().any(|f| f.spec.label == expected),
                "missing {expected}: {found:#?}"
            );
        }

        // A one-column table groups when its rows are a numbered run.
        input.vectors = vec![rect(220., 120., 350., 142.), rect(220., 200., 350., 222.)];
        let found = candidates(&input, &input.words);
        assert_eq!(found.len(), 2, "{found:#?}");
        assert!(
            found.iter().any(|f| f.spec.label == "Member 1 · Name"),
            "a numbered one-column table must group: {found:#?}"
        );
        assert!(
            found.iter().any(|f| f.spec.label == "Member 2 · Name"),
            "a numbered one-column table must group: {found:#?}"
        );

        // Labels without that numbered pattern are an ordinary answer block.
        input.words = vec![
            word("Name", 235., 98., 285., 112.),
            word("Home", 30., 124., 82., 138.),
            word("Work", 30., 204., 82., 218.),
        ];
        let found = candidates(&input, &input.words);
        assert_eq!(found.len(), 2, "{found:#?}");
        assert!(
            found
                .iter()
                .all(|f| viewer_core::sections::split(&f.spec.label).is_none()),
            "an ordinary answer block must stay ungrouped: {found:#?}"
        );
    }

    fn raster_input(words: Vec<Word>) -> PageInput {
        PageInput {
            page: 0,
            width: 1600,
            height: 1440,
            gray: vec![255; 1600 * 1440],
            scale: 4.,
            words,
            vectors: vec![],
            blanks: vec![],
            circles: vec![],
            blocked: vec![],
            name_prefix: "raster".into(),
            supplement_ocr: false,
            scan_dominated: false,
        }
    }

    /// Paint one rectangle, in page points, black into the gray raster.
    fn paint(input: &mut PageInput, left: f32, top: f32, right: f32, bottom: f32) {
        let width = input.width as usize;
        let x0 = (left * input.scale).max(0.) as usize;
        let y0 = (top * input.scale).max(0.) as usize;
        let x1 = ((right * input.scale) as usize).min(input.width as usize);
        let y1 = ((bottom * input.scale) as usize).min(input.height as usize);
        for y in y0..y1 {
            for x in x0..x1 {
                input.gray[y * width + x] = 0;
            }
        }
    }

    /// Paint a checkbox-sized square outline with a one-point stroke.
    fn paint_box_outline(input: &mut PageInput, left: f32, top: f32, size: f32) {
        let right = left + size;
        let bottom = top + size;
        paint(input, left, top, right, top + 1.);
        paint(input, left, bottom - 1., right, bottom);
        paint(input, left, top, left + 1., bottom);
        paint(input, right - 1., top, right, bottom);
    }

    fn overlapping(shape: &Shape, left: f32, top: f32, right: f32, bottom: f32) -> bool {
        let r = shape.rect;
        r.left < right && r.right > left && r.top < bottom && r.bottom > top
    }

    #[test]
    fn dense_interior_box_edges_do_not_pair_into_a_hollow_control() {
        let mut input = raster_input(vec![]);
        // A printed empty checkbox pairs its edges and is detected.
        paint_box_outline(&mut input, 40., 100., 12.);
        // Ornament ink: the same continuous square edges around a solid
        // interior. Dense artwork is not a control however box-like its
        // outline is.
        paint_box_outline(&mut input, 100., 100., 12.);
        paint(&mut input, 101., 101., 111., 111.);
        let shapes = raster_shapes(&input);
        assert!(
            shapes
                .iter()
                .any(|s| overlapping(s, 40., 100., 52., 112.) && s.closed && !s.round && !s.filled),
            "the empty checkbox must still be detected: {shapes:#?}"
        );
        assert!(
            !shapes
                .iter()
                .any(|s| overlapping(s, 100., 100., 112., 112.) && !s.filled),
            "the dense ornament must not pair into a hollow control: {shapes:#?}"
        );
    }

    #[test]
    fn text_ink_is_masked_before_raster_shape_detection() {
        let mut input = raster_input(vec![]);
        paint_box_outline(&mut input, 40., 100., 12.);
        let bare = raster_shapes(&input);
        assert!(
            bare.iter()
                .any(|s| overlapping(s, 40., 100., 52., 112.) && s.closed),
            "control: the unmasked outline must be detected: {bare:#?}"
        );
        // The same ink sitting under a word is printed text, not a control:
        // letter fragments straddling a line gap must not become boxes.
        input.words = vec![test_word("the", 38., 96., 60., 114.)];
        let masked = raster_shapes(&input);
        assert!(
            !masked.iter().any(|s| overlapping(s, 40., 100., 52., 112.)),
            "ink under a word rect must be masked out: {masked:#?}"
        );
    }

    #[test]
    fn symbol_only_tokens_are_not_masked() {
        let mut input = raster_input(vec![]);
        paint_box_outline(&mut input, 40., 100., 12.);
        // A scanned or bitmap control can sit under a symbol-only token (OCR
        // often reads a box as "[]"). Blanking that token would erase the
        // control itself; only alphanumeric words carry letterform ink.
        input.words = vec![test_word("[]", 38., 96., 54., 114.)];
        let shapes = raster_shapes(&input);
        assert!(
            shapes
                .iter()
                .any(|s| overlapping(s, 40., 100., 52., 112.) && s.closed),
            "a symbol-only token must not mask the control beneath it: {shapes:#?}"
        );
    }

    #[test]
    fn scan_dominated_pages_are_not_masked() {
        let mut input = raster_input(vec![]);
        paint_box_outline(&mut input, 40., 100., 12.);
        input.scan_dominated = true;
        // The text layer of a scan is OCR output whose boxes are estimates;
        // even an alphanumeric word over the control must not erase it.
        input.words = vec![test_word("Yes", 38., 96., 60., 114.)];
        let shapes = raster_shapes(&input);
        assert!(
            shapes
                .iter()
                .any(|s| overlapping(s, 40., 100., 52., 112.) && s.closed),
            "scan pages skip the mask entirely: {shapes:#?}"
        );
    }

    #[test]
    fn tall_field_keeps_its_top_row_caption() {
        // A multiline Notes box with its caption beside the top line, and the
        // next row's label closer but a row down. Row separation must win over
        // horizontal proximity.
        let r = TextRect {
            left: 100.,
            top: 100.,
            right: 300.,
            bottom: 200.,
        };
        let words = vec![
            test_word("Notes", 20., 100., 60., 114.),
            test_word("Date", 65., 119., 95., 133.),
        ];
        let (text, _) = label(&words, r, false, false).expect("a caption");
        assert_eq!(text, "Notes");
    }
    #[test]
    fn union_area_counts_overlaps_once() {
        // The reviewer's example: three full-width bands on a 400x400 page
        // at y 0-100, 50-150 and 300-400 sum to 75% of the page but their
        // union is only 62.5%, so the page must not qualify as a scan.
        let bands = [
            TextRect {
                left: 0.,
                top: 0.,
                right: 400.,
                bottom: 100.,
            },
            TextRect {
                left: 0.,
                top: 50.,
                right: 400.,
                bottom: 150.,
            },
            TextRect {
                left: 0.,
                top: 300.,
                right: 400.,
                bottom: 400.,
            },
        ];
        let union = union_area(&bands);
        assert!(
            (union - 100_000.).abs() < 1.,
            "union of the three bands is 250x400: {union}"
        );
    }

    #[test]
    fn union_area_adds_up_disjoint_strips() {
        let strips = (0..8)
            .map(|index| TextRect {
                left: 0.,
                top: index as f32 * 60.,
                right: 440.,
                bottom: (index + 1) as f32 * 60.,
            })
            .collect::<Vec<_>>();
        let union = union_area(&strips);
        assert!(
            (union - 440. * 480.).abs() < 1.,
            "eight disjoint strips cover the whole page: {union}"
        );
    }

    #[test]
    fn union_area_of_empty_and_nested_rects() {
        assert_eq!(union_area(&[]), 0.);
        let nested = [
            TextRect {
                left: 0.,
                top: 0.,
                right: 100.,
                bottom: 100.,
            },
            TextRect {
                left: 10.,
                top: 10.,
                right: 50.,
                bottom: 50.,
            },
        ];
        let union = union_area(&nested);
        assert!(
            (union - 10_000.).abs() < 1.,
            "a nested rect adds nothing: {union}"
        );
    }
    #[test]
    fn union_area_skips_inverted_rects() {
        // The reviewer's scenario: full-width bands at y 0-20 and y 380-400
        // of a 400x400 page, plus what clamping an off-page image at
        // y -400..-350 produces — an inverted rectangle that must not count.
        let bands = [
            TextRect {
                left: 0.,
                top: 0.,
                right: 400.,
                bottom: 20.,
            },
            TextRect {
                left: 0.,
                top: 380.,
                right: 400.,
                bottom: 400.,
            },
            TextRect {
                left: 0.,
                top: 0.,
                right: 400.,
                bottom: -350.,
            },
        ];
        let union = union_area(&bands);
        assert!(
            (union - 16_000.).abs() < 1.,
            "only the two real bands cover anything: {union}"
        );
    }

    #[test]
    fn redundant_pieces_flags_only_the_repeat_of_a_duplicated_strip() {
        let strip = TextRect {
            left: 0.,
            top: 0.,
            right: 440.,
            bottom: 60.,
        };
        let next = TextRect {
            left: 0.,
            top: 60.,
            right: 440.,
            bottom: 120.,
        };
        let redundant = redundant_pieces(&[strip, strip, next]);
        assert_eq!(
            redundant,
            vec![false, true, false],
            "the first copy is scan content, the repeat is redundant"
        );
    }

    #[test]
    fn redundant_pieces_flags_an_overlay_inside_scan_coverage() {
        // A scan in two half-page tiles plus a full-width watermark band
        // pasted across the middle: the band is artwork, not scan content.
        let tiles = [
            TextRect {
                left: 0.,
                top: 0.,
                right: 440.,
                bottom: 310.,
            },
            TextRect {
                left: 0.,
                top: 310.,
                right: 440.,
                bottom: 620.,
            },
            TextRect {
                left: 0.,
                top: 200.,
                right: 440.,
                bottom: 260.,
            },
        ];
        let redundant = redundant_pieces(&tiles);
        assert_eq!(
            redundant,
            vec![false, false, true],
            "the watermark adds no coverage the tiles do not already have"
        );
    }

    #[test]
    fn redundant_pieces_flags_an_overlay_painted_before_the_scan() {
        // Stream order is not paint order. A watermark listed before the
        // tiles still adds coverage on the first pass, then the tiles cover
        // it, so the cleanup pass must flag it as artwork.
        let pieces = [
            TextRect {
                left: 0.,
                top: 200.,
                right: 440.,
                bottom: 260.,
            },
            TextRect {
                left: 0.,
                top: 0.,
                right: 440.,
                bottom: 310.,
            },
            TextRect {
                left: 0.,
                top: 310.,
                right: 440.,
                bottom: 620.,
            },
        ];
        let redundant = redundant_pieces(&pieces);
        assert_eq!(
            redundant,
            vec![true, false, false],
            "an overlay listed before the scan tiles is still artwork"
        );
    }

    #[test]
    fn redundant_pieces_keeps_a_unique_thin_strip() {
        // A full-height strip thinner than 1% of the page still owns its
        // band. Treating that unique coverage as redundant would block the
        // strip as artwork and hide every control inside it.
        let strips = [
            TextRect {
                left: 0.,
                top: 0.,
                right: 4.,
                bottom: 620.,
            },
            TextRect {
                left: 4.,
                top: 0.,
                right: 440.,
                bottom: 620.,
            },
        ];
        let redundant = redundant_pieces(&strips);
        assert_eq!(
            redundant,
            vec![false, false],
            "unique thin coverage is scan content: {redundant:?}"
        );
    }

    #[test]
    fn redundant_pieces_keeps_overlapping_scan_tiles() {
        // Scanner tiling artifacts overlap neighboring tiles slightly; each
        // still owns most of its band and must not be flagged.
        let tiles = [
            TextRect {
                left: 0.,
                top: 0.,
                right: 440.,
                bottom: 320.,
            },
            TextRect {
                left: 0.,
                top: 300.,
                right: 440.,
                bottom: 620.,
            },
        ];
        let redundant = redundant_pieces(&tiles);
        assert_eq!(redundant, vec![false, false]);
    }

    #[test]
    fn reprints_kept_scan_matches_a_duplicate_or_a_reassembled_band() {
        let strip = TextRect {
            left: 0.,
            top: 420.,
            right: 440.,
            bottom: 450.,
        };
        let next = TextRect {
            left: 0.,
            top: 390.,
            right: 440.,
            bottom: 420.,
        };
        let combined = TextRect {
            left: 0.,
            top: 390.,
            right: 440.,
            bottom: 450.,
        };
        let watermark = TextRect {
            left: 0.,
            top: 400.,
            right: 440.,
            bottom: 430.,
        };
        let kept = [strip, next];
        assert!(reprints_kept_scan(strip, &kept));
        assert!(
            reprints_kept_scan(combined, &kept),
            "two kept strips redrawn as one image are still scan content"
        );
        assert!(
            !reprints_kept_scan(watermark, &kept),
            "an overlay covered by the scan is not a reprint of the kept pieces"
        );
    }
}
