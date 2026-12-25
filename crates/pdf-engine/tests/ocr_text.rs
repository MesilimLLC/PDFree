use mupdf::{Buffer, Colorspace, Image, Matrix, pdf::PdfDocument};
use pdf_engine::{Engine, Event};
use std::{
    path::PathBuf,
    time::{Duration, Instant},
};

fn scanned_form() -> PathBuf {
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
            &Buffer::from_bytes(
                b"BT /F1 24 Tf 20 242 Td (Name:) Tj 0 -60 Td (Date:) Tj ET 0.8 w 100 230 220 26 re S 100 170 220 26 re S",
            )
            .unwrap(),
            None,
            false,
        )
        .unwrap();
    let mut page = doc.find_page(0).unwrap();
    page.dict_put("Resources", resources).unwrap();
    page.dict_put("Contents", stream).unwrap();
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
    let mut xobject = scan.new_dict().unwrap();
    xobject.dict_put("Scan", image).unwrap();
    let mut resources = scan.new_dict().unwrap();
    resources.dict_put("XObject", xobject).unwrap();
    let stream = scan
        .add_stream(
            &Buffer::from_bytes(b"q 400 0 0 300 0 0 cm /Scan Do Q").unwrap(),
            None,
            false,
        )
        .unwrap();
    let mut page = scan.find_page(0).unwrap();
    page.dict_put("Resources", resources).unwrap();
    page.dict_put("Contents", stream).unwrap();
    let path = std::env::temp_dir().join(format!(
        "pdfree-ocr-text-{}-{}.pdf",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    scan.save(path.to_str().unwrap()).unwrap();
    path
}

fn wait(engine: &Engine, predicate: impl Fn(&Event) -> bool) -> Event {
    let started = Instant::now();
    loop {
        assert!(started.elapsed() < Duration::from_secs(45));
        let event = engine.events.recv_timeout(Duration::from_secs(45)).unwrap();
        if predicate(&event) {
            return event;
        }
    }
}

#[test]
fn scanned_page_ocr_makes_text_selectable_and_searchable() {
    let path = scanned_form();
    let engine = Engine::spawn(1);
    engine.open(1, 1, path.clone());
    wait(&engine, |event| {
        matches!(event, Event::Opened { document: 1, .. })
    });
    engine.text_pages(1, vec![0]);
    let Event::Text { text, .. } = wait(&engine, |event| matches!(event, Event::Text { .. }))
    else {
        unreachable!()
    };
    let extracted: String = text.glyphs.iter().map(|glyph| glyph.ch).collect();
    assert!(
        extracted.to_lowercase().contains("name"),
        "OCR text missing Name: {extracted:?}"
    );
    engine.search(1, 1, "Date");
    let Event::SearchPage { hits, done, .. } = wait(&engine, |event| {
        matches!(event, Event::SearchPage { done: true, .. })
    }) else {
        unreachable!()
    };
    assert!(done);
    assert!(
        !hits.is_empty(),
        "search should find the scanned Date label"
    );
    let output = path.with_file_name(format!(
        "pdfree-ocr-searchable-{}-{}.pdf",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let pages = pdf_engine::write_searchable_copy(&path, &output, "eng").unwrap();
    assert_eq!(pages, 1);
    let engine = Engine::spawn(1);
    engine.open(2, 2, output.clone());
    wait(&engine, |event| {
        matches!(event, Event::Opened { document: 2, .. })
    });
    let saved = PdfDocument::open(output.to_str().unwrap()).unwrap();
    let native = saved
        .load_page(0)
        .unwrap()
        .to_text_page(mupdf::TextPageFlags::empty())
        .unwrap();
    let mut extracted = String::new();
    for block in native.blocks() {
        for line in block.lines() {
            for ch in line.chars() {
                if let Some(value) = ch.char() {
                    extracted.push(value);
                }
            }
        }
    }
    assert!(
        extracted.to_lowercase().contains("date"),
        "the saved copy must contain native Date text, got {extracted:?}"
    );
    let _ = std::fs::remove_file(path);
    let _ = std::fs::remove_file(output);
}
