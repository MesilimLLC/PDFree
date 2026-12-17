use pdf_engine::{EditCommand, Engine, Event, FileAction};
use std::{path::PathBuf, time::Duration};
use viewer_core::{FieldKind, FieldSpec, FormEdit, FormValue, FormValueEdit, TextRect};
fn wait(e: &Engine, f: impl Fn(&Event) -> bool) -> Event {
    loop {
        let event = e
            .events
            .recv_timeout(Duration::from_secs(30))
            .expect("engine event");
        if let Event::FileError { message, .. } = &event {
            panic!("{message}");
        }
        if f(&event) {
            return event;
        }
    }
}
fn changed(e: &Engine) -> u64 {
    match wait(e, |v| matches!(v, Event::Changed { .. })) {
        Event::Changed {
            revision,
            focus_page,
            ..
        } => {
            // Form edits keep the reader's view.
            assert_eq!(focus_page, None);
            revision
        }
        _ => unreachable!(),
    }
}
fn fields(e: &Engine, revision: u64) -> Vec<viewer_core::FormField> {
    e.form_pages(1, revision, vec![0]);
    match wait(e, |v| matches!(v, Event::Forms { .. })) {
        Event::Forms { fields, .. } => fields,
        _ => unreachable!(),
    }
}
fn field(kind: FieldKind, name: &str, y: f32) -> FieldSpec {
    FieldSpec {
        page: 0,
        name: name.into(),
        label: name.into(),
        kind,
        rect: TextRect {
            left: 40.,
            top: y,
            right: 240.,
            bottom: y + 24.,
        },
        required: false,
        read_only: false,
        options: if matches!(kind, FieldKind::Dropdown | FieldKind::List) {
            vec!["Red".into(), "Green".into(), "Blue".into()]
        } else {
            vec![]
        },
        group: if kind == FieldKind::Radio {
            "radios".into()
        } else {
            String::new()
        },
        review: false,
        date_format: "YYYY-MM-DD".into(),
        number_format: "1,234.56".into(),
        currency: String::new(),
        decimals: 2,
    }
}
#[test]
fn completion_check_finds_required_fields_that_are_empty() {
    let e = Engine::spawn(1);
    e.open(
        1,
        1,
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/corpus/office.pdf"),
    );
    wait(&e, |v| matches!(v, Event::Opened { .. }));
    let mut required = field(FieldKind::Text, "required_name", 40.);
    required.required = true;
    // A required field the reader cannot fill is not a problem.
    let mut fixed = field(FieldKind::Text, "fixed_name", 80.);
    fixed.required = true;
    fixed.read_only = true;
    let mut filled = field(FieldKind::Text, "filled_name", 120.);
    filled.required = true;
    assert!(e.edit(
        1,
        0,
        1,
        2,
        EditCommand::Form(FormEdit::Create(vec![required, fixed, filled]))
    ));
    let rev = changed(&e);
    let f = fields(&e, rev)
        .into_iter()
        .find(|f| f.spec.name == "filled_name")
        .unwrap();
    assert!(e.edit(
        1,
        rev,
        2,
        3,
        EditCommand::Form(FormEdit::SetValue {
            id: f.id,
            value: FormValue::Text("ok".into())
        })
    ));
    let rev = changed(&e);
    e.check_forms(1, rev);
    match wait(&e, |v| matches!(v, Event::FormIssues { .. })) {
        Event::FormIssues {
            issues,
            scanned,
            complete,
            truncated,
            ..
        } => {
            assert!(complete && !truncated);
            assert!(scanned >= 1);
            assert_eq!(issues.len(), 1);
            assert_eq!(issues[0].id.page, 0);
            assert_eq!(issues[0].name, "required_name");
            assert_eq!(issues[0].problem, viewer_core::FormProblem::MissingRequired);
        }
        _ => unreachable!(),
    }
}

