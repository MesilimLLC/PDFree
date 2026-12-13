//! Spreadsheet exchange of form values: one CSV row per fillable field.
//!
//! The file has a header and five columns: page, field label, stable name,
//! type, and value. Import matches rows by page and stable name, or by page
//! and label for old four-column files. It reports rows that match no field,
//! rows that match a field the file cannot fill, and values a field cannot
//! take. It never applies a row it cannot identify.
use crate::forms::{FieldKind, FormField, FormValue, FormValueEdit};

pub const SHEET_HEADER: [&str; 5] = ["Page", "Field", "Name", "Type", "Value"];

/// The field holds a value this file can carry. Signatures are not text
/// values, passwords must not be written to a plain file, and a read-only
/// field cannot be filled.
fn exchangeable(field: &FormField) -> bool {
    field.editable
        && !field.password
        && (field.spec.kind.is_text()
            || matches!(
                field.spec.kind,
                FieldKind::Checkbox | FieldKind::Radio | FieldKind::Dropdown | FieldKind::List
            ))
}

/// Why a field that matched a row cannot take its value. `None` means the
/// field can be filled from the file.
fn blocked_reason(field: &FormField) -> Option<String> {
    if field.password {
        return Some("the field is a password".into());
    }
    if !field.editable {
        // The engine names the real cause; keep the panel and this report
        // in agreement instead of calling every locked field read-only.
        return Some(match field.reason.as_str() {
            "" | "Read-only field" => "the field is read-only".into(),
            "Digital signature field" => "a signature field is not in the values file".into(),
            other => format!("the field is locked ({other})"),
        });
    }
    if matches!(
        field.spec.kind,
        FieldKind::VisualSignature | FieldKind::DigitalSignature
    ) {
        Some("a signature field is not in the values file".into())
    } else {
        None
    }
}

/// The visible label of a field, or its stable name when the page has no label.
pub fn field_label(field: &FormField) -> &str {
    let label = field.spec.label.trim();
    if label.is_empty() {
        &field.spec.name
    } else {
        label
    }
}

/// The stable name of a field, generated from its page and label when the
/// field was created. It does not change when the label changes.
pub fn field_name(field: &FormField) -> &str {
    &field.spec.name
}

fn quote(cell: &str) -> String {
    if cell.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", cell.replace('"', "\"\""))
    } else {
        cell.to_string()
    }
}

/// Fields that need a row. A radio group is one field, so only its first
/// exchangeable member writes a row; every member shares the group name.
fn exportable(fields: &[FormField]) -> impl Iterator<Item = &FormField> {
    let mut groups = std::collections::BTreeSet::new();
    fields.iter().filter(move |field| {
        exchangeable(field)
            && (field.spec.kind != FieldKind::Radio
                || field.spec.group.is_empty()
                || groups.insert(field.spec.group.clone()))
    })
}

/// Number of rows `export` writes for this field list.
pub fn export_rows(fields: &[FormField]) -> usize {
    exportable(fields).count()
}

/// The whole fillable form as CSV, in page and field order. The UTF-8 byte
/// order mark lets spreadsheet programs read the labels and values correctly.
pub fn export(fields: &[FormField]) -> String {
    let mut out = String::from("\u{feff}");
    out.push_str(&SHEET_HEADER.join(","));
    out.push_str("\r\n");
    for field in exportable(fields) {
        let mut label = field_label(field);
        let mut value = field.value.text();
        if field.spec.kind == FieldKind::Radio && !field.spec.group.is_empty() {
            // Name the row after the selected member so the label and value agree.
            let selected = fields.iter().find(|other| {
                other.spec.page == field.spec.page
                    && other.spec.kind == FieldKind::Radio
                    && other.spec.group == field.spec.group
                    && !other.value.text().is_empty()
                    && !other.value.text().eq_ignore_ascii_case("off")
            });
            if let Some(selected) = selected {
                value = selected.value.text();
            }
            if let Some(member) = fields.iter().find(|other| {
                other.spec.page == field.spec.page
                    && other.spec.kind == FieldKind::Radio
                    && other.spec.group == field.spec.group
                    && !other.export_value.is_empty()
                    && other.export_value == value
            }) {
                label = field_label(member);
            }
        }
        for cell in [
            (field.spec.page + 1).to_string(),
            label.to_string(),
            field_name(field).to_string(),
            field.spec.kind.label().to_string(),
            value,
        ] {
            out.push_str(&quote(&cell));
            out.push(',');
        }
        out.pop();
        out.push_str("\r\n");
    }
    out
}

struct Row {
    line: usize,
    cells: Vec<String>,
}

