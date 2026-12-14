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

    // Pages 1 and 2 hold only a title underline and an inline "cash is"
    // sentence blank. Neither is a field, even though both came from widgets.
    // A page check also catches a stray field that returns with a new label.
    let early = fields
        .iter()
        .filter(|f| f.spec.page < 2)
        .collect::<Vec<_>>();
    assert!(
        early.is_empty(),
        "pages 1-2 must have no fields: {early:#?}"
    );

    let label = |text: &str| fields.iter().filter(|f| f.spec.label == text).count();
    let grouped = |suffix: &str| {
        fields
            .iter()
            .filter(|f| f.spec.label.ends_with(suffix))
            .count()
    };
    // The four member blocks have no printed column header. Their repeated
    // Name, Percent, and X labels still group by member.
    assert_eq!(grouped("· Name"), 4);
    assert_eq!(grouped("· Percent"), 4);
    assert_eq!(grouped("· Address"), 4);
    // The executive-member page has two address blocks of three lines each.
    // Every line takes the Address caption of its block and stays ungrouped.
    assert_eq!(label("Address"), 6);

    // The capital-contributions table has no printed row labels. Its lead-in
    // names the text and amount columns, and the currency mark names the
    // amount. Each row takes a Contribution number so its two cells stay
    // together. The inline total keeps the section title and its review mark.
    let on_five = fields
        .iter()
        .filter(|f| f.spec.page == 5)
        .collect::<Vec<_>>();
    let capital = on_five
        .iter()
        .filter(|f| {
            viewer_core::sections::split(&f.spec.label).is_some_and(|(row, column)| {
                row.starts_with("Contribution ") && matches!(column, "Description" | "Amount")
            })
        })
        .collect::<Vec<_>>();
    assert_eq!(capital.len(), 18, "{capital:#?}");
    assert_eq!(
        capital
            .iter()
            .filter(|f| f.spec.label.ends_with("· Description"))
            .count(),
        9
    );
    assert_eq!(
        capital
            .iter()
            .filter(|f| f.spec.label.ends_with("· Amount"))
            .count(),
        9
    );
    assert!(
        capital.iter().all(|f| !f.spec.review),
        "named rows must not need review: {capital:#?}"
    );
    assert_eq!(
        on_five
            .iter()
            .filter(|f| f.spec.label == "CAPITAL CONTRIBUTIONS")
            .count(),
        1,
        "only the inline total keeps the section name"
    );
    let inline = on_five
        .iter()
        .find(|f| f.spec.label == "CAPITAL CONTRIBUTIONS")
        .expect("the inline total keeps the section name");
    assert!(
        inline.spec.review,
        "a generic section name must keep its review mark"
    );

    // Each certification date line has three blanks: day, month, and year.
    for page in [4, 5, 6] {
        let mut date_fields = fields
            .iter()
            .filter(|f| f.spec.page == page && f.spec.label.starts_with("Date ("))
            .collect::<Vec<_>>();
        date_fields.sort_by(|a, b| a.spec.rect.left.total_cmp(&b.spec.rect.left));
        let labels = date_fields
            .iter()
            .map(|f| f.spec.label.as_str())
            .collect::<Vec<_>>();
        assert_eq!(
            labels,
            ["Date (day)", "Date (month)", "Date (year)"],
            "page {} certification date labels",
            page + 1
        );
        assert!(
            date_fields
                .windows(2)
                .all(|pair| (pair[0].spec.rect.top - pair[1].spec.rect.top).abs() < 1.),
            "page {} date blanks must share one line: {date_fields:#?}",
            page + 1
        );
        assert!(
            date_fields.iter().all(|f| !f.spec.review),
            "date blanks must not need review: {date_fields:#?}"
        );
    }

    let signature_blanks = fields
        .iter()
        .filter(|f| f.spec.label.ends_with("· X") || f.spec.label.contains("Signature"))
        .collect::<Vec<_>>();
    // The printed-name line under a signature is text. Its own caption sits
    // below it, so the signature word above must not change its type.
    assert_eq!(
        signature_blanks.len(),
        13,
        "signature blanks: {signature_blanks:#?}"
    );
    assert_eq!(grouped("· X"), 4);
    let signature_lines = signature_blanks
        .iter()
        .filter(|f| f.spec.label.contains("Signature"))
        .collect::<Vec<_>>();
    assert_eq!(
        signature_lines.len(),
        9,
        "caption labels: {signature_blanks:#?}"
    );
    assert_eq!(
        signature_lines
            .iter()
            .filter(|f| f.spec.kind == FieldKind::VisualSignature)
            .count(),
        8,
        "open signature lines must become visual slots: {signature_blanks:#?}"
    );
    assert_eq!(
        signature_lines
            .iter()
            .filter(|f| f.spec.kind == FieldKind::Text)
            .count(),
        1,
        "only the printed-name line stays text: {signature_blanks:#?}"
    );
    assert!(
        signature_blanks.iter().all(|f| !f.spec.review),
        "clear signature lines must not need review: {signature_blanks:#?}"
    );
}

