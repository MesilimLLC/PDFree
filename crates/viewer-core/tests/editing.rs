use viewer_core::{
    Annotation, EditHistory, HIGHLIGHT_DEFAULT_OPACITY, HIGHLIGHT_DEFAULT_RGB, TextRect,
    validate_pdf_name,
};

fn note(text: &str) -> Annotation {
    Annotation::Note {
        page: 0,
        x: 20.0,
        y: 30.0,
        text: text.into(),
    }
}

#[test]
fn journal_undo_redo_checkpoint_and_branch_preserve_annotation_contents() {
    let mut history = EditHistory::default();
    assert!(!history.dirty());
    history.push(vec![note("Hello 😀\nSecond line")]).unwrap();
    history.mark_saved();
    history.push(vec![note("Changed")]).unwrap();
    assert!(history.dirty());
    assert!(history.undo());
    assert!(!history.dirty());
    assert_eq!(history.annotations(), &[note("Hello 😀\nSecond line")]);
    assert!(history.redo());
    assert!(history.undo());
    history.push(vec![note("New branch")]).unwrap();
    assert!(!history.can_redo());
    assert!(history.dirty());
}

#[test]
fn history_limits_and_invalid_annotations_do_not_corrupt_the_current_state() {
    let mut history = EditHistory::default();
    assert!(history.push(vec![note(&"x".repeat(16_385))]).is_err());
    assert!(
        history
            .push(vec![Annotation::Highlight {
                page: 0,
                rects: vec![TextRect {
                    left: f32::NAN,
                    top: 0.0,
                    right: 10.0,
                    bottom: 10.0
                }],
                rgb: HIGHLIGHT_DEFAULT_RGB,
                opacity: HIGHLIGHT_DEFAULT_OPACITY,
            }])
            .is_err()
    );
    // An opacity outside 0.1..=1.0, or not finite, is rejected too.
    for opacity in [0.0, 0.05, 1.5, f32::NAN, f32::INFINITY] {
        assert!(
            history
                .push(vec![Annotation::Highlight {
                    page: 0,
                    rects: vec![TextRect {
                        left: 1.0,
                        top: 1.0,
                        right: 10.0,
                        bottom: 10.0
                    }],
                    rgb: HIGHLIGHT_DEFAULT_RGB,
                    opacity,
                }])
                .is_err(),
            "opacity {opacity} should be rejected"
        );
    }
    // A color channel outside 0..=1 is rejected before any state changes.
    assert!(
        history
            .push(vec![Annotation::Highlight {
                page: 0,
                rects: vec![TextRect {
                    left: 1.0,
                    top: 1.0,
                    right: 10.0,
                    bottom: 10.0
                }],
                rgb: [1.5, 0.0, 0.0],
                opacity: viewer_core::HIGHLIGHT_DEFAULT_OPACITY,
            }])
            .is_err()
    );
    assert!(history.push(vec![note("x"); 2001]).is_err());
    for i in 0..250 {
        history.push(vec![note(&i.to_string())]).unwrap();
    }
    let mut undos = 0;
    while history.undo() {
        undos += 1;
    }
    assert_eq!(undos, 200);
    assert!(!history.annotations().is_empty());
}

#[test]
fn filename_rules_preserve_unicode_and_pdf_extension() {
    assert_eq!(validate_pdf_name("Résumé 😀"), Ok("Résumé 😀.pdf".into()));
    assert_eq!(validate_pdf_name("Report.PDF"), Ok("Report.PDF".into()));
    for bad in ["", " ", ".", "..", "a/b", "a\0b"] {
        assert!(validate_pdf_name(bad).is_err(), "accepted {bad:?}");
    }
}

#[cfg(windows)]
#[test]
fn filename_rules_reject_windows_hazards() {
    for bad in [
        "report.",
        "report ",
        "CON",
        "nul.pdf",
        "COM1.pdf",
        "LPT9.notes.pdf",
        "a\\b",
        "C:report",
        "a?b",
    ] {
        assert!(validate_pdf_name(bad).is_err(), "accepted {bad:?}");
    }
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
#[test]
fn posix_filename_rules_allow_posix_names_and_enforce_byte_limit() {
    assert_eq!(validate_pdf_name("A\\B: *? |"), Ok("A\\B: *? |.pdf".into()));
    assert!(validate_pdf_name("report.").is_ok());
    assert!(validate_pdf_name("report ").is_ok());
    assert_eq!(validate_pdf_name(&"a".repeat(251)).unwrap().len(), 255);
    assert!(validate_pdf_name(&"a".repeat(252)).is_err());
    assert!(validate_pdf_name(&"é".repeat(126)).is_err());
}
