use viewer_core::sheet;
use viewer_core::{FieldKind, FieldRef, FieldSpec, FormField, FormValue, TextRect};

fn field(
    page: usize,
    widget: i32,
    name: &str,
    label: &str,
    kind: FieldKind,
    value: FormValue,
) -> FormField {
    FormField {
        id: FieldRef {
            field: widget,
            widget,
            page,
        },
        spec: FieldSpec {
            page,
            name: name.into(),
            label: label.into(),
            kind,
            rect: TextRect {
                left: 20.,
                top: 20.,
                right: 180.,
                bottom: 44.,
            },
            required: false,
            read_only: false,
            options: match kind {
                FieldKind::Dropdown | FieldKind::List => vec!["Cat".into(), "Dog".into()],
                _ => vec![],
            },
            group: String::new(),
            review: false,
            date_format: "YYYY-MM-DD".into(),
            number_format: "1,234.56".into(),
            currency: String::new(),
            decimals: 2,
        },
        value,
        // Buttons keep their states in appearance dictionaries; the records
        // carry only the on-state, like the engine returns them.
        export_values: match kind {
            FieldKind::Dropdown | FieldKind::List => vec!["Cat".into(), "Dog".into()],
            _ => vec![],
        },
        export_value: "Yes".into(),
        editable: true,
        signable: true,
        signed: false,
        authorable: true,
        reason: String::new(),
        detection: None,
        password: false,
        multi_select: kind == FieldKind::List,
    }
}

#[test]
fn import_accepts_local_number_and_currency_formats() {
    let mut money = field(
        0,
        1,
        "total",
        "Total",
        FieldKind::Number,
        FormValue::Text(String::new()),
    );
    money.spec.number_format = "1.234,56".into();
    money.spec.currency = "EUR".into();
    let plan = sheet::import(
        &[money],
        "Page,Field,Name,Type,Value\r\n1,Total,total,Number,\"1.234,56 €\"\r\n",
    )
    .unwrap();
    assert!(plan.invalid.is_empty(), "{:?}", plan.invalid);
    assert_eq!(plan.values[0].value, FormValue::Text("1234.56".into()));
}

#[test]
fn import_does_not_reinterpret_overprecise_canonical_numbers_as_grouping() {
    let mut number = field(
        0,
        1,
        "amount",
        "Amount",
        FieldKind::Number,
        FormValue::Text(String::new()),
    );
    number.spec.number_format = "1.234,56".into();
    number.spec.decimals = 2;
    let csv = "Page,Name,Value\r\n1,amount,1.239\r\n";
    let plan = sheet::import(std::slice::from_ref(&number), csv).unwrap();
    assert!(plan.values.is_empty());
    assert_eq!(plan.invalid.len(), 1);

    number.spec.decimals = 3;
    let plan = sheet::import(&[number], csv).unwrap();
    assert!(plan.invalid.is_empty());
    assert_eq!(plan.values[0].value, FormValue::Text("1.239".into()));
}

#[test]
fn export_uses_clear_names_and_quotes_special_values() {
    let mut read_only = field(
        1,
        6,
        "fixed",
        "Fixed",
        FieldKind::Text,
        FormValue::Text("keep".into()),
    );
    read_only.editable = false;
    let mut password = field(
        0,
        7,
        "secret",
        "Password",
        FieldKind::Text,
        FormValue::Text("hidden".into()),
    );
    password.password = true;
    let fields = [
        field(
            0,
            1,
            "name",
            "Name",
            FieldKind::Text,
            FormValue::Text("Ada, \"Countess\"\nLovelace".into()),
        ),
        field(
            0,
            2,
            "amount",
            "Amount",
            FieldKind::Number,
            FormValue::Text("10".into()),
        ),
        // A field with no printed label falls back to its PDF name.
        field(
            1,
            3,
            "account_code",
            " ",
            FieldKind::Text,
            FormValue::Text("A-1".into()),
        ),
        field(
            1,
            4,
            "signature",
            "Signature",
            FieldKind::VisualSignature,
            FormValue::Text(String::new()),
        ),
        read_only,
        password,
    ];
    let csv = sheet::export(&fields);
    assert_eq!(sheet::export_rows(&fields), 3);
    assert!(
        csv.starts_with("\u{feff}Page,Field,Name,Type,Value\r\n"),
        "{csv:?}"
    );
    assert!(
        csv.contains("1,Name,name,Text,\"Ada, \"\"Countess\"\"\nLovelace\"\r\n"),
        "{csv:?}"
    );
    assert!(csv.contains("1,Amount,amount,Number,10\r\n"), "{csv:?}");
    assert!(
        csv.contains("2,account_code,account_code,Text,A-1\r\n"),
        "an empty label uses the field name: {csv:?}"
    );
    assert!(!csv.contains("Password"), "{csv:?}");
    assert!(!csv.contains("Fixed"), "read-only fields are not fillable");
    assert!(!csv.contains("Signature"), "{csv:?}");
}

