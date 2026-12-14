//! Grouping labels for tables and repeated sections.
//!
//! A table cell label carries its row and column, for example
//! `Member 1 · Capital contribution`. The part before the last separator is
//! the row or section; the part after it is the column. A later repeat uses
//! the same form to copy one field layout into the other rows.

use crate::forms::{FieldKind, FieldSpec, FormField};
use crate::{TextRect, names};

/// Separates a row or section from a column in a table label.
pub const SEPARATOR: &str = " · ";

/// Join a row or section with a column.
pub fn label(section: &str, column: &str) -> String {
    let section = section.trim();
    let column = column.trim();
    if section.is_empty() {
        column.to_string()
    } else if column.is_empty() || section.eq_ignore_ascii_case(column) {
        section.to_string()
    } else {
        format!("{section}{SEPARATOR}{column}")
    }
}

/// Split a grouped label into its row or section and its column. The last
/// separator wins, so a section may itself contain the separator.
pub fn split(label: &str) -> Option<(&str, &str)> {
    let (section, column) = label.rsplit_once(SEPARATOR)?;
    let section = section.trim();
    let column = column.trim();
    if section.is_empty() || column.is_empty() {
        None
    } else {
        Some((section, column))
    }
}

fn overlap(a: TextRect, b: TextRect) -> f32 {
    let width = (a.right.min(b.right) - a.left.max(b.left)).max(0.);
    let height = (a.bottom.min(b.bottom) - a.top.max(b.top)).max(0.);
    width * height
}

fn area(r: TextRect) -> f32 {
    (r.right - r.left).max(0.) * (r.bottom - r.top).max(0.)
}

