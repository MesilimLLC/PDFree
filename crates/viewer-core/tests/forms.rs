use viewer_core::{FieldKind, FieldSpec, FormValue, TextRect};

fn spec(kind: FieldKind) -> FieldSpec {
    FieldSpec {
        page: 0,
        name: "name".into(),
        label: "Name".into(),
        kind,
        rect: TextRect {
            left: 20.,
            top: 20.,
            right: 180.,
            bottom: 44.,
        },
        required: false,
        read_only: false,
        options: vec![],
        group: String::new(),
        review: false,
        date_format: "YYYY-MM-DD".into(),
        number_format: "1,234.56".into(),
        currency: String::new(),
        decimals: 2,
    }
}

#[test]
fn number_precision_changes_validate_the_stored_canonical_value() {
    let mut number = spec(FieldKind::Number);
    number.number_format = "1.234,56".into();
    number.decimals = 3;
    let value = FormValue::Text("1.239".into());
    assert!(number.validate_value(&value).is_ok());
    number.decimals = 2;
    assert!(number.validate_value(&value).is_err());
}

#[test]
fn completion_check_lists_missing_required_and_invalid_values() {
    use viewer_core::{FieldRef, FormField, FormProblem, page_issues};
    let entry = |name: &str, kind: FieldKind, required: bool, value: FormValue, read_only: bool| {
        FormField {
            id: FieldRef {
                field: match name {
                    "name" => 1,
                    "spaces" => 2,
                    "when" => 3,
                    "fixed" => 4,
                    "note" => 5,
                    _ => 6,
                },
                widget: 1,
                page: 2,
            },
            spec: FieldSpec {
                name: name.into(),
                label: name.into(),
                required,
                read_only,
                ..spec(kind)
            },
            value,
            export_values: vec![],
            export_value: "Yes".into(),
            editable: true,
            signable: true,
            signed: false,
            authorable: true,
            reason: String::new(),
            detection: None,
            password: false,
            multi_select: false,
        }
    };
    let fields = [
        entry(
            "name",
            FieldKind::Text,
            true,
            FormValue::Text(String::new()),
            false,
        ),
        // Spaces alone are not a value.
        entry(
            "spaces",
            FieldKind::Text,
            true,
            FormValue::Text("   ".into()),
            false,
        ),
        entry(
            "when",
            FieldKind::Date,
            false,
            FormValue::Text("2026-02-30".into()),
            false,
        ),
        // A read-only field cannot be filled, so it never counts as missing.
        entry(
            "fixed",
            FieldKind::Text,
            true,
            FormValue::Text(String::new()),
            true,
        ),
        entry(
            "note",
            FieldKind::Text,
            true,
            FormValue::Text("ok".into()),
            false,
        ),
    ];
    let issues = page_issues(&fields);
    assert_eq!(issues.len(), 3);
    assert_eq!(issues[0].name, "name");
    assert_eq!(
        issues[0].id,
        FieldRef {
            field: 1,
            widget: 1,
            page: 2,
        }
    );
    assert_eq!(issues[0].problem, FormProblem::MissingRequired);
    assert!(issues[0].detail.is_empty());
    assert_eq!(issues[1].name, "spaces");
    assert_eq!(issues[1].problem, FormProblem::MissingRequired);
    assert_eq!(issues[2].name, "when");
    assert_eq!(issues[2].problem, FormProblem::InvalidValue);
    assert!(issues[2].detail.contains("date"), "{}", issues[2].detail);
}

#[test]
fn radio_group_issues_are_reported_once_per_field() {
    use viewer_core::{FieldRef, FormField, page_issues};
    let member = |widget: i32, label: &str| FormField {
        id: FieldRef {
            field: 7,
            widget,
            page: 1,
        },
        spec: FieldSpec {
            page: 1,
            name: "choice".into(),
            label: label.into(),
            kind: FieldKind::Radio,
            group: "choice".into(),
            required: true,
            ..spec(FieldKind::Radio)
        },
        value: FormValue::Text("Off".into()),
        export_values: vec![],
        export_value: "Off".into(),
        editable: true,
        signable: false,
        signed: false,
        authorable: true,
        reason: String::new(),
        detection: None,
        password: false,
        multi_select: false,
    };
    let issues = page_issues(&[member(1, "Standard"), member(2, "Express")]);
    assert_eq!(issues.len(), 1, "one parent field produces one issue");
    assert_eq!(issues[0].label, "Standard");
    assert_eq!(issues[0].id.widget, 1);
}