#[test]
fn export_neutralizes_formula_cells_and_import_restores_them() {
    let dangerous = field(
        0,
        1,
        "=name",
        "=1+1",
        FieldKind::Text,
        FormValue::Text("@SUM(A1:A2)".into()),
    );
    let negative = field(
        0,
        2,
        "negative",
        "Negative",
        FieldKind::Number,
        FormValue::Text("-1.25".into()),
    );
    let fields = [dangerous, negative];
    let csv = sheet::export(&fields);
    assert!(
        csv.contains("'=1+1,'=name,Text,'@SUM(A1:A2)\r\n"),
        "{csv:?}"
    );
    assert!(
        csv.contains("1,Negative,negative,Number,-1.25\r\n"),
        "{csv:?}"
    );

    let plan = sheet::import(&fields, &csv).unwrap();
    assert_eq!(plan.invalid, []);
    assert_eq!(plan.values.len(), 2);
    assert_eq!(plan.values[0].value, FormValue::Text("@SUM(A1:A2)".into()));
    assert_eq!(plan.values[1].value, FormValue::Text("-1.25".into()));
}

#[test]
fn text_values_round_trip_whitespace_and_crlf() {
    let value = "  indented\r\nnext\n";
    let text_field = field(
        0,
        1,
        "notes",
        "Notes",
        FieldKind::Text,
        FormValue::Text(value.into()),
    );
    let exported = sheet::export(std::slice::from_ref(&text_field));
    let csv = format!("\u{feff}\r\n{}", exported.trim_start_matches('\u{feff}'));
    let plan = sheet::import(&[text_field], &csv).unwrap();
    assert_eq!(plan.values.len(), 1);
    assert_eq!(plan.values[0].value, FormValue::Text(value.into()));
}

#[test]
fn import_matches_page_and_name_and_reports_rows_without_a_field() {
    let fields = [
        field(
            0,
            1,
            "first_name",
            "Name",
            FieldKind::Text,
            FormValue::Text(String::new()),
        ),
        field(
            0,
            2,
            "second_name",
            "Name",
            FieldKind::Text,
            FormValue::Text(String::new()),
        ),
        field(
            1,
            3,
            "when",
            "Date",
            FieldKind::Date,
            FormValue::Text(String::new()),
        ),
    ];
    let csv = "Page,Field,Type,Value\r\n\
               1,Name,Text,Ada\r\n\
               1,Name,Text,Grace\r\n\
               2,Date,Date,2026-02-30\r\n\
               3,Ghost,Text,x\r\n\
               1,,Text,x\r\n";
    let plan = sheet::import(&fields, csv).unwrap();
    assert_eq!(plan.values.len(), 2);
    assert_eq!(plan.values[0].id.widget, 1);
    assert_eq!(plan.values[0].value, FormValue::Text("Ada".into()));
    assert_eq!(plan.values[1].id.widget, 2);
    assert_eq!(plan.values[1].value, FormValue::Text("Grace".into()));
    assert_eq!(plan.invalid.len(), 1);
    assert_eq!(plan.invalid[0].line, 4);
    assert_eq!(
        plan.invalid[0].detail,
        "page 2 · Date: Enter a date as YYYY-MM-DD (for example 2026-12-31)."
    );
    assert_eq!(plan.unmatched.len(), 2);
    assert_eq!(plan.unmatched[0].line, 5);
    assert_eq!(plan.unmatched[0].detail, "page 3 · Ghost");
    assert_eq!(plan.unmatched[1].line, 6);
    assert_eq!(plan.unmatched[1].detail, "page 1 · no field name");
}

