//! Whole-form expectations for the detection fixtures.
//!
//! `tests/corpus/expected-fields.json` lists every field each fixture must
//! produce: page, box, label, and type. Detection must return exactly that
//! set. A missing field, an extra field, a box that moves more than
//! `BOX_TOLERANCE` points, or a changed label or type fails the test.
//!
//! Update an entry only together with a reviewed detection change: render the
//! page and check that every box sits on its blank.
use pdf_engine::{Engine, Event};
use std::{collections::BTreeSet, path::PathBuf, time::Duration};
use viewer_core::{FieldKind, FormField};

/// The boxes are authored from rendered pages, so allow a small rounding
/// difference between platforms.
const BOX_TOLERANCE: f32 = 1.;

struct Expected {
    page: usize,
    rect: [f32; 4],
    label: String,
    kind: FieldKind,
}

fn kind(name: &str) -> FieldKind {
    match name {
        "Text" => FieldKind::Text,
        "Multiline" => FieldKind::Multiline,
        "Date" => FieldKind::Date,
        "Number" => FieldKind::Number,
        "Checkbox" => FieldKind::Checkbox,
        "Radio" => FieldKind::Radio,
        "Dropdown" => FieldKind::Dropdown,
        "List" => FieldKind::List,
        "VisualSignature" => FieldKind::VisualSignature,
        "DigitalSignature" => FieldKind::DigitalSignature,
        other => panic!("unknown field type in expected-fields.json: {other:?}"),
    }
}

fn detect(file: &str) -> Vec<FormField> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/corpus")
        .join(file);
    let e = Engine::spawn(1);
    e.open(1, 1, path);
    let pages = loop {
        if let Event::Opened { info, .. } = e.events.recv_timeout(Duration::from_secs(60)).unwrap()
        {
            break info.pages;
        }
    };
    let all = (0..pages).collect::<Vec<_>>();
    assert!(
        e.detect_fields(1, 0, 1, 2, all.clone()),
        "{file}: detect started"
    );
    let mut revision = 0;
    loop {
        match e.events.recv_timeout(Duration::from_secs(180)).unwrap() {
            Event::Changed { revision: r, .. } => revision = r,
            Event::DetectionDone { .. } => break,
            Event::FileError { message, .. } => panic!("{file}: {message}"),
            _ => {}
        }
    }
    e.form_pages(1, revision, all);
    let mut fields = vec![];
    let mut received = std::collections::HashSet::new();
    while received.len() < pages {
        match e.events.recv_timeout(Duration::from_secs(30)).unwrap() {
            Event::Forms {
                page,
                fields: page_fields,
                ..
            } => {
                received.insert(page);
                fields.extend(page_fields);
            }
            Event::ReaderError { message, .. } => panic!("{file}: {message}"),
            _ => {}
        }
    }
    fields
}

/// Largest difference between any two matching box edges.
fn offset(rect: viewer_core::TextRect, want: [f32; 4]) -> f32 {
    (rect.left - want[0])
        .abs()
        .max((rect.top - want[1]).abs())
        .max((rect.right - want[2]).abs())
        .max((rect.bottom - want[3]).abs())
}

fn describe(page: usize, rect: [f32; 4], label: &str, kind: FieldKind) -> String {
    format!(
        "page {page} [{:.2}, {:.2}, {:.2}, {:.2}] {label:?} {kind:?}",
        rect[0], rect[1], rect[2], rect[3]
    )
}

#[test]
fn detection_fixtures_produce_every_expected_field_and_no_others() {
    let path =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/corpus/expected-fields.json");
    let data = serde_json::from_slice::<serde_json::Value>(&std::fs::read(&path).unwrap()).unwrap();
    let fixtures = data["fixtures"].as_array().unwrap();
    assert!(!fixtures.is_empty(), "no fixtures in {}", path.display());
    let mut covered = BTreeSet::new();
    for fixture in fixtures {
        let file = fixture["file"].as_str().unwrap();
        let want = fixture["fields"]
            .as_array()
            .unwrap()
            .iter()
            .map(|field| {
                let rect = field["box"].as_array().unwrap();
                Expected {
                    page: field["page"].as_u64().unwrap() as usize,
                    rect: [
                        rect[0].as_f64().unwrap() as f32,
                        rect[1].as_f64().unwrap() as f32,
                        rect[2].as_f64().unwrap() as f32,
                        rect[3].as_f64().unwrap() as f32,
                    ],
                    label: field["label"].as_str().unwrap().to_string(),
                    kind: kind(field["type"].as_str().unwrap()),
                }
            })
            .collect::<Vec<_>>();
        let found = detect(file);
        covered.insert(file.to_string());

        // Match each expected field to one unused found field with the same
        // page, label, type, and box. Every found field can match once.
        let mut unused = found.iter().collect::<Vec<_>>();
        let mut missing = vec![];
        for expected in &want {
            let best = unused
                .iter()
                .enumerate()
                .filter(|(_, field)| {
                    field.spec.page == expected.page
                        && field.spec.label == expected.label
                        && field.spec.kind == expected.kind
                })
                .map(|(index, field)| (index, offset(field.spec.rect, expected.rect)))
                .filter(|(_, distance)| *distance <= BOX_TOLERANCE)
                .min_by(|a, b| a.1.total_cmp(&b.1))
                .map(|(index, _)| index);
            match best {
                Some(index) => {
                    unused.remove(index);
                }
                None => missing.push(expected),
            }
        }
        let mut report = format!(
            "{file}: {} missing, {} extra ({} expected, {} found)\n",
            missing.len(),
            unused.len(),
            want.len(),
            found.len()
        );
        report.push_str(
            "A changed label or type appears as one missing and one extra at the same box.\n",
        );
        for field in &missing {
            report.push_str(&format!(
                "  missing: {}\n",
                describe(field.page, field.rect, &field.label, field.kind)
            ));
        }
        for field in &unused {
            let rect = field.spec.rect;
            report.push_str(&format!(
                "  extra:   {}\n",
                describe(
                    field.spec.page,
                    [rect.left, rect.top, rect.right, rect.bottom],
                    &field.spec.label,
                    field.spec.kind
                )
            ));
        }
        assert!(
            missing.is_empty() && unused.is_empty(),
            "detection does not match the whole-form expectation:\n{report}"
        );
    }
    let want = ["flat-form.pdf", "operating-agreement-flat.pdf"]
        .into_iter()
        .map(String::from)
        .collect::<BTreeSet<_>>();
    assert_eq!(
        covered, want,
        "the expectation must cover both detection fixtures"
    );
}