#[test]
fn completion_check_skips_required_fields_that_cannot_be_edited() {
    use viewer_core::{FieldRef, FormField, page_issues};
    let mut scripted = FormField {
        id: FieldRef {
            field: 8,
            widget: 1,
            page: 0,
        },
        spec: FieldSpec {
            required: true,
            ..spec(FieldKind::Text)
        },
        value: FormValue::Text(String::new()),
        export_values: vec![],
        export_value: String::new(),
        editable: false,
        signable: false,
        signed: false,
        authorable: true,
        reason: "Scripted or calculated field".into(),
        detection: None,
        password: false,
        multi_select: false,
    };
    scripted.spec.read_only = false;
    assert!(page_issues(&[scripted]).is_empty());
}

#[test]
fn typed_values_reject_invalid_input_without_coercion() {
    let number = spec(FieldKind::Number);
    assert!(
        number
            .validate_value(&FormValue::Text("NaN".into()))
            .is_err()
    );
    // A comma with one or two trailing digits is a local decimal marker.
    assert!(
        number
            .validate_value(&FormValue::Text("1,23".into()))
            .is_ok()
    );
    assert!(
        number
            .validate_value(&FormValue::Text("-123456789012345678.25".into()))
            .is_ok()
    );
    let date = spec(FieldKind::Date);
    assert!(
        date.validate_value(&FormValue::Text("2026-02-29".into()))
            .is_err()
    );
    assert!(
        date.validate_value(&FormValue::Text("2028-02-29".into()))
            .is_ok()
    );
    assert!(date.validate_value(&FormValue::Text(String::new())).is_ok());
}

#[test]
fn local_date_number_and_currency_formats_are_accepted() {
    let mut date = spec(FieldKind::Date);
    date.date_format = "DD.MM.YYYY".into();
    assert!(
        date.validate_value(&FormValue::Text("31.12.2026".into()))
            .is_ok()
    );
    assert!(
        date.validate_value(&FormValue::Text("31/12/2026".into()))
            .is_ok()
    );
    assert!(
        date.validate_value(&FormValue::Text("2026-12-31".into()))
            .is_ok()
    );
    assert!(
        date.validate_value(&FormValue::Text("31.02.2026".into()))
            .is_err()
    );

    let mut money = spec(FieldKind::Number);
    money.number_format = "1.234,56".into();
    money.currency = "EUR".into();
    assert!(money.validate().is_ok());
    assert!(
        money
            .validate_value(&FormValue::Text("1.234,56 €".into()))
            .is_ok()
    );
    assert!(
        money
            .validate_value(&FormValue::Text("€ 1.234,567".into()))
            .is_err()
    );
    assert!(
        money
            .validate_value(&FormValue::Text("1234.56".into()))
            .is_ok()
    );

    let malformed = viewer_core::display_number("not-a-number", &money, viewer_core::Locale::EsEs);
    assert_eq!(malformed, "not-a-number");

    money.number_format = "nonsense".into();
    assert!(money.validate().is_err());
    money.number_format = "1.234,56".into();
    money.currency = "XYZ".into();
    assert!(money.validate().is_err());
}

#[test]
fn field_validation_rejects_degenerate_geometry_and_bad_options() {
    let mut f = spec(FieldKind::Text);
    f.rect.right = f.rect.left;
    assert!(f.validate().is_err());
    f = spec(FieldKind::Dropdown);
    assert!(f.validate().is_err());
    f.options = vec!["One".into(), "One".into()];
    assert!(f.validate().is_err());
    f.options = vec!["One".into(), "Two".into()];
    assert!(f.validate().is_ok());
    assert!(f.validate_value(&FormValue::Text("Three".into())).is_err());
}

#[test]
fn literal_off_is_a_real_text_value_and_image_headers_are_bounded() {
    assert!(!FormValue::Text("Off".into()).is_empty());
    assert!(
        spec(FieldKind::Text)
            .validate_value(&FormValue::Text("Off".into()))
            .is_ok()
    );
    let mut png = vec![0_u8; 24];
    png[..8].copy_from_slice(b"\x89PNG\r\n\x1a\n");
    png[12..16].copy_from_slice(b"IHDR");
    png[16..20].copy_from_slice(&9000_u32.to_be_bytes());
    png[20..24].copy_from_slice(&10_u32.to_be_bytes());
    assert!(viewer_core::signature_image_size(&png).is_err());
}