#[test]
fn import_uses_stable_names_and_accepts_name_only_files() {
    let fields = [
        field(
            0,
            1,
            "p1_name",
            "Name",
            FieldKind::Text,
            FormValue::Text(String::new()),
        ),
        field(
            0,
            2,
            "p1_name_2",
            "Name",
            FieldKind::Text,
            FormValue::Text(String::new()),
        ),
    ];
    let csv = "Page,Field,Name,Type,Value\r\n\
               1,Name,p1_name_2,Text,Grace\r\n\
               1,Name,p1_name,Text,Ada\r\n\
               1,Name,p1_missing,Text,x\r\n";
    let plan = sheet::import(&fields, csv).unwrap();
    assert_eq!(plan.values.len(), 2);
    // The stable name picks the right field even when the labels are equal.
    assert_eq!(plan.values[0].id.widget, 2);
    assert_eq!(plan.values[0].value, FormValue::Text("Grace".into()));
    assert_eq!(plan.values[1].id.widget, 1);
    assert_eq!(plan.values[1].value, FormValue::Text("Ada".into()));
    assert_eq!(plan.unmatched.len(), 1);
    assert_eq!(plan.unmatched[0].detail, "page 1 · p1_missing");

    // A file can leave out Field when every row has a stable Name.
    let plan = sheet::import(&fields, "Page,Name,Value\r\n1,p1_name_2,Ada\r\n").unwrap();
    assert_eq!(plan.values.len(), 1);
    assert_eq!(plan.values[0].id.widget, 2);
    assert_eq!(plan.values[0].value, FormValue::Text("Ada".into()));
}

#[test]
fn radio_group_is_one_row_with_one_key() {
    let mut first = field(
        0,
        1,
        "p1_choice",
        "First",
        FieldKind::Radio,
        FormValue::Text("Second".into()),
    );
    first.spec.group = "p1_choice".into();
    first.export_value = "First".into();
    let mut second = field(
        0,
        2,
        "p1_choice",
        "Second",
        FieldKind::Radio,
        FormValue::Text("Second".into()),
    );
    second.id.field = first.id.field;
    second.spec.group = "p1_choice".into();
    second.export_value = "Second".into();
    let fields = [first, second];
    let csv = sheet::export(&fields);
    assert_eq!(sheet::export_rows(&fields), 1);
    assert!(
        csv.contains("1,Second,p1_choice,Radio button,Second\r\n"),
        "{csv}"
    );
    let plan = sheet::import(&fields, "Page,Name,Value\r\n1,p1_choice,Second\r\n").unwrap();
    assert_eq!(plan.values.len(), 1);
    assert_eq!(plan.values[0].id.widget, 1);
    assert_eq!(plan.values[0].value, FormValue::Text("Second".into()));
}

#[test]
fn label_only_radio_rows_match_group_representatives_before_siblings() {
    let mut first_no = field(
        0,
        1,
        "question_one",
        "No",
        FieldKind::Radio,
        FormValue::Text("Off".into()),
    );
    first_no.id.field = 10;
    first_no.spec.group = "question_one".into();
    first_no.export_value = "No".into();
    let mut first_yes = field(
        0,
        2,
        "question_one",
        "Yes",
        FieldKind::Radio,
        FormValue::Text("Off".into()),
    );
    first_yes.id.field = 10;
    first_yes.spec.group = "question_one".into();
    first_yes.export_value = "Yes".into();
    let mut second_yes = field(
        0,
        3,
        "question_two",
        "Yes",
        FieldKind::Radio,
        FormValue::Text("Off".into()),
    );
    second_yes.id.field = 20;
    second_yes.spec.group = "question_two".into();
    second_yes.export_value = "Yes".into();
    let mut second_no = field(
        0,
        4,
        "question_two",
        "No",
        FieldKind::Radio,
        FormValue::Text("Off".into()),
    );
    second_no.id.field = 20;
    second_no.spec.group = "question_two".into();
    second_no.export_value = "No".into();

    let fields = [first_no, first_yes, second_yes, second_no];
    let plan = sheet::import(&fields, "Page,Field,Value\r\n1,Yes,Yes\r\n").unwrap();
    assert!(plan.invalid.is_empty(), "{:?}", plan.invalid);
    assert_eq!(plan.values.len(), 1);
    assert_eq!(plan.values[0].id.field, 20);
    assert_eq!(plan.values[0].id.widget, 3);
}

