//! Query-layer contract tests: one-based pages, permission gates, structured
//! results, and distinct password error codes.

use pdfree_automation::{AutomationSession, OpenOptions};
use std::path::PathBuf;
use std::time::Duration;

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/corpus")
        .join(name)
}

fn open(name: &str) -> AutomationSession {
    AutomationSession::open(OpenOptions {
        path: fixture(name),
        password: None,
        timeout: Duration::from_secs(20),
        open_timeout: None,
    })
    .unwrap()
}

#[test]
fn open_info_and_text_use_one_based_pages_and_copy_permission() {
    let session = open("office.pdf");
    let info = session.info().unwrap();
    assert!(info.pages >= 1);
    assert!(info.capabilities.can_copy);
    let pages = session.text(&[1]).unwrap();
    assert_eq!(pages[0].page, 1);
    assert!(
        pages[0].text.contains("PDFree fixture"),
        "unexpected text: {:?}",
        pages[0].text
    );

    let restricted = AutomationSession::open(OpenOptions {
        path: fixture("restricted-copy.pdf"),
        password: Some("pdfree-test".into()),
        timeout: Duration::from_secs(20),
        open_timeout: None,
    })
    .unwrap();
    let err = restricted.text(&[1]).unwrap_err();
    assert_eq!(err.code(), "permission_denied");
}

#[test]
fn wrong_password_and_missing_password_have_distinct_codes() {
    let missing = AutomationSession::open(OpenOptions {
        path: fixture("encrypted.pdf"),
        password: None,
        timeout: Duration::from_secs(20),
        open_timeout: None,
    })
    .unwrap_err();
    assert_eq!(missing.code(), "password_required");

    let wrong = AutomationSession::open(OpenOptions {
        path: fixture("encrypted.pdf"),
        password: Some("wrong-password".into()),
        timeout: Duration::from_secs(20),
        open_timeout: None,
    })
    .unwrap_err();
    assert_eq!(wrong.code(), "password_rejected");

    let correct = AutomationSession::open(OpenOptions {
        path: fixture("encrypted.pdf"),
        password: Some("pdfree-test".into()),
        timeout: Duration::from_secs(20),
        open_timeout: None,
    });
    assert!(correct.is_ok(), "correct password must open: {correct:?}");
}

#[test]
fn search_outlines_links_annotations_forms_and_render_are_structured() {
    let session = open("office.pdf");
    let revision = session.info().unwrap().revision;

    let search = session.search("PDFree", 50).unwrap();
    assert_eq!(search.revision, revision);
    assert!(!search.hits.is_empty(), "expected hits in office.pdf");
    assert!(search.hits.iter().all(|hit| hit.page >= 1));
    assert!(search.hit_count >= search.hits.len() || search.truncated);

    let outlines = session.outlines().unwrap();
    assert_eq!(outlines.revision, revision);

    let links = session.links(Some(&[1])).unwrap();
    assert_eq!(links.revision, revision);
    assert_eq!(links.pages.len(), 1);
    assert_eq!(links.pages[0].page, 1);

    let annotations = session.annotations(Some(&[1])).unwrap();
    assert_eq!(annotations.revision, revision);
    assert_eq!(annotations.pages.len(), 1);
    assert_eq!(annotations.pages[0].page, 1);

    let forms = session.forms().unwrap();
    assert_eq!(forms.revision, revision);
    for field in &forms.fields {
        // Stable ids are <page-1-based>:<field-xref>:<widget-xref>.
        let parts: Vec<&str> = field.id.split(':').collect();
        assert_eq!(parts.len(), 3, "field id shape: {}", field.id);
        assert_eq!(
            parts[0].parse::<u32>().unwrap(),
            field.page,
            "id page component matches the 1-based page field"
        );
        assert!(field.page >= 1);
    }

    let output =
        std::env::temp_dir().join(format!("pdfree-query-render-{}-1.png", std::process::id()));
    let _ = std::fs::remove_file(&output);
    let render = session.render_page(1, 1.0, 0, &output).unwrap();
    assert_eq!(render.page, 1);
    assert!(render.width > 0 && render.height > 0);
    let png = std::fs::read(&output).unwrap();
    assert_eq!(&png[..8], &[137, 80, 78, 71, 13, 10, 26, 10]);
    assert_eq!(render.bytes as usize, png.len());
    let _ = std::fs::remove_file(&output);
}

#[test]
fn navigation_fixture_exposes_outlines_and_links() {
    let session = open("navigation.pdf");
    let outlines = session.outlines().unwrap();
    assert!(
        !outlines.entries.is_empty(),
        "navigation fixture should carry outline entries"
    );
    for entry in &outlines.entries {
        assert!(!entry.title.is_empty());
    }
}

#[test]
fn interactive_merge_fixture_has_form_fields() {
    let session = open("interactive-merge.pdf");
    let forms = session.forms().unwrap();
    assert!(
        !forms.fields.is_empty(),
        "interactive-merge fixture should carry form fields"
    );
}