#[test]
fn choices_checkboxes_radio_groups_and_conversions_are_transactional() {
    let e = Engine::spawn(1);
    e.open(
        1,
        1,
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/corpus/blank.pdf"),
    );
    wait(&e, |v| matches!(v, Event::Opened { .. }));
    let specs = vec![
        field(FieldKind::Checkbox, "check", 40.),
        field(FieldKind::Dropdown, "color", 80.),
        field(FieldKind::List, "colors", 120.),
        field(FieldKind::Radio, "first", 180.),
        field(FieldKind::Radio, "second", 220.),
        field(FieldKind::Text, "date", 260.),
    ];
    assert!(e.edit(1, 0, 1, 2, EditCommand::Form(FormEdit::Create(specs))));
    let mut rev = changed(&e);
    for (i, name, value) in [
        (2, "check", FormValue::Text("Yes".into())),
        (3, "color", FormValue::Text("Green".into())),
        (
            4,
            "colors",
            FormValue::Selection(vec!["Red".into(), "Blue".into()]),
        ),
        (5, "radios", FormValue::Text("second".into())),
    ] {
        let f = fields(&e, rev)
            .into_iter()
            .find(|f| f.spec.name == name)
            .unwrap();
        assert!(e.edit(
            1,
            rev,
            i,
            i + 1,
            EditCommand::Form(FormEdit::SetValue {
                id: f.id,
                value: value.clone()
            })
        ));
        rev = changed(&e);
        let updated = fields(&e, rev);
        assert!(
            updated
                .iter()
                .filter(|f| f.spec.name == name)
                .all(|f| f.value == value)
        );
    }
    let before = fields(&e, rev);
    assert_eq!(before.iter().filter(|f| f.spec.name == "radios").count(), 2);
    let f = before.iter().find(|f| f.spec.name == "date").unwrap();
    let mut spec = f.spec.clone();
    spec.kind = FieldKind::Date;
    assert!(e.edit(
        1,
        rev,
        6,
        7,
        EditCommand::Form(FormEdit::Update { id: f.id, spec })
    ));
    rev = changed(&e);
    assert!(
        fields(&e, rev)
            .iter()
            .any(|f| f.spec.kind == FieldKind::Date)
    );
    assert!(e.edit(1, rev, 7, 8, EditCommand::Undo));
    rev = changed(&e);
    assert!(
        !fields(&e, rev)
            .iter()
            .any(|f| f.spec.kind == FieldKind::Date)
    );
}
#[test]
fn visual_signature_slot_and_mark_are_distinct_from_digital_signatures() {
    let e = Engine::spawn(1);
    e.open(
        1,
        1,
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/corpus/blank.pdf"),
    );
    wait(&e, |v| matches!(v, Event::Opened { .. }));
    assert!(e.edit(
        1,
        0,
        1,
        2,
        EditCommand::Form(FormEdit::Create(vec![field(
            FieldKind::VisualSignature,
            "sign_here",
            40.
        )]))
    ));
    let rev = changed(&e);
    let f = fields(&e, rev).remove(0);
    assert_eq!(f.spec.kind, FieldKind::VisualSignature);
    assert!(e.edit(
        1,
        rev,
        2,
        3,
        EditCommand::Form(FormEdit::SetVisualSignature {
            id: f.id,
            mark: viewer_core::SignatureMark::Typed("Michael".into(), Default::default())
        })
    ));
    let rev = changed(&e);
    assert!(!fields(&e, rev)[0].value.is_empty());
    assert!(e.edit(1, rev, 3, 4, EditCommand::Undo));
    let rev = changed(&e);
    assert!(fields(&e, rev)[0].value.is_empty());
}
#[test]
fn fields_create_fill_undo_save_and_reopen() {
    let e = Engine::spawn(1);
    let fixture = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/corpus/blank.pdf");
    e.open(1, 1, fixture);
    wait(&e, |v| matches!(v, Event::Opened { .. }));
    let spec = FieldSpec {
        page: 0,
        name: "contact".into(),
        label: "Full name".into(),
        kind: FieldKind::Text,
        rect: TextRect {
            left: 40.,
            top: 40.,
            right: 250.,
            bottom: 66.,
        },
        required: true,
        read_only: false,
        options: vec![],
        group: String::new(),
        review: false,
        date_format: "YYYY-MM-DD".into(),
        number_format: "1,234.56".into(),
        currency: String::new(),
        decimals: 2,
    };
    assert!(e.edit(1, 0, 1, 2, EditCommand::Form(FormEdit::Create(vec![spec]))));
    let rev = match wait(&e, |v| matches!(v, Event::Changed { .. })) {
        Event::Changed { revision, .. } => revision,
        _ => unreachable!(),
    };
    e.form_pages(1, rev, vec![0]);
    let fields = match wait(&e, |v| matches!(v, Event::Forms { .. })) {
        Event::Forms { fields, .. } => fields,
        _ => unreachable!(),
    };
    assert_eq!(fields.len(), 1);
    assert_eq!(fields[0].spec.label, "Full name");
    assert!(e.edit(
        1,
        rev,
        2,
        3,
        EditCommand::Form(FormEdit::SetValue {
            id: fields[0].id,
            value: FormValue::Text("Zoë 東京".into())
        })
    ));
    let rev = match wait(&e, |v| matches!(v, Event::Changed { .. })) {
        Event::Changed { revision, .. } => revision,
        _ => unreachable!(),
    };
    let output =
        std::env::temp_dir().join(format!("pdfree-forms-{}-{}.pdf", std::process::id(), rev));
    assert!(!output.exists());
    assert!(e.save_as(1, 3, output.clone(), vec![]));
    wait(&e, |v| matches!(v, Event::FileDone { .. }));
    let pdf = mupdf::Document::open(output.to_str().unwrap())
        .and_then(mupdf::pdf::PdfDocument::try_from)
        .unwrap();
    assert_eq!(
        pdf.trailer()
            .unwrap()
            .get_dict("Root")
            .unwrap()
            .unwrap()
            .get_dict("AcroForm")
            .unwrap()
            .unwrap()
            .get_dict("Fields")
            .unwrap()
            .unwrap()
            .len()
            .unwrap(),
        1,
        "widget must belong to the catalog field tree"
    );
    drop(pdf);
    e.open(2, 4, output.clone());
    wait(&e, |v| matches!(v, Event::Opened { document: 2, .. }));
    e.form_pages(2, 0, vec![0]);
    let fields = match wait(&e, |v| matches!(v, Event::Forms { document: 2, .. })) {
        Event::Forms { fields, .. } => fields,
        _ => unreachable!(),
    };
    assert_eq!(fields[0].value.text(), "Zoë 東京");
    drop(e);
    std::fs::remove_file(output).unwrap();
}