#[test]
fn operating_agreement_signature_blanks_are_detected() {
    let (count, fields) = detect("operating-agreement.pdf");
    let signature_blanks = fields
        .iter()
        .filter(|f| f.spec.label == "X" || f.spec.label.contains("Signature"))
        .collect::<Vec<_>>();
    assert_eq!(count, 14, "detected: {fields:#?}");
    assert_eq!(fields.len(), 65, "existing widgets plus detected fields");
    assert_eq!(
        signature_blanks.len(),
        13,
        "signature blanks: {signature_blanks:#?}"
    );
    assert!(
        signature_blanks.iter().all(|f| !f.spec.review),
        "clear signature lines must not need review: {signature_blanks:#?}"
    );
    let x_fields = signature_blanks
        .iter()
        .filter(|f| f.spec.label == "X")
        .collect::<Vec<_>>();
    assert!(
        x_fields.iter().all(|f| f.spec.kind == FieldKind::Text),
        "an X is not a signature line: {x_fields:#?}"
    );

    let on = |page: usize| {
        fields
            .iter()
            .filter(|f| f.spec.page == page)
            .collect::<Vec<_>>()
    };
    let x = on(4);
    assert_eq!(x.len(), 19);
    let x_fields = x.iter().filter(|f| f.spec.label == "X").collect::<Vec<_>>();
    assert_eq!(x_fields.len(), 4);
    assert!(
        x_fields.iter().all(|f| f.spec.kind == FieldKind::Text),
        "a caption must not set the signature type: {x_fields:#?}"
    );

    let page_six = on(5);
    let page_six_signatures = page_six
        .iter()
        .filter(|f| f.spec.label == "Signature of Member")
        .collect::<Vec<_>>();
    assert_eq!(page_six_signatures.len(), 4);
    assert_eq!(
        page_six_signatures
            .iter()
            .filter(|f| f.spec.kind == FieldKind::VisualSignature)
            .count(),
        3,
        "three open signature lines must become visual slots: {page_six_signatures:#?}"
    );
    assert_eq!(
        page_six_signatures
            .iter()
            .filter(|f| f.spec.kind == FieldKind::Text)
            .count(),
        1,
        "the printed-name line stays text: {page_six_signatures:#?}"
    );

    let page_seven = on(6);
    let page_seven_signatures = page_seven
        .iter()
        .filter(|f| f.spec.label.contains("Signature"))
        .collect::<Vec<_>>();
    assert_eq!(page_seven_signatures.len(), 5);
    assert!(
        page_seven_signatures
            .iter()
            .all(|f| f.spec.kind == FieldKind::VisualSignature),
        "every open signature line must become a visual slot: {page_seven_signatures:#?}"
    );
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
