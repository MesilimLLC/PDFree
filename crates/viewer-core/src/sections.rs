//! Grouping labels for tables and repeated sections.
//!
//! A table cell label carries its row and column, for example
//! `Member 1 · Capital contribution`. The part before the last separator is
//! the row or section; the part after it is the column. A later repeat uses
//! the same form to copy one field layout into the other rows.

use crate::forms::{FieldKind, FieldRef, FieldSpec, FormField};
use crate::{TextRect, names};
use std::collections::HashMap;

/// Separates a row or section from a column in a table label.
pub const SEPARATOR: &str = " · ";
const TABLE_ROW_TOLERANCE: f32 = 3.0;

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

fn horizontal_gap(a: TextRect, b: TextRect) -> f32 {
    (a.left - b.right).max(b.left - a.right).max(0.)
}

fn vertical_gap(a: TextRect, b: TextRect) -> f32 {
    (a.top - b.bottom).max(b.top - a.bottom).max(0.)
}

fn numbered_section(section: &str) -> Option<(&str, u32)> {
    let (prefix, number) = section.rsplit_once(' ')?;
    (!prefix.is_empty())
        .then(|| number.parse().ok().map(|number| (prefix, number)))
        .flatten()
}

fn sequence_resets(current: &str, candidate: &str, downward: bool) -> bool {
    let (Some((current_prefix, current_number)), Some((candidate_prefix, candidate_number))) =
        (numbered_section(current), numbered_section(candidate))
    else {
        return false;
    };
    !current_prefix.eq_ignore_ascii_case(candidate_prefix)
        || if downward {
            candidate_number < current_number
        } else {
            candidate_number > current_number
        }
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
    let height = selected.rect.bottom - selected.rect.top;
    // Seed from fields in the selected logical row. Their rectangles can be
    // vertically offset (for example, a multiline row), so top equality is
    // too strict. Keep the row horizontally connected to the selected cell
    // to avoid pulling in a side-by-side table with the same section label.
    let row_vertical_gap = (height * 2.).max(TABLE_ROW_TOLERANCE * 12.);
    let row_horizontal_gap = (height * 4.).max(TABLE_ROW_TOLERANCE * 24.);
    let mut selected_row: Vec<&FormField> = Vec::new();
    let mut row_rects = vec![selected.rect];
    loop {
        let mut added = false;
        for field in fields.iter().filter(on_page) {
            if selected_row.iter().any(|member| member.id == field.id)
                || !split(&field.spec.label)
                    .is_some_and(|(field_section, _)| field_section == section)
                || vertical_gap(field.spec.rect, selected.rect) > row_vertical_gap
                || !row_rects
                    .iter()
                    .any(|rect| horizontal_gap(*rect, field.spec.rect) <= row_horizontal_gap)
            {
                continue;
            }
            row_rects.push(field.spec.rect);
            selected_row.push(field);
            added = true;
        }
        if !added {
            break;
        }
    }
    let mut table_left = selected.rect.left;
    let mut table_right = selected.rect.right;
    let mut table_top = selected.rect.top;
    let mut table_bottom = selected.rect.bottom;
    for field in &selected_row {
        table_left = table_left.min(field.spec.rect.left);
        table_right = table_right.max(field.spec.rect.right);
        table_top = table_top.min(field.spec.rect.top);
        table_bottom = table_bottom.max(field.spec.rect.bottom);
    }
    let mut accepted_pairs = selected_row
        .iter()
        .filter_map(|field| {
            let (row, column) = split(&field.spec.label)?;
            Some(((row.to_string(), column.to_string()), field.id))
        })
        .collect::<HashMap<_, _>>();
    // A row can contain cells entirely inside a taller cell's bounds. Record
    // those cells too, even though they do not extend the table themselves.
    let record_row =
        |pairs: &mut HashMap<(String, String), FieldRef>, row: &str, top: f32, bottom: f32| {
            for field in fields.iter().filter(on_page).filter(|field| {
                field.spec.rect.right > table_left
                    && field.spec.rect.left < table_right
                    && field.spec.rect.bottom > top
                    && field.spec.rect.top < bottom
            }) {
                if let Some((section, column)) = split(&field.spec.label)
                    && section == row
                {
                    pairs
                        .entry((section.to_string(), column.to_string()))
                        .or_insert(field.id);
                }
            }
        };
    let selected_anchor = selected_row
        .iter()
        .filter_map(|field| {
            let (field_section, _) = split(&field.spec.label)?;
            (field_section == section).then_some(field.spec.rect.top)
        })
        .min_by(f32::total_cmp)
        .unwrap_or(selected.rect.top);
    let offset = selected.rect.top - selected_anchor;
    let row_gap = (height * 3.).max(TABLE_ROW_TOLERANCE * 12.);
    let mut top_section = section.to_string();
    loop {
        let next = fields
            .iter()
            .filter(on_page)
            .filter(|field| {
                split(&field.spec.label).is_some()
                    && field.spec.rect.right > table_left
                    && field.spec.rect.left < table_right
                    && field.spec.rect.top < table_top
                    && field.spec.rect.bottom >= table_top - row_gap
            })
            .max_by(|a, b| a.spec.rect.bottom.total_cmp(&b.spec.rect.bottom));
        let Some(field) = next else { break };
        let (candidate_section, candidate_column) = split(&field.spec.label).unwrap();
        if sequence_resets(&top_section, candidate_section, false) {
            break;
        }
        let pair = (candidate_section.to_string(), candidate_column.to_string());
        if accepted_pairs.get(&pair).is_some_and(|id| *id != field.id) {
            break;
        }
        if field.spec.rect.top < table_top {
            table_top = field.spec.rect.top;
            top_section = candidate_section.to_string();
            record_row(
                &mut accepted_pairs,
                candidate_section,
                table_top,
                table_bottom,
            );
        }
    }
    let mut bottom_section = section.to_string();
    loop {
        let next = fields
            .iter()
            .filter(on_page)
            .filter(|field| {
                split(&field.spec.label).is_some()
                    && field.spec.rect.right > table_left
                    && field.spec.rect.left < table_right
                    && field.spec.rect.bottom > table_bottom
                    && field.spec.rect.top <= table_bottom + row_gap
            })
            .min_by(|a, b| a.spec.rect.top.total_cmp(&b.spec.rect.top));
        let Some(field) = next else { break };
        let (candidate_section, candidate_column) = split(&field.spec.label).unwrap();
        if sequence_resets(&bottom_section, candidate_section, true) {
            break;
        }
        let pair = (candidate_section.to_string(), candidate_column.to_string());
        if accepted_pairs.get(&pair).is_some_and(|id| *id != field.id) {
            break;
        }
        if field.spec.rect.bottom > table_bottom {
            table_bottom = field.spec.rect.bottom;
            bottom_section = candidate_section.to_string();
            record_row(
                &mut accepted_pairs,
                candidate_section,
                table_top,
                table_bottom,
            );
        }
    }
    let in_table = |field: &&FormField| {
        on_page(field)
            && field.spec.rect.right > table_left
            && field.spec.rect.left < table_right
            && field.spec.rect.bottom > table_top
            && field.spec.rect.top < table_bottom
    };
    let anchor = |wanted: &str| {
        fields
            .iter()
            .filter(in_table)
            .filter_map(|field| {
                let (field_section, _) = split(&field.spec.label)?;
                (field_section == wanted).then_some(field.spec.rect.top)
            })
            .min_by(f32::total_cmp)
    };
    let mut sections = fields
        .iter()
        .filter(in_table)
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
        let already = fields.iter().filter(in_table).any(|field| {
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
            signed: false,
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
            field("Member 2 · Amount", 160., 3),
        ];
        let specs = repeated(&fields, &fields[0].spec, &[]);
        assert_eq!(specs.len(), 1);
        assert_eq!(specs[0].label, "Member 2 · Name");
        assert_eq!(specs[0].rect.top, 160.);
        assert_eq!(specs[0].rect.left, 200.);
        assert_eq!(specs[0].name, "p1_member_2_name");
    }

    #[test]
    fn repeat_uses_logical_row_and_stops_at_a_stacked_table_reset() {
        let fields = vec![
            field("Member 1 · Name", 100., 1),
            field("Member 1 · Amount", 110., 2),
            field("Member 2 · Name", 160., 3),
            field("Member 1 · Name", 220., 4),
            field("Member 1 · Amount", 220., 5),
            field("Member 2 · Amount", 280., 6),
        ];
        let specs = repeated(&fields, &fields[1].spec, &[]);
        assert_eq!(specs.len(), 1);
        assert_eq!(specs[0].label, "Member 2 · Amount");
        assert_eq!(specs[0].rect.top, 170.);
    }

    #[test]
    fn repeat_does_not_use_a_stacked_table_to_satisfy_a_missing_cell() {
        let fields = vec![
            field("Member 1 · Name", 100., 1),
            field("Member 2 · Name", 160., 2),
            field("Member 2 · Amount", 160., 3),
            field("Member 1 · Amount", 220., 4),
            field("Member 2 · Amount", 280., 5),
        ];
        let specs = repeated(&fields, &fields[2].spec, &[]);
        assert_eq!(specs.len(), 1);
        assert_eq!(specs[0].label, "Member 1 · Amount");
        assert_eq!(specs[0].rect.top, 100.);
    }

    #[test]
    fn repeat_stops_at_a_stacked_table_with_a_different_section_prefix() {
        let fields = vec![
            field("Member 1 · Name", 100., 1),
            field("Member 1 · Amount", 100., 2),
            field("Member 2 · Amount", 160., 3),
            field("Witness 1 · Amount", 220., 4),
            field("Witness 2 · Amount", 280., 5),
        ];
        let specs = repeated(&fields, &fields[0].spec, &[]);
        assert_eq!(specs.len(), 1);
        assert_eq!(specs[0].label, "Member 2 · Name");
        assert_eq!(specs[0].rect.top, 160.);
    }

    #[test]
    fn repeat_grows_past_a_tall_cell_staggered_in_the_same_row() {
        let mut fields = vec![
            field("Member 1 · Name", 100., 1),
            field("Member 1 · Amount", 100., 2),
            field("Member 2 · Name", 170., 3),
            field("Member 2 · Amount", 175., 4),
            field("Member 3 · Amount", 270., 5),
        ];
        fields[1].spec.rect.bottom = 150.;
        fields[3].spec.rect.bottom = 260.;

        let specs = repeated(&fields, &fields[0].spec, &[]);
        assert_eq!(specs.len(), 1);
        assert_eq!(specs[0].label, "Member 3 · Name");
        assert_eq!(specs[0].rect.top, 270.);
    }

    #[test]
    fn repeat_records_cells_inside_a_tall_row_before_checking_the_next_table() {
        let mut fields = vec![
            field("Member 1 · Name", 100., 1),
            field("Member 1 · Amount", 100., 2),
            field("Member 2 · Amount", 160., 3),
            field("Member 2 · Name", 170., 4),
            field("Member 2 · Name", 270., 5),
            field("Member 3 · Amount", 300., 6),
        ];
        fields[1].spec.rect.bottom = 150.;
        fields[2].spec.rect.bottom = 260.;
        assert!(repeated(&fields, &fields[0].spec, &[]).is_empty());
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