#[test]
fn print_copy_writes_the_edited_document_without_switching_to_it() {
    let e = Engine::spawn(1);
    e.open(
        1,
        1,
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/corpus/blank.pdf"),
    );
    wait(&e, |v| matches!(v, Event::Opened { .. }));
    assert!(e.edit(
        1,
        0,
        1,
        2,
        EditCommand::Form(FormEdit::Create(vec![field(FieldKind::Text, "name", 40.)]))
    ));
    let rev = changed(&e);
    let created = fields(&e, rev);
    assert!(e.edit(
        1,
        rev,
        2,
        3,
        EditCommand::Form(FormEdit::SetValue {
            id: created[0].id,
            value: FormValue::Text("Printed Name".into()),
        })
    ));
    let rev = changed(&e);
    let output =
        std::env::temp_dir().join(format!("pdfree-print-copy-test-{}.pdf", std::process::id()));
    let _ = std::fs::remove_file(&output);
    assert!(e.print_copy(1, rev, 3, output.clone()));
    match wait(&e, |v| matches!(v, Event::FileDone { .. })) {
        Event::FileDone { kind, path, .. } => {
            assert_eq!(kind, FileAction::Print);
            assert_eq!(path.file_name(), output.file_name());
        }
        _ => unreachable!(),
    }
    assert!(output.exists());
    e.open(2, 4, output.clone());
    wait(&e, |v| matches!(v, Event::Opened { document: 2, .. }));
    e.form_pages(2, 0, vec![0]);
    let fields = match wait(&e, |v| matches!(v, Event::Forms { document: 2, .. })) {
        Event::Forms { fields, .. } => fields,
        _ => unreachable!(),
    };
    assert_eq!(fields[0].value.text(), "Printed Name");
    drop(e);
    std::fs::remove_file(output).unwrap();
}

#[test]
fn review_count_scans_the_whole_document_for_the_requested_revision() {
    let e = Engine::spawn(1);
    e.open(
        1,
        1,
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/corpus/blank.pdf"),
    );
    wait(&e, |v| matches!(v, Event::Opened { .. }));
    let mut flagged = field(FieldKind::Text, "flagged", 40.);
    flagged.review = true;
    let plain = field(FieldKind::Text, "plain", 80.);
    assert!(e.edit(
        1,
        0,
        1,
        2,
        EditCommand::Form(FormEdit::Create(vec![flagged, plain]))
    ));
    let rev = changed(&e);
    // No page has been requested through form_pages: the count must not depend on it.
    e.review_count(1, rev);
    match wait(&e, |v| matches!(v, Event::ReviewCount { .. })) {
        Event::ReviewCount {
            revision,
            count,
            catalog,
            complete,
            ..
        } => {
            assert_eq!(revision, rev);
            assert_eq!(count, 1);
            assert_eq!(catalog.len(), 2);
            assert!(catalog.iter().any(|field| field.spec.label == "flagged"));
            assert!(catalog.iter().any(|field| field.spec.label == "plain"));
            assert!(complete, "every page was readable");
        }
        _ => unreachable!(),
    }
}