#[test]
fn label_only_radio_matching_skips_a_locked_group_member() {
    let mut locked_no = field(
        0,
        1,
        "question",
        "No",
        FieldKind::Radio,
        FormValue::Text("Off".into()),
    );
    locked_no.id.field = 10;
    locked_no.editable = false;
    locked_no.export_value = "No".into();
    let mut editable_yes = field(
        0,
        2,
        "question",
        "Yes",
        FieldKind::Radio,
        FormValue::Text("Off".into()),
    );
    editable_yes.id.field = 10;
    editable_yes.export_value = "Yes".into();
    let same_label_text = field(
        0,
        3,
        "yes_text",
        "Yes",
        FieldKind::Text,
        FormValue::Text(String::new()),
    );

    let fields = [locked_no, editable_yes, same_label_text];
    let plan = sheet::import(&fields, "Page,Field,Value\r\n1,Yes,Yes\r\n").unwrap();
    assert!(plan.invalid.is_empty(), "{:?}", plan.invalid);
    assert_eq!(plan.values.len(), 1);
    assert_eq!(plan.values[0].id.field, 10);
    assert_eq!(plan.values[0].id.widget, 2);
}

#[test]
fn radio_export_and_import_keep_members_across_pages() {
    let mut first = field(
        0,
        1,
        "choice",
        "First",
        FieldKind::Radio,
        FormValue::Text("Second".into()),
    );
    first.id.field = 42;
    first.spec.group = "choice".into();
    first.export_value = "First".into();
    let mut second = field(
        1,
        2,
        "choice",
        "Second",
        FieldKind::Radio,
        FormValue::Text("Second".into()),
    );
    second.id.field = 42;
    second.spec.group = "choice".into();
    second.export_value = "Second".into();
    let fields = [first, second];
    let csv = sheet::export(&fields);
    assert_eq!(sheet::export_rows(&fields), 1);
    assert!(
        csv.contains("1,First,choice,Radio button,Second\r\n"),
        "{csv}"
    );

    let plan = sheet::import(&fields, &csv).unwrap();
    assert!(plan.invalid.is_empty(), "{:?}", plan.invalid);
    assert_eq!(plan.values.len(), 1);
    assert_eq!(plan.values[0].id.field, 42);
    assert_eq!(plan.values[0].value, FormValue::Text("Second".into()));

    let label_only = csv.replace("First,choice,", "First,,");
    let plan = sheet::import(&fields, &label_only).unwrap();
    assert!(plan.unmatched.is_empty(), "{:?}", plan.unmatched);
    assert_eq!(plan.values.len(), 1);
    assert_eq!(plan.values[0].value, FormValue::Text("Second".into()));
}

#[test]
fn import_reports_read_only_password_and_signature_fields_as_blocked() {
    let mut read_only = field(
        0,
        1,
        "fixed",
        "Fixed",
        FieldKind::Text,
        FormValue::Text("keep".into()),
    );
    read_only.editable = false;
    let mut password = field(
        0,
        2,
        "secret",
        "Password",
        FieldKind::Text,
        FormValue::Text("hidden".into()),
    );
    password.password = true;
    let signature = field(
        0,
        3,
        "sign",
        "Signature",
        FieldKind::VisualSignature,
        FormValue::Text(String::new()),
    );
    let name = field(
        0,
        4,
        "name",
        "Name",
        FieldKind::Text,
        FormValue::Text(String::new()),
    );
    let csv = "Page,Field,Name,Type,Value\r\n\
               1,Fixed,fixed,Text,x\r\n\
               1,Password,,Text,x\r\n\
               1,Password,secret,Text,y\r\n\
               1,Signature,sign,Text,x\r\n\
               1,Name,name,Text,Ada\r\n\
               1,Ghost,ghost,Text,x\r\n";
    let plan = sheet::import(&[read_only, password, signature, name], csv).unwrap();
    assert_eq!(plan.values.len(), 1, "only the fillable row applies");
    assert_eq!(plan.values[0].id.widget, 4);
    assert_eq!(plan.values[0].value, FormValue::Text("Ada".into()));
    assert_eq!(plan.blocked.len(), 4, "repeated blocked rows also say so");
    assert_eq!(
        plan.blocked[0].detail,
        "page 1 · fixed: the field is read-only"
    );
    assert_eq!(
        plan.blocked[1].detail,
        "page 1 · Password: the field is a password"
    );
    assert_eq!(
        plan.blocked[2].detail,
        "page 1 · secret: the field is a password"
    );
    assert_eq!(
        plan.blocked[3].detail,
        "page 1 · sign: a signature field is not in the values file"
    );
    assert_eq!(plan.unmatched.len(), 1);
    assert_eq!(plan.unmatched[0].detail, "page 1 · ghost");
    assert!(plan.invalid.is_empty());
}