/// Parse RFC 4180 style CSV. A quoted value may contain commas, quotes, and
/// line breaks. Empty lines are dropped.
fn parse(text: &str) -> Result<Vec<Row>, String> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut rows = Vec::new();
    let mut cells = Vec::new();
    let mut cell = String::new();
    let mut quoted = false;
    let mut line = 1;
    let mut row_line = 1;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if quoted {
            match c {
                '"' => {
                    if chars.peek() == Some(&'"') {
                        chars.next();
                        cell.push('"');
                    } else {
                        quoted = false;
                    }
                }
                '\r' if chars.peek() == Some(&'\n') => {
                    chars.next();
                    cell.push('\n');
                    line += 1;
                }
                '\n' => {
                    cell.push('\n');
                    line += 1;
                }
                _ => cell.push(c),
            }
            continue;
        }
        match c {
            '"' if cell.is_empty() => quoted = true,
            ',' => cells.push(std::mem::take(&mut cell)),
            '\r' if chars.peek() == Some(&'\n') => {
                chars.next();
                line += 1;
                cells.push(std::mem::take(&mut cell));
                rows.push(Row {
                    line: row_line,
                    cells: std::mem::take(&mut cells),
                });
                row_line = line;
            }
            '\n' => {
                line += 1;
                cells.push(std::mem::take(&mut cell));
                rows.push(Row {
                    line: row_line,
                    cells: std::mem::take(&mut cells),
                });
                row_line = line;
            }
            _ => cell.push(c),
        }
    }
    if quoted {
        return Err("The file has a quoted value that does not end.".into());
    }
    if !cell.is_empty() || !cells.is_empty() {
        cells.push(cell);
        rows.push(Row {
            line: row_line,
            cells,
        });
    }
    Ok(rows)
}

fn column(header: &[String], name: &str) -> Option<usize> {
    header
        .iter()
        .position(|cell| cell.trim().eq_ignore_ascii_case(name))
}

/// A row that names no field, with the reason for the report.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SheetProblem {
    pub line: usize,
    pub detail: String,
}