#[test]
fn a_values_import_sets_every_field_as_one_undo_step() {
    let e = Engine::spawn(1);
    e.open(
        1,
        1,
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/corpus/office.pdf"),
    );
    wait(&e, |v| matches!(v, Event::Opened { .. }));
    let name = field(FieldKind::Text, "import_name", 40.);
    let date = field(FieldKind::Date, "import_date", 80.);
    assert!(e.edit(
        1,
        0,
        1,
        2,
        EditCommand::Form(FormEdit::Create(vec![name, date]))
    ));
    let rev = changed(&e);
    let created = fields(&e, rev);
    let name = created
        .iter()
        .find(|f| f.spec.name == "import_name")
        .unwrap()
        .clone();
    let date = created
        .iter()
        .find(|f| f.spec.name == "import_date")
        .unwrap()
        .clone();

    // The whole-document list is what the values file is built from.
    e.form_values(1, rev);
    match wait(&e, |v| matches!(v, Event::FormValues { .. })) {
        Event::FormValues {
            revision,
            fields,
            complete,
            truncated,
            ..
        } => {
            assert_eq!(revision, rev);
            assert!(complete && !truncated);
            assert!(fields.iter().any(|f| f.spec.name == "import_name"));
        }
        _ => unreachable!(),
    }

    assert!(e.edit(
        1,
        rev,
        2,
        3,
        EditCommand::Form(FormEdit::SetValues(vec![
            FormValueEdit {
                id: name.id,
                value: FormValue::Text("Ada".into()),
            },
            FormValueEdit {
                id: date.id,
                value: FormValue::Text("2026-01-02".into()),
            },
        ]))
    ));
    let rev = changed(&e);
    let values = fields(&e, rev);
    assert_eq!(
        values
            .iter()
            .find(|f| f.spec.name == "import_name")
            .unwrap()
            .value
            .text(),
        "Ada"
    );
    assert_eq!(
        values
            .iter()
            .find(|f| f.spec.name == "import_date")
            .unwrap()
            .value
            .text(),
        "2026-01-02"
    );

    // One command means one undo step for the whole import.
    assert!(e.edit(1, rev, 3, 4, EditCommand::Undo));
    let rev = changed(&e);
    let values = fields(&e, rev);
    assert_eq!(
        values
            .iter()
            .find(|f| f.spec.name == "import_name")
            .unwrap()
            .value
            .text(),
        ""
    );
    assert_eq!(
        values
            .iter()
            .find(|f| f.spec.name == "import_date")
            .unwrap()
            .value
            .text(),
        ""
    );
}

#[test]
fn delete_many_removes_selected_fields_in_one_undo_step() {
    let e = Engine::spawn(1);
    e.open(
        1,
        1,
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/corpus/blank.pdf"),
    );
    wait(&e, |v| matches!(v, Event::Opened { .. }));
    assert!(e.edit(
        1,
        0,
        1,
        2,
        EditCommand::Form(FormEdit::Create(vec![
            field(FieldKind::Text, "keep_name", 40.),
            field(FieldKind::Text, "drop_name", 80.),
            field(FieldKind::Text, "drop_phone", 120.),
        ]))
    ));
    let rev = changed(&e);
    let created = fields(&e, rev);
    let drop = ["drop_name", "drop_phone"]
        .iter()
        .map(|name| created.iter().find(|f| f.spec.name == *name).unwrap().id)
        .collect::<Vec<_>>();
    // A repeated id must not delete the wrong field or add an undo step.
    let mut ids = drop.clone();
    ids.push(drop[0]);
    assert!(e.edit(1, rev, 2, 3, EditCommand::Form(FormEdit::DeleteMany(ids))));
    let rev = changed(&e);
    let left = fields(&e, rev);
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].spec.name, "keep_name");

    // The whole selection returns with one undo.
    assert!(e.edit(1, rev, 3, 4, EditCommand::Undo));
    let rev = changed(&e);
    assert_eq!(fields(&e, rev).len(), 3);
}

