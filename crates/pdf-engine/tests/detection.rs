use mupdf::{Buffer, Colorspace, Image, Matrix, pdf::PdfDocument};
use pdf_engine::{Engine, Event};
use std::{path::PathBuf, time::Duration};
fn sample(scanned: bool) -> PathBuf {
    sample_named(scanned, "")
}
fn sample_named(scanned: bool, suffix: &str) -> PathBuf {
    let mut doc = PdfDocument::new();
    doc.new_page((400., 300.)).unwrap();
    let font = doc
        .new_object_from_str("<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>")
        .unwrap();
    let font = doc.add_object(&font).unwrap();
    let mut fonts = doc.new_dict().unwrap();
    fonts.dict_put("F1", font).unwrap();
    let mut resources = doc.new_dict().unwrap();
    resources.dict_put("Font", fonts).unwrap();
    let content = "BT /F1 12 Tf 20 242 Td (Name:) Tj 0 -60 Td (Date:) Tj ET 0.8 w 100 230 220 26 re S 100 170 220 26 re S";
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
    let name = if suffix.is_empty() {
        format!("pdfree-detect-{}-{scanned}.pdf", std::process::id())
    } else {
        format!(
            "pdfree-detect-{}-{scanned}-{suffix}.pdf",
            std::process::id()
        )
    };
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
fn three_page_form() -> PathBuf {
    let mut doc = PdfDocument::new();
    let font = doc
        .new_object_from_str("<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>")
        .unwrap();
    let font = doc.add_object(&font).unwrap();
    for index in 0..3 {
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
        let mut page = doc.find_page(index).unwrap();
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