#[test]
fn import_uses_the_engine_reason_for_other_locked_fields() {
    let mut scripted = field(
        0,
        1,
        "total",
        "Total",
        FieldKind::Number,
        FormValue::Text("10".into()),
    );
    scripted.editable = false;
    scripted.reason = "Scripted or calculated field".into();
    let mut signed = field(
        0,
        2,
        "name",
        "Name",
        FieldKind::Text,
        FormValue::Text("Ada".into()),
    );
    signed.editable = false;
    signed.reason = "Signed document".into();
    let csv = "Page,Name,Value\r\n1,total,20\r\n1,name,Ada\r\n";
    let plan = sheet::import(&[scripted, signed], csv).unwrap();
    assert!(plan.values.is_empty());
    assert_eq!(
        plan.blocked[0].detail,
        "page 1 · total: the field is locked (Scripted or calculated field)"
    );
    assert_eq!(
        plan.blocked[1].detail,
        "page 1 · name: the field is locked (Signed document)"
    );
    assert!(plan.unmatched.is_empty());
}

#[test]
fn import_reports_a_digital_signature_field_as_blocked() {
    let mut signature = field(
        0,
        1,
        "signature",
        "Signature",
        FieldKind::DigitalSignature,
        FormValue::Text(String::new()),
    );
    signature.editable = false;
    signature.reason = "Digital signature field".into();
    let plan = sheet::import(&[signature], "Page,Name,Value\r\n1,signature,x\r\n").unwrap();
    assert!(plan.values.is_empty());
    assert!(plan.unmatched.is_empty());
    assert_eq!(
        plan.blocked[0].detail,
        "page 1 · signature: a signature field is not in the values file"
    );
}

#[test]
fn import_prefers_a_fillable_field_over_a_blocked_one_with_the_same_name() {
    let mut locked = field(
        0,
        1,
        "p1_name",
        "Name",
        FieldKind::Text,
        FormValue::Text(String::new()),
    );
    locked.editable = false;
    let open = field(
        0,
        2,
        "p1_name",
        "Name",
        FieldKind::Text,
        FormValue::Text(String::new()),
    );
    let plan = sheet::import(&[locked, open], "Page,Name,Value\r\n1,p1_name,Ada\r\n").unwrap();
    assert!(plan.blocked.is_empty(), "the fillable copy must win");
    assert_eq!(plan.values.len(), 1);
    assert_eq!(plan.values[0].id.widget, 2);
    assert_eq!(plan.values[0].value, FormValue::Text("Ada".into()));
}

#[test]
fn import_keeps_a_blocked_field_in_label_order() {
    let mut first = field(
        0,
        1,
        "p1_notes",
        "Notes",
        FieldKind::Text,
        FormValue::Text(String::new()),
    );
    first.editable = false;
    let second = field(
        0,
        2,
        "p1_notes_2",
        "Notes",
        FieldKind::Text,
        FormValue::Text(String::new()),
    );
    let csv = "Page,Field,Value\r\n1,Notes,one\r\n1,Notes,two\r\n";
    let plan = sheet::import(&[first, second], csv).unwrap();
    assert_eq!(plan.values.len(), 1);
    assert_eq!(plan.values[0].id.widget, 2);
    assert_eq!(plan.values[0].value, FormValue::Text("two".into()));
    assert_eq!(plan.blocked.len(), 1);
    assert_eq!(plan.blocked[0].line, 2);
    assert_eq!(
        plan.blocked[0].detail,
        "page 1 · Notes: the field is read-only"
    );
}

