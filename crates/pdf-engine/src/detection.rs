//! Offline field recognition. Only owned pixels/text leave the coordinator.
use mupdf::{Colorspace, Matrix, TextPageFlags, drawing::DrawingItem, pdf::PdfDocument};
use std::{
    collections::VecDeque,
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
}

fn ocr_runtime() -> Result<OcrRuntime> {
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
        if !executable.is_file() || !tessdata.join("eng.traineddata").is_file() {
            return Err("Offline English OCR is unavailable. Use the complete portable package, or place fields manually.".into());
        }
        Ok(OcrRuntime {
            executable,
            tessdata: Some(tessdata),
        })
    }

    #[cfg(not(windows))]
    {
        let dir = configured_dir.unwrap_or(executable_dir);
        let tessdata = dir.join("tessdata");
        let tessdata = tessdata
            .join("eng.traineddata")
            .is_file()
            .then(|| dir.join("tessdata"));
        let packaged_executable = dir.join("tesseract");
        let executable = if packaged_executable.is_file() {
            packaged_executable
        } else {
            PathBuf::from("tesseract")
        };
        Ok(OcrRuntime {
            executable,
            tessdata,
        })
    }
}

#[derive(Clone, Debug)]
struct Word {
    text: String,
    rect: TextRect,
    confidence: f32,
}
struct PageInput {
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
}
type ActiveWorker = (Receiver<Result<Vec<DetectedField>>>, JoinHandle<()>);
pub(crate) struct Detection {
    pub document: u64,
    pub revision: u64,
    pub operation: u64,
    pub generation: u64,
    pub total: usize,
    pub processed: usize,
    pages: VecDeque<usize>,
    name_seed: u128,
    active: Option<ActiveWorker>,
    cancel: Arc<AtomicBool>,
    pub found: Vec<DetectedField>,
}
impl Drop for Detection {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Release);
        if let Some((_, handle)) = self.active.take() {
            let _ = handle.join();
        }
    }
}
impl Detection {
    pub fn new(
        document: u64,
        revision: u64,
        operation: u64,
        generation: u64,
        pages: Vec<usize>,
    ) -> Result<Self> {
        if pages.is_empty() || pages.len() > crate::constants::MAX_DETECTION_PAGES {
            return Err("Detect 1–100 pages per run; use page ranges for larger documents.".into());
        }
        Ok(Self {
            document,
            revision,
            operation,
            generation,
            total: pages.len(),
            processed: 0,
            pages: pages.into(),
            name_seed: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_err(err)?
                .as_nanos(),
            active: None,
            cancel: Arc::new(AtomicBool::new(false)),
            found: vec![],
        })
    }
    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Release);
    }
    pub fn advance(&mut self, doc: &PdfDocument) -> Result<bool> {
        if self.cancel.load(Ordering::Acquire) {
            return Err("Field detection cancelled; no fields were created.".into());
        }
        if let Some((receiver, _)) = &self.active {
            match receiver.try_recv() {
                Ok(result) => {
                    let (_, handle) = self.active.take().unwrap();
                    let _ = handle.join();
                    self.found.extend(result?);
                    self.processed += 1;
                    if self.found.len() > crate::constants::MAX_DETECTION_FIELDS {
                        return Err(
                            "Detection exceeded 2,000 fields; narrow the page range.".into()
                        );
                    }
                }
                Err(mpsc::TryRecvError::Empty) => return Ok(false),
                Err(_) => return Err("OCR worker stopped unexpectedly.".into()),
            }
        }
        if let Some(page) = self.pages.pop_front() {
            let input = snapshot(
                doc,
                page,
                format!("PDFree_Detected_{}_{}", self.name_seed, page + 1),
            )?;
            let (sender, receiver) = mpsc::sync_channel(1);
            let cancel = self.cancel.clone();
            let handle = thread::Builder::new()
                .name("pdf-form-recognition".into())
                .spawn(move || {
                    let result = recognize(input, &cancel);
                    let _ = sender.send(result);
                })
                .map_err(err)?;
            self.active = Some((receiver, handle));
            return Ok(false);
        }
        Ok(true)
    }
}
fn snapshot(doc: &PdfDocument, page: usize, name_prefix: String) -> Result<PageInput> {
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
    // small images from detection; a full-page image is a scan, whose
    // fields are exactly what raster detection exists to find.
    let page_area = bounds.width() * bounds.height();
    blocked.extend(images.into_iter().filter(|r| {
        let area = (r.right - r.left).max(0.) * (r.bottom - r.top).max(0.);
        area > 0. && area <= 0.20 * page_area
    }));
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
                    .map_err(err)?
                    .as_nanos()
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

fn ocr(input: &PageInput, factor: u32, psm: &str, cancel: &AtomicBool) -> Result<Vec<Word>> {
    let runtime = ocr_runtime()?;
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
            "eng",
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
    if checkbox
        && (-2. ..=crate::constants::CHECKBOX_RIGHT_MAX).contains(&right)
        && vertical < crate::constants::CHECKBOX_VERTICAL_TOLERANCE
    {
        Some(right + vertical * 2.)
    } else if (-3. ..=crate::constants::CHECKBOX_LEFT_MAX).contains(&left)
        && vertical < crate::constants::CHECKBOX_ABOVE_MAX
        && reaches_line
    {
        Some(left + vertical * 2.)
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
        .filter(|b| (b.top - baseline).abs() < crate::constants::DATE_PART_ROW_TOLERANCE)
        .collect::<Vec<_>>();
    row.sort_by(|a, b| a.left.total_cmp(&b.left));
    if row.len() != 3 {
        return None;
    }
    let index = row.iter().position(|b| {
        (b.left - r.left).abs() < crate::constants::DATE_PART_ROW_TOLERANCE
            && (b.right - r.right).abs() < crate::constants::DATE_PART_ROW_TOLERANCE
    })?;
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
    let day = word_after("day", row[0].right, crate::constants::DATE_PART_DAY_GAP);
    let of = word_before("of", row[1].left, crate::constants::DATE_PART_OF_GAP);
    let year = word_before("20", row[2].left, crate::constants::DATE_PART_YEAR_GAP)
        || word_before("19", row[2].left, crate::constants::DATE_PART_YEAR_GAP);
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
fn signature_caption(words: &[Word], r: TextRect) -> Option<(String, f32)> {
    // The line above a signature blank may be an unrelated date sentence.
    // Only a caption that says "Signature" types the blank as a signature.
    caption_below(words, r)
        .filter(|(text, _)| text.to_ascii_lowercase().contains("signature"))
        .map(|(text, _)| (text, 1.))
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
fn nearest_heading(words: &[Word], r: TextRect, page_height: f32) -> Option<String> {
    let mut above = words
        .iter()
        .filter(|w| {
            w.rect.bottom <= r.top - crate::constants::HEADING_MIN_GAP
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
        if !(crate::constants::HEADING_MIN_GAP..=crate::constants::HEADING_MAX_GAP).contains(&gap)
            || top >= page_height - crate::constants::FOOTER_MARGIN
        {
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
        if rank > 2 {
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
    const MARKS: &[&str] = &[
        "article", "section", "part", "schedule", "exhibit", "appendix", "annex",
    ];
    let lower = text.to_ascii_lowercase();
    let tokens = lower
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>();
    if let Some(index) = tokens.iter().position(|word| MARKS.contains(word)) {
        let has_topic = tokens[index + 1..].iter().any(|word| {
            !word.chars().all(|c| c.is_ascii_digit())
                && !matches!(
                    *word,
                    "i" | "ii" | "iii" | "iv" | "v" | "vi" | "vii" | "viii" | "ix" | "x"
                )
                && !MARKS.contains(word)
        });
        if has_topic {
            return 0;
        }
        // A bare "EXHIBIT 1" is a section marker, not a field name.
        return 3;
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
fn word_blocks(word: &Word, r: TextRect, ignore_short_ocr: bool) -> bool {
    let touches = overlap(word.rect, r) > crate::constants::WORD_OVERLAP_THRESHOLD
        || overlap(r, word.rect) > crate::constants::WORD_OVERLAP_THRESHOLD;
    // An empty scanned checkbox often OCRs as a short token such as "[]_",
    // "(1)" or "to". Such a token is the box itself, not a value.
    let noise = ignore_short_ocr
        && word.text.chars().filter(|c| c.is_alphanumeric()).count()
            <= crate::constants::MAX_CHECKBOX_OCR_CHARS;
    touches && !noise
}
#[derive(Clone, Copy)]
struct Shape {
    rect: TextRect,
    closed: bool,
    round: bool,
    native: bool,
    // Baseline of a printed underscore blank, before the field rect expanded
    // upward. None means the shape is not a printed blank.
    blank: Option<f32>,
}
fn checkbox_candidate(shape: Shape, w: f32, h: f32) -> bool {
    let min = if shape.native {
        5.
    } else {
        crate::constants::MIN_RASTER_CHECKBOX_SIZE
    };
    shape.blank.is_none()
        && (w - h).abs() < 5.
        && (min..=22.).contains(&w)
        && (min..=22.).contains(&h)
}
fn raster_shapes(input: &PageInput) -> Vec<Shape> {
    // Downsample to ~150 DPI. Group horizontal runs; pair box edges only when
    // both vertical sides are present, so letters and table text are excluded.
    let factor = crate::constants::RASTER_DOWNSCALE_FACTOR;
    let w = (input.width / factor) as usize;
    let h = (input.height / factor) as usize;
    let scale = input.scale / factor as f32;
    let mut hist = [0usize; 256];
    for p in input.gray.iter().step_by(4) {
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
        input.gray[(y * factor as usize) * input.width as usize + x * factor as usize] < threshold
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
            if sides > 0.75
                && ((width >= crate::constants::SHAPE_WIDTH_RANGE.0 && height >= 10.)
                    || ((width - height).abs() < 4. && width <= 22.))
            {
                shapes.push(Shape {
                    rect: TextRect {
                        left: x1 as f32 / scale,
                        top: y as f32 / scale,
                        right: x2 as f32 / scale,
                        bottom: bottom as f32 / scale,
                    },
                    closed: true,
                    round: false,
                    native: false,
                    blank: None,
                });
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
            shapes.push(Shape {
                rect: TextRect {
                    left: x1 as f32 / scale,
                    top: (y as f32 / scale - 18.).max(0.),
                    right: x2 as f32 / scale,
                    bottom: (y as f32 / scale - 1.).max(3.),
                },
                closed: false,
                round: false,
                native: false,
                blank: None,
            });
        }
    }
    // Round isolated outlines require explicit grouping text before becoming
    // radio fields. OCR occupancy rejects letters and existing printed marks.
    let mut visited = vec![false; w * h];
    let limit = (crate::constants::ROUND_LIMIT_FACTOR * scale) as usize;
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
            if cw > limit
                || ch > limit
                || cw < (crate::constants::MIN_ROUND_DIMENSION * scale) as usize
                || ch < (crate::constants::MIN_ROUND_DIMENSION * scale) as usize
                || cw.abs_diff(ch) > crate::constants::MAX_CORNER_DIFF
            {
                continue;
            }
            let corners = [(l, t), (r, t), (l, b), (r, b)]
                .iter()
                .filter(|(xx, yy)| dark(*xx, *yy))
                .count();
            if corners == 0
                && !dark((l + r) / 2, (t + b) / 2)
                && count * 100 / (cw * ch) < crate::constants::MIN_FILL_RATIO
            {
                shapes.push(Shape {
                    rect: TextRect {
                        left: l as f32 / scale,
                        top: t as f32 / scale,
                        right: (r + 1) as f32 / scale,
                        bottom: (b + 1) as f32 / scale,
                    },
                    closed: true,
                    round: true,
                    native: false,
                    blank: None,
                });
            }
        }
    }
    shapes
}
type HashSetLocal = std::collections::HashSet<usize>;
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
    }));
    rects.extend(input.circles.iter().map(|r| Shape {
        rect: *r,
        closed: true,
        round: true,
        native: true,
        blank: None,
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
        let check = checkbox_candidate(shape, w, h);
        let min_width = if shape.blank.is_some() { 18. } else { 35. };
        let sized = (min_width..=500.).contains(&w) && (9. ..=65.).contains(&h);
        if !check && !sized {
            continue;
        }
        if input.blocked.iter().any(|b| {
            overlap(r, *b) > crate::constants::BLOCKED_OVERLAP_THRESHOLD
                || overlap(*b, r) > crate::constants::BLOCKED_OVERLAP_REVERSE_THRESHOLD
        }) || found.iter().any(|f| {
            overlap(r, f.spec.rect) > crate::constants::FOUND_OVERLAP_THRESHOLD
                || overlap(f.spec.rect, r) > crate::constants::FOUND_OVERLAP_THRESHOLD
        }) {
            continue;
        }
        if words
            .iter()
            .any(|word| word_blocks(word, r, check && !shape.native))
        {
            continue;
        }
        let line = !shape.closed && shape.blank.is_none();
        let nearest_label = label(words, r, check, line);
        let nearby = if line
            && nearest_label
                .as_ref()
                .is_none_or(|(label, _)| !has_useful_label(label))
        {
            nearby_useful_word(words, r, check, line).or(nearest_label)
        } else {
            nearest_label
        };
        // A word printed on the blank's own line, to its left, is its caption.
        // A caption below is only used when the line has none.
        let same_line_caption = words.iter().any(|word| {
            r.left - word.rect.right >= -3.
                && r.left - word.rect.right <= crate::constants::DIRECT_LABEL_LEFT_MAX
                && (word.rect.top - r.top).abs() < crate::constants::DIRECT_LABEL_VERTICAL_TOLERANCE
        });
        let caption = if shape.blank.is_some() {
            signature_caption(words, r)
        } else {
            None
        };
        // A short caption under a printed blank names it. This keeps the
        // printed-name line under a signature caption from inheriting that
        // caption from the line above.
        let below = if shape.blank.is_some() && !same_line_caption {
            caption_below(words, r)
                .filter(|(_, width)| *width <= crate::constants::BELOW_CAPTION_MAX_WIDTH)
                .map(|(text, _)| (text, 1.))
        } else {
            None
        };
        // A certification date row can sit under a signature sentence. Its
        // explicit date parts take precedence over that sentence caption.
        let date_part = shape
            .blank
            .and_then(|baseline| certification_date_label(words, r, baseline, &input.blanks));
        let labeled =
            date_part.is_some() || caption.is_some() || below.is_some() || nearby.is_some();
        let (label, ocr_conf) = date_part
            .map(|label| (label.to_string(), 1.))
            .or(caption)
            .or(below)
            .or_else(|| nearby.clone())
            .unwrap_or(("Field".into(), 0.4));
        // A prose or generic caption needs a name from its section. Keep a
        // real blank even when its caption is prose if a heading can name it.
        let weak = viewer_core::label::is_weak(&label);
        let heading = if weak {
            nearest_heading(words, r, page_height)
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
        let useful_label = has_useful_label(&lower);
        if shape.blank.is_none()
            && ((grid && !check && (!useful_label || !same_line_caption))
                || (!shape.closed && !useful_label))
        {
            continue;
        }
        let tokens = lower
            .split(|c: char| !c.is_ascii_alphanumeric())
            .collect::<Vec<_>>();
        let group = if check && shape.round {
            words
                .iter()
                .filter(|word| {
                    let header = word.text.to_ascii_lowercase();
                    (header.contains("select one")
                        || header.contains("choose one")
                        || ((header == "select" || header == "choose")
                            && words.iter().any(|next| {
                                next.text.eq_ignore_ascii_case("one")
                                    && (next.rect.top - word.rect.top).abs()
                                        < crate::constants::RADIO_GROUP_TOP_DIFF
                                    && next.rect.left >= word.rect.right
                                    && next.rect.left - word.rect.right
                                        < crate::constants::RADIO_GROUP_LEFT_MAX
                            })))
                        && word.rect.bottom <= r.top + crate::constants::RADIO_GROUP_TOP_DIFF
                        && r.top - word.rect.bottom < crate::constants::RADIO_GROUP_TOP_MAX
                })
                .min_by(|a, b| (r.top - a.rect.bottom).total_cmp(&(r.top - b.rect.bottom)))
                .map(|word| {
                    format!(
                        "{}_group_{}",
                        input.name_prefix,
                        word.rect.top.round() as i32
                    )
                })
        } else {
            None
        };
        // An isolated round outline is not enough evidence for a form control.
        // In particular, letters in short words must not become checkboxes.
        if shape.round && group.is_none() {
            continue;
        }
        let kind = if date_part.is_some() {
            // A date split into day, month, and year parts is text, not a
            // full date with one format.
            FieldKind::Text
        } else if group.is_some() {
            FieldKind::Radio
        } else if check {
            FieldKind::Checkbox
        } else if lower.contains("signature")
            || lower.contains("signed by")
            || (shape.blank.is_some() && lower.trim() == "x")
        {
            FieldKind::VisualSignature
        } else if lower.contains("date")
            || tokens.contains(&"dob")
            || lower.contains("birth")
            || lower.contains("born on")
        {
            FieldKind::Date
        } else if ["amount", "quantity", "price", "total", "age"]
            .iter()
            .any(|s| tokens.contains(s))
            || lower.contains("number of")
        {
            FieldKind::Number
        } else {
            FieldKind::Text
        };
        let (label, kind) = if weak {
            let kind = viewer_core::label::suggested_kind(&label, heading.as_deref(), kind);
            let label = viewer_core::label::suggestion(&label, heading.as_deref()).unwrap_or(label);
            (label, kind)
        } else {
            (label, kind)
        };
        let mut score = if labeled {
            crate::constants::SCORE_WITH_LABEL
                + crate::constants::SCORE_OCR_WEIGHT * ocr_conf.max(0.)
        } else {
            crate::constants::SCORE_WITHOUT_LABEL
        };
        if !shape.closed && shape.blank.is_none() && (!shape.native || w < 90.) {
            score = score.min(crate::constants::SCORE_MAX_UNCLOSED);
        }
        let spec = FieldSpec {
            page: input.page,
            name: format!("{}_{}", input.name_prefix, found.len() + 1),
            label,
            kind,
            rect: r,
            required: false,
            read_only: false,
            options: vec![],
            group: group.unwrap_or_default(),
            review: weak || score < crate::constants::REVIEW_THRESHOLD,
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
    found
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
        },
        (left as f32 / input.scale, top as f32 / input.scale),
    )
}
fn recognize(mut input: PageInput, cancel: &AtomicBool) -> Result<Vec<DetectedField>> {
    let angle = deskew(&mut input, cancel)?;
    let words = if input.words.is_empty() {
        ocr(
            &input,
            crate::constants::OCR_FACTOR_PRIMARY,
            crate::constants::OCR_PSM_PRIMARY,
            cancel,
        )?
    } else {
        input.words.clone()
    };
    let mut found = candidates(&input, &words);
    // The OCR recheck only refines uncertain fields. When the page already
    // has digital text, unavailable OCR must not discard first-pass fields.
    let recheck = if found.iter().any(|f| f.spec.review) {
        let (crop, offset) = recheck_crop(&input, &found);
        match ocr(
            &crop,
            crate::constants::OCR_FACTOR_SECONDARY,
            crate::constants::OCR_PSM_SECONDARY,
            cancel,
        ) {
            Ok(second) => Some((second, offset)),
            Err(error) if input.words.is_empty() => return Err(error),
            Err(_) => None,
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
                field.spec.label = rechecked.spec.label.clone();
                field.spec.kind = rechecked.spec.kind;
                field.confidence.score = rechecked.confidence.score;
                // A field that needed a check keeps that mark; only the review
                // flow clears it. A better OCR pass may add a review, not remove one.
                field.spec.review = field.spec.review || rechecked.spec.review;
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
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;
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
        };
        let result = candidates(&input, &input.words);
        assert_eq!(result.len(), 1);
        assert_eq!(result[0].spec.kind, FieldKind::Date);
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
        };

        let found = candidates(&input, &input.words);
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].spec.kind, FieldKind::Number);
        assert_eq!(found[0].spec.label, "Quantity");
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
    fn signature_caption_below_a_blank_names_it() {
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
        let input = PageInput {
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
        };
        let found = candidates(&input, &input.words);
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].spec.kind, FieldKind::VisualSignature);
        assert_eq!(found[0].spec.label, "Signature of Member");
        assert!(!found[0].spec.review);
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
        };
        let found = candidates(&input, &input.words);
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].spec.label, "Quantity");
        assert_eq!(found[0].spec.kind, FieldKind::Number);

        input.words.retain(|w| w.text != "Quantity:");
        let found = candidates(&input, &input.words);
        assert!(
            found.is_empty(),
            "a header alone must not label a line: {found:?}"
        );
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
    fn radio_groups_require_multiple_round_controls_and_explicit_grouping() {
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
        assert!(candidates(&input, &words).is_empty());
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
        };
        let found = candidates(&input, &input.words);
        assert_eq!(found.len(), 1, "{found:#?}");
        assert_eq!(found[0].spec.label, "ARTICLE 2 — PARTIES");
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
        };
        let found = candidates(&input, &input.words);
        assert_eq!(found.len(), 1, "{found:#?}");
        assert_eq!(found[0].spec.label, "Payment details");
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
        let long = Word {
            text: "Yes".into(),
            rect: r,
            confidence: 0.9,
        };
        assert!(word_blocks(&long, r, true));
        assert!(word_blocks(&short, r, false));
    }
}
