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
            field: 1,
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
    assert_eq!(plan.values.len(), 1);
    assert_eq!(plan.values[0].value, FormValue::Text("Ada".into()));
    assert_eq!(plan.unmatched.len(), 1);
    assert_eq!(
        plan.unmatched[0].detail,
        "page 1 · p1_name (more than one row)"
    );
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