/// Copy the selected field into the other rows of its table where that row
/// does not yet have a field for the same column. The row anchor is the
/// highest field in a row, so a field keeps its vertical offset in the row.
///
/// Fields without a grouped label, and radio groups, are left unchanged.
pub fn repeated(fields: &[FormField], selected: &FieldSpec, used: &[String]) -> Vec<FieldSpec> {
    let Some((section, column)) = split(&selected.label) else {
        return Vec::new();
    };
    if selected.kind == FieldKind::Radio {
        return Vec::new();
    }
    let on_page = |field: &&FormField| field.spec.page == selected.page;
    let anchor = |wanted: &str| {
        fields
            .iter()
            .filter(on_page)
            .filter_map(|field| {
                let (field_section, _) = split(&field.spec.label)?;
                (field_section == wanted).then_some(field.spec.rect.top)
            })
            .min_by(f32::total_cmp)
    };
    let Some(selected_anchor) = anchor(section) else {
        return Vec::new();
    };
    let offset = selected.rect.top - selected_anchor;
    let height = selected.rect.bottom - selected.rect.top;
    // Keep a copy inside the selected table. Two tables on one page can use
    // the same member names, and those names alone do not identify a table.
    // Start with the selected row, then grow through nearby rows that overlap
    // its horizontal span. Another table below with the same x-ranges but a
    // separate vertical gap is not part of this table.
    let (table_left, table_right) = fields
        .iter()
        .filter(on_page)
        .filter(|field| {
            split(&field.spec.label).is_some_and(|(field_section, _)| field_section == section)
        })
        .fold(
            (f32::INFINITY, f32::NEG_INFINITY),
            |(left, right), field| {
                (
                    left.min(field.spec.rect.left),
                    right.max(field.spec.rect.right),
                )
            },
        );
    let mut table_top = fields
        .iter()
        .filter(on_page)
        .filter(|field| {
            split(&field.spec.label).is_some_and(|(field_section, _)| field_section == section)
        })
        .map(|field| field.spec.rect.top)
        .fold(f32::INFINITY, f32::min);
    let mut table_bottom = fields
        .iter()
        .filter(on_page)
        .filter(|field| {
            split(&field.spec.label).is_some_and(|(field_section, _)| field_section == section)
        })
        .map(|field| field.spec.rect.bottom)
        .fold(f32::NEG_INFINITY, f32::max);
    let row_gap = (height * 4.).max(36.);
    loop {
        let mut grown = false;
        for field in fields.iter().filter(on_page) {
            if field.spec.rect.right <= table_left || field.spec.rect.left >= table_right {
                continue;
            }
            if field.spec.rect.top < table_top && field.spec.rect.bottom >= table_top - row_gap {
                table_top = table_top.min(field.spec.rect.top);
                grown = true;
            }
            if field.spec.rect.bottom > table_bottom
                && field.spec.rect.top <= table_bottom + row_gap
            {
                table_bottom = table_bottom.max(field.spec.rect.bottom);
                grown = true;
            }
        }
        if !grown {
            break;
        }
    }
    let mut sections = fields
        .iter()
        .filter(on_page)
        .filter(|field| {
            field.spec.rect.right > table_left
                && field.spec.rect.left < table_right
                && field.spec.rect.bottom > table_top
                && field.spec.rect.top < table_bottom
        })
        .filter_map(|field| split(&field.spec.label).map(|(section, _)| section.to_string()))
        .collect::<Vec<_>>();
    sections.sort();
    sections.dedup();
    let mut used = used.to_vec();
    let mut result = Vec::new();
    for target in sections {
        if target == section {
            continue;
        }
        let already = fields.iter().filter(on_page).any(|field| {
            split(&field.spec.label).is_some_and(|(field_section, field_column)| {
                field_section == target && field_column == column
            })
        });
        if already {
            continue;
        }
        let Some(target_anchor) = anchor(&target) else {
            continue;
        };
        let top = target_anchor + offset;
        let rect = TextRect {
            left: selected.rect.left,
            top,
            right: selected.rect.right,
            bottom: top + height,
        };
        // Never drop a new field on an existing one, even when the row has a
        // different label at that position.
        if fields
            .iter()
            .filter(on_page)
            .any(|field| overlap(rect, field.spec.rect) > area(rect) * 0.4)
        {
            continue;
        }
        let label = label(&target, column);
        let name = names::for_field(selected.page, &label, &used);
        used.push(name.clone());
        result.push(FieldSpec {
            page: selected.page,
            name,
            label,
            kind: selected.kind,
            rect,
            required: selected.required,
            read_only: selected.read_only,
            options: selected.options.clone(),
            group: String::new(),
            review: selected.review,
            date_format: selected.date_format.clone(),
            number_format: selected.number_format.clone(),
            currency: selected.currency.clone(),
            decimals: selected.decimals,
        });
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::forms::FormValue;

    fn field(label: &str, top: f32, widget: i32) -> FormField {
        let left = if label.ends_with("Amount") {
            400.
        } else {
            200.
        };
        FormField {
            id: crate::forms::FieldRef {
                field: 1,
                widget,
                page: 0,
            },
            spec: FieldSpec {
                page: 0,
                name: names::for_field(0, label, &[]),
                label: label.into(),
                kind: FieldKind::Text,
                rect: TextRect {
                    left,
                    top,
                    right: left + 130.,
                    bottom: top + 22.,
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
            },
            value: FormValue::Text(String::new()),
            export_values: vec![],
            export_value: String::new(),
            editable: true,
            signable: false,
            authorable: true,
            reason: String::new(),
            detection: None,
            password: false,
            multi_select: false,
        }
    }

    #[test]
    fn grouped_labels_split_on_the_last_separator() {
        assert_eq!(label("Member 1", "Name"), "Member 1 · Name");
        assert_eq!(split("Members · 1 · Name"), Some(("Members · 1", "Name")));
        assert_eq!(split("Name"), None);
    }

    #[test]
    fn repeat_copies_a_layout_into_the_missing_row() {
        let fields = vec![
            field("Member 1 · Name", 100., 1),
            field("Member 1 · Amount", 100., 2),
            field("Member 2 · Amount", 200., 3),
        ];
        let specs = repeated(&fields, &fields[0].spec, &[]);
        assert_eq!(specs.len(), 1);
        assert_eq!(specs[0].label, "Member 2 · Name");
        assert_eq!(specs[0].rect.top, 200.);
        assert_eq!(specs[0].rect.left, 200.);
        assert_eq!(specs[0].name, "p1_member_2_name");
    }

    #[test]
    fn repeat_stays_inside_the_selected_table() {
        let mut other = field("Member 2 · Name", 180., 2);
        other.spec.rect.left = 700.;
        other.spec.rect.right = 830.;
        let fields = vec![field("Member 1 · Name", 100., 1), other];
        assert!(repeated(&fields, &fields[0].spec, &[]).is_empty());
    }

    #[test]
    fn repeat_skips_a_complete_row_and_ungrouped_fields() {
        let fields = vec![
            field("Member 1 · Name", 100., 1),
            field("Member 2 · Name", 200., 2),
        ];
        assert!(repeated(&fields, &fields[0].spec, &[]).is_empty());
        let plain = field("Name", 100., 3);
        assert!(repeated(std::slice::from_ref(&plain), &plain.spec, &[]).is_empty());
    }
}
