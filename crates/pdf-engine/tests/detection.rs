use mupdf::{Buffer, Colorspace, Image, Matrix, pdf::PdfDocument};
use pdf_engine::{EditCommand, Engine, Event};
use std::{
    path::{Path, PathBuf},
    time::Duration,
};

fn sample(scanned: bool) -> PathBuf {
    sample_named(scanned, "")
}
fn sample_named(scanned: bool, suffix: &str) -> PathBuf {
    sample_with(
        scanned,
        suffix,
        "BT /F1 12 Tf 20 242 Td (Name:) Tj 0 -60 Td (Date:) Tj ET 0.8 w 100 230 220 26 re S 100 170 220 26 re S",
    )
}
fn spanish_sample() -> PathBuf {
    sample_with(
        true,
        "spanish",
        "BT /F1 24 Tf 20 242 Td (Nombre:) Tj 0 -90 Td (Tel\\351fono:) Tj ET 0.8 w 130 230 230 30 re S 130 140 230 30 re S",
    )
}
fn sample_with(scanned: bool, suffix: &str, content: &str) -> PathBuf {
    let mut doc = PdfDocument::new();
    doc.new_page((400., 300.)).unwrap();
    let font = doc
        .new_object_from_str(
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>",
        )
        .unwrap();
    let font = doc.add_object(&font).unwrap();
    let mut fonts = doc.new_dict().unwrap();
    fonts.dict_put("F1", font).unwrap();
    let mut resources = doc.new_dict().unwrap();
    resources.dict_put("Font", fonts).unwrap();
    let stream = doc
        .add_stream(
            &Buffer::from_bytes(content.as_bytes()).unwrap(),
            None,
            false,
        )
        .unwrap();
    let mut p = doc.find_page(0).unwrap();
    p.dict_put("Resources", resources).unwrap();
    p.dict_put("Contents", stream).unwrap();
    if scanned {
        let pix = doc
            .load_page(0)
            .unwrap()
            .to_pixmap(
                &Matrix::new_scale(3., 3.),
                &Colorspace::device_rgb(),
                false,
                false,
            )
            .unwrap();
        let image = Image::from_pixmap(&pix).unwrap();
        let mut scan = PdfDocument::new();
        scan.new_page((400., 300.)).unwrap();
        let image = scan.add_image(&image).unwrap();
        let mut x = scan.new_dict().unwrap();
        x.dict_put("Scan", image).unwrap();
        let mut res = scan.new_dict().unwrap();
        res.dict_put("XObject", x).unwrap();
        let stream = scan
            .add_stream(
                &Buffer::from_bytes(b"q 400 0 0 300 0 0 cm /Scan Do Q").unwrap(),
                None,
                false,
            )
            .unwrap();
        let mut p = scan.find_page(0).unwrap();
        p.dict_put("Resources", res).unwrap();
        p.dict_put("Contents", stream).unwrap();
        doc = scan;
    }
    static NEXT_SAMPLE_ID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let sample_id = NEXT_SAMPLE_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let timestamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let name = format!(
        "pdfree-detect-{}-{scanned}-{timestamp}-{sample_id}-{suffix}.pdf",
        std::process::id()
    );
    let p = std::env::temp_dir().join(name);
    assert!(!p.exists());
    doc.save(p.to_str().unwrap()).unwrap();
    p
}
fn remove_temp_pdf(path: PathBuf) {
    let mut last_error = None;
    for _ in 0..40 {
        match std::fs::remove_file(&path) {
            Ok(()) => return,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return,
            Err(error)
                if error.kind() == std::io::ErrorKind::PermissionDenied
                    || error.raw_os_error() == Some(32) =>
            {
                last_error = Some(error);
                std::thread::sleep(Duration::from_millis(25));
            }
            Err(error) => panic!("could not remove test PDF {}: {error}", path.display()),
        }
    }
    panic!(
        "could not remove test PDF {} after retries: {}",
        path.display(),
        last_error.unwrap()
    );
}
struct TempPdf(PathBuf);
impl Drop for TempPdf {
    fn drop(&mut self) {
        for _ in 0..40 {
            match std::fs::remove_file(&self.0) {
                Ok(()) => return,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => return,
                Err(error)
                    if error.kind() == std::io::ErrorKind::PermissionDenied
                        || error.raw_os_error() == Some(32) =>
                {
                    std::thread::sleep(Duration::from_millis(25));
                }
                Err(_) => return,
            }
        }
    }
}
struct TempDir(PathBuf);
impl Drop for TempDir {
    fn drop(&mut self) {
        for _ in 0..40 {
            match std::fs::remove_dir_all(&self.0) {
                Ok(()) => return,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => return,
                Err(error)
                    if error.kind() == std::io::ErrorKind::PermissionDenied
                        || error.raw_os_error() == Some(32) =>
                {
                    std::thread::sleep(Duration::from_millis(25));
                }
                Err(_) => return,
            }
        }
    }
}
fn run(scanned: bool) {
    let path = sample(scanned);
    let e = Engine::spawn(1);
    e.open(1, 1, path.clone());
    loop {
        if matches!(
            e.events.recv_timeout(Duration::from_secs(20)).unwrap(),
            Event::Opened { .. }
        ) {
            break;
        }
    }
    if scanned {
        assert!(e.detect_fields(1, 0, 99, 2, vec![0]));
        e.cancel_detection();
        loop {
            match e.events.recv_timeout(Duration::from_secs(60)).unwrap() {
                Event::FileError { operation: 99, .. } => break,
                Event::Changed { .. } => panic!("Cancellation installed fields"),
                _ => {}
            }
        }
    }
    assert!(e.detect_fields(1, 0, 1, 2, vec![0]));
    let mut revision = 0;
    let count = loop {
        match e.events.recv_timeout(Duration::from_secs(60)).unwrap() {
            Event::Changed { revision: r, .. } => revision = r,
            Event::DetectionDone { count: c, .. } => {
                break c;
            }
            Event::FileError { message, .. } => panic!("{message}"),
            _ => {}
        }
    };
    assert!(revision > 0);
    e.form_pages(1, revision, vec![0]);
    loop {
        if let Event::Forms { fields, .. } = e.events.recv_timeout(Duration::from_secs(20)).unwrap()
        {
            assert_eq!(
                count,
                2,
                "detected: {:?}",
                fields
                    .iter()
                    .map(|f| (&f.spec.label, f.spec.rect))
                    .collect::<Vec<_>>()
            );
            assert_eq!(fields.len(), 2);
            assert!(fields.iter().any(|f| f.spec.label == "Date"));
            assert!(
                fields
                    .iter()
                    .all(|f| f.spec.kind == viewer_core::FieldKind::Text),
                "captions must not set a type: {fields:?}"
            );
            break;
        }
    }
    assert!(e.detect_fields(1, revision, 2, 3, vec![0]));
    loop {
        match e.events.recv_timeout(Duration::from_secs(60)).unwrap() {
            Event::DetectionDone { count, .. } => {
                assert_eq!(count, 0, "repeat detection must preserve existing fields");
                break;
            }
            Event::FileError { message, .. } => panic!("{message}"),
            _ => {}
        }
    }
    drop(e);
    remove_temp_pdf(path);
}
#[test]
fn native_form_detection_creates_fields_as_one_revision() {
    run(false);
}
#[test]
fn spanish_scanned_form_finds_spanish_fields() {
    let path = spanish_sample();
    let _path = TempPdf(path.clone());
    let e = Engine::spawn(1);
    e.open(1, 1, path.clone());
    loop {
        if let Event::Opened { document: 1, .. } =
            e.events.recv_timeout(Duration::from_secs(20)).unwrap()
        {
            break;
        }
    }
    assert!(e.detect_fields_in(1, 0, 1, 2, vec![0], "spa"));
    let mut revision = 0;
    loop {
        match e.events.recv_timeout(Duration::from_secs(60)).unwrap() {
            Event::Changed { revision: r, .. } => revision = r,
            Event::DetectionDone { count, .. } => {
                assert_eq!(count, 2, "both Spanish fields must be found");
                break;
            }
            Event::FileError { message, .. } => panic!("{message}"),
            _ => {}
        }
    }
    assert!(revision > 0);
    e.form_pages(1, revision, vec![0]);
    loop {
        if let Event::Forms { fields, .. } = e.events.recv_timeout(Duration::from_secs(20)).unwrap()
        {
            assert_eq!(fields.len(), 2, "detected: {fields:?}");
            let expected = [
                (
                    true,
                    viewer_core::TextRect {
                        left: 130.,
                        top: 40.,
                        right: 360.,
                        bottom: 70.,
                    },
                ),
                (
                    false,
                    viewer_core::TextRect {
                        left: 130.,
                        top: 130.,
                        right: 360.,
                        bottom: 160.,
                    },
                ),
            ];
            for (is_name, rect) in expected {
                let field = fields
                    .iter()
                    .find(|field| {
                        let label = field.spec.label.to_lowercase();
                        if is_name {
                            label == "nombre"
                        } else {
                            label.starts_with("tel") && label.ends_with("fono")
                        }
                    })
                    .unwrap_or_else(|| panic!("missing Spanish field: {fields:?}"));
                // The 30-point boxes are above the 28-point multiline
                // threshold, so detection must keep both as text areas.
                assert_eq!(
                    field.spec.kind,
                    viewer_core::FieldKind::Multiline,
                    "{field:?}"
                );
                for (edge, got, want) in [
                    ("left", field.spec.rect.left, rect.left),
                    ("top", field.spec.rect.top, rect.top),
                    ("right", field.spec.rect.right, rect.right),
                    ("bottom", field.spec.rect.bottom, rect.bottom),
                ] {
                    assert!(
                        (got - want).abs() <= 1.5,
                        "Spanish field {edge} moved by {:.2} pt: {field:?}",
                        (got - want).abs()
                    );
                }
            }
            break;
        }
    }
    drop(e);
    remove_temp_pdf(path);
}
fn three_page_form() -> PathBuf {
    pages_form(3)
}
fn pages_form(pages: usize) -> PathBuf {
    let mut doc = PdfDocument::new();
    let font = doc
        .new_object_from_str(
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>",
        )
        .unwrap();
    let font = doc.add_object(&font).unwrap();
    for index in 0..pages {
        doc.new_page((400., 300.)).unwrap();
        let mut fonts = doc.new_dict().unwrap();
        fonts.dict_put("F1", font.clone()).unwrap();
        let mut resources = doc.new_dict().unwrap();
        resources.dict_put("Font", fonts).unwrap();
        let stream = doc
            .add_stream(
                &Buffer::from_bytes(
                    b"BT /F1 12 Tf 20 242 Td (Name:) Tj ET 0.8 w 100 230 220 26 re S",
                )
                .unwrap(),
                None,
                false,
            )
            .unwrap();
        let mut page = doc.find_page(index as i32).unwrap();
        page.dict_put("Resources", resources).unwrap();
        page.dict_put("Contents", stream).unwrap();
    }
    let path = std::env::temp_dir().join(format!(
        "pdfree-detect-parallel-{}-{}.pdf",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    doc.save(path.to_str().unwrap()).unwrap();
    path
}
#[test]
fn detection_processes_a_multi_page_form_in_one_run() {
    let path = three_page_form();
    let e = Engine::spawn(1);
    e.open(1, 1, path.clone());
    loop {
        if let Event::Opened { document: 1, .. } =
            e.events.recv_timeout(Duration::from_secs(20)).unwrap()
        {
            break;
        }
    }
    assert!(e.detect_fields(1, 0, 1, 2, vec![0, 1, 2]));
    loop {
        match e.events.recv_timeout(Duration::from_secs(60)).unwrap() {
            Event::DetectionDone {
                count,
                cached_pages,
                ..
            } => {
                assert_eq!(count, 3, "one field on each page");
                assert_eq!(cached_pages, 0);
                break;
            }
            Event::FileError { message, .. } => panic!("{message}"),
            _ => {}
        }
    }
    drop(e);
    remove_temp_pdf(path);
}
#[test]
fn detection_scans_more_than_100_pages_as_one_edit() {
    let path = pages_form(101);
    let _path = TempPdf(path.clone());
    let e = Engine::spawn(3);
    e.open(1, 1, path.clone());
    loop {
        if let Event::Opened {
            document: 1, info, ..
        } = e.events.recv_timeout(Duration::from_secs(20)).unwrap()
        {
            assert_eq!(info.pages, 101);
            break;
        }
    }
    let pages = (0..101).collect::<Vec<_>>();
    assert!(e.detect_fields(1, 0, 7, 8, pages));
    let mut revision = 0;
    loop {
        match e.events.recv_timeout(Duration::from_secs(120)).unwrap() {
            Event::Changed { revision: r, .. } => revision = r,
            Event::DetectionDone { count, .. } => {
                assert_eq!(count, 101, "one field on each of the 101 pages");
                break;
            }
            Event::FileError { message, .. } => panic!("{message}"),
            _ => {}
        }
    }
    assert_eq!(revision, 1, "the whole run must install one revision");
    e.form_pages(1, revision, vec![0, 100]);
    let mut checked = Vec::new();
    while checked.len() < 2 {
        if let Event::Forms { page, fields, .. } =
            e.events.recv_timeout(Duration::from_secs(20)).unwrap()
            && (page == 0 || page == 100)
            && !checked.contains(&page)
        {
            assert_eq!(fields.len(), 1, "page {page} must have one field");
            checked.push(page);
        }
    }
    // The two chunks are one history step, so one undo removes all fields.
    assert!(e.edit(1, revision, 9, 10, EditCommand::Undo));
    let revision = loop {
        match e.events.recv_timeout(Duration::from_secs(60)).unwrap() {
            Event::Changed { revision, .. } => break revision,
            Event::FileError { message, .. } => panic!("{message}"),
            _ => {}
        }
    };
    e.form_pages(1, revision, vec![0, 100]);
    let mut checked = Vec::new();
    while checked.len() < 2 {
        if let Event::Forms { page, fields, .. } =
            e.events.recv_timeout(Duration::from_secs(20)).unwrap()
            && (page == 0 || page == 100)
            && !checked.contains(&page)
        {
            assert!(fields.is_empty(), "one undo must remove every field");
            checked.push(page);
        }
    }
    drop(e);
    remove_temp_pdf(path);
}
#[test]
fn changed_file_does_not_reuse_the_old_cache() {
    let path = sample_named(
        false,
        &format!(
            "changed-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ),
    );
    let e = Engine::spawn(1);
    e.open(1, 1, path.clone());
    loop {
        if let Event::Opened { document: 1, .. } =
            e.events.recv_timeout(Duration::from_secs(20)).unwrap()
        {
            break;
        }
    }
    assert!(e.detect_fields(1, 0, 1, 2, vec![0]));
    loop {
        match e.events.recv_timeout(Duration::from_secs(60)).unwrap() {
            Event::DetectionDone { count: 2, .. } => break,
            Event::DetectionDone { count, .. } => panic!("first count: {count}"),
            Event::FileError { message, .. } => panic!("{message}"),
            _ => {}
        }
    }
    let changed = three_page_form();
    e.open(2, 1, changed.clone());
    loop {
        if let Event::Opened { document: 2, .. } =
            e.events.recv_timeout(Duration::from_secs(20)).unwrap()
        {
            break;
        }
    }
    assert!(e.detect_fields(2, 0, 2, 3, vec![0]));
    loop {
        match e.events.recv_timeout(Duration::from_secs(60)).unwrap() {
            Event::DetectionDone {
                count,
                cached_pages,
                ..
            } => {
                assert_eq!(count, 1, "changed page content must be scanned");
                assert_eq!(cached_pages, 0, "changed file must not reuse the old cache");
                break;
            }
            Event::FileError { message, .. } => panic!("{message}"),
            _ => {}
        }
    }
    drop(e);
    remove_temp_pdf(path);
    remove_temp_pdf(changed);
}
#[test]
fn cached_detection_reuses_an_unchanged_file() {
    let path = sample_named(
        false,
        &format!(
            "cache-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ),
    );
    let e = Engine::spawn(1);
    e.open(1, 1, path.clone());
    loop {
        if let Event::Opened { document: 1, .. } =
            e.events.recv_timeout(Duration::from_secs(20)).unwrap()
        {
            break;
        }
    }
    assert!(e.detect_fields(1, 0, 1, 2, vec![0]));
    loop {
        match e.events.recv_timeout(Duration::from_secs(60)).unwrap() {
            Event::DetectionDone {
                count,
                cached_pages,
                ..
            } => {
                assert_eq!(count, 2);
                assert_eq!(cached_pages, 0, "the first run must recognize the page");
                break;
            }
            Event::FileError { message, .. } => panic!("{message}"),
            _ => {}
        }
    }
    // Reopen the same bytes. The new document has revision 0 and must reuse
    // the page result instead of running recognition again.
    e.open(2, 1, path.clone());
    loop {
        if let Event::Opened { document: 2, .. } =
            e.events.recv_timeout(Duration::from_secs(20)).unwrap()
        {
            break;
        }
    }
    assert!(e.detect_fields(2, 0, 2, 3, vec![0]));
    let mut revision = 0;
    loop {
        match e.events.recv_timeout(Duration::from_secs(60)).unwrap() {
            Event::Changed { revision: r, .. } => revision = r,
            Event::DetectionDone {
                count,
                cached_pages,
                ..
            } => {
                assert_eq!(count, 2);
                assert_eq!(cached_pages, 1, "unchanged file must hit the cache");
                break;
            }
            Event::FileError { message, .. } => panic!("{message}"),
            _ => {}
        }
    }
    e.form_pages(2, revision, vec![0]);
    loop {
        if let Event::Forms { fields, .. } = e.events.recv_timeout(Duration::from_secs(20)).unwrap()
        {
            assert_eq!(fields.len(), 2);
            assert!(fields.iter().any(|f| f.spec.label == "Name"));
            assert!(fields.iter().any(|f| f.spec.label == "Date"));
            assert!(
                fields
                    .iter()
                    .all(|f| f.spec.kind == viewer_core::FieldKind::Text),
                "captions must not set a type: {fields:?}"
            );
            let names = fields
                .iter()
                .map(|f| f.spec.name.as_str())
                .collect::<std::collections::HashSet<_>>();
            assert_eq!(names.len(), fields.len(), "cached names must stay unique");
            break;
        }
    }
    drop(e);
    remove_temp_pdf(path);
}
#[test]
fn scanned_form_detection_uses_offline_ocr() {
    run(true);
}
#[test]
fn spanish_detection_does_not_reuse_english_page_cache() {
    let mut doc = PdfDocument::new();
    doc.new_page((400., 300.)).unwrap();
    let path = std::env::temp_dir().join(format!(
        "pdfree-detect-blank-{}-{}.pdf",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    doc.save(path.to_str().unwrap()).unwrap();
    let _path = TempPdf(path.clone());
    let e = Engine::spawn(1);
    e.open(1, 1, path.clone());
    loop {
        if let Event::Opened { document: 1, .. } =
            e.events.recv_timeout(Duration::from_secs(20)).unwrap()
        {
            break;
        }
    }
    assert!(e.detect_fields(1, 0, 1, 2, vec![0]));
    loop {
        match e.events.recv_timeout(Duration::from_secs(20)).unwrap() {
            Event::DetectionDone {
                count,
                cached_pages,
                ..
            } => {
                assert_eq!(count, 0);
                assert_eq!(cached_pages, 0);
                break;
            }
            Event::FileError { message, .. } => panic!("{message}"),
            _ => {}
        }
    }
    // No fields were installed, so the source bytes and revision are unchanged.
    // The empty English page result must not satisfy the Spanish run.
    assert!(e.detect_fields_in(1, 0, 2, 3, vec![0], "spa"));
    loop {
        match e.events.recv_timeout(Duration::from_secs(20)).unwrap() {
            Event::DetectionDone { cached_pages, .. } => {
                assert_eq!(
                    cached_pages, 0,
                    "English results must not serve Spanish OCR"
                );
                break;
            }
            Event::FileError { message, .. } => panic!("{message}"),
            _ => {}
        }
    }
    drop(e);
    remove_temp_pdf(path);
}

fn detect_for_disk_cache(engine: &Engine, path: &Path) -> (usize, usize) {
    engine.open(1, 1, path.to_path_buf());
    loop {
        if let Event::Opened { document: 1, .. } =
            engine.events.recv_timeout(Duration::from_secs(20)).unwrap()
        {
            break;
        }
    }
    assert!(engine.detect_fields(1, 0, 1, 2, vec![0]));
    loop {
        match engine.events.recv_timeout(Duration::from_secs(60)).unwrap() {
            Event::DetectionDone {
                count,
                cached_pages,
                ..
            } => return (count, cached_pages),
            Event::FileError { message, .. } => panic!("{message}"),
            _ => {}
        }
    }
}

fn detect_all_for_disk_cache(
    engine: &Engine,
    path: &Path,
    operation: u64,
    page_count: usize,
) -> (usize, usize) {
    engine.open(1, operation, path.to_path_buf());
    loop {
        if let Event::Opened { document: 1, .. } =
            engine.events.recv_timeout(Duration::from_secs(20)).unwrap()
        {
            break;
        }
    }
    let pages = (0..page_count).collect::<Vec<_>>();
    assert!(engine.detect_fields(1, 0, operation + 1, operation + 2, pages));
    loop {
        match engine.events.recv_timeout(Duration::from_secs(60)).unwrap() {
            Event::DetectionDone {
                count,
                cached_pages,
                ..
            } => return (count, cached_pages),
            Event::FileError { message, .. } => panic!("{message}"),
            _ => {}
        }
    }
}

/// Field-description files left in a disk cache directory. The generation
/// marker is not a cache entry: it must survive Clear cache so scans that
/// started before the clear cannot repopulate removed pages.
fn disk_cache_files_remaining(dir: &Path) -> Vec<String> {
    std::fs::read_dir(dir)
        .unwrap()
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| {
            name.starts_with("pdfree-detection-tmp-")
                || name
                    .strip_prefix("pdfree-detection-")
                    .is_some_and(|rest| rest.starts_with('v') && rest.ends_with(".bin"))
        })
        .collect()
}

#[test]
fn disk_cache_reuses_every_page_in_same_and_new_sessions() {
    // The detection-cache unit tests cover the 1,000-page payload and the
    // 100,000-page maximum. This integration test keeps the reuse proof small.
    const PAGES: usize = 3;
    let path = pages_form(PAGES);
    let dir = std::env::temp_dir().join(format!(
        "pdfree-detection-reuse-disk-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let _path = TempPdf(path.clone());
    let _dir = TempDir(dir.clone());

    let first = Engine::spawn_with_detection_cache(3, Some(dir.clone()));
    let (count, cached) = detect_all_for_disk_cache(&first, &path, 1, PAGES);
    assert_eq!(count, PAGES);
    assert_eq!(cached, 0, "the first session must scan every page");

    // Reopen in the same session. The memory cache must reuse every page.
    let (count, cached) = detect_all_for_disk_cache(&first, &path, 4, PAGES);
    assert_eq!(count, PAGES);
    assert_eq!(cached, PAGES, "the session cache must reuse every page");
    drop(first);

    // A new session must reuse every page result from disk.
    let second = Engine::spawn_with_detection_cache(3, Some(dir.clone()));
    let (count, cached) = detect_all_for_disk_cache(&second, &path, 10, PAGES);
    assert_eq!(count, PAGES);
    assert_eq!(cached, PAGES, "every cached page must be reused");
    drop(second);
    remove_temp_pdf(path);
}

#[test]
fn disk_cache_reuses_pages_across_sessions_and_clear_removes_them() {
    let path = sample_named(false, "disk-cache");
    let dir = std::env::temp_dir().join(format!(
        "pdfree-detection-disk-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let _path = TempPdf(path.clone());
    let _dir = TempDir(dir.clone());

    let first = Engine::spawn_with_detection_cache(1, Some(dir.clone()));
    let (count, cached) = detect_for_disk_cache(&first, &path);
    assert_eq!(count, 2);
    assert_eq!(cached, 0, "the first session must scan the page");
    assert!(
        std::fs::read_dir(&dir).unwrap().next().is_some(),
        "the first session must write a cache file"
    );
    drop(first);

    // A new engine is a new session. The source bytes are unchanged, so the
    // page result must come from disk instead of a new scan.
    let second = Engine::spawn_with_detection_cache(1, Some(dir.clone()));
    let (count, cached) = detect_for_disk_cache(&second, &path);
    assert_eq!(count, 2);
    assert_eq!(cached, 1, "the second session must reuse the cached page");

    second.clear_detection_cache();
    loop {
        match second.events.recv_timeout(Duration::from_secs(20)).unwrap() {
            Event::DetectionCacheCleared {
                files,
                bytes,
                error,
            } => {
                assert!(error.is_none(), "clear failed: {error:?}");
                assert_eq!(files, 1);
                assert!(bytes > 0);
                break;
            }
            Event::FileError { message, .. } => panic!("{message}"),
            _ => {}
        }
    }
    assert!(
        disk_cache_files_remaining(&dir).is_empty(),
        "clear must remove the disk entry"
    );
    // Reopening in the same engine must not reuse its private memory copy.
    let (count, cached) = detect_for_disk_cache(&second, &path);
    assert_eq!(count, 2);
    assert_eq!(cached, 0, "clear must remove the session cache too");
    // The rescan wrote a fresh entry. Remove it before the third session so
    // the test can prove the earlier clear removed the old disk entry.
    second.clear_detection_cache();
    loop {
        if let Event::DetectionCacheCleared { error, .. } =
            second.events.recv_timeout(Duration::from_secs(20)).unwrap()
        {
            assert!(error.is_none(), "second clear failed: {error:?}");
            break;
        }
    }
    assert!(disk_cache_files_remaining(&dir).is_empty());
    drop(second);

    let third = Engine::spawn_with_detection_cache(1, Some(dir.clone()));
    let (count, cached) = detect_for_disk_cache(&third, &path);
    assert_eq!(count, 2);
    assert_eq!(cached, 0, "a cleared cache must not be reused");
    drop(third);
    remove_temp_pdf(path);
}

#[test]
fn detection_preview_installs_nothing_and_emits_no_change() {
    let path = sample(true);
    let _path = TempPdf(path.clone());
    let e = Engine::spawn(1);
    e.open(1, 1, path.clone());
    loop {
        if matches!(
            e.events.recv_timeout(Duration::from_secs(20)).unwrap(),
            Event::Opened { .. }
        ) {
            break;
        }
    }
    assert!(e.detect_fields_with_mode(
        1,
        0,
        1,
        2,
        pdf_engine::DetectionRequest {
            pages: vec![0],
            language: "eng".into(),
            install: false,
        }
    ));
    let mut saw_candidates = false;
    let count = loop {
        match e.events.recv_timeout(Duration::from_secs(60)).unwrap() {
            Event::DetectionCandidates {
                operation: 1,
                candidates,
                ..
            } => {
                saw_candidates = true;
                assert!(
                    !candidates.is_empty(),
                    "preview still reports the candidates it found"
                );
            }
            Event::Changed { .. } => {
                panic!("preview mode must never install fields or emit a change")
            }
            Event::DetectionDone { count, .. } => break count,
            Event::FileError { message, .. } => panic!("{message}"),
            _ => {}
        }
    };
    assert!(saw_candidates);
    assert_eq!(count, 2, "preview finds both fields without installing");

    // Nothing was installed: the forms query stays empty at revision 0.
    e.form_pages(1, 0, vec![0]);
    loop {
        match e.events.recv_timeout(Duration::from_secs(20)).unwrap() {
            Event::Forms { fields, .. } => {
                assert!(fields.is_empty(), "preview leaked fields: {fields:?}");
                break;
            }
            Event::ReaderError { message, .. } => panic!("{message}"),
            _ => {}
        }
    }
    drop(e);
}