#[test]
fn import_reports_duplicate_stable_names() {
    let fields = [field(
        0,
        1,
        "p1_name",
        "Name",
        FieldKind::Text,
        FormValue::Text(String::new()),
    )];
    let csv = "Page,Name,Value\r\n\
               1,p1_name,Ada\r\n\
               1,p1_name,Grace\r\n";
    let plan = sheet::import(&fields, csv).unwrap();
    assert!(plan.values.is_empty());
    assert!(plan.unmatched.is_empty());
    assert_eq!(plan.invalid.len(), 2);
    assert_eq!(plan.invalid[0].line, 2);
    assert_eq!(plan.invalid[1].line, 3);
}

#[test]
fn import_coalesces_identical_rows_for_a_shared_parent_field() {
    let mut first = field(
        0,
        1,
        "shared_name",
        "Name",
        FieldKind::Text,
        FormValue::Text(String::new()),
    );
    first.id.field = 42;
    let mut second = field(
        1,
        2,
        "shared_name",
        "Name",
        FieldKind::Text,
        FormValue::Text(String::new()),
    );
    second.id.field = 42;

    let plan = sheet::import(
        &[first, second],
        "Page,Name,Value\r\n1,shared_name,Ada\r\n2,shared_name,Ada\r\n",
    )
    .unwrap();
    assert_eq!(plan.values.len(), 1);
    assert!(plan.invalid.is_empty());
    assert!(plan.unmatched.is_empty());
    assert_eq!(plan.values[0].id.field, 42);
    assert_eq!(plan.values[0].value, FormValue::Text("Ada".into()));
}

#[test]
fn import_rejects_conflicting_rows_for_a_shared_parent_field() {
    let mut first = field(
        0,
        1,
        "shared_name",
        "Name",
        FieldKind::Text,
        FormValue::Text(String::new()),
    );
    first.id.field = 42;
    let mut second = field(
        1,
        2,
        "shared_name",
        "Name",
        FieldKind::Text,
        FormValue::Text(String::new()),
    );
    second.id.field = 42;

    let plan = sheet::import(
        &[first, second],
        "Page,Name,Value\r\n1,shared_name,Ada\r\n1,shared_name,Ada\r\n2,shared_name,Grace\r\n",
    )
    .unwrap();
    assert!(plan.values.is_empty());
    assert_eq!(plan.invalid.len(), 3);
    assert_eq!(plan.invalid[0].line, 2);
    assert_eq!(plan.invalid[1].line, 3);
    assert_eq!(plan.invalid[2].line, 4);
}

#[test]
fn radio_rows_reject_conflicts_but_keep_legacy_off_rows() {
    let mut first = field(
        0,
        1,
        "choice",
        "First",
        FieldKind::Radio,
        FormValue::Text("Off".into()),
    );
    first.id.field = 42;
    first.export_value = "First".into();
    let mut second = field(
        0,
        2,
        "choice",
        "Second",
        FieldKind::Radio,
        FormValue::Text("Off".into()),
    );
    second.id.field = 42;
    second.export_value = "Second".into();
    let fields = [first, second];

    let named = sheet::import(
        &fields,
        "Page,Name,Value\r\n1,choice,First\r\n1,choice,Second\r\n",
    )
    .unwrap();
    assert!(named.values.is_empty());
    assert_eq!(named.invalid.len(), 2);

    let legacy = sheet::import(
        &fields,
        "Page,Field,Value\r\n1,First,Off\r\n1,Second,Second\r\n",
    )
    .unwrap();
    assert!(legacy.invalid.is_empty());
    assert_eq!(legacy.values.len(), 1);
    assert_eq!(legacy.values[0].value, FormValue::Text("Second".into()));
}