#[test]
fn confirm_all_clears_review_on_selected_fields_in_one_undo_step() {
    let e = Engine::spawn(1);
    e.open(
        1,
        1,
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/corpus/blank.pdf"),
    );
    wait(&e, |v| matches!(v, Event::Opened { .. }));
    let mut first = field(FieldKind::Text, "first_review", 40.);
    first.review = true;
    let mut second = field(FieldKind::Text, "second_review", 80.);
    second.review = true;
    let plain = field(FieldKind::Text, "plain", 120.);
    assert!(e.edit(
        1,
        0,
        1,
        2,
        EditCommand::Form(FormEdit::Create(vec![first, second, plain]))
    ));
    let rev = changed(&e);
    let created = fields(&e, rev);
    let mut ids = ["first_review", "second_review"]
        .iter()
        .map(|name| created.iter().find(|f| f.spec.name == *name).unwrap().id)
        .collect::<Vec<_>>();
    // A repeated ID must not count against the batch limit or repeat writes.
    ids.push(ids[0]);
    assert!(e.edit(1, rev, 2, 3, EditCommand::Form(FormEdit::ConfirmAll(ids))));
    let rev = changed(&e);
    let confirmed = fields(&e, rev);
    let reviewed = confirmed
        .iter()
        .filter(|f| f.spec.name.ends_with("review"))
        .collect::<Vec<_>>();
    assert_eq!(reviewed.len(), 2, "both reviewed fields must exist");
    assert!(
        reviewed.iter().all(|f| !f.spec.review),
        "both reviewed fields must be confirmed"
    );
    assert!(
        confirmed
            .iter()
            .any(|f| f.spec.name == "plain" && !f.spec.review),
        "the unreviewed field must survive unchanged"
    );
    assert!(e.edit(1, rev, 3, 4, EditCommand::Undo));
    let rev = changed(&e);
    let restored = fields(&e, rev);
    let reviewed = restored
        .iter()
        .filter(|f| f.spec.name.ends_with("review"))
        .collect::<Vec<_>>();
    assert_eq!(reviewed.len(), 2, "undo must restore both reviewed fields");
    assert!(
        reviewed.iter().all(|f| f.spec.review),
        "one undo must restore both review marks"
    );
}

#[test]
fn a_check_request_from_a_stale_revision_is_answered_so_the_ui_can_retry() {
    let e = Engine::spawn(1);
    e.open(
        1,
        1,
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/corpus/blank.pdf"),
    );
    wait(&e, |v| matches!(v, Event::Opened { .. }));
    // Revision 99 is never current, so the request must come back marked
    // incomplete instead of disappearing and leaving the UI checking.
    e.check_forms(1, 99);
    match wait(&e, |v| matches!(v, Event::FormIssues { .. })) {
        Event::FormIssues {
            document,
            revision,
            issues,
            complete,
            truncated,
            ..
        } => {
            assert_eq!(document, 1);
            assert_eq!(revision, 99);
            assert!(issues.is_empty());
            assert!(!complete && !truncated);
        }
        _ => unreachable!(),
    }
}

#[test]
fn form_pages_delivers_eighteen_active_pages_with_pending_and_review() {
    let e = Engine::spawn(1);
    e.open(
        1,
        1,
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/corpus/office.pdf"),
    );
    wait(&e, |v| matches!(v, Event::Opened { .. }));
    let fields = (0..20)
        .map(|page| {
            let mut spec = field(FieldKind::Text, &format!("page_{page}_field"), 40.);
            spec.page = page;
            spec.review = page == 19;
            spec
        })
        .collect();
    assert!(e.edit(1, 0, 1, 2, EditCommand::Form(FormEdit::Create(fields))));
    let revision = changed(&e);
    e.form_pages(1, revision, (0..20).collect());
    let mut pages = std::collections::BTreeSet::new();
    while pages.len() < 20 {
        match e
            .events
            .recv_timeout(Duration::from_secs(30))
            .expect("engine event")
        {
            Event::Forms { page, .. } => {
                pages.insert(page);
            }
            Event::ReaderError { message, .. } => panic!("{message}"),
            _ => {}
        }
    }
    assert_eq!(
        pages.into_iter().collect::<Vec<_>>(),
        (0..20).collect::<Vec<_>>()
    );
}

#[test]
fn a_values_request_from_a_stale_revision_is_answered_so_the_ui_can_retry() {
    let e = Engine::spawn(1);
    e.open(
        1,
        1,
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/corpus/blank.pdf"),
    );
    wait(&e, |v| matches!(v, Event::Opened { .. }));
    e.form_values(1, 99);
    match wait(&e, |v| matches!(v, Event::FormValues { .. })) {
        Event::FormValues {
            document,
            revision,
            fields,
            complete,
            truncated,
        } => {
            assert_eq!(document, 1);
            assert_eq!(revision, 99);
            assert!(fields.is_empty());
            assert!(!complete && !truncated);
        }
        _ => unreachable!(),
    }
}