impl SheetProblem {
    pub fn text(&self) -> String {
        format!("line {}: {}", self.line, self.detail)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SheetImport {
    /// Values to set, in file order. Each field appears at most once.
    pub values: Vec<FormValueEdit>,
    /// Rows that match no field of the document.
    pub unmatched: Vec<SheetProblem>,
    /// Rows that match a field that cannot take a value from this file, such
    /// as a read-only, password, or signature field.
    pub blocked: Vec<SheetProblem>,
    /// Rows that match a field but hold a value it cannot take.
    pub invalid: Vec<SheetProblem>,
}

/// Every value a button can take: its own on-state, the members of its radio
/// group, and Off. Buttons keep their states in appearance dictionaries, not
/// in `/Opt`, so the field records alone do not list them.
fn button_choices(fields: &[FormField], field: &FormField) -> Vec<String> {
    let mut values = vec!["Off".to_string()];
    values.extend(field.export_values.iter().cloned());
    if field.spec.kind == FieldKind::Radio && !field.spec.group.is_empty() {
        for other in fields {
            if other.spec.page == field.spec.page
                && other.spec.kind == FieldKind::Radio
                && other.spec.group == field.spec.group
                && !other.export_value.is_empty()
            {
                values.push(other.export_value.clone());
            }
        }
    } else if !field.export_value.is_empty() {
        values.push(field.export_value.clone());
    }
    // Keeping the current value is always allowed.
    let current = field.value.text();
    if !current.is_empty() && !current.eq_ignore_ascii_case("off") {
        values.push(current);
    }
    values.sort();
    values.dedup();
    values
}

fn field_value(field: &FormField, raw: &str, buttons: &[String]) -> Result<FormValue, String> {
    let kind = field.spec.kind;
    if kind.is_text() {
        let mut text = raw.to_string();
        // A spreadsheet can rewrite a date to a common variant. Accept it,
        // then store the field's own format. Numbers get the same treatment:
        // a local spreadsheet may use a comma decimal or grouping marks.
        if kind == FieldKind::Date
            && let Some(normalized) = crate::normalize_date(&text, &field.spec.date_format)
        {
            text = normalized;
        }
        if kind == FieldKind::Number
            && let Ok(normalized) =
                crate::normalize_number(&text, &field.spec.number_format, field.spec.decimals)
        {
            text = normalized;
        }
        let value = FormValue::Text(text);
        field.spec.validate_value(&value)?;
        return Ok(value);
    }
    let choice = raw.trim();
    let options = if field.export_values.is_empty() {
        &field.spec.options
    } else {
        &field.export_values
    };
    match kind {
        FieldKind::Checkbox | FieldKind::Radio => {
            if choice.is_empty() || choice.eq_ignore_ascii_case("off") {
                return Ok(FormValue::Text("Off".into()));
            }
            if let Some(value) = buttons.iter().find(|v| v.eq_ignore_ascii_case(choice)) {
                return Ok(FormValue::Text(value.clone()));
            }
            Err(format!(
                "choose one of: {}",
                buttons
                    .iter()
                    .filter(|v| !v.eq_ignore_ascii_case("off"))
                    .cloned()
                    .collect::<Vec<_>>()
                    .join(", ")
            ))
        }
        FieldKind::Dropdown => {
            let value = if choice.is_empty() {
                String::new()
            } else if let Some(value) = options.iter().find(|v| v.as_str() == choice) {
                value.clone()
            } else {
                return Err(format!("choose one of: {}", options.join(", ")));
            };
            let value = FormValue::Text(value);
            field.spec.validate_value(&value)?;
            Ok(value)
        }
        FieldKind::List => {
            let mut selected: Vec<String> = Vec::new();
            for part in choice.lines().map(str::trim).filter(|p| !p.is_empty()) {
                let Some(value) = options.iter().find(|v| v.as_str() == part) else {
                    return Err(format!("choose from: {}", options.join(", ")));
                };
                if !selected.contains(value) {
                    selected.push(value.clone());
                }
            }
            if selected.len() > 1 && !field.multi_select {
                return Err("this list accepts one choice".into());
            }
            Ok(FormValue::Selection(selected))
        }
        _ => Err("This field type is not in the values file.".into()),
    }
}

/// Match file rows to fields of the current document. A non-empty Name cell
/// matches the stable field name. Otherwise the Field cell matches the visible
/// label; repeated rows with the same page and label take the next field in
/// document order. Old four-column files have no Name column and use labels.
pub fn import(fields: &[FormField], text: &str) -> Result<SheetImport, String> {
    let rows = parse(text)?;
    let Some(header) = rows.first() else {
        return Err(
            "The file is empty. Add a header row with Page, Field, Name, and Value.".into(),
        );
    };
    let Some(page_col) = column(&header.cells, "Page") else {
        return Err("The first line must have a Page column.".into());
    };
    let field_col = column(&header.cells, "Field");
    let name_col = column(&header.cells, "Name");
    if field_col.is_none() && name_col.is_none() {
        return Err("The first line must have a Field or Name column.".into());
    }
    let Some(value_col) = column(&header.cells, "Value") else {
        return Err("The first line must have a Value column.".into());
    };
    let mut plan = SheetImport::default();
    // How many rows with this page and label were matched already.
    let mut taken: std::collections::BTreeMap<(usize, String), usize> =
        std::collections::BTreeMap::new();
    let mut seen_names: std::collections::BTreeSet<(usize, String)> =
        std::collections::BTreeSet::new();
    for row in &rows[1..] {
        if row.cells.iter().all(|c| c.trim().is_empty()) {
            continue;
        }
        let cell = |index: usize| {
            row.cells
                .get(index)
                .map(|s| s.trim().to_string())
                .unwrap_or_default()
        };
        let page = cell(page_col);
        let Ok(page) = page.parse::<usize>() else {
            plan.unmatched.push(SheetProblem {
                line: row.line,
                detail: format!("page {page:?} is not a page number"),
            });
            continue;
        };
        if page == 0 {
            plan.unmatched.push(SheetProblem {
                line: row.line,
                detail: "page 0 is not a page number; pages start at 1".into(),
            });
            continue;
        }
        let label = field_col.map(cell).unwrap_or_default();
        let name = name_col.map(cell).unwrap_or_default();
        if label.is_empty() && name.is_empty() {
            plan.unmatched.push(SheetProblem {
                line: row.line,
                detail: format!("page {page} · no field name"),
            });
            continue;
        }
        let by_name = !name.is_empty();
        let field = if by_name {
            // Prefer a fillable field with this name. An imported or
            // malformed PDF can repeat a name, and the read-only copy must
            // not shadow the one the file can fill.
            fields
                .iter()
                .find(|f| f.spec.page == page - 1 && exchangeable(f) && field_name(f) == name)
                .or_else(|| {
                    fields
                        .iter()
                        .find(|f| f.spec.page == page - 1 && field_name(f) == name)
                })
        } else {
            // Count every field with this label, so a read-only or password
            // field keeps its place in document order.
            let key = (page - 1, label.clone());
            let occurrence = *taken.get(&key).unwrap_or(&0);
            let field = fields
                .iter()
                .filter(|f| f.spec.page == page - 1 && field_label(f) == label)
                .nth(occurrence);
            if field.is_some() {
                taken.insert(key, occurrence + 1);
            }
            field
        };
        let Some(field) = field else {
            let shown = if by_name { &name } else { &label };
            plan.unmatched.push(SheetProblem {
                line: row.line,
                detail: format!("page {page} · {shown}"),
            });
            continue;
        };
        let shown = if by_name { &name } else { &label };
        if let Some(reason) = blocked_reason(field) {
            plan.blocked.push(SheetProblem {
                line: row.line,
                detail: format!("page {page} · {shown}: {reason}"),
            });
            continue;
        }
        if by_name {
            if seen_names.contains(&(page - 1, name.clone())) {
                plan.unmatched.push(SheetProblem {
                    line: row.line,
                    detail: format!("page {page} · {name} (more than one row)"),
                });
                continue;
            }
            seen_names.insert((page - 1, name.clone()));
        }
        let buttons = if matches!(field.spec.kind, FieldKind::Checkbox | FieldKind::Radio) {
            button_choices(fields, field)
        } else {
            Vec::new()
        };
        match field_value(field, &cell(value_col), &buttons) {
            Ok(value) => plan.values.push(FormValueEdit {
                id: field.id,
                value,
            }),
            Err(detail) => plan.invalid.push(SheetProblem {
                line: row.line,
                detail: format!("page {page} · {shown}: {detail}"),
            }),
        }
    }
    Ok(plan)
}