#[test]
fn import_requires_a_value_cell_but_accepts_an_explicit_empty_cell() {
    let field = field(
        0,
        1,
        "name",
        "Name",
        FieldKind::Text,
        FormValue::Text("Ada".into()),
    );

    let missing = sheet::import(
        std::slice::from_ref(&field),
        "Page,Name,Value\r\n1,name\r\n",
    )
    .unwrap();
    assert!(missing.values.is_empty());
    assert_eq!(missing.invalid.len(), 1);
    assert!(missing.invalid[0].detail.contains("missing Value cell"));

    let empty = sheet::import(&[field], "Page,Name,Value\r\n1,name,\r\n").unwrap();
    assert!(empty.invalid.is_empty());
    assert_eq!(empty.values.len(), 1);
    assert_eq!(empty.values[0].value, FormValue::Text(String::new()));
}

#[test]
fn import_reads_quoted_cells_and_choice_values() {
    let fields = [
        field(
            0,
            1,
            "colour",
            "Colour, shade",
            FieldKind::Dropdown,
            FormValue::Text(String::new()),
        ),
        field(
            0,
            2,
            "agree",
            "Agree",
            FieldKind::Checkbox,
            FormValue::Text("Off".into()),
        ),
        field(
            0,
            3,
            "pets",
            "Pets",
            FieldKind::List,
            FormValue::Selection(vec![]),
        ),
    ];
    let csv = "Field,Value,Page\r\n\
               \"Colour, shade\",Cat,1\r\n\
               Agree,yes,1\r\n\
               Pets,\"Cat\r\nDog\",1\r\n";
    let plan = sheet::import(&fields, csv).unwrap();
    assert_eq!(plan.invalid, []);
    assert_eq!(plan.unmatched, []);
    assert_eq!(plan.values.len(), 3);
    assert_eq!(plan.values[0].value, FormValue::Text("Cat".into()));
    assert_eq!(plan.values[1].value, FormValue::Text("Yes".into()));
    assert_eq!(
        plan.values[2].value,
        FormValue::Selection(vec!["Cat".into(), "Dog".into()])
    );
}

#[test]
fn import_accepts_button_values_and_normalizes_dates() {
    let agree = field(
        0,
        1,
        "agree",
        "Agree",
        FieldKind::Checkbox,
        FormValue::Text("Off".into()),
    );
    let mut first = field(
        0,
        2,
        "pick_one",
        "First",
        FieldKind::Radio,
        FormValue::Text("Off".into()),
    );
    first.spec.group = "pick".into();
    first.export_value = "First".into();
    let mut second = field(
        0,
        3,
        "pick_two",
        "Second",
        FieldKind::Radio,
        FormValue::Text("Off".into()),
    );
    second.id.field = first.id.field;
    second.spec.group = "pick".into();
    second.export_value = "Second".into();
    let when = field(
        0,
        4,
        "when",
        "When",
        FieldKind::Date,
        FormValue::Text(String::new()),
    );
    let csv = "Page,Field,Type,Value\r\n\
               1,Agree,Checkbox,Yes\r\n\
               1,Second,Radio,Second\r\n\
               1,When,Date,01/02/2026\r\n";
    let plan = sheet::import(&[agree, first, second, when], csv).unwrap();
    assert_eq!(
        plan.invalid,
        [],
        "the exported button values must be accepted"
    );
    assert_eq!(plan.unmatched, []);
    assert_eq!(plan.values.len(), 3);
    assert_eq!(plan.values[0].value, FormValue::Text("Yes".into()));
    // A radio row applies to the member it names, not the first member.
    assert_eq!(plan.values[1].id.widget, 3);
    assert_eq!(plan.values[1].value, FormValue::Text("Second".into()));
    // A spreadsheet's date variant is stored in the field's own format.
    assert_eq!(plan.values[2].value, FormValue::Text("2026-01-02".into()));
}

#[test]
fn import_rejects_a_file_without_the_required_columns() {
    let error = sheet::import(&[], "Page,Field\r\n1,Name\r\n").unwrap_err();
    assert!(error.contains("Value"), "{error}");
    let error = sheet::import(&[], "Page,Type,Value\r\n1,Text,x\r\n").unwrap_err();
    assert!(error.contains("Field or Name"), "{error}");
    let error = sheet::import(&[], "Page,Field,Value\r\n1,Name,\"open\r\n").unwrap_err();
    assert!(error.contains("quoted"), "{error}");
    let error = sheet::import(&[], "").unwrap_err();
    assert!(error.contains("empty"), "{error}");
}
