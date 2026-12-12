use pdf_engine::{Engine, Event};
use std::path::PathBuf;
use std::time::Duration;
use viewer_core::{FieldKind, FormField};

fn detect(file: &str) -> (usize, Vec<FormField>) {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/corpus")
        .join(file);
    let e = Engine::spawn(1);
    e.open(1, 1, path);
    loop {
        if matches!(
            e.events.recv_timeout(Duration::from_secs(30)).unwrap(),
            Event::Opened { .. }
        ) {
            break;
        }
    }
    let pages = (0..7).collect::<Vec<_>>();
    assert!(e.detect_fields(1, 0, 7, 2, pages.clone()));
    let mut revision = 0;
    let count;
    loop {
        match e.events.recv_timeout(Duration::from_secs(180)).unwrap() {
            Event::Changed { revision: r, .. } => revision = r,
            Event::DetectionDone { count: c, .. } => {
                count = c;
                break;
            }
            Event::FileError { message, .. } => panic!("{message}"),
            _ => {}
        }
    }
    e.form_pages(1, revision, pages);
    let mut fields = vec![];
    let mut received = std::collections::HashSet::new();
    while received.len() < 7 {
        match e.events.recv_timeout(Duration::from_secs(30)).unwrap() {
            Event::Forms {
                page, fields: f, ..
            } => {
                received.insert(page);
                fields.extend(f);
            }
            Event::ReaderError { message, .. } => panic!("{message}"),
            _ => {}
        }
    }
    (count, fields)
}

#[test]
fn flattened_operating_agreement_blanks_are_detected() {
    let (count, fields) = detect("operating-agreement-flat.pdf");
    // The flattened copy has no widgets, so detection creates every field.
    assert_eq!(fields.len(), count, "flattened copy must have no widgets");
    assert!(count > 0, "detected: {fields:#?}");

    let label = |text: &str| fields.iter().filter(|f| f.spec.label == text).count();
    assert_eq!(label("Name"), 4);
    assert_eq!(label("Percent"), 4);
    assert_eq!(label("Address"), 4);

    // Each certification date line has three blanks: day, month, and year.
    // Find them by their common top edge, not by their caption wording.
    for page in [4, 5, 6] {
        let mut rows: Vec<(f32, Vec<&FormField>)> = vec![];
        for field in fields.iter().filter(|f| {
            f.spec.page == page && matches!(f.spec.kind, FieldKind::Text | FieldKind::Date)
        }) {
            match rows
                .iter_mut()
                .find(|(top, _)| (top - field.spec.rect.top).abs() < 1.)
            {
                Some((_, row)) => row.push(field),
                None => rows.push((field.spec.rect.top, vec![field])),
            }
        }
        let date_rows = rows
            .iter()
            .filter(|(_, row)| row.len() == 3)
            .collect::<Vec<_>>();
        assert_eq!(
            date_rows.len(),
            1,
            "page {} must have one three-blank date line: {rows:?}",
            page + 1
        );
        assert!(
            date_rows[0].1.iter().all(|f| !f.spec.review),
            "date blanks must not need review: {:?}",
            date_rows[0].1
        );
    }

    let signatures = fields
        .iter()
        .filter(|f| f.spec.kind == FieldKind::VisualSignature)
        .collect::<Vec<_>>();
    assert_eq!(signatures.len(), 14, "signature blanks: {signatures:#?}");
    assert_eq!(signatures.iter().filter(|f| f.spec.label == "X").count(), 4);
    assert_eq!(
        signatures
            .iter()
            .filter(|f| f.spec.label.contains("Signature"))
            .count(),
        10,
        "caption labels: {signatures:#?}"
    );
    assert!(
        signatures.iter().all(|f| !f.spec.review),
        "signature blanks must not need review: {signatures:#?}"
    );
}

#[test]
fn operating_agreement_signature_blanks_are_detected() {
    let (count, fields) = detect("operating-agreement.pdf");
    let signatures = fields
        .iter()
        .filter(|f| f.spec.kind == FieldKind::VisualSignature)
        .collect::<Vec<_>>();
    assert_eq!(count, 14, "detected: {fields:#?}");
    assert_eq!(fields.len(), 65, "existing widgets plus detected fields");
    assert_eq!(signatures.len(), 13, "signature blanks: {signatures:#?}");
    assert!(
        signatures.iter().all(|f| !f.spec.review),
        "signature blanks must not need review: {signatures:#?}"
    );

    let on = |page: usize| {
        fields
            .iter()
            .filter(|f| f.spec.page == page)
            .collect::<Vec<_>>()
    };
    let x = on(4);
    assert_eq!(x.len(), 19);
    assert_eq!(
        x.iter()
            .filter(|f| f.spec.kind == FieldKind::VisualSignature)
            .count(),
        4
    );
    assert!(
        x.iter()
            .filter(|f| f.spec.kind == FieldKind::VisualSignature)
            .all(|f| f.spec.label == "X")
    );

    let page_six = on(5);
    assert_eq!(
        page_six
            .iter()
            .filter(|f| f.spec.kind == FieldKind::VisualSignature)
            .count(),
        4
    );
    assert!(
        page_six
            .iter()
            .filter(|f| f.spec.kind == FieldKind::VisualSignature)
            .all(|f| f.spec.label == "Signature of Member")
    );

    let page_seven = on(6);
    let page_seven_signatures = page_seven
        .iter()
        .filter(|f| f.spec.kind == FieldKind::VisualSignature)
        .collect::<Vec<_>>();
    assert_eq!(page_seven_signatures.len(), 5);
    assert_eq!(
        page_seven_signatures
            .iter()
            .filter(|f| f.spec.label == "Signature of Chief Executive Member")
            .count(),
        1
    );
    assert_eq!(
        page_seven_signatures
            .iter()
            .filter(|f| f.spec.label == "Signature of Member")
            .count(),
        4
    );

    assert!(on(2).is_empty(), "page 3 has no blanks");
    assert!(on(3).is_empty(), "page 4 has no blanks");
    assert!(
        fields
            .iter()
            .all(|f| !f.spec.label.contains("Page ") && !f.spec.label.contains("http")),
        "footer text must not become a field"
    );
}
