use super::State;
use crate::{
    AppWindow, FormBrowserRow, FormIssueRow, FormOption, FormSurface, FormText, SignatureDetailRow,
};
use pdf_engine::FormValuesMode;
use pdf_engine::{EditCommand, Event};
use slint::{ComponentHandle, Model, ModelRc, VecModel};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use viewer_core::{
    FieldKind, FieldRef, FieldSpec, FormEdit, FormField, FormIssue, FormProblem, FormValue, Layout,
    TextRect, clamp_zoom,
};

// The field browser opens on section grouping so related fields stay
// together even when they come from different pages. Page grouping remains
// available in the Group by control.
const FORM_BROWSER_GROUP_SECTION: i32 = 1;

// A large catalog makes a full search rebuild expensive. Wait for a short
// pause in typing; the query text still updates at once.
const FORM_SEARCH_DELAY: Duration = Duration::from_millis(150);

// Keep the browser selection and each confirmation batch within the bound
// that ConfirmAll and DeleteMany enforce.
const MAX_BATCH_FIELDS: usize = pdf_engine::MAX_FORM_BATCH_FIELDS;

// The form request keeps the active layout, a pending browser target, and the
// review page in one batch. The engine budget has room for all three.
const MAX_ACTIVE_FORM_PAGES: usize = pdf_engine::MAX_ACTIVE_FORM_PAGES;

pub(crate) fn requestable_form_pages(
    wanted: &[usize],
    failed_pages: &BTreeSet<usize>,
) -> Vec<usize> {
    wanted
        .iter()
        .copied()
        .filter(|page| !failed_pages.contains(page))
        .collect()
}

/// The form a typed date or number takes before it is written to the PDF.
fn normalized_value(spec: &FieldSpec, typed: &str) -> Result<String, String> {
    // Dates typed in a common variant format are corrected to the field's
    // format, and numbers with grouping, a comma decimal or a currency symbol
    // return to the canonical form.
    Ok(match spec.kind {
        FieldKind::Date => {
            viewer_core::normalize_date(typed, &spec.date_format).unwrap_or_else(|| typed.into())
        }
        FieldKind::Number => {
            viewer_core::normalize_number_value(typed, &spec.number_format, spec.decimals)?
        }
        _ => typed.into(),
    })
}

/// Actions that continue review navigation. They must wait for the target
/// page records, or they can skip the page and advance the queue.
fn waits_for_navigation_page(action: &str) -> bool {
    matches!(
        action,
        "form-enter-next" | "form-enter-previous" | "form-review-next" | "form-review-previous"
    )
}

/// Actions that read the navigation target page: the continuations above and
/// ordinary next/previous, which must not step past an unloaded target.
fn holds_navigation_target(action: &str) -> bool {
    waits_for_navigation_page(action) || matches!(action, "form-next" | "form-previous")
}
/// Actions that hold a form navigation continuation. A newer navigation
/// action replaces any of these, including the main Review action waiting on
/// an unloaded queue front.
fn is_navigation_continuation(action: &str) -> bool {
    action == "form-review" || holds_navigation_target(action)
}

/// Pick the next or previous review page. When the current page is not in the
/// queue, choose by document order and wrap at the ends.
fn adjacent_review_page(pages: &[usize], current: usize, previous: bool) -> Option<usize> {
    if pages.is_empty() {
        return None;
    }
    if let Some(index) = pages.iter().position(|page| *page == current) {
        let next = if previous {
            (index + pages.len() - 1) % pages.len()
        } else {
            (index + 1) % pages.len()
        };
        return Some(pages[next]);
    }
    let mut ordered = pages.to_vec();
    ordered.sort_unstable();
    if previous {
        ordered
            .iter()
            .rev()
            .copied()
            .find(|page| *page < current)
            .or_else(|| ordered.last().copied())
    } else {
        ordered
            .iter()
            .copied()
            .find(|page| *page > current)
            .or_else(|| ordered.first().copied())
    }
}

/// Find the model row for one checked field in the rebuilt list.
fn browser_row_index(ui: &AppWindow, id: &FieldRef) -> Option<usize> {
    let model = ui.get_form_browser_rows();
    (0..model.row_count()).find(|index| {
        model.row_data(*index).is_some_and(|row| {
            row.kind == 1
                && row.page == id.page as i32
                && row.field == id.field
                && row.widget == id.widget
        })
    })
}

// Extra rows above and below the viewport keep scrolling smooth without
// creating the whole catalog.
const BROWSER_OVERSCAN: f32 = 120.;
// A small end margin keeps the last row away from the clip edge so focus and
// accessibility can still reach it.
const BROWSER_END_SPACE: f32 = 8.;

fn browser_row_height(ui: &AppWindow, kind: i32) -> f32 {
    if kind == 0 {
        ui.get_form_browser_heading_height()
    } else {
        ui.get_form_browser_row_height()
    }
}

/// The floor used by the browser list layout: one heading, two field rows,
/// and the same end margin the row model leaves after the last row.
fn browser_min_visible_height(ui: &AppWindow) -> f32 {
    ui.get_form_browser_heading_height() + 2. * ui.get_form_browser_row_height() + BROWSER_END_SPACE
}

/// Keep only the rows near the viewport. Each row keeps its own top and height,
/// so compact headings do not change the scroll position of the fields.
pub(crate) fn update_browser_window(ui: &AppWindow) {
    let model = ui.get_form_browser_rows();
    if model.row_count() == 0 {
        ui.set_form_browser_window_first(-1);
        ui.set_form_browser_window_last(-1);
        ui.set_form_browser_visible_rows(ModelRc::new(VecModel::from(Vec::new())));
        return;
    }
    let visible = ui.get_form_browser_visible_height().max(240.);
    let content_height = ui.get_form_browser_content_height();
    let scroll = (-ui.get_form_browser_scroll_y()).clamp(0., (content_height - visible).max(0.));
    let from = scroll - BROWSER_OVERSCAN;
    let to = scroll + visible + BROWSER_OVERSCAN;
    let mut first = -1;
    let mut last = -1;
    let mut rows = Vec::new();
    for index in 0..model.row_count() {
        let Some(row) = model.row_data(index) else {
            continue;
        };
        let bottom = row.top + browser_row_height(ui, row.kind);
        if bottom < from {
            continue;
        }
        if row.top > to {
            break;
        }
        if first < 0 {
            first = index as i32;
        }
        last = index as i32;
        rows.push(row);
    }
    if first == ui.get_form_browser_window_first() && last == ui.get_form_browser_window_last() {
        return;
    }
    let focus_field = browser_field_at(ui, ui.get_form_browser_focus_row());
    ui.set_form_browser_window_first(first);
    ui.set_form_browser_window_last(last);
    ui.set_form_browser_visible_rows(ModelRc::new(VecModel::from(rows.clone())));
    restore_focus_after_window(ui, focus_field, &rows);
}

/// Field identity at a full-model row index.
fn browser_field_at(ui: &AppWindow, index: i32) -> Option<FieldRef> {
    if index < 0 {
        return None;
    }
    let rows = ui.get_form_browser_rows();
    let row = rows.row_data(index as usize)?;
    (row.kind == 1).then_some(FieldRef {
        page: row.page as usize,
        field: row.field,
        widget: row.widget,
    })
}

/// Keep keyboard focus inside the list when its virtual window changes.
/// Scrolling or resizing replaces the row delegates, so the focused field must
/// ask for focus again by identity. If that field left the window, the first
/// field row keeps the keyboard in the list instead of the document.
fn restore_focus_after_window(
    ui: &AppWindow,
    focus_field: Option<FieldRef>,
    rows: &[FormBrowserRow],
) {
    if ui.get_file_busy() || focus_field.is_none() {
        return;
    }
    let find = |id: &FieldRef| {
        rows.iter().find(|entry| {
            entry.kind == 1
                && entry.page as usize == id.page
                && entry.field == id.field
                && entry.widget == id.widget
        })
    };
    let target = focus_field
        .as_ref()
        .and_then(find)
        .or_else(|| rows.iter().find(|entry| entry.kind == 1))
        .map(|row| row.index);
    let Some(index) = target else {
        return;
    };
    // Focusing a row outside the viewport makes the ScrollView reveal it and
    // undo the wheel scroll that replaced the delegates. Arm the guard so the
    // next content change puts the wheel position back.
    if browser_row_off_viewport(ui, index as usize) {
        ui.set_form_browser_scroll_guard(-ui.get_form_browser_scroll_y());
    }
    ui.invoke_focus_browser_row(index);
}

/// Whether a model row sits outside the list viewport. Overscan rows count as
/// inside the window but outside the viewport, which is where the focus
/// reveal can still scroll.
fn browser_row_off_viewport(ui: &AppWindow, row: usize) -> bool {
    let Some((top, bottom)) = browser_row_bounds(ui, row) else {
        return false;
    };
    let visible = ui.get_form_browser_visible_height();
    if visible <= 0. {
        return false;
    }
    let content_height = ui.get_form_browser_content_height();
    let scroll = (-ui.get_form_browser_scroll_y()).clamp(0., (content_height - visible).max(0.));
    top < scroll || bottom > scroll + visible
}

/// Scroll one field row into view after the list has measured its new height.
/// This runs from the UI, so it must not borrow the app state.
pub(crate) fn reveal_browser_row(ui: &AppWindow, row: i32) {
    if row >= 0 {
        scroll_browser_row_into_view(ui, row as usize, ui.get_form_browser_visible_height());
        update_browser_window(ui);
    }
}

/// The top and bottom of one row.
fn browser_row_bounds(ui: &AppWindow, row: usize) -> Option<(f32, f32)> {
    let model = ui.get_form_browser_rows();
    let entry = model.row_data(row)?;
    Some((entry.top, entry.top + browser_row_height(ui, entry.kind)))
}

/// Scroll the virtual list by the smallest amount that keeps one field row
/// inside the viewport, with one row of space around it.
fn scroll_browser_row_into_view(ui: &AppWindow, row: usize, visible_height: f32) {
    if visible_height <= 0. {
        return;
    }
    let Some((target_top, target_bottom)) = browser_row_bounds(ui, row) else {
        return;
    };
    let content_height = ui.get_form_browser_content_height().max(target_bottom);
    let scroll_y = ui.get_form_browser_scroll_y();
    let visible_top = -scroll_y;
    let visible_bottom = visible_top + visible_height;
    // Keep a row of space after the focus ring. Without the margin the focus
    // system can try to reveal a row that sits exactly on the edge and leave
    // part of it clipped by the list viewport.
    let margin = (target_bottom - target_top).min(visible_height / 2.);
    let target_scroll = if target_top < visible_top + margin {
        -(target_top - margin)
    } else if target_bottom + margin > visible_bottom {
        -(target_bottom + margin - visible_height)
    } else {
        scroll_y
    };
    let max_scroll = (content_height - visible_height).max(0.);
    ui.set_form_browser_scroll_y(target_scroll.clamp(-max_scroll, 0.));
}

/// Put keyboard focus back on a row after a model rebuild. The model change
/// recreates every visible focus scope, so the old focus is gone.
fn restore_browser_focus(ui: &AppWindow, row: i32) {
    if row < 0 {
        return;
    }
    scroll_browser_row_into_view(ui, row as usize, ui.get_form_browser_visible_height());
    update_browser_window(ui);
    ui.invoke_focus_browser_row(row);
}

// The issue list is for a person to work through. A longer tail adds no
// value: fix these, then check again.
const MAX_ISSUE_ROWS: usize = 50;

// A values file is a small data file. Reading a larger one on the UI thread
// would freeze the window.
const MAX_VALUES_FILE_BYTES: u64 = viewer_core::sheet::MAX_SHEET_BYTES as u64;

fn issue_detail(locale: viewer_core::Locale, issue: &FormIssue) -> String {
    match issue.problem {
        FormProblem::MissingRequired => {
            crate::i18n::problem_label(locale, issue.problem).to_string()
        }
        FormProblem::InvalidValue => format!(
            "{}: {}",
            crate::i18n::problem_label(locale, issue.problem),
            crate::i18n::status(locale, &issue.detail)
        ),
    }
}

fn issue_summary(
    locale: viewer_core::Locale,
    issues: &[FormIssue],
    complete: bool,
    truncated: bool,
) -> String {
    let missing = issues
        .iter()
        .filter(|i| i.problem == FormProblem::MissingRequired)
        .count();
    let invalid = issues.len() - missing;
    crate::i18n::issue_summary(
        locale,
        missing,
        invalid,
        complete,
        truncated || issues.len() > MAX_ISSUE_ROWS,
    )
}

/// Which file dialog the values buttons ask for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ValuesDialog {
    Export,
    Import,
}

/// Which file dialog the field-list buttons ask for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FieldMapDialog {
    Save,
    Load,
}

// A field list is a small layout file. Reading a larger one on the UI thread
// would freeze the window.
const MAX_FIELD_MAP_BYTES: u64 = 2 * 1024 * 1024;

fn canonical_export_target(path: &Path) -> Result<PathBuf, String> {
    if let Ok(path) = std::fs::canonicalize(path) {
        return Ok(path);
    }
    if std::fs::symlink_metadata(path).is_ok() {
        return Err("Could not verify the output destination.".into());
    }
    let name = path.file_name().ok_or("Choose a valid output filename.")?;
    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    Ok(std::fs::canonicalize(parent)
        .map_err(|_| "Could not verify the output destination.")?
        .join(name))
}

fn same_canonical_path(left: &Path, right: &Path) -> bool {
    #[cfg(windows)]
    {
        left.to_string_lossy()
            .eq_ignore_ascii_case(&right.to_string_lossy())
    }
    #[cfg(not(windows))]
    {
        left == right
    }
}

fn same_file_identity(source: &Path, target: &Path) -> Option<bool> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let source = std::fs::metadata(source).ok()?;
        let target = std::fs::metadata(target).ok()?;
        Some(source.dev() == target.dev() && source.ino() == target.ino())
    }
    #[cfg(windows)]
    {
        use std::{fs::File, os::windows::io::AsRawHandle};
        use windows_sys::Win32::Storage::FileSystem::{
            BY_HANDLE_FILE_INFORMATION, GetFileInformationByHandle,
        };

        let source = File::open(source).ok()?;
        let target = File::open(target).ok()?;
        let mut source_info = BY_HANDLE_FILE_INFORMATION::default();
        let mut target_info = BY_HANDLE_FILE_INFORMATION::default();
        let source_read =
            unsafe { GetFileInformationByHandle(source.as_raw_handle(), &mut source_info) };
        let target_read =
            unsafe { GetFileInformationByHandle(target.as_raw_handle(), &mut target_info) };
        if source_read == 0 || target_read == 0 {
            return None;
        }
        Some(
            source_info.dwVolumeSerialNumber == target_info.dwVolumeSerialNumber
                && source_info.nFileIndexHigh == target_info.nFileIndexHigh
                && source_info.nFileIndexLow == target_info.nFileIndexLow,
        )
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = (source, target);
        Some(false)
    }
}

/// Writes `bytes` to a new file beside `path`, then renames it over `path`.
/// The rename replaces the directory entry, so a link already at `path` is
/// replaced rather than followed. The temporary file is created exclusively,
/// and owner-only from the start on Unix, so its contents are never readable by
/// others while they are written. The permissions of a replaced file are not
/// copied: a path lookup taken before the write is not a stable reference to
/// the file being replaced, so the export never inherits permissions from it.
fn write_export_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    if path.file_name().is_none() {
        return Err(std::io::Error::other("The export needs a file name."));
    }
    let parent = match path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent,
        _ => Path::new("."),
    };
    // A short fixed prefix keeps the temporary name well inside NAME_MAX, however
    // long the chosen destination name is.
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_nanos())
        .unwrap_or_default();
    let temp = parent.join(format!(".pdfree-export-{}-{nonce}.tmp", std::process::id()));
    let result = (|| {
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(&temp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        std::fs::rename(&temp, path)
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&temp);
    }
    result
}

fn validate_export_destination(
    open_pdf: Option<&Path>,
    target: &Path,
    extension: &str,
) -> Result<(), String> {
    if !target
        .extension()
        .and_then(|value| value.to_str())
        .is_some_and(|value| value.eq_ignore_ascii_case(extension))
    {
        return Err(format!("Choose a .{extension} file for this export."));
    }
    let Some(open_pdf) = open_pdf else {
        return Ok(());
    };
    let source =
        std::fs::canonicalize(open_pdf).map_err(|_| "Could not verify the open PDF path.")?;
    let destination = canonical_export_target(target)?;
    if same_canonical_path(&source, &destination) {
        return Err("The export destination cannot be the open PDF.".into());
    }
    if target
        .try_exists()
        .map_err(|_| "Could not verify the output destination.")?
        && same_file_identity(open_pdf, target).ok_or("Could not verify the output destination.")?
    {
        return Err("The export destination cannot be the open PDF.".into());
    }
    Ok(())
}

fn kind_from_name(name: &str) -> Option<FieldKind> {
    // Field lists saved before the clearer label used this older name.
    if name == "Multiline text" {
        return Some(FieldKind::Multiline);
    }
    FieldKind::ALL
        .iter()
        .copied()
        .find(|kind| kind.label() == name)
}

fn layout_field(field: &FormField) -> bool {
    // A password field has no readable value and a multi-select list keeps a
    // separate selection flag. The layout file cannot recreate either one.
    !field.password && !field.multi_select
}

fn encode_field_map(fields: &[FormField]) -> String {
    let saved = fields
        .iter()
        .filter(|field| layout_field(field) && field.spec.validate().is_ok())
        .map(|field| {
            let s = &field.spec;
            serde_json::json!({
                "page": s.page,
                "name": s.name,
                "label": s.label,
                "kind": s.kind.label(),
                "rect": [s.rect.left, s.rect.top, s.rect.right, s.rect.bottom],
                "required": s.required,
                "read_only": s.read_only,
                "options": s.options,
                "group": s.group,
                "review": s.review,
                "date_format": s.date_format,
                "number_format": s.number_format,
                "currency": s.currency,
                "decimals": s.decimals,
            })
        })
        .collect::<Vec<_>>();
    serde_json::json!({"version": 1, "fields": saved}).to_string()
}

fn number(value: &serde_json::Value, key: &str) -> Option<f64> {
    value.get(key).and_then(serde_json::Value::as_f64)
}

fn flag(value: &serde_json::Value, key: &str) -> bool {
    value
        .get(key)
        .and_then(serde_json::Value::as_bool)
        .unwrap_or(false)
}

fn text(value: &serde_json::Value, key: &str) -> String {
    value
        .get(key)
        .and_then(serde_json::Value::as_str)
        .unwrap_or_default()
        .to_string()
}

/// Read a saved field list and validate every field. An invalid field is an
/// error, not a silent omission, so applying a damaged file is predictable.
fn decode_field_map(source: &str) -> Result<Vec<FieldSpec>, String> {
    const UNREADABLE_LIST: &str =
        "PDFree could not read this field list. Choose a file saved with Save field list.";
    let value = serde_json::from_str::<serde_json::Value>(source).map_err(|_| UNREADABLE_LIST)?;
    if number(&value, "version") != Some(1.) {
        return Err("This field list uses an unsupported version.".into());
    }
    let fields = value
        .get("fields")
        .and_then(serde_json::Value::as_array)
        .ok_or(UNREADABLE_LIST)?;
    if fields.len() > 2_000 {
        return Err("A field list can hold at most 2,000 fields.".into());
    }
    fields
        .iter()
        .enumerate()
        .map(|(index, field)| {
            let page = number(field, "page")
                .filter(|page| *page >= 0. && page.fract() == 0.)
                .map(|page| page as usize)
                .ok_or_else(|| format!("Field {} has no page.", index + 1))?;
            let kind = kind_from_name(&text(field, "kind"))
                .ok_or_else(|| format!("Field {} has an unknown type.", index + 1))?;
            let rect = field
                .get("rect")
                .and_then(serde_json::Value::as_array)
                .filter(|rect| rect.len() == 4)
                .ok_or_else(|| format!("Field {} has no rectangle.", index + 1))?;
            let coordinate = |at: usize| {
                rect[at]
                    .as_f64()
                    .filter(|value| value.is_finite())
                    .map(|value| value as f32)
                    .ok_or_else(|| format!("Field {} has an invalid rectangle.", index + 1))
            };
            let spec = FieldSpec {
                page,
                name: text(field, "name"),
                label: text(field, "label"),
                kind,
                rect: TextRect {
                    left: coordinate(0)?,
                    top: coordinate(1)?,
                    right: coordinate(2)?,
                    bottom: coordinate(3)?,
                },
                required: flag(field, "required"),
                read_only: flag(field, "read_only"),
                options: field
                    .get("options")
                    .and_then(serde_json::Value::as_array)
                    .map(|items| {
                        items
                            .iter()
                            .filter_map(|item| item.as_str().map(str::to_string))
                            .collect()
                    })
                    .unwrap_or_default(),
                group: text(field, "group"),
                review: flag(field, "review"),
                date_format: text(field, "date_format"),
                number_format: {
                    let value = text(field, "number_format");
                    if value.is_empty() {
                        "1,234.56".into()
                    } else {
                        value
                    }
                },
                currency: text(field, "currency"),
                decimals: number(field, "decimals")
                    .filter(|n| *n >= 0. && *n <= 12. && n.fract() == 0.)
                    .unwrap_or(2.) as u8,
            };
            let spec = if spec.name.trim().is_empty() {
                let name = viewer_core::names::for_field(spec.page, &spec.label, &[]);
                FieldSpec { name, ..spec }
            } else {
                spec
            };
            spec.validate()
                .map_err(|e| format!("Field {}: {e}", index + 1))?;
            Ok(spec)
        })
        .collect()
}

fn plural(n: usize, one: &'static str, many: &'static str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

fn field_word(copy: &FormText, n: usize) -> &str {
    if n == 1 {
        copy.field_word_one.as_str()
    } else {
        copy.field_word_many.as_str()
    }
}

/// Use the field's label, then its stable name, then a translated fallback so
/// assistive technology never receives an empty field name.
fn field_label<'a>(label: &'a str, name: &'a str, fallback: &'a str) -> &'a str {
    if !label.trim().is_empty() {
        label
    } else if !name.trim().is_empty() {
        name
    } else {
        fallback
    }
}

fn field_blank(field: &FormField) -> bool {
    field.is_empty() || field.value.text().trim().is_empty()
}

fn radio_group_key(spec: &FieldSpec) -> Option<String> {
    (spec.kind == FieldKind::Radio && !spec.group.trim().is_empty()).then(|| spec.group.clone())
}

/// A radio group is one answer. Any chosen member fills every option in it.
fn answered_radio_groups(fields: &[FormField]) -> BTreeSet<String> {
    fields
        .iter()
        .filter(|field| !field_blank(field))
        .filter_map(|field| radio_group_key(&field.spec))
        .collect()
}

/// True when the Empty filter should include this field.
fn blank_for_empty_filter(field: &FormField, answered: &BTreeSet<String>) -> bool {
    if let Some(key) = radio_group_key(&field.spec) {
        !answered.contains(&key)
    } else {
        field_blank(field)
    }
}

fn short_text(text: &str) -> String {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut chars = text.chars();
    let mut short = chars.by_ref().take(28).collect::<String>();
    if chars.next().is_some() {
        short.push('…');
    }
    short
}

/// Show a short single-line value, or a translated marker for a blank field.
fn browser_value(copy: &FormText, field: &FormField) -> (String, bool) {
    // A radio group stores its selected value on the parent field. Only the
    // member whose export value matches is actually chosen.
    if field.spec.kind == FieldKind::Radio {
        if field.value.text() == field.export_value {
            (short_text(&field.value.text()), false)
        } else {
            (copy.field_blank.to_string(), true)
        }
    } else if field_blank(field) {
        (copy.field_blank.to_string(), true)
    } else if field.password {
        (copy.field_hidden.to_string(), false)
    } else {
        (short_text(&field.value.text()), false)
    }
}

/// Merge a review scan into the catalog. A complete scan drops fields that it
/// did not see. A partial scan keeps known fields from unreadable pages. The
/// caller adds back fields from loaded pages after this merge. A kept known
/// value can be newer than the scan in one revision. After a revision the
/// known values are stale, so the first complete scan supplies fresh values;
/// a partial scan supplies them for the pages it reads.
fn merge_catalog(
    mut known: BTreeMap<FieldRef, FormField>,
    catalog: &[FormField],
    complete: bool,
    scanned_pages: &[usize],
) -> BTreeMap<FieldRef, FormField> {
    let scanned_pages = scanned_pages.iter().copied().collect::<BTreeSet<_>>();
    let mut merged: BTreeMap<FieldRef, FormField> = catalog
        .iter()
        .cloned()
        .map(|mut field| {
            if let Some(current) = known.remove(&field.id)
                && !scanned_pages.contains(&field.spec.page)
            {
                field.value = current.value;
            }
            (field.id, field)
        })
        .collect();
    if !complete {
        merged.extend(
            known
                .into_iter()
                .filter(|(_, field)| !scanned_pages.contains(&field.spec.page)),
        );
    }
    merged
}

/// List a few problem rows and count the rest.
fn sample(problems: &[viewer_core::SheetProblem]) -> String {
    const SHOWN: usize = 4;
    let mut text = problems
        .iter()
        .take(SHOWN)
        .map(|p| p.text())
        .collect::<Vec<_>>()
        .join("; ");
    if problems.len() > SHOWN {
        text.push_str(&format!("; and {} more", problems.len() - SHOWN));
    }
    text
}

fn import_report(plan: &viewer_core::SheetImport, truncated: bool, complete: bool) -> String {
    let mut text = if plan.values.is_empty() {
        "No values were imported.".to_string()
    } else {
        format!(
            "Importing {}. Undo removes the whole import.",
            plural(plan.values.len(), "value", "values")
        )
    };
    if !plan.unmatched.is_empty() {
        text.push_str(&format!(
            " {} did not match: {}.",
            plural(plan.unmatched.len(), "field name", "field names"),
            sample(&plan.unmatched)
        ));
    }
    if !plan.blocked.is_empty() {
        text.push_str(&format!(
            " {} cannot be filled: {}.",
            plural(plan.blocked.len(), "field", "fields"),
            sample(&plan.blocked)
        ));
    }
    if !plan.invalid.is_empty() {
        text.push_str(&format!(
            " {} cannot be used: {}.",
            plural(plan.invalid.len(), "value", "values"),
            sample(&plan.invalid)
        ));
    }
    if !complete {
        text.push_str(" Some pages could not be read.");
    }
    if truncated {
        text.push_str(" The form has more fields than one file can hold.");
    }
    text
}

/// Position of a field kind in the panel's kind list.
fn kind_index(kind: FieldKind) -> i32 {
    FieldKind::ALL.iter().position(|k| *k == kind).unwrap_or(0) as i32
}

/// Last choice in the Type filter: both signature kinds together.
const KIND_FILTER_SIGNATURES: i32 = FieldKind::ALL.len() as i32 + 1;

fn kind_matches_filter(kind: FieldKind, filter: i32) -> bool {
    filter <= 0
        || (filter == KIND_FILTER_SIGNATURES
            && matches!(
                kind,
                FieldKind::VisualSignature | FieldKind::DigitalSignature
            ))
        || kind_index(kind) + 1 == filter
}

/// Lowercase and fold supported accents and letter mappings for search.
/// The field text and query both use this form.
fn fold_text(value: &str) -> String {
    let mut folded = String::with_capacity(value.len());
    for original in value.chars() {
        for c in original.to_lowercase() {
            match c {
                // A decomposed accent (for example e + U+0301) marks the
                // letter before it. The base letter is already in the result.
                '\u{0300}'..='\u{036f}' => {}
                'á' | 'à' | 'â' | 'ä' | 'ã' | 'å' | 'ā' | 'ă' | 'ą' => folded.push('a'),
                'ç' | 'ć' | 'č' => folded.push('c'),
                'ď' | 'đ' | 'ð' => folded.push('d'),
                'é' | 'è' | 'ê' | 'ë' | 'ē' | 'ė' | 'ę' | 'ě' => folded.push('e'),
                'ğ' => folded.push('g'),
                'í' | 'ì' | 'î' | 'ï' | 'ī' | 'į' | 'ı' => folded.push('i'),
                'ł' => folded.push('l'),
                'ñ' | 'ń' | 'ň' => folded.push('n'),
                'ó' | 'ò' | 'ô' | 'ö' | 'õ' | 'ø' | 'ō' | 'ő' => folded.push('o'),
                'ř' => folded.push('r'),
                'ś' | 'š' | 'ş' => folded.push('s'),
                'ť' | 'ţ' => folded.push('t'),
                'ú' | 'ù' | 'û' | 'ü' | 'ū' | 'ů' | 'ű' | 'ų' => folded.push('u'),
                'ý' | 'ÿ' => folded.push('y'),
                'ž' | 'ź' | 'ż' => folded.push('z'),
                'æ' => folded.push_str("ae"),
                'œ' => folded.push_str("oe"),
                'ß' => folded.push_str("ss"),
                'þ' => folded.push_str("th"),
                _ => folded.push(c),
            }
        }
    }
    folded
}

/// A review aid, not detection. Detection stays conservative and does not type
/// a field from its caption. When the caption names a common answer type, the
/// review queue offers it so the reader can accept it in one action.
fn suggested_kind(spec: &FieldSpec, locale: viewer_core::Locale) -> Option<FieldKind> {
    if !spec.review || !spec.kind.is_text() {
        return None;
    }
    let words = spec
        .label
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_string)
        .collect::<Vec<_>>();
    let has = |names: &[&str]| words.iter().any(|word| names.contains(&word.as_str()));
    let spanish = locale == viewer_core::Locale::EsEs;
    let dates: &[&str] = if spanish {
        // "Nacimiento" alone can mean place of birth, so only a date word
        // marks a date field.
        &["fecha", "fechas"]
    } else {
        &["date", "dated", "dates"]
    };
    let signatures: &[&str] = if spanish {
        &["firma", "firmas", "firmado", "firmar"]
    } else {
        &["signature", "signatures", "signed", "sign"]
    };
    let numbers: &[&str] = if spanish {
        &[
            "importe", "total", "cantidad", "precio", "coste", "costo", "saldo", "sueldo",
            "impuesto", "iva", "subtotal",
        ]
    } else {
        &[
            "amount", "total", "sum", "qty", "quantity", "percent", "price", "cost", "fee",
            "balance", "salary", "tax",
        ]
    };
    let kind = if has(dates) {
        FieldKind::Date
    } else if has(signatures) {
        // A printed signature line is a visual slot. A certificate signature
        // needs a saved file and a certificate, so it stays a manual choice.
        FieldKind::VisualSignature
    } else if has(numbers) {
        // "Phone number", "Account number", and "Reference number" are
        // identifiers, not amounts, so the bare word "number" is not enough.
        FieldKind::Number
    } else {
        return None;
    };
    // A field that already has this type needs no hint.
    (kind != spec.kind).then_some(kind)
}

#[derive(Clone)]
struct PendingSelection {
    page: usize,
    name: String,
    widget: Option<i32>,
    // A browser target has a full identity, so radio members with the same
    // group name stay distinct after their page loads.
    id: Option<FieldRef>,
    // True when the selection came from the user (click, draw, duplicate)
    // and should reveal its field. False for edit restores.
    reveal: bool,
    // True when the editor may take keyboard focus. A browser row keeps
    // focus on the row so the list stays in view.
    focus: bool,
    // A keyboard move/resize restores focus to the same page handle.
    handle_focus: Option<bool>,
}

/// One confirm action. `Chosen` waits for a draft save; `InFlight` waits for
/// the engine. Review flags change only when `InFlight` succeeds.
enum Confirmation {
    Chosen(Vec<FieldRef>),
    InFlight(Vec<FieldRef>),
}

/// `D:20261216231500Z` as `2026-12-16 23:15:00 UTC`; anything else is shown as
/// written, so an odd date stays visible instead of being hidden.
/// `""`, `Z`, or a PDF offset such as `-08'00'`, `+05'30` or `+05`.
fn valid_pdf_zone(zone: &str) -> bool {
    let Some(rest) = zone.strip_prefix(['+', '-']) else {
        return zone.is_empty() || zone == "Z";
    };
    let rest = rest.strip_suffix('\'').unwrap_or(rest);
    let two_digits = |s: &str| s.len() == 2 && s.bytes().all(|b| b.is_ascii_digit());
    match rest.split_once('\'') {
        None => two_digits(rest),
        Some((hours, minutes)) => two_digits(hours) && two_digits(minutes),
    }
}

fn pdf_date_text(raw: &str) -> String {
    let digits = raw.strip_prefix("D:").unwrap_or(raw);
    let numeric = digits.bytes().take_while(u8::is_ascii_digit).count();
    let zone = &digits[numeric..];
    if numeric == 14 && valid_pdf_zone(zone) {
        // Only Z means UTC; no zone at all is not claimed to be anything.
        let zone = match zone {
            "" => String::new(),
            "Z" => " UTC".to_string(),
            other => format!(" ({other})"),
        };
        return format!(
            "{}-{}-{} {}:{}:{}{zone}",
            &digits[0..4],
            &digits[4..6],
            &digits[6..8],
            &digits[8..10],
            &digits[10..12],
            &digits[12..14]
        );
    }
    raw.to_string()
}
#[derive(Default)]
pub(crate) struct Forms {
    pub(super) records: BTreeMap<usize, Vec<FormField>>,
    // Pages still desired by the viewport or a continuation, including
    // failed pages that are temporarily suppressed from rereads.
    pub(super) wanted: Vec<usize>,
    // Failed pages remain in `wanted` until an explicit retry or revision
    // change, but are not sent to the engine while present here.
    pub(super) failed_pages: BTreeSet<usize>,
    // Document and revision whose read failures are suppressed. A new
    // revision is a fresh read and must not inherit those failures.
    failed_pages_epoch: Option<(u64, u64)>,
    selected: Option<FieldRef>,
    // Fields checked for one batch delete. This is separate from the row
    // that is open in the editor, so reviewing can continue while the
    // selection builds.
    browser_checked: BTreeSet<FieldRef>,
    // Fields in a delete edit waiting for the engine. On success their checks
    // clear; on failure the selection stays for a retry.
    deleting: Option<BTreeSet<FieldRef>>,
    pending: Option<PendingSelection>,
    pending_properties: Option<FieldSpec>,
    draw: Option<(usize, f32, f32)>,
    drag: Option<(FormField, f32, f32, bool)>,
    pending_action: Option<String>,
    // A confirm edit and the fields it covers. Its catalog flags and selection
    // change only after the engine accepts the edit.
    confirmation: Option<Confirmation>,
    // (previous, page, pages remaining, review-only)
    navigation: Option<(bool, usize, usize, bool)>,
    blur: i32,
    close_after_commit: Option<bool>,
    open_after_commit: Option<std::path::PathBuf>,
    review_pages: std::collections::VecDeque<usize>,
    pub(super) detection_scope: Option<String>,
    // (document, revision) of the last full-document review count requested.
    review_requested: Option<(u64, u64)>,
    signature_pad: super::signature_pad::SignaturePad,
    signature_image: Option<Vec<u8>>,
    signature_pending: bool,
    // Page to auto-detect once its field records arrive after opening Form.
    auto_detect_page: Option<usize>,
    // Scope and pre-existing field count of the last detection run, so a run
    // that creates nothing can say why instead of only reporting zero.
    pub(super) detection_pages: Vec<usize>,
    // OCR model of the last detection run, from the panel language.
    pub(super) detection_language: String,
    detection_existing: usize,
    detection_existing_complete: bool,
    // Last overlay model sent to the UI; skip identical rebuilds and their
    // layout and pointer churn.
    last_surfaces: std::cell::RefCell<Vec<FormSurface>>,
    certificate: Option<std::path::PathBuf>,
    signed_target: Option<std::path::PathBuf>,
    // Completion check: missing required fields and invalid values across the
    // whole document. `check_action` holds the save, print, or sign request
    // that waits for the result.
    issues: Vec<FormIssue>,
    check_action: Option<String>,
    // True only while a completion check owns the shared busy flag. A
    // cancelled scan must not clear a later edit's busy state.
    check_busy: bool,
    // Set by cancel. A stale result must not start another check.
    check_cancelled: bool,
    // True while the issue rows are on screen, so a form edit refreshes them.
    issues_shown: bool,
    // Set while a checked action runs, so it is not held a second time.
    check_skipped: bool,
    // A certificate dialog request for the window loop, after the check.
    // The original signature field stays with the held action so selecting an
    // issue cannot retarget signing at another field.
    certificate_request: Option<u64>,
    certificate_pick_request: Option<u64>,
    target_pick_request: Option<u64>,
    certificate_target: Option<FieldRef>,
    // Signature details: the DER certificate shown in the dialog, and a
    // pending request for the export save dialog.
    inspected_certificate: Option<Vec<u8>>,
    certificate_export_request: bool,
    // Values file exchange: a pending file dialog, the export target, and the
    // import text waiting for the whole-document field list.
    values_dialog: Option<ValuesDialog>,
    values_export: Option<PathBuf>,
    values_import: Option<String>,
    // One retry when an edit lands while the field list is read.
    values_stale: bool,
    // True from a values request until its FormValues event is handled. The
    // tick retries a held import once the file operation has finished.
    values_requested: bool,
    // Only one values/layout scan may be outstanding because the engine's
    // exchange channel coalesces requests into one slot.
    values_scan_active: bool,
    // Saved field-list exchange: a pending file dialog, the save target, and
    // the parsed layout waiting for the whole-document field list.
    field_map_dialog: Option<FieldMapDialog>,
    field_map_save: Option<PathBuf>,
    field_map_load: Option<Vec<FieldSpec>>,
    field_map_stale: bool,
    field_map_requested: bool,
    // Whole-document fields from the review scan, keyed by field identity.
    // The key keeps radio members apart, and each field keeps its last value.
    // The catalog outlives one revision: a reload shows the known fields until
    // the new review scan arrives, so an unloaded page does not drop them.
    pub(super) browser: BTreeMap<FieldRef, FormField>,
    pub(super) browser_loaded: bool,
    browser_partial: bool,
    browser_truncated: bool,
    browser_unreadable: bool,
    // The first complete review scan after a revision change supplies fresh
    // values; a partial scan leaves the flag set for the pages it missed.
    // A browser target chosen while a draft was being saved. The exact id
    // makes a name fallback unnecessary. Apply it after the new revision.
    browser_pending: Option<(FieldRef, TextRect)>,
    // Browser focus that must wait for an asynchronous save or page load.
    browser_focus_pending: Option<FieldRef>,
    // When the next search rebuild is due. Typing moves the deadline.
    search_deadline: Option<Instant>,
}
impl Forms {
    #[cfg(test)]
    pub(super) fn test_wanted(&self) -> &[usize] {
        &self.wanted
    }
    #[cfg(test)]
    pub(super) fn test_failed_pages(&self) -> Vec<usize> {
        self.failed_pages.iter().copied().collect()
    }
    #[cfg(test)]
    pub(super) fn test_pending_action(&self) -> Option<&str> {
        self.pending_action.as_deref()
    }
    #[cfg(test)]
    pub(super) fn test_set_pending_action(&mut self, action: &str) {
        self.pending_action = Some(action.into());
    }
    #[cfg(test)]
    pub(super) fn test_navigation(&self) -> Option<(bool, usize, usize, bool)> {
        self.navigation
    }
    #[cfg(test)]
    pub(super) fn test_set_navigation(&mut self, navigation: Option<(bool, usize, usize, bool)>) {
        self.navigation = navigation;
    }
    #[cfg(test)]
    pub(super) fn test_set_review_pages(&mut self, pages: &[usize]) {
        self.review_pages = pages.iter().copied().collect();
    }
    #[cfg(test)]
    pub(super) fn test_review_pages(&self) -> Vec<usize> {
        self.review_pages.iter().copied().collect()
    }
    #[cfg(test)]
    pub(super) fn test_has_pending(&self) -> bool {
        self.pending.is_some()
    }
    #[cfg(test)]
    pub(super) fn test_mark_partial_scan(&mut self) {
        self.browser_loaded = true;
        self.browser_partial = true;
        self.browser_unreadable = true;
        self.browser_truncated = false;
    }
    #[cfg(test)]
    pub(super) fn test_confirmation_ids(&self) -> Option<Vec<FieldRef>> {
        match &self.confirmation {
            Some(Confirmation::Chosen(ids) | Confirmation::InFlight(ids)) => Some(ids.clone()),
            None => None,
        }
    }
    #[cfg(test)]
    pub(super) fn test_browser_checked(&self) -> Vec<FieldRef> {
        self.browser_checked.iter().copied().collect()
    }
    #[cfg(test)]
    pub(super) fn test_set_browser_focus_pending(&mut self, id: FieldRef) {
        self.browser_focus_pending = Some(id);
    }
    #[cfg(test)]
    pub(super) fn test_browser_focus_pending(&self) -> Option<FieldRef> {
        self.browser_focus_pending
    }
    #[cfg(test)]
    pub(super) fn test_set_deleting(&mut self, ids: Vec<FieldRef>) {
        self.deleting = Some(ids.into_iter().collect());
    }
    #[cfg(test)]
    pub(super) fn test_set_pending_focus(
        &mut self,
        page: usize,
        name: &str,
        focus: bool,
        handle_focus: Option<bool>,
    ) {
        self.pending = Some(PendingSelection {
            page,
            name: name.into(),
            widget: None,
            id: None,
            reveal: false,
            focus,
            handle_focus,
        });
    }
    #[cfg(test)]
    pub(super) fn test_pending_focus(&self) -> Option<(bool, Option<bool>)> {
        self.pending
            .as_ref()
            .map(|pending| (pending.focus, pending.handle_focus))
    }
    #[cfg(test)]
    pub(super) fn test_set_held_check(&mut self, action: &str) {
        self.check_action = Some(action.into());
        self.check_busy = true;
    }
    #[cfg(test)]
    pub(super) fn test_set_chosen_confirmation(&mut self, ids: Vec<FieldRef>) {
        self.confirmation = Some(Confirmation::Chosen(ids));
        self.pending_action = Some("form-confirm-high".into());
    }
    #[cfg(test)]
    pub(super) fn test_confirmation_is_chosen(&self) -> bool {
        matches!(self.confirmation.as_ref(), Some(Confirmation::Chosen(_)))
    }
    #[cfg(test)]
    pub(super) fn test_set_pending_selection(&mut self, page: usize, name: &str) {
        self.pending = Some(PendingSelection {
            page,
            name: name.into(),
            widget: None,
            id: None,
            reveal: false,
            focus: false,
            handle_focus: None,
        });
    }
}
impl State {
    fn retry_form_page(&mut self, page: usize) {
        if self.forms.failed_pages.remove(&page) {
            // Force form_refresh to send a new request for this explicitly
            // retried page; unchanged viewport refreshes keep it suppressed.
            self.forms.wanted.retain(|wanted| *wanted != page);
        }
    }

    pub(super) fn reset_forms(&mut self, ui: &AppWindow) {
        self.forms = Default::default();
        ui.set_form_draw(false);
        ui.set_form_draft_visible(false);
        ui.set_form_detecting(false);
        ui.set_detection_status("".into());
        ui.set_form_status("".into());
        ui.set_form_review_count(0);
        ui.set_form_review_partial(false);
        ui.set_form_review_suggestion("".into());
        ui.set_form_review_suggestion_action("".into());
        ui.set_form_review_signature_empty_required(false);
        ui.set_form_review_high_count(0);
        ui.set_form_review_confirm_label("".into());
        ui.set_signature_visible(false);
        ui.set_signature_status("".into());
        ui.set_digital_visible(false);
        ui.set_digital_status("".into());
        ui.set_digital_signing(false);
        ui.set_digital_password("".into());
        ui.set_digital_certificate("".into());
        ui.set_digital_target("".into());
        ui.set_digital_reason("".into());
        ui.set_digital_location("".into());
        ui.set_digital_contact("".into());
        ui.set_signature_details_visible(false);
        ui.set_signature_details_can_export(false);
        ui.set_signature_detail_rows(ModelRc::default());
        ui.set_signature_details_copy_text("".into());
        ui.set_signature_details_error(false);
        ui.set_signature_details_message("".into());
        ui.set_document_signed(false);
        ui.set_form_has_visual_signature(false);
        ui.set_form_mode(0);
        ui.set_form_selected(false);
        ui.set_form_value_preview("".into());
        ui.set_form_label("".into());
        ui.set_form_section("".into());
        ui.set_form_name("".into());
        ui.set_form_edit_index(-1);
        ui.set_form_edit_focus_pending(false);
        ui.set_form_value_focus_pending(false);
        ui.set_form_list_focus(false);
        ui.set_form_surfaces(ModelRc::default());
        ui.set_form_issues(ModelRc::default());
        ui.set_form_check_summary("".into());
        ui.set_form_check_action("".into());
        ui.set_form_checking(false);
        ui.set_form_browser_rows(ModelRc::default());
        ui.set_form_browser_visible_rows(ModelRc::default());
        ui.set_form_browser_window_first(-1);
        ui.set_form_browser_window_last(-1);
        ui.set_form_browser_scroll_y(0.);
        ui.set_form_browser_content_height(0.);
        ui.set_form_browser_reveal_target(-1);
        ui.set_form_browser_query("".into());
        ui.set_form_browser_filter(0);
        ui.set_form_browser_kind(0);
        ui.set_form_browser_group(FORM_BROWSER_GROUP_SECTION);
        ui.set_form_browser_checked(0);
        ui.set_form_browser_delete_label("".into());
        ui.set_form_browser_select_all_count(0);
        ui.set_form_browser_select_all_label("".into());
        ui.set_form_browser_summary("".into());
        ui.set_form_browser_filtered_empty(false);
        ui.set_can_form(false);
        ui.set_has_form(false);
        ui.set_can_edit_forms(false);
    }
    /// Copy loaded page records into the catalog. Inserting also keeps a field
    /// that a partial review scan has not listed yet.
    fn remember_values(&mut self) {
        for record in self.forms.records.values().flatten() {
            self.forms.browser.insert(record.id, record.clone());
        }
    }
    /// Replace the catalog with the review scan. A complete scan drops removed
    /// fields, but a loaded page still supplies its current fields and values.
    /// A partial scan can miss a page that was evicted first, so keep them.
    fn merge_browser_catalog(&mut self, catalog: &[FormField], complete: bool, pages: &[usize]) {
        let known = std::mem::take(&mut self.forms.browser);
        // Values from the current scan win for pages it read. Cached values
        // remain only as a fallback for pages that could not be read.
        self.forms.browser = merge_catalog(known, catalog, complete, pages);
        // A stale catalog row may have been deleted in the revision being
        // scanned. Do not let its pending selection block later restores.
        if let Some(pending) = &self.forms.pending
            && let Some(id) = pending.id
            && !self.forms.browser.contains_key(&id)
            && !self
                .forms
                .records
                .values()
                .flatten()
                .any(|field| field.id == id)
        {
            self.forms.pending = None;
        }
        // A partial scan does not read every page, so its values stay stale
        // until a complete scan supplies the rest. Keep the old values only
        // as a fallback for pages this scan could not read.
        self.remember_values();
        // A deleted or locked field must leave the batch selection, so a
        // stale check cannot submit an invalid edit.
        let valid = self
            .forms
            .browser
            .iter()
            .filter(|(_, field)| field.authorable)
            .map(|(id, _)| *id)
            .collect::<BTreeSet<_>>();
        self.forms.browser_checked.retain(|id| valid.contains(id));
    }
    fn selected_form(&self) -> Option<FormField> {
        self.forms
            .records
            .values()
            .flatten()
            .find(|f| Some(f.id) == self.forms.selected)
            .cloned()
    }
    fn form_page_visible(&self, ui: &AppWindow, page: usize) -> bool {
        let view = viewer_core::Viewport {
            width: (ui.get_view_width() - 14.).max(1.),
            height: ui.get_view_height().max(1.),
            scroll_x: (-ui.get_scroll_x()).max(0.),
            scroll_y: (-ui.get_scroll_y()).max(0.),
            zoom: self.viewport.zoom,
            dpi: 1.0,
        };
        self.viewport.layout.visible_pages(view).contains(&page)
    }
    /// The catalog plus fresh page records. Before the first review scan
    /// returns, the catalog can be empty while a page is already loaded.
    fn review_fields(&self) -> BTreeMap<FieldRef, FormField> {
        let mut fields = self.forms.browser.clone();
        for field in self.forms.records.values().flatten() {
            fields.insert(field.id, field.clone());
        }
        fields
    }
    /// Reviewed fields whose detection score is high. These were flagged by a
    /// weak shape, not by a weak read, so a batch confirmation is safe. Fresh
    /// page records come first; a complete catalog fills unloaded pages.
    fn high_confidence_review_ids(&self) -> Vec<FieldRef> {
        let mut seen = BTreeSet::new();
        let mut ids = Vec::new();
        let mut fields = self.forms.records.values().flatten().collect::<Vec<_>>();
        // A truncated catalog may contain only its first N fields. Only page
        // records returned for the current revision can safely extend that
        // partial catalog into a confirmation batch.
        if !self.forms.browser_truncated {
            fields.extend(self.forms.browser.values());
        }
        for field in fields {
            if !seen.insert(field.id) {
                continue;
            }
            if field.authorable
                && field.spec.review
                // Radio and grouped option fields need a manual group check.
                // That is a review reason, not a weak read.
                && field.spec.kind != FieldKind::Radio
                && field.spec.group.is_empty()
                && field
                    .detection
                    .as_ref()
                    .is_some_and(|c| c.score >= viewer_core::REVIEW_SCORE_THRESHOLD)
            {
                ids.push(field.id);
            }
        }
        // The engine rejects a larger batch. Keep the next fields in review
        // so a later press can confirm them.
        ids.truncate(MAX_BATCH_FIELDS);
        ids
    }
    /// Page queue for review navigation. Detection fills this list. It can be
    /// empty when a saved document with reviewed fields is reopened, so rebuild
    /// it from the catalog when needed.
    fn fill_review_pages(&mut self, page_count: usize) {
        // Keep pages from the latest detection run and add unresolved fields
        // from earlier runs. Rebuilding every time keeps the queue complete
        // after two page-scoped detections. A page deletion can shrink the
        // document before this queue is rebuilt; out-of-range entries cannot
        // produce form records and must not block navigation.
        let mut pages = self
            .forms
            .review_pages
            .iter()
            .copied()
            // A loaded page with no reviewed fields is finished. Drop it so
            // a stale catalog cannot add it back on the next review step.
            .filter(|page| {
                *page < page_count
                    && !self.forms.failed_pages.contains(page)
                    && self
                        .forms
                        .records
                        .get(page)
                        .is_none_or(|fields| fields.iter().any(|f| f.spec.review))
            })
            .collect::<std::collections::BTreeSet<_>>();
        pages.extend(
            self.review_fields()
                .into_values()
                .filter(|field| {
                    field.spec.page < page_count
                        && field.spec.review
                        && !self.forms.failed_pages.contains(&field.spec.page)
                })
                .map(|field| field.spec.page),
        );
        self.forms.review_pages = pages.into_iter().collect();
    }
    /// Show the suggested type for the selected review field and how many
    /// fields the batch confirmation will clear.
    fn set_review_controls(&self, ui: &AppWindow) {
        let locale = crate::i18n::locale_for_index(ui.get_form_locale());
        let copy = crate::i18n::text(locale);
        let selected = self
            .forms
            .pending
            .is_none()
            .then(|| self.selected_form())
            .flatten();
        let kind = selected
            .as_ref()
            .and_then(|field| suggested_kind(&field.spec, locale));
        ui.set_form_review_signature_empty_required(kind == Some(FieldKind::VisualSignature));
        let signature_blocked = kind == Some(FieldKind::VisualSignature)
            && selected.as_ref().is_some_and(|field| !field.is_empty());
        let (suggestion, action) = match kind {
            Some(kind) if signature_blocked => (
                format!(
                    "{}{}",
                    copy.review_suggested,
                    crate::i18n::kind_label(locale, kind)
                ),
                String::new(),
            ),
            Some(kind) => (
                format!(
                    "{}{}",
                    copy.review_suggested,
                    crate::i18n::kind_label(locale, kind)
                ),
                format!(
                    "{}{}",
                    copy.use_suggested,
                    crate::i18n::kind_label(locale, kind)
                ),
            ),
            None => (String::new(), String::new()),
        };
        ui.set_form_review_suggestion(suggestion.into());
        ui.set_form_review_suggestion_action(action.into());
        // The catalog can still hold fields from the previous revision until
        // the fresh review scan arrives. Incomplete scans cannot offer a batch.
        // A truncated full scan may offer only fresh records from loaded pages.
        let high = if self.forms.browser_loaded && !self.forms.browser_unreadable {
            self.high_confidence_review_ids().len()
        } else {
            0
        };
        ui.set_form_review_high_count(high as i32);
        ui.set_form_review_confirm_label(
            if high == 0 {
                if self.forms.browser_truncated && !self.forms.browser_unreadable {
                    copy.confirm_high_loaded.to_string()
                } else {
                    copy.confirm_high.to_string()
                }
            } else if self.forms.browser_truncated && !self.forms.browser_unreadable {
                format!("{} ({high})", copy.confirm_high_loaded)
            } else {
                format!("{} ({high})", copy.confirm_high)
            }
            .into(),
        );
    }
    fn form_error(&self, ui: &AppWindow, message: impl Into<String>) {
        let message = message.into();
        let locale = crate::i18n::locale_for_index(ui.get_form_locale());
        ui.set_form_status(crate::i18n::status(locale, &message).into());
    }
    /// Detection errors must stay visible after the transient scan state
    /// ends. The panel shows form-status at all times, while detection-status
    /// is only rendered during an active scan.
    fn detection_error(&self, ui: &AppWindow, message: impl Into<String>) {
        let message = message.into();
        ui.set_detection_status(message.clone().into());
        self.form_error(ui, message);
    }
    // Cache actions can run without the Form panel, so report them in both the
    // panel and the global message bar.
    fn cache_message(&self, ui: &AppWindow, message: impl Into<String>) {
        let message = message.into();
        let locale = crate::i18n::locale_for_index(ui.get_form_locale());
        let status = crate::i18n::status(locale, &message);
        ui.set_form_status(status.clone().into());
        ui.set_file_message(status.into());
    }
    /// Hold save, print, and sign until the completion check has run. The
    /// action is kept and runs when the form has no problems, or when the
    /// reader chooses to continue.
    pub(super) fn form_gate(&mut self, ui: &AppWindow, action: &str) -> bool {
        if self.forms.check_skipped
            || ui.get_file_busy()
            || !ui.get_ready()
            // A plain PDF has no form to check. A damaged form tree cannot
            // hold fields either, but its check must still run and hold the
            // action instead of letting it through.
            || (!ui.get_can_form() && !ui.get_has_form())
            || self.dialog_open
            || (ui.get_note_visible() && !ui.get_note_read_only())
        {
            return false;
        }
        ui.set_file_message("Checking the form…".into());
        self.start_check(ui, Some(action.to_string()));
        // A save or print is in progress even while the pages are checked.
        // The busy state keeps the toolbar and other file actions honest.
        ui.set_file_busy(true);
        self.forms.check_busy = true;
        true
    }
    /// Ask the engine for a completion check of every page at this revision.
    fn start_check(&mut self, ui: &AppWindow, action: Option<String>) {
        if !ui.get_ready() {
            return;
        }
        self.forms.check_action = action;
        self.forms.check_cancelled = false;
        self.forms.issues.clear();
        self.forms.issues_shown = false;
        self.forms.check_skipped = false;
        ui.set_form_issues(ModelRc::default());
        let locale = crate::i18n::locale_for_index(ui.get_form_locale());
        ui.set_form_check_action(
            crate::i18n::action_label(locale, self.forms.check_action.as_deref()).into(),
        );
        ui.set_form_check_summary(
            crate::i18n::status(locale, "Checking every page for missing or invalid fields…")
                .into(),
        );
        ui.set_form_checking(true);
        self.engine
            .check_forms(self.document.document, self.editor.revision);
    }
    fn set_issue_rows(&self, ui: &AppWindow) {
        let rows = self
            .forms
            .issues
            .iter()
            .take(MAX_ISSUE_ROWS)
            .enumerate()
            .map(|(index, issue)| {
                let locale = crate::i18n::locale_for_index(ui.get_form_locale());
                let copy = crate::i18n::text(locale);
                let name = field_label(&issue.label, &issue.name, copy.field_fallback.as_str());
                FormIssueRow {
                    index: index as i32,
                    title: format!("{}{} · {name}", copy.page_prefix, issue.id.page + 1).into(),
                    detail: issue_detail(locale, issue).into(),
                }
            })
            .collect::<Vec<_>>();
        ui.set_form_issues(ModelRc::new(VecModel::from(rows)));
    }
    fn rebuild_browser(&self, ui: &AppWindow) {
        // Row indices can change when the list is rebuilt. A deferred reveal
        // measured against the old order must not scroll a different field
        // into view; checking a field installs a fresh target after this
        // rebuild when it still needs one.
        ui.set_form_browser_reveal_target(-1);
        let locale = crate::i18n::locale_for_index(ui.get_form_locale());
        let copy = crate::i18n::text(locale);
        let all: Vec<FormField> = self.forms.browser.values().cloned().collect();
        let total = all.len();
        let query_text = ui.get_form_browser_query().trim().to_string();
        let query = fold_text(&query_text);
        let filter = ui.get_form_browser_filter();
        let answered_radio = if filter == 1 {
            answered_radio_groups(&all)
        } else {
            BTreeSet::new()
        };
        let kind_filter = ui.get_form_browser_kind();
        let group = ui.get_form_browser_group();
        let section_of = |spec: &FieldSpec| {
            viewer_core::sections::split(&spec.label)
                .map(|(section, _)| section.to_string())
                .unwrap_or_default()
        };
        // Type counts describe the rows available before the Type choice itself
        // narrows them. They follow the search text and Show filter so the
        // ComboBox cannot claim matches that the current list cannot show.
        let mut kind_counts = [0usize; FieldKind::ALL.len()];
        let mut before_kind = Vec::new();
        for (index, field) in all.into_iter().enumerate() {
            let matches_before_kind = {
                let spec = &field.spec;
                let label = field_label(&spec.label, &spec.name, copy.field_fallback.as_str());
                let section = section_of(spec);
                let matches_query = query.is_empty()
                    || fold_text(label).contains(&query)
                    || fold_text(&spec.name).contains(&query)
                    || fold_text(&section).contains(&query);
                let matches_filter = match filter {
                    1 => blank_for_empty_filter(&field, &answered_radio),
                    2 => spec.review,
                    3 => spec.required,
                    _ => true,
                };
                matches_query && matches_filter
            };
            if matches_before_kind {
                kind_counts[kind_index(field.spec.kind) as usize] += 1;
                before_kind.push((index, field));
            }
        }
        ui.set_form_kind_filter_labels(ModelRc::new(VecModel::from(
            crate::i18n::kind_filter_labels(&copy, &kind_counts),
        )));
        let mut shown = before_kind
            .into_iter()
            .filter(|(_, field)| kind_matches_filter(field.spec.kind, kind_filter))
            .collect::<Vec<_>>();
        if group == 1 {
            shown.sort_by(|(_, a), (_, b)| {
                section_of(&a.spec)
                    .to_lowercase()
                    .cmp(&section_of(&b.spec).to_lowercase())
                    .then(a.spec.page.cmp(&b.spec.page))
                    .then(a.spec.rect.top.total_cmp(&b.spec.rect.top))
                    .then(a.spec.rect.left.total_cmp(&b.spec.rect.left))
                    .then(a.spec.name.cmp(&b.spec.name))
            });
        } else {
            shown.sort_by(|(_, a), (_, b)| {
                a.spec
                    .page
                    .cmp(&b.spec.page)
                    .then(a.spec.rect.top.total_cmp(&b.spec.rect.top))
                    .then(a.spec.rect.left.total_cmp(&b.spec.rect.left))
                    .then(a.spec.name.cmp(&b.spec.name))
            });
        }
        let key_of = |spec: &FieldSpec| {
            if group == 1 {
                format!("s{}", section_of(spec).to_lowercase())
            } else {
                format!("p{}", spec.page)
            }
        };
        let mut group_counts: BTreeMap<String, usize> = BTreeMap::new();
        for (_, field) in &shown {
            *group_counts.entry(key_of(&field.spec)).or_default() += 1;
        }
        let field_height = ui.get_form_browser_row_height();
        let heading_height = ui.get_form_browser_heading_height();
        let selected = self.forms.selected;
        let mut rows = Vec::new();
        let mut top = 0.;
        let mut last_group: Option<String> = None;
        for (_, field) in &shown {
            let spec = &field.spec;
            let key = key_of(spec);
            if last_group.as_deref() != Some(key.as_str()) {
                let title = if group == 1 {
                    let section = section_of(spec);
                    if section.is_empty() {
                        copy.no_section.to_string()
                    } else {
                        section
                    }
                } else {
                    format!("{}{}", copy.page_prefix, spec.page + 1)
                };
                let count = group_counts.get(&key).copied().unwrap_or(0);
                let index = rows.len() as i32;
                rows.push(FormBrowserRow {
                    index,
                    top,
                    kind: 0,
                    page: -1,
                    field: -1,
                    widget: -1,
                    name: "".into(),
                    title: format!("{title} · {count} {}", field_word(&copy, count)).into(),
                    detail: "".into(),
                    value: "".into(),
                    blank: false,
                    selected: false,
                    review: false,
                    checked: false,
                    deletable: false,
                });
                top += heading_height;
                last_group = Some(key);
            }
            let label = field_label(&spec.label, &spec.name, copy.field_fallback.as_str());
            let mut details = Vec::new();
            if group == 1 {
                details.push(format!("{}{}", copy.page_prefix, spec.page + 1));
            } else {
                let section = section_of(spec);
                if !section.is_empty() {
                    details.push(section);
                }
            }
            details.push(crate::i18n::kind_label(locale, spec.kind).to_string());
            if spec.required {
                details.push(copy.required.to_string());
            }
            if spec.review {
                details.push(copy.field_review.to_string());
            }
            let (value, blank) = browser_value(&copy, field);
            let index = rows.len() as i32;
            rows.push(FormBrowserRow {
                index,
                top,
                kind: 1,
                page: spec.page as i32,
                field: field.id.field,
                widget: field.id.widget,
                name: spec.name.clone().into(),
                title: label.into(),
                detail: details.join(" · ").into(),
                value: value.into(),
                blank,
                selected: selected == Some(field.id),
                review: spec.review,
                checked: self.forms.browser_checked.contains(&field.id),
                deletable: field.authorable,
            });
            top += field_height;
        }
        let empty_summary = || {
            let mut constraints = Vec::new();
            if !query_text.is_empty() {
                constraints.push(format!("{} “{query_text}”", copy.field_search));
            }
            let filter_label = match filter {
                1 => Some(copy.filter_empty.to_string()),
                2 => Some(copy.filter_review.to_string()),
                3 => Some(copy.filter_required.to_string()),
                _ => None,
            };
            if let Some(label) = filter_label {
                constraints.push(format!("{} “{label}”", copy.field_filter));
            }
            let type_label = if kind_filter == KIND_FILTER_SIGNATURES {
                Some(copy.types_signatures.to_string())
            } else if kind_filter > 0 {
                FieldKind::ALL
                    .get(kind_filter as usize - 1)
                    .map(|kind| crate::i18n::kind_label(locale, *kind).to_string())
            } else {
                None
            };
            if let Some(label) = type_label {
                constraints.push(format!("{} “{label}”", copy.field_type));
            }
            if constraints.is_empty() {
                copy.fields_empty.to_string()
            } else {
                format!("{} {}", copy.fields_empty, constraints.join(" · "))
            }
        };
        let summary = if total == 0 && !self.forms.browser_loaded {
            copy.fields_loading.to_string()
        } else if total == 0 {
            copy.fields_none.to_string()
        } else if shown.is_empty() {
            let empty = empty_summary();
            if !self.forms.browser_loaded {
                format!("{} · {}", empty, copy.fields_loading)
            } else if self.forms.browser_partial {
                format!(
                    "{empty} {}",
                    crate::i18n::status(locale, "The field list may be incomplete.")
                )
            } else {
                empty
            }
        } else {
            let word = field_word(&copy, total);
            let base = if shown.len() == total {
                format!("{total} {word}")
            } else {
                format!("{} / {total} {word}", shown.len())
            };
            if !self.forms.browser_loaded {
                format!("{base} · {}", copy.fields_loading)
            } else if self.forms.browser_partial {
                format!(
                    "{base} {}",
                    crate::i18n::status(locale, "The field list may be incomplete.")
                )
            } else {
                base
            }
        };
        let focus_field = browser_field_at(ui, ui.get_form_browser_focus_row());
        let select_all = rows
            .iter()
            .filter(|row| row.kind == 1 && row.deletable)
            .count();
        let select_all_remaining = rows
            .iter()
            .filter(|row| row.kind == 1 && row.deletable && !row.checked)
            .count();
        ui.set_form_browser_select_all_count(select_all_remaining as i32);
        ui.set_form_browser_select_all_label(
            if select_all == 0 {
                String::new()
            } else {
                format!("{} ({select_all})", copy.select_all_shown)
            }
            .into(),
        );
        ui.set_form_browser_content_height(top + BROWSER_END_SPACE);
        ui.set_form_browser_rows(ModelRc::new(VecModel::from(rows)));
        ui.set_form_browser_window_first(-1);
        ui.set_form_browser_window_last(-1);
        update_browser_window(ui);
        // The window update saw the new row order. Restore by field identity
        // so a filter or insertion cannot move focus to a different field.
        if let Some(id) = focus_field {
            if let Some(row) = browser_row_index(ui, &id) {
                restore_browser_focus(ui, row as i32);
            } else if let Some(row) = ui
                .get_form_browser_visible_rows()
                .iter()
                .find(|row| row.kind == 1)
            {
                restore_browser_focus(ui, row.index);
            }
        }
        ui.set_form_browser_summary(summary.into());
        ui.set_form_browser_filtered_empty(
            self.forms.browser_loaded
                && !self.forms.browser_partial
                && total > 0
                && shown.is_empty(),
        );
        let checked = self.forms.browser_checked.len();
        ui.set_form_browser_checked(checked as i32);
        ui.set_form_browser_delete_label(
            if checked == 0 {
                String::new()
            } else {
                format!("{} ({checked})", copy.delete_selected)
            }
            .into(),
        );
        self.set_review_controls(ui);
    }
    /// Mark or unmark one field for batch deletion. This does not change the
    /// row that is open in the editor.
    pub fn form_browser_toggle(&mut self, ui: &AppWindow, page: i32, field: i32, widget: i32) {
        if page < 0 || ui.get_file_busy() {
            return;
        }
        let id = FieldRef {
            field,
            widget,
            page: page as usize,
        };
        let Some(found) = self.forms.browser.get(&id) else {
            return;
        };
        if !found.authorable {
            return;
        }
        if !self.forms.browser_checked.contains(&id)
            && self.forms.browser_checked.len() >= MAX_BATCH_FIELDS
        {
            self.form_error(
                ui,
                format!("You can delete up to {MAX_BATCH_FIELDS} fields at once."),
            );
            return;
        }
        let focused_row = browser_row_index(ui, &id)
            .filter(|index| ui.get_form_browser_focus_row() == *index as i32)
            .map(|index| index as i32);
        let action_row_appears = self.forms.browser_checked.is_empty();
        if !self.forms.browser_checked.insert(id) {
            self.forms.browser_checked.remove(&id);
        }
        let checked = self.forms.browser_checked.contains(&id);
        self.rebuild_browser(ui);
        if action_row_appears && checked {
            // The checked-action row takes space above the list. Follow the
            // checked field now, then correct once the list reports its new
            // height. The immediate scroll also covers the minimum list size,
            // where the action row does not change that height.
            if let Some(index) = browser_row_index(ui, &id) {
                reveal_browser_row(ui, index as i32);
                // At the minimum list height the action row cannot change the
                // height, so no deferred reveal can consume the target.
                if ui.get_form_browser_visible_height() > browser_min_visible_height(ui) {
                    ui.set_form_browser_reveal_target(index as i32);
                } else {
                    ui.set_form_browser_reveal_target(-1);
                }
            }
        } else if !checked && self.forms.browser_checked.is_empty() {
            ui.set_form_browser_reveal_target(-1);
        }
        if let Some(row) = focused_row {
            restore_browser_focus(ui, row);
        }
    }

    /// Check every deletable field currently shown by the browser filters.
    /// This only marks the batch; the document changes on Delete selected.
    pub fn form_browser_select_all(&mut self, ui: &AppWindow) {
        if ui.get_file_busy() {
            return;
        }
        let model = ui.get_form_browser_rows();
        let mut changed = false;
        for index in 0..model.row_count() {
            let Some(row) = model.row_data(index) else {
                continue;
            };
            if row.kind != 1 || !row.deletable {
                continue;
            }
            let id = FieldRef {
                page: row.page as usize,
                field: row.field,
                widget: row.widget,
            };
            if self.forms.browser_checked.contains(&id) {
                continue;
            }
            if self.forms.browser_checked.len() >= MAX_BATCH_FIELDS {
                self.form_error(
                    ui,
                    format!("You can delete up to {MAX_BATCH_FIELDS} fields at once."),
                );
                break;
            }
            self.forms.browser_checked.insert(id);
            changed = true;
        }
        if changed {
            self.rebuild_browser(ui);
        }
    }

    /// Select a field whose page arrived while an asynchronous save was busy.
    /// The Forms event leaves the selection pending; a later FileDone retries
    /// it here once busy clears.
    fn apply_pending_selection(&mut self, ui: &AppWindow, page: Option<usize>) {
        if self.forms.pending.is_some() && ui.get_form_mode() == 0 {
            self.forms.pending = None;
        }
        let Some(pending) = self.forms.pending.clone() else {
            return;
        };
        // A Forms event must be the target page, so stale rows from another
        // page cannot satisfy the selection. FileDone has no page and retries
        // only after the target page records are present.
        if ui.get_form_mode() == 0
            || ui.get_file_busy()
            || page.is_some_and(|page| page != pending.page)
            || !self.forms.records.contains_key(&pending.page)
        {
            return;
        }
        let index = if let Some(id) = pending.id {
            self.forms
                .records
                .values()
                .flatten()
                .position(|f| f.id == id)
        } else {
            self.forms
                .records
                .values()
                .flatten()
                .position(|f| {
                    f.spec.page == pending.page
                        && pending.widget.is_some_and(|id| f.id.widget == id)
                })
                .or_else(|| {
                    self.forms.records.values().flatten().position(|f| {
                        f.spec.page == pending.page
                            && (f.spec.name == pending.name
                                || (f.spec.kind == FieldKind::Radio
                                    && f.export_value == pending.name))
                    })
                })
        };
        // The target page is loaded. If the field is gone, do not keep a
        // pending selection that blocks later actions.
        self.forms.pending = None;
        // form_select_inner only navigates for reveal=true, so an internal
        // restore loads its field without moving a reader who has scrolled
        // away.
        if let Some(index) = index {
            let handle_focus = pending.handle_focus;
            self.form_select_inner(ui, index as i32, pending.reveal, pending.focus);
            if let Some(resize) = handle_focus {
                if ui.get_form_mode() > 0
                    && ui.get_form_edit_index() >= 0
                    && self.form_page_visible(ui, pending.page)
                    && ui.get_form_authorable()
                {
                    ui.set_form_handle_focus_kind(if resize { 2 } else { 1 });
                    ui.set_form_handle_focus_request(
                        ui.get_form_handle_focus_request().wrapping_add(1),
                    );
                } else {
                    ui.set_form_handle_focus_kind(0);
                }
            }
        }
    }

    /// A user moved focus away from the browser. Drop delayed browser and
    /// pending-selection focus requests so a later event cannot take it back.
    pub fn form_browser_focus_left(&mut self) {
        self.forms.browser_focus_pending = None;
        if let Some(pending) = &mut self.forms.pending {
            pending.focus = false;
        }
    }
    /// A user moved focus out of a form editor, value control, or page handle.
    /// Drop the delayed focus restore so FileDone cannot take focus back.
    pub fn form_focus_left(&mut self) {
        if let Some(pending) = self.forms.pending.as_mut() {
            pending.focus = false;
            pending.handle_focus = None;
        }
    }

    /// Put keyboard focus back in the browser after a save or page read
    /// fails. If the target row is gone, the first field row keeps focus in
    /// the list.
    fn restore_browser_focus_after_failure(&self, ui: &AppWindow, id: Option<FieldRef>) {
        if ui.get_form_mode() == 0 || ui.get_file_busy() {
            return;
        }
        let Some(id) = id else {
            return;
        };
        let row = browser_row_index(ui, &id).or_else(|| {
            ui.get_form_browser_visible_rows()
                .iter()
                .find(|row| row.kind == 1)
                .map(|row| row.index as usize)
        });
        if let Some(row) = row {
            restore_browser_focus(ui, row as i32);
        }
    }

    /// Apply a browser focus request that waited for a save or page load.
    fn apply_browser_focus_pending(&mut self, ui: &AppWindow) {
        if ui.get_file_busy() {
            return;
        }
        let Some(id) = self.forms.browser_focus_pending else {
            return;
        };
        // A newer selection replaces the request. Keep a request for a field
        // that is still waiting to become selected.
        if self.forms.selected != Some(id) {
            return;
        }
        self.forms.browser_focus_pending = None;
        let Some(row) = browser_row_index(ui, &id) else {
            return;
        };
        restore_browser_focus(ui, row as i32);
    }
    /// Move keyboard focus to the next field row. Section headings are skipped,
    /// and the virtualized list scrolls the target row into view. Selecting the
    /// row still takes Space or Enter.
    pub fn form_browser_step(&mut self, ui: &AppWindow, row: i32, delta: i32) {
        if ui.get_file_busy() || row < 0 || delta == 0 {
            return;
        }
        let model = ui.get_form_browser_rows();
        let mut next = None;
        for index in 0..model.row_count() {
            let is_field = model.row_data(index).is_some_and(|entry| entry.kind == 1);
            let beyond = if delta > 0 {
                index as i32 > row
            } else {
                (index as i32) < row
            };
            if is_field && beyond {
                next = Some(index);
                // Down takes the first field after the current row. Up keeps
                // scanning, so it ends on the nearest field before it. Both
                // paths skip section headings.
                if delta > 0 {
                    break;
                }
            }
        }
        let Some(next) = next else {
            return;
        };
        // A delayed restore for the previously requested row must not take
        // focus back after the user moves to another row.
        self.forms.browser_focus_pending = None;
        scroll_browser_row_into_view(ui, next, ui.get_form_browser_visible_height());
        update_browser_window(ui);
        ui.invoke_focus_browser_row(next as i32);
    }
    /// Select a field from the browser and make it fill the viewport. A field
    /// on a page that is not loaded yet is selected when its page arrives.
    pub fn form_browser_select(&mut self, ui: &AppWindow, page: i32, field: i32, widget: i32) {
        if page < 0 {
            return;
        }
        if ui.get_file_busy() {
            self.form_error(ui, "Wait for the current file action to finish.");
            return;
        }
        if self
            .forms
            .pending_action
            .as_deref()
            .is_some_and(is_navigation_continuation)
        {
            self.forms.pending_action = None;
            self.forms.navigation = None;
        }
        ui.set_form_handle_focus_kind(0);
        let id = FieldRef {
            field,
            widget,
            page: page as usize,
        };
        let Some(spec) = self.forms.browser.get(&id).map(|field| field.spec.clone()) else {
            return;
        };
        let focused_row = browser_row_index(ui, &id)
            .filter(|index| ui.get_form_browser_focus_row() == *index as i32)
            .map(|index| index as i32);
        // Browser navigation deliberately keeps focus on the row. Clear any
        // value-control latch left by keyboard editing the previously selected
        // field so a rebuilt editor cannot take focus from the browser.
        ui.set_form_list_focus(false);
        ui.set_form_value_focus_pending(false);
        let loaded = self
            .forms
            .records
            .values()
            .flatten()
            .enumerate()
            .find(|(_, f)| f.id == id);
        if let Some((record_index, _)) = loaded {
            // A duplicate page read can fail after the records are already
            // loaded. Selecting the row clears the failure so the loaded page
            // stays in review.
            self.forms.failed_pages.remove(&spec.page);
            // The browser row keeps keyboard focus, so the panel does not
            // scroll to the editor and the list stays in view.
            self.form_select_inner(ui, record_index as i32, true, false);
        } else {
            self.retry_form_page(spec.page);
            if self.form_commit(ui) {
                if ui.get_file_busy() {
                    self.forms.browser_pending = Some((id, spec.rect));
                }
                self.rebuild_browser(ui);
                if let Some(row) = focused_row {
                    if ui.get_file_busy() {
                        self.forms.browser_focus_pending = Some(id);
                    } else {
                        restore_browser_focus(ui, row);
                    }
                }
                return;
            }
            self.forms.pending = Some(PendingSelection {
                page: spec.page,
                name: spec.name.clone(),
                widget: None,
                id: Some(id),
                reveal: true,
                focus: false,
                handle_focus: None,
            });
            if focused_row.is_some() {
                // The row rebuilds when its page loads. Restore focus after
                // that selection, not before the delegates are recreated.
                self.forms.browser_focus_pending = Some(id);
            }
            let copy = crate::i18n::text(crate::i18n::locale_for_index(ui.get_form_locale()));
            self.form_error(
                ui,
                format!(
                    "{}{} · {}",
                    copy.page_prefix,
                    spec.page + 1,
                    copy.loading_field
                ),
            );
        }
        self.form_zoom_to(ui, spec.page, spec.rect);
        self.rebuild_browser(ui);
        if let Some(row) = focused_row {
            if self.forms.pending.is_some() || ui.get_file_busy() {
                self.forms.browser_focus_pending = Some(id);
            } else {
                restore_browser_focus(ui, row);
            }
        }
    }
    /// Zoom so the field is readable and centered, with enough page context
    /// around it to see its label.
    fn form_zoom_to(&mut self, ui: &AppWindow, page: usize, rect: TextRect) {
        if self.viewport.sizes.is_empty() || page >= self.viewport.sizes.len() {
            return;
        }
        let view_width = (ui.get_view_width() - 14.0).max(1.0);
        let view_height = ui.get_view_height().max(1.0);
        let field_width = (rect.right - rect.left).abs().max(2.0) * 96.0 / 72.0;
        let field_height = (rect.bottom - rect.top).abs().max(2.0) * 96.0 / 72.0;
        let target = clamp_zoom(
            (view_width * 0.78 / field_width)
                .min(view_height * 0.55 / field_height)
                .min(4.0),
        );
        self.viewport.zoom = target;
        self.viewport.reading_page = page;
        self.viewport.current_page = page;
        self.viewport.pointer = None;
        self.viewport.layout = Layout::with_mode(
            &self.viewport.sizes,
            target,
            view_width,
            self.viewport.mode,
            page,
        );
        ui.set_document_width(self.viewport.layout.width);
        ui.set_document_height(self.viewport.layout.height);
        ui.set_page_entry((page + 1).to_string().into());
        ui.set_current_page_number((page + 1) as i32);
        ui.set_fit_page(false);
        let scale = target * 96.0 / 72.0;
        let page_rect = self.viewport.layout.pages[page];
        let center_x = page_rect.x + (rect.left + rect.right) * 0.5 * scale;
        let center_y = page_rect.y + (rect.top + rect.bottom) * 0.5 * scale;
        let max_x = (self.viewport.layout.width - view_width).max(0.0);
        let max_y = (self.viewport.layout.height - view_height).max(0.0);
        // Center the field, but never leave its page top or left edge above
        // the viewport when the field sits near that edge. A top-of-page field
        // should show the page heading instead of mostly the previous page.
        let scroll_x = (center_x - view_width * 0.5)
            .max(page_rect.x)
            .clamp(0.0, max_x);
        let scroll_y = (center_y - view_height * 0.5)
            .max(page_rect.y)
            .clamp(0.0, max_y);
        ui.set_scroll_x(-scroll_x);
        ui.set_scroll_y(-scroll_y);
        self.viewport.previous_view = Some([
            view_width,
            view_height,
            scroll_x,
            scroll_y,
            target,
            ui.window().scale_factor(),
        ]);
        self.viewport.generation += 1;
        self.viewport.dirty = true;
        self.form_overlays(ui);
    }
    /// Show the form panel when a save, print, or sign check found problems.
    /// A manual check that the user closed stays closed.
    fn open_form_panel(&mut self, ui: &AppWindow) {
        if ui.get_form_mode() > 0 {
            return;
        }
        self.forms.pending = None;
        self.forms.pending_properties = None;
        self.forms.selected = None;
        self.forms.browser_checked.clear();
        ui.set_form_selected(false);
        ui.set_form_value_preview("".into());
        ui.set_form_mode(1);
        ui.set_form_draw(false);
        self.forms.wanted.clear();
        ui.set_form_browser_query("".into());
        ui.set_form_browser_filter(0);
        ui.set_form_browser_kind(0);
        ui.set_form_browser_group(FORM_BROWSER_GROUP_SECTION);
        self.rebuild_browser(ui);
        self.form_error(ui, "Fix the listed fields, then run the action again.");
    }
    /// Go to the page of one listed problem and select its field.
    pub fn form_issue_select(&mut self, ui: &AppWindow, index: i32) {
        if ui.get_file_busy() {
            return;
        }
        let Some(issue) = self.forms.issues.get(index as usize).cloned() else {
            return;
        };
        self.forms.issues_shown = true;
        let loaded = self
            .forms
            .records
            .values()
            .flatten()
            .enumerate()
            .find(|(_, f)| f.id == issue.id);
        if let Some((index, _)) = loaded {
            self.form_select(ui, index as i32);
            return;
        }
        self.retry_form_page(issue.id.page);
        // The page is not loaded yet. Keep the exact field as the next
        // selection and go to its page; radio members share a name.
        self.forms.pending = Some(PendingSelection {
            page: issue.id.page,
            name: String::new(),
            widget: None,
            id: Some(issue.id),
            reveal: true,
            focus: true,
            handle_focus: None,
        });
        self.navigate(ui, issue.id.page);
        self.forms.wanted.clear();
        let copy = crate::i18n::text(crate::i18n::locale_for_index(ui.get_form_locale()));
        self.form_error(
            ui,
            format!(
                "{}{} · {}",
                copy.page_prefix,
                issue.id.page + 1,
                copy.loading_field
            ),
        );
    }
    pub fn take_certificate_request(&mut self) -> Option<u64> {
        self.forms.certificate_request.take()
    }
    pub fn take_certificate_pick_request(&mut self) -> Option<u64> {
        self.forms.certificate_pick_request.take()
    }
    pub fn take_target_pick_request(&mut self) -> Option<u64> {
        self.forms.target_pick_request.take()
    }
    /// The window loop asks for the certificate export path, because a native
    /// file dialog must run outside the UI callback.
    pub fn take_certificate_export_request(&mut self) -> Option<(u64, PathBuf)> {
        if !std::mem::take(&mut self.forms.certificate_export_request) {
            return None;
        }
        let source = self.document.path.clone().unwrap_or_default();
        Some((
            self.document.document,
            source.with_file_name(format!(
                "{}-signer.cer",
                source.file_stem().unwrap_or_default().to_string_lossy()
            )),
        ))
    }
    pub fn certificate_export_result(
        &mut self,
        ui: &AppWindow,
        document: u64,
        path: Option<PathBuf>,
    ) {
        let (Some(path), Some(der)) = (path, self.forms.inspected_certificate.as_ref()) else {
            return;
        };
        if document != self.document.document {
            return;
        }
        // Check the exact path the save dialog returned: the file written is the
        // file the user confirmed, so a name without .cer is refused, not renamed.
        if let Err(message) =
            validate_export_destination(self.document.path.as_deref(), &path, "cer")
        {
            ui.set_signature_details_error(true);
            ui.set_signature_details_message(
                crate::i18n::status(
                    crate::i18n::locale_for_index(ui.get_form_locale()),
                    &message,
                )
                .into(),
            );
            return;
        }
        let (message, failed) = match write_export_atomic(&path, der) {
            Ok(()) => (
                format!(
                    "Exported the signer's public certificate to {}. It contains no private key.",
                    path.display()
                ),
                false,
            ),
            Err(e) => (format!("Could not export the certificate: {e}"), true),
        };
        ui.set_signature_details_error(failed);
        ui.set_signature_details_message(
            crate::i18n::status(
                crate::i18n::locale_for_index(ui.get_form_locale()),
                &message,
            )
            .into(),
        );
    }
    fn inspect_signature(&mut self, ui: &AppWindow) {
        let Some(field) = self.selected_form().map(|f| f.id.field) else {
            return;
        };
        if ui.get_dirty_document() {
            self.form_error(
                ui,
                "Save and review your edits before checking a signature.",
            );
            return;
        }
        self.editor.operation += 1;
        if self.engine.inspect_signature(
            self.document.document,
            self.editor.revision,
            self.editor.operation,
            field,
        ) {
            ui.set_file_busy(true);
            ui.set_file_message("Checking the signature…".into());
        }
    }
    fn show_signature_details(
        &mut self,
        ui: &AppWindow,
        integrity: &pdf_engine::SignatureIntegrity,
    ) {
        let d = &integrity.details;
        let locale = crate::i18n::locale_for_index(ui.get_form_locale());
        let mut rows: Vec<SignatureDetailRow> = vec![SignatureDetailRow {
            label: crate::i18n::detail_label(locale, "Signer").into(),
            value: integrity.signer.as_str().into(),
        }];
        let mut add = |label: &str, value: &str| {
            if !value.is_empty() {
                rows.push(SignatureDetailRow {
                    label: crate::i18n::detail_label(locale, label).into(),
                    value: value.into(),
                });
            }
        };
        add("Reason", &d.reason);
        add("Location", &d.location);
        add("Contact", &d.contact);
        add(
            "Signed (as the signer states)",
            &pdf_date_text(&d.signing_time),
        );
        if let Some(c) = &d.certificate {
            add("Issued to", &c.subject);
            add("Issued by", &c.issuer);
            add("Serial number", &c.serial);
            add("Valid from", &c.not_before);
            add("Valid until", &c.not_after);
            // Spaces after each byte let a long fingerprint wrap in the dialog.
            add("SHA-256 fingerprint", &c.sha256.replace(':', ": "));
        }
        let copy_text = rows
            .iter()
            .map(|r| format!("{}: {}", r.label, r.value))
            .collect::<Vec<_>>()
            .join("\n");
        ui.set_signature_detail_rows(ModelRc::new(VecModel::from(rows)));
        ui.set_signature_details_copy_text(copy_text.into());
        // Not a label/value pair: say it as a note under the rows.
        ui.set_signature_details_error(false);
        ui.set_signature_details_message(if d.certificate.is_none() {
            crate::i18n::status(
                locale,
                "The signature matched this file, but its certificate could not be read for display.",
            )
            .into()
        } else {
            "".into()
        });
        self.forms.inspected_certificate = d.certificate.as_ref().map(|c| c.der.clone());
        ui.set_signature_details_can_export(self.forms.inspected_certificate.is_some());
        ui.set_signature_details_visible(true);
    }
    /// The window loop asks for the values file path, because a native file
    /// dialog must run outside the UI callback.
    pub fn take_values_dialog(&mut self) -> Option<(u64, ValuesDialog, PathBuf)> {
        let kind = self.forms.values_dialog.take()?;
        let source = self.document.path.clone().unwrap_or_default();
        let suggested = source.with_file_name(format!(
            "{}-values.csv",
            source.file_stem().unwrap_or_default().to_string_lossy()
        ));
        Some((self.document.document, kind, suggested))
    }
    /// The window loop asks for the field-list path, because a native file
    /// dialog must run outside the UI callback.
    pub fn take_field_map_dialog(&mut self) -> Option<(u64, FieldMapDialog, PathBuf)> {
        let kind = self.forms.field_map_dialog.take()?;
        let source = self.document.path.clone().unwrap_or_default();
        let suggested = source.with_file_name(format!(
            "{}-fields.json",
            source.file_stem().unwrap_or_default().to_string_lossy()
        ));
        Some((self.document.document, kind, suggested))
    }
    pub fn field_map_dialog_result(
        &mut self,
        ui: &AppWindow,
        document: u64,
        kind: FieldMapDialog,
        path: Option<PathBuf>,
    ) {
        if document != self.document.document || ui.get_file_busy() {
            return;
        }
        let Some(path) = path else {
            return;
        };
        if self.forms.values_scan_active {
            self.form_error(
                ui,
                "Another form values scan is running; this field-list operation was cancelled.",
            );
            return;
        }
        self.forms.field_map_save = None;
        self.forms.field_map_load = None;
        self.forms.field_map_stale = false;
        match kind {
            FieldMapDialog::Save => {
                self.forms.field_map_save = Some(path);
                self.form_error(ui, "Reading every field for the field list…");
            }
            FieldMapDialog::Load => {
                if std::fs::metadata(&path).is_ok_and(|m| m.len() > MAX_FIELD_MAP_BYTES) {
                    self.form_error(ui, "The field list must be 2 MiB or smaller.");
                    return;
                }
                match std::fs::read_to_string(&path)
                    .map_err(|error| format!("Could not read {}: {error}", path.display()))
                    .and_then(|text| decode_field_map(&text))
                {
                    Ok(specs) => {
                        self.forms.field_map_load = Some(specs);
                        self.form_error(ui, "Matching the field list to this form…");
                    }
                    Err(error) => {
                        self.form_error(ui, error);
                        return;
                    }
                }
            }
        }
        if self.forms.field_map_save.is_some() || self.forms.field_map_load.is_some() {
            self.forms.field_map_requested = true;
        }
        self.request_form_values();
    }
    fn apply_field_map(&mut self, ui: &AppWindow, saved: Vec<FieldSpec>, existing: &[FormField]) {
        if self.form_commit(ui) {
            if ui.get_file_busy() {
                self.forms.field_map_load = Some(saved);
                self.forms.field_map_requested = true;
            }
            return;
        }
        let page_count = self.viewport.sizes.len();
        let mut used = existing
            .iter()
            .map(|field| field.spec.name.clone())
            .collect::<Vec<_>>();
        let mut specs = Vec::new();
        let mut skipped = 0usize;
        let mut outside = 0usize;
        let mut groups: BTreeMap<String, String> = BTreeMap::new();
        for mut spec in saved {
            if spec.page >= page_count {
                outside += 1;
                continue;
            }
            let overlaps = existing.iter().any(|field| {
                if field.spec.page != spec.page {
                    return false;
                }
                let other = field.spec.rect;
                let width =
                    (spec.rect.right.min(other.right) - spec.rect.left.max(other.left)).max(0.);
                let height =
                    (spec.rect.bottom.min(other.bottom) - spec.rect.top.max(other.top)).max(0.);
                let area = (spec.rect.right - spec.rect.left) * (spec.rect.bottom - spec.rect.top);
                width * height > area * 0.4
            });
            if overlaps {
                skipped += 1;
                continue;
            }
            if spec.kind == FieldKind::Radio && !spec.group.is_empty() {
                // A saved radio group repeats the group name on every member.
                // The group and each member need different internal names.
                let saved_group = spec.group.clone();
                let group = if let Some(group) = groups.get(&saved_group) {
                    group.clone()
                } else {
                    let group = if used.contains(&saved_group) {
                        viewer_core::names::unique(&saved_group, &used)
                    } else {
                        saved_group
                    };
                    used.push(group.clone());
                    groups.insert(spec.group.clone(), group.clone());
                    group
                };
                spec.group = group.clone();
                let member_label = if spec.label.trim().is_empty() {
                    group.clone()
                } else {
                    spec.label.trim().to_string()
                };
                spec.name = viewer_core::names::for_field(spec.page, &member_label, &used);
                used.push(spec.name.clone());
            } else {
                if spec.name.trim().is_empty() {
                    spec.name = viewer_core::names::for_field(spec.page, &spec.label, &used);
                }
                spec.name = viewer_core::names::unique(&spec.name, &used);
                used.push(spec.name.clone());
            }
            if spec.validate().is_err() {
                skipped += 1;
                continue;
            }
            specs.push(spec);
        }
        if specs.is_empty() {
            let message = if outside > 0 {
                format!(
                    "No fields were added; {outside} fields belong to pages this PDF does not have."
                )
            } else if skipped == 0 {
                "The field list is empty.".to_string()
            } else {
                format!("No fields were added; {skipped} areas already have fields.")
            };
            self.form_error(ui, message);
            return;
        }
        let added = specs.len();
        let first = specs[0].clone();
        self.form_pending(first.page, first.name, None, true);
        self.form_submit(ui, FormEdit::Create(specs));
        let mut message = format!(
            "Adding {} from the field list.",
            plural(added, "field", "fields")
        );
        if skipped > 0 {
            message.push_str(&format!(
                " Skipped {skipped} areas that already have fields."
            ));
        }
        if outside > 0 {
            message.push_str(&format!(
                " Skipped {outside} fields on pages this PDF does not have."
            ));
        }
        self.form_error(ui, message);
    }
    pub fn values_dialog_result(
        &mut self,
        ui: &AppWindow,
        document: u64,
        kind: ValuesDialog,
        path: Option<PathBuf>,
    ) {
        if document != self.document.document || ui.get_file_busy() {
            return;
        }
        let Some(path) = path else {
            return;
        };
        if self.forms.values_scan_active {
            self.form_error(
                ui,
                "Another form values scan is running; this values-file operation was cancelled.",
            );
            return;
        }
        self.forms.values_export = None;
        self.forms.values_import = None;
        self.forms.values_stale = false;
        match kind {
            ValuesDialog::Export => {
                self.forms.values_export = Some(path);
                self.form_error(ui, "Reading every field for the values file…");
            }
            ValuesDialog::Import => {
                if std::fs::metadata(&path).is_ok_and(|m| m.len() > MAX_VALUES_FILE_BYTES) {
                    self.form_error(ui, "The values file must be 4 MiB or smaller.");
                    return;
                }
                match std::fs::read_to_string(&path) {
                    Ok(text) => {
                        self.forms.values_import = Some(text);
                        self.form_error(ui, "Matching the file to this form…");
                    }
                    Err(error) => {
                        self.form_error(ui, format!("Could not read {}: {error}", path.display()));
                        return;
                    }
                }
            }
        }
        if self.forms.values_import.is_some() {
            self.forms.values_requested = true;
        }
        self.request_form_values();
    }
    fn form_pending(&mut self, page: usize, name: String, widget: Option<i32>, reveal: bool) {
        self.form_pending_focus(page, name, widget, reveal, reveal);
    }
    fn form_pending_focus(
        &mut self,
        page: usize,
        name: String,
        widget: Option<i32>,
        reveal: bool,
        focus: bool,
    ) {
        self.forms.pending = Some(PendingSelection {
            page,
            name,
            widget,
            id: None,
            reveal,
            focus,
            handle_focus: None,
        });
    }
    pub(super) fn completion_check_running(&self) -> bool {
        self.forms.check_action.is_some() && self.forms.check_busy
    }
    pub(super) fn cancel_held_action(&mut self) {
        self.forms.check_action = None;
        self.forms.certificate_target = None;
    }
    fn request_form_values(&mut self) {
        if self.forms.values_scan_active {
            return;
        }
        let mode = if self.forms.field_map_save.is_some() || self.forms.field_map_load.is_some() {
            FormValuesMode::Layout
        } else if self.forms.values_export.is_some() {
            FormValuesMode::Export
        } else {
            FormValuesMode::Import
        };
        self.forms.values_scan_active = true;
        self.engine
            .form_values_with_mode(self.document.document, self.editor.revision, mode);
    }
    pub(super) fn retry_deferred(&mut self, ui: &AppWindow) {
        if ui.get_file_busy() {
            return;
        }
        if !self.forms.values_requested && self.forms.values_import.is_some() {
            self.forms.values_stale = false;
            self.forms.values_requested = true;
            self.request_form_values();
            return;
        }
        if !self.forms.field_map_requested
            && (self.forms.field_map_save.is_some() || self.forms.field_map_load.is_some())
        {
            self.forms.field_map_stale = false;
            self.forms.field_map_requested = true;
            self.request_form_values();
        }
    }
    /// True when a navigation target is already requested or is where the
    /// reader is looking, so its records can still arrive.
    fn navigation_page_is_requested(&self, page: usize, page_count: usize) -> bool {
        page < page_count
            && (self.forms.wanted.contains(&page)
                || page == self.viewport.current_page
                || page == self.viewport.reading_page
                || self
                    .forms
                    .pending
                    .as_ref()
                    .is_some_and(|pending| pending.page == page)
                || self.forms.review_pages.front() == Some(&page))
    }
    /// The page a navigation step waits for while its records are unloaded,
    /// with its review flag. A target that is no longer requested or visible
    /// is stale and must not block the continuation forever.
    fn waiting_navigation_page(&self, page_count: usize) -> Option<(usize, bool)> {
        self.forms.navigation.and_then(|(_, page, _, review)| {
            (page < page_count
                && !self.forms.records.contains_key(&page)
                && self.navigation_page_is_requested(page, page_count))
            .then_some((page, review))
        })
    }
    /// The page a pending navigation action waits for while its records are
    /// still unloaded. form_refresh requests it even when the active layout
    /// has moved away, so a save cannot strand the continuation.
    fn pending_navigation_page(&self, page_count: usize) -> Option<usize> {
        if !self
            .forms
            .pending_action
            .as_deref()
            .is_some_and(holds_navigation_target)
        {
            return None;
        }
        self.forms.navigation.and_then(|(_, page, _, _)| {
            (page < page_count && !self.forms.records.contains_key(&page)).then_some(page)
        })
    }
    /// Drop a navigation target that is neither loaded nor requested and is
    /// not where the reader is looking. A new action must start from the
    /// current page instead of waiting on a page that will not load.
    fn discard_unrequested_navigation(&mut self, page_count: usize) -> Option<bool> {
        let (_, page, _, review) = self.forms.navigation?;
        if page < page_count
            && (self.forms.records.contains_key(&page)
                || self.navigation_page_is_requested(page, page_count))
        {
            return None;
        }
        self.forms.navigation = None;
        Some(review)
    }
    /// Drop a navigation target that no longer exists. The engine filters an
    /// out-of-range page from the request and emits no Forms event or
    /// ReaderError, so the continuation must not wait for one.
    fn clear_out_of_range_navigation(&mut self, page_count: usize) -> bool {
        let Some((_, page, _, _)) = self.forms.navigation else {
            return false;
        };
        if page < page_count {
            return false;
        }
        self.forms.navigation = None;
        if self
            .forms
            .pending_action
            .as_deref()
            .is_some_and(holds_navigation_target)
        {
            self.forms.pending_action = None;
        }
        true
    }
    /// Resume an action that waited for an asynchronous save or page load.
    fn resume_pending_action(&mut self, ui: &AppWindow) {
        if ui.get_form_mode() == 0 {
            // The form panel is closed. A continuation from its old session
            // must not move the reader or reopen a review action.
            self.forms.navigation = None;
            self.forms.pending_action = None;
            return;
        }
        if ui.get_file_busy() || self.forms.pending.is_some() {
            return;
        }
        let page_count = ui.get_page_count().max(0) as usize;
        // The target can become unrequested after Event::Changed clears the
        // page request. Keep review mode while dropping that stale target so
        // the continuation starts from the page in front of the reader.
        if self.discard_unrequested_navigation(page_count) == Some(true) {
            let review_action = match self.forms.pending_action.as_deref() {
                Some("form-enter-next") => Some("form-review-next"),
                Some("form-enter-previous") => Some("form-review-previous"),
                _ => None,
            };
            if let Some(action) = review_action {
                self.forms.pending_action = Some(action.into());
            }
        }
        let Some(action) = self.forms.pending_action.clone() else {
            return;
        };
        // A navigation action needs the target page records. Another page
        // event must not make it skip the target and advance the queue.
        if holds_navigation_target(&action) && self.waiting_navigation_page(page_count).is_some() {
            return;
        }
        self.forms.pending_action = None;
        self.action(ui, &action);
    }
    fn form_submit(&mut self, ui: &AppWindow, edit: FormEdit) {
        if !ui.get_file_busy() {
            self.submit_edit(ui, EditCommand::Form(edit));
            if !ui.get_file_busy() {
                // The edit did not start, so no selection will be restored.
                self.forms.pending = None;
            }
        }
    }
    /// Commit an open draft before `action`. Returns true when the draft was
    /// refused or its edit started; in the second case the action waits.
    fn form_commit_then(&mut self, ui: &AppWindow, action: &str) -> bool {
        if !self.form_commit(ui) {
            return false;
        }
        if ui.get_file_busy() {
            self.forms.pending_action = Some(action.into());
        }
        true
    }
    /// Whether the selected field holds a typed value that the next commit
    /// would write to the document.
    pub fn form_draft_pending(&self, ui: &AppWindow) -> bool {
        self.selected_form().is_some_and(|f| {
            let typed = ui.get_form_value();
            // A value that cannot be normalized is still an unapplied edit.
            f.editable
                && f.spec.kind.is_text()
                && f.value.text() != typed.as_str()
                && normalized_value(&f.spec, &typed).map_or(true, |value| f.value.text() != value)
        })
    }
    fn form_commit(&mut self, ui: &AppWindow) -> bool {
        let Some(f) = self.selected_form() else {
            return false;
        };
        if !f.editable || !f.spec.kind.is_text() || f.value.text() == ui.get_form_value().as_str() {
            return false;
        }
        if ui.get_file_busy() {
            return true;
        }
        match normalized_value(&f.spec, &ui.get_form_value()) {
            Ok(normalized) if normalized != ui.get_form_value().as_str() => {
                ui.set_form_value(normalized.into());
            }
            Ok(_) => {}
            Err(error) => {
                self.form_error(ui, error);
                return true;
            }
        }
        let value = FormValue::Text(ui.get_form_value().to_string());
        // A date variant of the stored value is not a change, so it must not
        // add an undo step.
        if f.value.text() == value.text() {
            return false;
        }
        let validation = match &value {
            FormValue::Text(_)
                if f.spec.kind == FieldKind::Dropdown || f.spec.kind == FieldKind::List =>
            {
                f.spec.validate_value_with_options(
                    &value,
                    (!f.export_values.is_empty()).then_some(f.export_values.as_slice()),
                )
            }
            _ => f.spec.validate_value(&value),
        };
        if let Err(e) = validation {
            self.form_error(ui, e);
            return true;
        }
        self.form_pending(f.spec.page, f.spec.name.clone(), Some(f.id.widget), false);
        self.form_submit(ui, FormEdit::SetValue { id: f.id, value });
        true
    }
    pub(super) fn form_blur(&mut self, ui: &AppWindow) {
        if self.forms.blur != ui.get_form_blur() {
            self.forms.blur = ui.get_form_blur();
            self.form_commit(ui);
        }
    }
    pub(super) fn form_before_close_kind(&mut self, ui: &AppWindow, unload: bool) -> bool {
        if ui.get_file_busy() {
            return true;
        }
        if self.form_commit(ui) {
            if ui.get_file_busy() {
                self.forms.close_after_commit = Some(unload);
            }
            true
        } else {
            false
        }
    }
    pub(super) fn form_before_open(&mut self, ui: &AppWindow, path: &std::path::Path) -> bool {
        if ui.get_file_busy() {
            return true;
        }
        if self.form_commit(ui) {
            if ui.get_file_busy() {
                self.forms.open_after_commit = Some(path.to_path_buf());
            }
            true
        } else {
            false
        }
    }
    fn selected_spec(&self, ui: &AppWindow, base: Option<&FieldSpec>) -> Result<FieldSpec, String> {
        let kind = *FieldKind::ALL
            .get(ui.get_form_kind() as usize)
            .ok_or("Invalid field type")?;
        let mut s = base.cloned().unwrap_or(FieldSpec {
            page: 0,
            name: String::new(),
            label: String::new(),
            kind,
            rect: TextRect {
                left: 0.,
                top: 0.,
                right: 100.,
                bottom: 24.,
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
        });
        s.kind = kind;
        s.label = ui.get_form_label().to_string();
        s.required = ui.get_form_required();
        s.read_only = ui.get_form_readonly();
        s.options = ui
            .get_form_options_text()
            .lines()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .collect();
        s.group = ui.get_form_group().to_string();
        s.date_format = ui.get_form_date().to_string();
        s.number_format = ui.get_form_number_format().to_string();
        let currency = ui.get_form_currency();
        s.currency = if currency.is_empty() || crate::i18n::is_currency_none(currency.as_str()) {
            String::new()
        } else {
            currency.to_string()
        };
        s.decimals = ui
            .get_form_decimals()
            .parse()
            .map_err(|_| "Enter 0–12 decimal places")?;
        Ok(s)
    }
    fn new_form_name(&self, label: &str, page: usize) -> String {
        let used = self
            .forms
            .records
            .values()
            .flatten()
            .map(|f| f.spec.name.clone())
            .collect::<Vec<_>>();
        viewer_core::names::for_field(page, label, &used)
    }
    /// Apply the field properties. With `confirm`, also mark the field as
    /// reviewed, so a weak detected name can be fixed in one action.
    fn apply_form_properties(&mut self, ui: &AppWindow, confirm: bool) {
        let Some(f) = self.selected_form() else {
            return;
        };
        let mut spec = match self.selected_spec(ui, Some(&f.spec)).and_then(|s| {
            s.validate()?;
            Ok(s)
        }) {
            Ok(spec) => spec,
            Err(e) => {
                self.form_error(ui, e);
                return;
            }
        };
        if confirm {
            spec.review = false;
        }
        if self.form_commit(ui) {
            if ui.get_file_busy() {
                self.forms.pending_properties = Some(spec);
            }
        } else {
            self.form_pending(f.spec.page, f.spec.name, Some(f.id.widget), false);
            self.form_submit(ui, FormEdit::Update { id: f.id, spec });
        }
    }
    pub(super) fn form_action(&mut self, ui: &AppWindow, action: &str) -> bool {
        // A chosen high-confidence batch belongs to its held action. Any other
        // action replaces that continuation, so drop the chosen IDs.
        if action != "form-confirm-high"
            && matches!(
                self.forms.confirmation.as_ref(),
                Some(Confirmation::Chosen(_))
            )
        {
            self.forms.confirmation = None;
            if self.forms.pending_action.as_deref() == Some("form-confirm-high") {
                // The held confirmation no longer has its chosen batch.
                self.forms.pending_action = None;
            }
        }
        if action == "form-language" {
            let locale = crate::i18n::locale_for_index(ui.get_form_locale());
            crate::i18n::apply(ui, locale);
            self.engine
                .set_ocr_language(crate::i18n::ocr_language(locale));
            // A new field starts with the chosen local formats. A selected
            // field keeps the formats stored in the document.
            if !ui.get_form_selected() {
                ui.set_form_date(locale.date_format().into());
                ui.set_form_number_format(locale.number_format().into());
                ui.set_form_currency(crate::i18n::text(locale).currency_none);
            } else if crate::i18n::is_currency_none(ui.get_form_currency().as_str()) {
                ui.set_form_currency(crate::i18n::text(locale).currency_none);
            }
            self.set_issue_rows(ui);
            if ui.get_form_checking() {
                self.form_error(ui, "Checking every page for missing or invalid fields…");
                ui.set_form_check_summary(
                    crate::i18n::status(
                        locale,
                        "Checking every page for missing or invalid fields…",
                    )
                    .into(),
                );
            } else if self.forms.issues_shown {
                ui.set_form_check_summary(
                    issue_summary(
                        locale,
                        &self.forms.issues,
                        true,
                        self.forms.issues.len() > MAX_ISSUE_ROWS,
                    )
                    .into(),
                );
            }
            if let Some(action) = self.forms.check_action.as_deref() {
                ui.set_form_check_action(crate::i18n::action_label(locale, Some(action)).into());
            }
            self.forms.search_deadline = None;
            self.rebuild_browser(ui);
            return true;
        }
        if action == "form-browser-select-all" {
            self.form_browser_select_all(ui);
            return true;
        }
        if action == "form-browser-clear-selection" {
            self.forms.browser_checked.clear();
            // The action row can disappear without changing the list height.
            // Drop its pending reveal so a later resize cannot scroll to a
            // row that is no longer checked.
            ui.set_form_browser_reveal_target(-1);
            self.rebuild_browser(ui);
            return true;
        }
        // A keystroke only moves the search deadline. The list rebuilds after
        // a short pause, so typing in a large catalog stays responsive.
        if action == "form-browser-search" {
            self.forms.search_deadline = Some(Instant::now() + FORM_SEARCH_DELAY);
            return true;
        }
        // Search, filter, and grouping changes only rebuild the local list.
        if action == "form-browser-refresh" {
            self.forms.search_deadline = None;
            self.rebuild_browser(ui);
            return true;
        }
        // A running check holds the save, print, or sign request. Cancel ends
        // the wait now; the result still fills the list when it arrives.
        if action == "form-check-cancel" {
            if self.forms.check_action.take().is_some() {
                let during_check = ui.get_form_checking();
                let owns_busy = self.forms.check_busy;
                self.forms.check_busy = false;
                self.forms.check_cancelled = true;
                self.forms.check_skipped = false;
                self.editor.pending_rename = None;
                if owns_busy {
                    ui.set_file_busy(false);
                    ui.set_file_message("".into());
                }
                ui.set_form_check_action("".into());
                let locale = crate::i18n::locale_for_index(ui.get_form_locale());
                ui.set_form_check_summary(
                    crate::i18n::status(
                        locale,
                        if during_check {
                            "Check cancelled. The action did not run."
                        } else {
                            "The held action was cancelled. It did not run."
                        },
                    )
                    .into(),
                );
            }
            // The cancel cleared busy without a FileDone. Resume a review
            // continuation that arrived while the check ran.
            self.resume_pending_action(ui);
            return true;
        }
        // Signing needs a complete form and a clean, saved document. The check
        // runs first, then the certificate dialog.
        if action == "certificate-select" {
            // A held sign resumes against the field it started with, not the
            // issue row the reader happened to select while fixing problems.
            if let Some(target) = self.forms.certificate_target {
                if self.forms.selected != Some(target) {
                    let index = self
                        .forms
                        .records
                        .values()
                        .flatten()
                        .position(|field| field.id == target);
                    if let Some(index) = index {
                        self.form_select_inner(ui, index as i32, false, false);
                    } else {
                        self.form_error(ui, "The signature field is no longer available.");
                        return true;
                    }
                }
                if self.forms.selected != Some(target) {
                    return true;
                }
            }
            if self.dialog_open || ui.get_file_busy() || !self.certificate_can_import(ui) {
                return true;
            }
            // A note is a separate draft. Saving the form must not bypass
            // that draft, and signing must not start with the note open.
            if ui.get_note_visible() && !ui.get_note_read_only() {
                self.form_error(ui, "Save or cancel the open note first.");
                return true;
            }
            if !self.form_gate(ui, action) {
                self.forms.certificate_target = self.selected_form().map(|field| field.id);
                ui.set_digital_status("".into());
                ui.set_digital_password("".into());
                ui.set_digital_certificate(
                    self.forms
                        .certificate
                        .as_ref()
                        .and_then(|p| p.file_name())
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_default()
                        .into(),
                );
                ui.set_digital_target(
                    self.forms
                        .signed_target
                        .as_ref()
                        .map(|p| p.to_string_lossy().into_owned())
                        .unwrap_or_default()
                        .into(),
                );
                ui.set_digital_visible(true);
            } else {
                self.forms.certificate_target = self.selected_form().map(|field| field.id);
            }
            return true;
        }
        if action == "form-cancel-detection" {
            self.engine.cancel_detection();
            return true;
        }
        if action == "form-digital-stop" {
            // Keep file-busy and digital-signing set until the engine emits
            // its terminal Signed or FileError event.
            self.engine.cancel_signing();
            return true;
        }
        if action == "form-digital-pick-cert" {
            if !self.dialog_open && !ui.get_file_busy() && !ui.get_digital_signing() {
                self.forms.certificate_pick_request = Some(self.document.document);
            }
            return true;
        }
        if action == "form-digital-pick-target" {
            if !self.dialog_open && !ui.get_file_busy() && !ui.get_digital_signing() {
                self.forms.target_pick_request = Some(self.document.document);
            }
            return true;
        }
        if !action.starts_with("form-") {
            if ui.get_form_mode() > 0 && self.form_commit(ui) {
                if ui.get_file_busy() {
                    self.forms.pending_action = Some(action.into());
                }
                return true;
            }
            if matches!(
                action,
                "annotate-note" | "annotate-highlight" | "toggle-highlight"
            ) {
                ui.set_form_mode(0);
                ui.set_form_draw(false);
            }
            return false;
        }
        if self.dialog_open {
            return true;
        }
        if ui.get_file_busy() {
            return true;
        }
        let page_count = ui.get_page_count().max(0) as usize;
        match action {
            "form-digital-cancel" => {
                ui.set_digital_visible(false);
                ui.set_digital_status("".into());
                ui.set_digital_password("".into());
                ui.set_digital_certificate("".into());
                ui.set_digital_target("".into());
                ui.set_digital_reason("".into());
                ui.set_digital_location("".into());
                ui.set_digital_contact("".into());
                self.forms.certificate = None;
                self.forms.signed_target = None;
                self.forms.certificate_target = None;
                self.forms.certificate_pick_request = None;
                self.forms.target_pick_request = None;
            }
            "form-digital-apply" => self.apply_digital_signature(ui),
            "form-signature-details" => self.inspect_signature(ui),
            "form-signature-details-close" => {
                ui.set_signature_details_visible(false);
                ui.set_signature_details_copy_text("".into());
                ui.set_file_message("".into());
                self.forms.inspected_certificate = None;
            }
            "form-signature-cert-export" => {
                if self.forms.inspected_certificate.is_some() {
                    self.forms.certificate_export_request = true;
                }
            }
            "form-sign-mode-type" => {
                ui.set_signature_status("".into());
                ui.set_signature_mode(0);
            }
            "form-sign-mode-draw" => {
                ui.set_signature_status("".into());
                ui.set_signature_mode(1);
                self.signature_render(ui);
            }
            "form-sign-type" | "form-sign-draw" => {
                if let Some(f) = self.selected_form()
                    && f.spec.kind == FieldKind::VisualSignature
                    && f.editable
                {
                    self.signature_reset(ui);
                    ui.set_file_message("".into());
                    ui.set_signature_status("".into());
                    ui.set_signature_mode(if action == "form-sign-type" { 0 } else { 1 });
                    ui.set_signature_visible(true);
                }
            }
            "form-sign-reset" => {
                self.forms.signature_pad.clear();
                self.forms.signature_image = None;
                ui.set_signature_has_image(false);
                ui.set_signature_text("".into());
                self.signature_render(ui);
            }
            "form-sign-font" => {
                let next =
                    (ui.get_signature_font() + 1) % viewer_core::SignatureFont::ALL.len() as i32;
                ui.set_signature_font(next);
            }
            "form-sign-undo" => {
                self.forms.signature_pad.undo();
                self.signature_render(ui);
            }
            "form-sign-redo" => {
                self.forms.signature_pad.redo();
                self.signature_render(ui);
            }
            "form-sign-cancel" => {
                ui.set_signature_visible(false);
                ui.set_signature_status("".into());
                self.signature_reset(ui);
            }
            "form-sign-clear" => {
                if let Some(f) = self.selected_form() {
                    self.form_submit(
                        ui,
                        FormEdit::SetVisualSignature {
                            id: f.id,
                            mark: viewer_core::SignatureMark::Empty,
                        },
                    );
                }
            }
            "form-sign-apply" => {
                if let Some(f) = self.selected_form() {
                    let mark = match ui.get_signature_mode() {
                        0 => viewer_core::SignatureMark::Typed(
                            ui.get_signature_text().to_string(),
                            viewer_core::SignatureFont::from_index(ui.get_signature_font()),
                        ),
                        1 => viewer_core::SignatureMark::Strokes(self.forms.signature_pad.to_vec()),
                        _ => viewer_core::SignatureMark::Image(
                            self.forms.signature_image.clone().unwrap_or_default(),
                        ),
                    };
                    self.forms.signature_pending = true;
                    self.form_pending(f.spec.page, f.spec.name, Some(f.id.widget), false);
                    self.form_submit(ui, FormEdit::SetVisualSignature { id: f.id, mark });
                }
            }
            "form-fill" | "form-prepare" => {
                if action == "form-prepare" && !ui.get_can_edit_forms() {
                    self.form_error(
                        ui,
                        "This document does not permit creating or changing form fields.",
                    );
                    return true;
                }
                if self.form_commit_then(ui, action) {
                    return true;
                }
                self.forms.navigation = None;
                // One form mode: filling and authoring share mode 1. The
                // legacy "form-prepare" entry only arms field drawing.
                let opening = ui.get_form_mode() == 0;
                if opening {
                    // Reopening the panel is an explicit retry after a
                    // failed page read.
                    self.forms.failed_pages.clear();
                    // Opening the panel must not restore a field from an
                    // earlier session or page. A restored selection would
                    // recreate its editor and pull the view back to it.
                    self.forms.pending = None;
                    self.forms.pending_properties = None;
                    self.forms.pending_action = None;
                    self.forms.confirmation = None;
                    self.forms.deleting = None;
                    self.forms.selected = None;
                    self.forms.browser_checked.clear();
                    ui.set_form_selected(false);
                    ui.set_form_value_preview("".into());
                    ui.set_form_browser_query("".into());
                    ui.set_form_browser_filter(0);
                    ui.set_form_browser_kind(0);
                    ui.set_form_browser_group(FORM_BROWSER_GROUP_SECTION);
                    ui.set_form_browser_scroll_y(0.);
                    ui.set_form_browser_content_height(0.);
                    ui.set_form_browser_reveal_target(-1);
                }
                ui.set_form_mode(1);
                ui.set_form_draw(action == "form-prepare");
                self.rebuild_browser(ui);
                if opening && action == "form-fill" && !self.viewport.sizes.is_empty() {
                    self.forms.auto_detect_page = Some(
                        self.viewport
                            .current_page
                            .min(self.viewport.sizes.len() - 1),
                    );
                }
                self.forms.wanted.clear();
                ui.set_form_status("".into());
                if opening {
                    self.fit_form_page(ui);
                }
            }
            "form-close" => {
                if !self.form_commit_then(ui, action) {
                    self.forms.search_deadline = None;
                    self.forms.auto_detect_page = None;
                    self.forms.navigation = None;
                    self.forms.pending = None;
                    self.forms.pending_action = None;
                    self.forms.selected = None;
                    self.forms.browser_checked.clear();
                    ui.set_form_selected(false);
                    ui.set_form_value_preview("".into());
                    ui.set_form_browser_checked(0);
                    ui.set_form_browser_delete_label("".into());
                    ui.set_form_browser_select_all_count(0);
                    ui.set_form_browser_select_all_label("".into());
                    ui.set_form_mode(0);
                    ui.set_form_draw(false);
                    self.forms.last_surfaces.borrow_mut().clear();
                    ui.set_form_surfaces(ModelRc::default());
                    self.forms.check_action = None;
                    self.forms.check_cancelled = false;
                    self.forms.issues.clear();
                    self.forms.issues_shown = false;
                    ui.set_form_issues(ModelRc::default());
                    ui.set_form_check_summary("".into());
                    ui.set_form_check_action("".into());
                    ui.set_form_checking(false);
                    ui.set_form_browser_rows(ModelRc::default());
                    ui.set_form_browser_visible_rows(ModelRc::default());
                    ui.set_form_browser_window_first(-1);
                    ui.set_form_browser_window_last(-1);
                    ui.set_form_browser_summary("".into());
                    ui.set_form_browser_filtered_empty(false);
                }
            }
            "form-new" => {
                if !self.form_commit_then(ui, action) {
                    self.forms.selected = None;
                    ui.set_form_selected(false);
                    ui.set_form_value_preview("".into());
                    ui.set_form_draw(true);
                    ui.set_form_name("".into());
                    self.form_error(
                        ui,
                        "Drag a rectangle inside a page. Options for choices: one per line.",
                    );
                }
            }
            "form-commit" => {
                self.form_commit(ui);
            }
            "form-toggle" => {
                if let Some(f) = self.selected_form()
                    && f.editable
                {
                    let text = if ui.get_form_checked() {
                        f.export_value.clone()
                    } else {
                        "Off".into()
                    };
                    self.form_pending_focus(
                        f.spec.page,
                        f.spec.name.clone(),
                        Some(f.id.widget),
                        false,
                        true,
                    );
                    self.form_submit(
                        ui,
                        FormEdit::SetValue {
                            id: f.id,
                            value: FormValue::Text(text),
                        },
                    );
                }
            }
            "form-choice" => {
                if let Some(f) = self.selected_form()
                    && let Some(v) = f.export_values.get(ui.get_form_choice() as usize)
                {
                    self.form_pending_focus(
                        f.spec.page,
                        f.spec.name.clone(),
                        Some(f.id.widget),
                        false,
                        true,
                    );
                    self.form_submit(
                        ui,
                        FormEdit::SetValue {
                            id: f.id,
                            value: FormValue::Text(v.clone()),
                        },
                    );
                }
            }
            "form-first" => {
                if !ui.get_file_busy() && !self.viewport.sizes.is_empty() {
                    if self.form_commit(ui) {
                        if ui.get_file_busy() {
                            self.forms.pending_action = Some(action.into());
                        }
                    } else {
                        self.forms.auto_detect_page = None;
                        self.forms.pending_action = None;
                        self.forms.navigation = Some((false, 0, self.viewport.sizes.len(), false));
                        self.form_error(ui, "");
                        self.navigate(ui, 0);
                        if self.forms.records.contains_key(&0) {
                            self.form_navigate(ui, false, true, false);
                        } else {
                            self.retry_form_page(0);
                            self.forms.wanted.clear();
                            self.forms.pending_action = Some("form-enter-next".into());
                        }
                    }
                }
            }
            "form-next" | "form-previous" => {
                self.discard_unrequested_navigation(page_count);
                if self
                    .forms
                    .pending_action
                    .as_deref()
                    .is_some_and(is_navigation_continuation)
                {
                    self.forms.pending_action = None;
                }
                if self.form_commit_then(ui, action) {
                    return true;
                }
                // Ordinary Tab/Previous/Next always walks every field in
                // reading order; it also exits the review queue.
                self.form_navigate(ui, action == "form-previous", false, false);
            }
            "form-review" | "form-review-next" | "form-review-previous" => {
                if action == "form-review" {
                    // The main Review action starts from the queue front. An
                    // older Next/Previous continuation must not replay after
                    // this action selects a field.
                    if self
                        .forms
                        .pending_action
                        .as_deref()
                        .is_some_and(is_navigation_continuation)
                    {
                        self.forms.pending_action = None;
                    }
                    self.forms.navigation = None;
                }
                if action != "form-review"
                    && self.forms.pending_action.as_deref() == Some("form-review")
                {
                    self.forms.pending_action = None;
                }
                // A new review action replaces a continuation whose target
                // is no longer requested, instead of being swallowed by the
                // page guard below.
                if self.discard_unrequested_navigation(page_count).is_some()
                    && self
                        .forms
                        .pending_action
                        .as_deref()
                        .is_some_and(holds_navigation_target)
                {
                    self.forms.pending_action = None;
                }
                if self.form_commit_then(ui, action) {
                    return true;
                }
                self.fill_review_pages(page_count);
                if action != "form-review"
                    && let Some((_, review)) = self.waiting_navigation_page(page_count)
                {
                    // A waiting review step must not advance from its
                    // unloaded page. A review press during an ordinary page
                    // load waits for that page, then reviews from it.
                    if !review {
                        self.forms.pending_action = Some(action.into());
                    }
                    return true;
                }
                if action == "form-review" {
                    while let Some(page) = self.forms.review_pages.front().copied() {
                        if page >= page_count {
                            self.forms.review_pages.pop_front();
                            continue;
                        }
                        if let Some(records) = self.forms.records.get(&page) {
                            if records.iter().any(|f| f.spec.review) {
                                break;
                            }
                            self.forms.review_pages.pop_front();
                        } else {
                            self.retry_form_page(page);
                            self.navigate(ui, page);
                            // Request the queue front again. Its response may
                            // have been dropped. form_refresh puts this page
                            // first, so an earlier page cannot starve it.
                            self.forms.wanted.clear();
                            self.forms.pending_action = Some("form-review".into());
                            return true;
                        }
                    }
                    if let Some(page) = self.forms.review_pages.front().copied() {
                        self.forms.navigation =
                            Some((false, page, self.forms.review_pages.len(), true));
                    }
                    self.form_navigate(ui, false, true, true);
                } else {
                    // Keep the queue while its own buttons move. Ordinary
                    // Next or Previous leaves the queue.
                    let previous = action == "form-review-previous";
                    let page = self.forms.navigation.map_or_else(
                        || {
                            self.forms
                                .selected
                                .map_or(self.viewport.current_page, |id| id.page)
                        },
                        |(_, page, _, _)| page,
                    );
                    let remaining = self.forms.review_pages.len().max(1);
                    self.forms.navigation = Some((previous, page, remaining, true));
                    self.form_navigate(ui, previous, false, true);
                }
            }

            "form-enter-next" | "form-enter-previous" => {
                let review = self.forms.navigation.is_some_and(|(.., r)| r);
                self.form_navigate(ui, action == "form-enter-previous", true, review);
            }

            "form-properties" => self.apply_form_properties(ui, false),
            "form-properties-confirm" => self.apply_form_properties(ui, true),
            "form-delete-selected" => {
                let checked = self.forms.browser_checked.clone();
                if checked.is_empty() {
                    self.form_error(ui, "Select one or more fields to delete.");
                    return true;
                }
                if ui.get_file_busy() {
                    return true;
                }
                // A draft on a field that is not in the batch still needs its
                // own save before the catalog changes.
                if self.forms.selected.is_none_or(|id| !checked.contains(&id))
                    && self.form_commit_then(ui, action)
                {
                    return true;
                }
                let mut ids = Vec::new();
                let mut review = false;
                for id in checked {
                    let Some(field) = self.forms.browser.get(&id) else {
                        continue;
                    };
                    if !field.authorable {
                        continue;
                    }
                    review |= field.spec.review;
                    ids.push(id);
                }
                if ids.is_empty() {
                    self.forms.browser_checked.clear();
                    self.rebuild_browser(ui);
                    self.form_error(ui, "The selected fields are no longer available.");
                    return true;
                }
                if ids.len() > MAX_BATCH_FIELDS {
                    self.form_error(
                        ui,
                        format!("You can delete up to {MAX_BATCH_FIELDS} fields at once."),
                    );
                    return true;
                }
                // Keep the selected field and its draft until the engine
                // accepts the edit. Event::Changed closes it on success, and
                // a rejected batch leaves it open for a retry.
                // The checks stay until the engine accepts the edit. A
                // failure leaves the batch ready for a retry.
                self.forms.deleting = Some(ids.iter().copied().collect());
                // Deleting one or more queued fields continues the queue in
                // the same way as a single delete.
                if review {
                    self.forms.pending_action = Some("form-review".into());
                }
                self.form_submit(ui, FormEdit::DeleteMany(ids));
            }
            "form-delete" => {
                if ui.get_file_busy() {
                    return true;
                }
                if let Some(f) = self.selected_form() {
                    // Deleting a queued field continues the queue, so the
                    // reader does not have to find the next one again.
                    if f.spec.review {
                        self.forms.pending_action = Some("form-review".into());
                    }
                    // The selection and draft stay until the engine accepts
                    // the edit, so a failed delete keeps both.
                    self.forms.deleting = Some(BTreeSet::from([f.id]));
                    self.form_submit(ui, FormEdit::Delete(f.id));
                }
            }
            "form-confirm" => {
                if let Some(f) = self.selected_form() {
                    if ui.get_file_busy() {
                        return true;
                    }
                    self.forms.pending_action = Some("form-review".into());
                    self.forms.confirmation = Some(Confirmation::InFlight(vec![f.id]));
                    self.form_submit(ui, FormEdit::Confirm(f.id));
                    if !ui.get_file_busy() {
                        // The edit did not start, so keep the review state.
                        self.forms.confirmation = None;
                        self.forms.pending_action = None;
                    }
                }
            }
            "form-confirm-high" => {
                if ui.get_file_busy() {
                    return true;
                }
                // A draft save already chose the batch. Reuse those IDs
                // because Changed has cleared browser_loaded.
                let ids = match self.forms.confirmation.take() {
                    Some(Confirmation::Chosen(ids)) => ids,
                    Some(in_flight) => {
                        self.forms.confirmation = Some(in_flight);
                        return true;
                    }
                    None => {
                        if !self.forms.browser_loaded {
                            self.form_error(ui, "Wait for the field list to finish loading.");
                            return true;
                        }
                        if self.forms.browser_unreadable {
                            self.form_error(ui, "Some pages could not be read.");
                            return true;
                        }
                        let ids = self.high_confidence_review_ids();
                        if ids.is_empty() {
                            self.form_error(
                                ui,
                                if self.forms.browser_truncated {
                                    "No high-confidence fields on loaded pages need review."
                                } else {
                                    "No high-confidence fields need review."
                                },
                            );
                            return true;
                        }
                        self.forms.confirmation = Some(Confirmation::Chosen(ids));
                        if self.form_commit_then(ui, action) {
                            if !ui.get_file_busy() {
                                // The draft did not start, so do not keep IDs.
                                self.forms.confirmation = None;
                            }
                            return true;
                        }
                        let Some(Confirmation::Chosen(ids)) = self.forms.confirmation.take() else {
                            return true;
                        };
                        ids
                    }
                };
                self.forms.confirmation = Some(Confirmation::InFlight(ids.clone()));
                self.forms.pending_action = Some("form-review".into());
                self.form_submit(ui, FormEdit::ConfirmAll(ids));
                if !ui.get_file_busy() {
                    self.forms.confirmation = None;
                    self.forms.pending_action = None;
                }
            }
            "form-use-suggested" => {
                if self.forms.pending.is_some() {
                    self.form_error(ui, "Wait for the selected field to load.");
                    return true;
                }
                let Some(f) = self.selected_form() else {
                    return true;
                };
                let locale = crate::i18n::locale_for_index(ui.get_form_locale());
                let Some(kind) = suggested_kind(&f.spec, locale) else {
                    return true;
                };
                if kind == FieldKind::VisualSignature
                    && (!f.is_empty() || !ui.get_form_value().is_empty())
                {
                    let copy = crate::i18n::text(locale);
                    self.form_error(ui, copy.review_signature_requires_empty);
                    return true;
                }
                // Capture the corrected label and other panel edits before a
                // pending value save restores the stored properties.
                let mut spec = match self.selected_spec(ui, Some(&f.spec)) {
                    Ok(spec) => spec,
                    Err(e) => {
                        self.form_error(ui, e);
                        return true;
                    }
                };
                spec.kind = kind;
                // Accepting the suggestion is the review decision, so the
                // type and the cleared mark are one edit and one undo step.
                spec.review = false;
                spec.options.clear();
                spec.group.clear();
                if let Err(e) = spec.validate() {
                    self.form_error(ui, e);
                    return true;
                }
                if self.form_commit(ui) {
                    if ui.get_file_busy() {
                        // The page event after the value save applies this
                        // spec, then the next event advances the queue.
                        self.forms.pending_properties = Some(spec);
                        self.forms.pending_action = Some("form-review".into());
                    }
                    return true;
                }
                self.forms.pending_action = Some("form-review".into());
                self.form_submit(ui, FormEdit::Update { id: f.id, spec });
            }
            "form-duplicate" => {
                if let Some(f) = self.selected_form() {
                    let mut spec = f.spec;
                    spec.name = self.new_form_name(&spec.label, spec.page);
                    spec.rect.left += 12.;
                    spec.rect.right += 12.;
                    spec.rect.top += 12.;
                    spec.rect.bottom += 12.;
                    self.form_pending(spec.page, spec.name.clone(), None, true);
                    self.form_submit(ui, FormEdit::Create(vec![spec]));
                }
            }
            "form-repeat" => {
                let Some(f) = self.selected_form() else {
                    return true;
                };
                if !f.authorable {
                    self.form_error(ui, "This field cannot be copied.");
                    return true;
                }
                if self.form_commit(ui) {
                    if ui.get_file_busy() {
                        self.forms.pending_action = Some(action.into());
                    }
                    return true;
                }
                let all = self
                    .forms
                    .records
                    .values()
                    .flatten()
                    .cloned()
                    .collect::<Vec<_>>();
                let used = all
                    .iter()
                    .map(|field| field.spec.name.clone())
                    .collect::<Vec<_>>();
                let specs = viewer_core::sections::repeated(&all, &f.spec, &used);
                if specs.is_empty() {
                    self.form_error(
                        ui,
                        "No other repeated row needs this field. Use table row labels such as “Member 1 · Name”.",
                    );
                    return true;
                }
                let first = specs[0].clone();
                self.form_pending(first.page, first.name, None, true);
                self.form_submit(ui, FormEdit::Create(specs));
            }
            "form-detect" => {
                ui.set_detection_status("Preparing field detection…".into());
                self.start_form_detection(ui);
            }
            "form-clear-cache" => {
                if ui.get_file_busy() {
                    self.form_error(ui, "Wait for the current file action to finish.");
                    return true;
                }
                self.engine.clear_detection_cache();
                self.cache_message(ui, "Clearing saved field scan results…");
            }
            "form-export-values" | "form-import-values" => {
                // An open inline draft commits first, or the read would miss
                // it and the import could replace it unseen.
                if self.form_commit_then(ui, action) {
                    return true;
                }
                if action == "form-export-values" {
                    if self.document.path.is_some() {
                        self.forms.values_dialog = Some(ValuesDialog::Export);
                    } else {
                        self.form_error(ui, "Open a saved PDF to export its values.");
                    }
                } else {
                    self.forms.values_dialog = Some(ValuesDialog::Import);
                }
            }

            "form-save-field-map" => {
                if self.document.path.is_some() {
                    self.forms.field_map_dialog = Some(FieldMapDialog::Save);
                } else {
                    self.form_error(ui, "Open a saved PDF to save its field list.");
                }
            }
            "form-load-field-map" => {
                if ui.get_can_edit_forms() {
                    self.forms.field_map_dialog = Some(FieldMapDialog::Load);
                } else {
                    self.form_error(ui, "This PDF does not permit new fields.");
                }
            }
            "form-check" => {
                if self.forms.check_action.is_some() {
                    // A held save, print, or sign keeps its place.
                    return true;
                }
                if self.form_commit(ui) {
                    if ui.get_file_busy() {
                        // The draft commits first. Its Changed event runs the check.
                        self.forms.issues_shown = true;
                        ui.set_form_check_summary(
                            crate::i18n::status(
                                crate::i18n::locale_for_index(ui.get_form_locale()),
                                "Checking after the field edit…",
                            )
                            .into(),
                        );
                        ui.set_form_checking(true);
                    }
                    return true;
                }
                self.start_check(ui, None);
            }
            "form-check-continue" => {
                let Some(action) = self.forms.check_action.take() else {
                    return true;
                };
                if ui.get_form_checking() {
                    // The result for the latest edit is still in flight.
                    self.forms.check_action = Some(action);
                    return true;
                }
                // The reader has seen the problems and chose to go on.
                self.forms.issues_shown = false;
                self.forms.issues.clear();
                ui.set_form_issues(ModelRc::default());
                ui.set_form_check_summary("".into());
                ui.set_form_check_action("".into());
                self.forms.check_skipped = true;
                self.action(ui, &action);
                self.forms.check_skipped = false;
                self.viewport.dirty = true;
                return true;
            }
            _ => {}
        }
        self.viewport.dirty = true;
        true
    }
    pub fn form_select(&mut self, ui: &AppWindow, index: i32) {
        // A click or keyboard step reveals its field. Internal restoration
        // after an edit must not move the document or take focus back.
        self.form_select_inner(ui, index, true, true);
    }

    /// Choose the field under a page click. Expanded hit boxes can overlap, so
    /// a point inside a field wins over a neighbour's padding.
    pub fn form_hit(&mut self, ui: &AppWindow, x: f32, y: f32) {
        let index = self.form_field_at(ui, x, y);
        if index >= 0 {
            self.form_select(ui, index);
        }
    }

    /// Field index under a page point, or -1. Later surfaces paint above
    /// earlier ones, so the last containing rectangle wins.
    pub fn form_field_at(&self, ui: &AppWindow, x: f32, y: f32) -> i32 {
        let surfaces = ui.get_form_surfaces();
        let rows = (0..surfaces.row_count()).filter_map(|index| surfaces.row_data(index));
        form_surface_at(rows, x, y).unwrap_or(-1)
    }
    fn form_select_inner(&mut self, ui: &AppWindow, index: i32, reveal: bool, focus: bool) {
        if ui.get_file_busy() {
            return;
        }
        ui.set_form_handle_focus_kind(0);
        let Some(f) = self
            .forms
            .records
            .values()
            .flatten()
            .nth(index as usize)
            .cloned()
        else {
            return;
        };
        // A pending focus request belongs to one field. Selecting another
        // field cancels it, so a late page load cannot steal focus back.
        if self
            .forms
            .browser_focus_pending
            .is_some_and(|pending| pending != f.id)
        {
            self.forms.browser_focus_pending = None;
        }
        let changed = self.forms.selected != Some(f.id);
        if changed && self.form_commit(ui) {
            if ui.get_file_busy() {
                self.forms.pending = Some(PendingSelection {
                    page: f.spec.page,
                    name: f.spec.name,
                    widget: Some(f.id.widget),
                    id: None,
                    reveal,
                    focus,
                    handle_focus: None,
                });
                return;
            }
            // A refused draft stays on the current field. A commit that did
            // not start an edit can still move to the field the person chose.
            if self.form_draft_pending(ui) {
                return;
            }
        }
        if changed {
            self.forms.drag = None;
            ui.set_form_draft_visible(false);
        }
        // A new selection replaces any stale pending target.
        self.forms.pending = None;
        if changed {
            // Clear the selection before destroying the old editor. Its blur
            // must not commit the old draft into the new field.
            self.forms.selected = None;
            ui.set_form_selected(false);
            ui.set_form_value_preview("".into());
        }
        self.forms.selected = Some(f.id);
        // Only an explicit selection that wants the editor may take keyboard
        // focus. A browser row keeps focus on the row. If the editor is
        // created during this update, `init` consumes this flag once.
        let edit_focus = focus && ui.get_form_mode() == 1 && f.editable && f.spec.kind.is_text();
        ui.set_form_edit_focus_pending(edit_focus);
        let value_focus = focus
            && ui.get_form_mode() == 1
            && f.editable
            && matches!(
                f.spec.kind,
                FieldKind::Checkbox | FieldKind::Radio | FieldKind::Dropdown | FieldKind::List
            );
        // A value change rebuilds the same selected field. Keep any focus
        // request set before the callback.
        if changed || !ui.get_form_value_focus_pending() {
            ui.set_form_value_focus_pending(value_focus);
        }
        if changed {
            // An edit rebuild restores the same field with reveal=false. Keep
            // the option the keyboard reached; a new selection starts at 0.
            if reveal || f.spec.kind != FieldKind::List {
                ui.set_form_value_focus_index(0);
            } else {
                let last = f.spec.options.len().saturating_sub(1) as i32;
                ui.set_form_value_focus_index(ui.get_form_value_focus_index().min(last));
            }
            if value_focus {
                ui.set_form_list_focus(true);
            } else if matches!(
                f.spec.kind,
                FieldKind::Checkbox | FieldKind::Radio | FieldKind::Dropdown
            ) {
                // Like the list, these controls restore focus after the
                // rebuild caused by toggling or selecting with the keyboard.
                // Keep the existing latch.
            } else if reveal || f.spec.kind != FieldKind::List {
                // An internal reselect after an edit keeps list focus.
                ui.set_form_list_focus(false);
            }
        }
        ui.set_form_password(f.password);
        ui.set_form_draw(false);
        let kind = kind_index(f.spec.kind);
        ui.set_form_kind(kind);
        ui.set_form_value_kind(kind);
        ui.set_form_label(f.spec.label.clone().into());
        ui.set_form_section(
            viewer_core::sections::split(&f.spec.label)
                .map(|(section, _)| section)
                .unwrap_or("")
                .into(),
        );
        ui.set_form_name(f.spec.name.clone().into());
        let locale = crate::i18n::locale_for_index(ui.get_form_locale());
        let number_preview = (f.spec.kind == FieldKind::Number && !f.value.text().is_empty())
            .then(|| viewer_core::display_number(&f.value.text(), &f.spec, locale));
        ui.set_form_value_preview(number_preview.clone().unwrap_or_default().into());
        // Formatting is a preview only. Keep the editable draft canonical so
        // merely blurring an untouched number cannot alter its stored digits.
        ui.set_form_value(f.value.text().into());
        ui.set_form_checked(f.value.text() == f.export_value);
        let has_visual_signature = f.spec.kind == FieldKind::VisualSignature && !f.is_empty();
        ui.set_form_required(f.spec.required);
        ui.set_form_readonly(f.spec.read_only);
        ui.set_form_options_text(
            f.spec
                .options
                .join(
                    "
",
                )
                .into(),
        );
        ui.set_form_group(f.spec.group.clone().into());
        ui.set_form_date(f.spec.date_format.into());
        ui.set_form_number_format(f.spec.number_format.into());
        ui.set_form_currency(if f.spec.currency.is_empty() {
            crate::i18n::text(locale).currency_none
        } else {
            f.spec.currency.clone().into()
        });
        ui.set_form_decimals(f.spec.decimals.to_string().into());
        ui.set_form_editable(f.editable);
        ui.set_form_authorable(f.authorable);
        ui.set_form_signable(f.signable);
        ui.set_form_signed(f.signed);
        ui.set_form_has_visual_signature(has_visual_signature);
        ui.set_form_choice_labels(ModelRc::new(VecModel::from(
            f.spec
                .options
                .iter()
                .map(|s| s.as_str().into())
                .collect::<Vec<_>>(),
        )));
        ui.set_form_choice(
            f.export_values
                .iter()
                .position(|s| *s == f.value.text())
                .map_or(-1, |i| i as i32),
        );
        let selected = match &f.value {
            FormValue::Selection(v) => v.clone(),
            FormValue::Text(s) => vec![s.clone()],
        };
        ui.set_form_options(ModelRc::new(VecModel::from(
            f.spec
                .options
                .iter()
                .enumerate()
                .map(|(i, s)| FormOption {
                    label: s.as_str().into(),
                    selected: f.export_values.get(i).is_some_and(|s| selected.contains(s)),
                })
                .collect::<Vec<_>>(),
        )));
        // The option rows were just rebuilt. Ask the persistent list scope for
        // focus again after the change, not during the old key event.
        if ui.get_form_list_focus() {
            let request = ui.get_form_list_focus_request() + 1;
            ui.set_form_list_focus_request(request);
        }
        self.form_error(
            ui,
            if !f.reason.is_empty() {
                f.reason
            } else if f.spec.review {
                "Review this detected field: check its name and type, then confirm.".into()
            } else {
                let copy = crate::i18n::text(locale);
                format!(
                    "{} · {}{}",
                    crate::i18n::kind_label(locale, f.spec.kind),
                    copy.page_prefix,
                    f.spec.page + 1
                )
            },
        );
        // A selection in an already-visible spread needs no navigation. Internal
        // edit restores (reveal=false) must not move the document at all.
        if reveal && !self.form_page_visible(ui, f.spec.page) {
            self.navigate(ui, f.spec.page);
        }
        // Navigation rebuilds the layout in Single or Facing mode, so place
        // the editor after it. No editor is visible yet when the field
        // changed, because `form-selected` was cleared above.
        self.form_overlays(ui);
        ui.set_form_selected(true);
        if edit_focus {
            ui.set_form_focus(ui.get_form_focus().wrapping_add(1));
        }
        self.rebuild_browser(ui);
    }
    fn form_navigate(&mut self, ui: &AppWindow, previous: bool, entering: bool, review: bool) {
        let page = self.forms.navigation.map_or_else(
            || {
                self.forms
                    .selected
                    .map_or(self.viewport.current_page, |id| id.page)
            },
            |(_, p, _, _)| p,
        );
        let mut on_page = self
            .forms
            .records
            .values()
            .flatten()
            .enumerate()
            .filter(|(_, f)| f.spec.page == page && (!review || f.spec.review))
            .map(|(i, f)| (i, f.id, f.spec.rect))
            .collect::<Vec<_>>();
        // Reading order: rows top-to-bottom, fields left-to-right within a
        // row, regardless of widget or review ordering in the document.
        on_page.sort_by(|a, b| {
            a.2.top
                .total_cmp(&b.2.top)
                .then(a.2.left.total_cmp(&b.2.left))
        });
        let mut rows: Vec<Vec<(usize, viewer_core::FieldRef, TextRect)>> = Vec::new();
        for item in on_page {
            let same_row = rows.last().is_some_and(|row: &Vec<_>| {
                let anchor = row[0].2;
                let overlap = anchor.bottom.min(item.2.bottom) - anchor.top.max(item.2.top);
                let shortest = (anchor.bottom - anchor.top).min(item.2.bottom - item.2.top);
                shortest > 0. && overlap > 0.5 * shortest
            });
            if same_row {
                rows.last_mut().unwrap().push(item);
            } else {
                rows.push(vec![item]);
            }
        }
        let eligible = rows
            .into_iter()
            .flat_map(|mut row| {
                row.sort_by(|a, b| {
                    a.2.left
                        .total_cmp(&b.2.left)
                        .then(a.2.top.total_cmp(&b.2.top))
                });
                row.into_iter().map(|(i, id, _)| (i, id))
            })
            .collect::<Vec<_>>();
        let position = if entering {
            None
        } else {
            eligible
                .iter()
                .position(|(_, id)| Some(*id) == self.forms.selected)
        };
        let target = if previous {
            position.and_then(|i| i.checked_sub(1)).or_else(|| {
                position
                    .is_none()
                    .then_some(eligible.len().saturating_sub(1))
            })
        } else {
            Some(position.map_or(0, |i| i + 1))
        };
        if let Some((index, _)) = target.and_then(|i| eligible.get(i)) {
            self.forms.navigation = None;
            self.form_select(ui, *index as i32);
            return;
        }
        let page_count = ui.get_page_count().max(0) as usize;
        if review {
            self.forms.review_pages.retain(|page| *page < page_count);
        }
        let pages = if review {
            self.forms.review_pages.iter().copied().collect::<Vec<_>>()
        } else {
            (0..page_count)
                .filter(|page| !self.forms.failed_pages.contains(page))
                .collect()
        };
        let remaining = self.forms.navigation.map_or(pages.len(), |(_, _, n, _)| n);
        if pages.is_empty() || remaining == 0 {
            self.forms.navigation = None;
            self.form_error(
                ui,
                if review {
                    "No more uncertain fields."
                } else {
                    "No form fields found."
                },
            );
            return;
        }
        let Some(next) = adjacent_review_page(&pages, page, previous) else {
            self.forms.navigation = None;
            return;
        };
        self.forms.navigation = Some((previous, next, remaining - 1, review));
        let action = if previous {
            "form-enter-previous"
        } else {
            "form-enter-next"
        };
        if self.forms.records.contains_key(&next) {
            self.form_navigate(ui, previous, true, review);
        } else {
            self.retry_form_page(next);
            self.navigate(ui, next);
            self.forms.wanted.clear();
            // The page load is asynchronous even when the file is not busy.
            // Resume selection when its field records arrive.
            self.forms.pending_action = Some(action.into());
        }
    }

    pub fn form_option(&mut self, ui: &AppWindow, index: i32, selected: bool) {
        if ui.get_file_busy() {
            return;
        }
        if let Some(f) = self.selected_form()
            && f.editable
            && let Some(v) = f.export_values.get(index as usize)
        {
            let mut values = match f.value {
                FormValue::Selection(v) => v,
                FormValue::Text(s) => {
                    if s.is_empty() {
                        vec![]
                    } else {
                        vec![s]
                    }
                }
            };
            if !f.multi_select {
                values.clear();
            }
            values.retain(|s| s != v);
            if selected {
                values.push(v.clone());
            }
            self.form_pending(f.spec.page, f.spec.name, Some(f.id.widget), false);
            self.form_submit(
                ui,
                FormEdit::SetValue {
                    id: f.id,
                    value: FormValue::Selection(values),
                },
            );
        }
    }
    fn signature_reset(&mut self, ui: &AppWindow) {
        self.forms.signature_pad.reset();
        ui.set_signature_has_strokes(false);
        ui.set_signature_has_image(false);
        self.forms.signature_image = None;
        ui.set_signature_text("".into());
        ui.set_signature_preview(slint::Image::default());
        ui.set_signature_can_undo(false);
        ui.set_signature_can_redo(false);
    }
    pub fn signature_can_import(&self) -> bool {
        self.selected_form()
            .is_some_and(|f| f.editable && f.spec.kind == FieldKind::VisualSignature)
    }
    pub fn certificate_can_import(&self, ui: &AppWindow) -> bool {
        if ui.get_dirty_document() {
            self.form_error(
                ui,
                "Save and review your edits before signing with a certificate.",
            );
            return false;
        }
        self.selected_form().is_some_and(|f| f.signable) && ui.get_can_form() && !ui.get_file_busy()
    }
    pub fn certificate_file_result(
        &mut self,
        ui: &AppWindow,
        document: u64,
        path: Option<std::path::PathBuf>,
    ) {
        if document != self.document.document {
            return;
        }
        if let Some(path) = path {
            ui.set_digital_certificate(
                path.file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default()
                    .into(),
            );
            ui.set_digital_status("".into());
            self.forms.certificate = Some(path);
        }
    }
    pub fn signed_target_result(
        &mut self,
        ui: &AppWindow,
        document: u64,
        path: Option<std::path::PathBuf>,
    ) {
        if document != self.document.document {
            return;
        }
        if let Some(path) = path {
            ui.set_digital_target(path.to_string_lossy().as_ref().into());
            ui.set_digital_status("".into());
            self.forms.signed_target = Some(path);
        }
    }
    pub fn certificate_dialog_result(
        &mut self,
        ui: &AppWindow,
        document: u64,
        certificate: Option<std::path::PathBuf>,
        target: Option<std::path::PathBuf>,
    ) {
        if document != self.document.document || !self.certificate_can_import(ui) {
            return;
        }
        if let (Some(certificate), Some(target)) = (certificate, target) {
            ui.set_digital_certificate(
                certificate
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default()
                    .into(),
            );
            ui.set_digital_target(target.to_string_lossy().as_ref().into());
            self.forms.certificate = Some(certificate);
            self.forms.signed_target = Some(target);
            ui.set_digital_password("".into());
            ui.set_digital_status("".into());
            ui.set_digital_visible(true);
        } else {
            self.forms.certificate_target = None;
        }
    }
    fn apply_digital_signature(&mut self, ui: &AppWindow) {
        if !self.certificate_can_import(ui) {
            return;
        }
        if ui.get_digital_over_limit() {
            ui.set_digital_status("".into());
            return;
        }
        let locale = crate::i18n::locale_for_index(ui.get_form_locale());
        let Some(certificate) = self.forms.certificate.clone() else {
            ui.set_digital_status(
                crate::i18n::status(locale, "Choose a signing certificate first.").into(),
            );
            return;
        };
        let Some(target) = self.forms.signed_target.clone() else {
            ui.set_digital_status(
                crate::i18n::status(locale, "Choose where to save the signed PDF.").into(),
            );
            return;
        };
        // Refuse bad text while the dialog still holds the certificate and
        // password, so the reader fixes one field instead of starting over.
        let details = super::signing_details(ui);
        if let Err(message) = details.validate() {
            ui.set_digital_status(crate::i18n::status(locale, &message).into());
            return;
        }
        let Some(f) = self.selected_form() else {
            ui.set_digital_status("The signature field is no longer available.".into());
            return;
        };
        // Keep the modal open with certificate, target, and metadata intact so
        // a wrong password only asks the user to retry the password. Only the
        // secret password field is cleared on dispatch.
        let password = pdf_engine::SecretPassword::new(ui.get_digital_password().to_string());
        ui.set_digital_password("".into());
        ui.set_digital_status("".into());
        self.editor.operation += 1;
        let ok = self.engine.sign(
            self.document.document,
            self.editor.revision,
            self.editor.operation,
            pdf_engine::SigningRequest {
                field: f.id,
                certificate,
                target,
                password,
                details,
            },
        );
        if ok {
            ui.set_file_busy(true);
            ui.set_digital_signing(true);
        }
    }
    pub fn signature_image_result(
        &mut self,
        ui: &AppWindow,
        document: u64,
        path: Option<std::path::PathBuf>,
    ) {
        if document != self.document.document || !self.signature_can_import() {
            return;
        }
        let Some(path) = path else {
            return;
        };
        let result = (|| -> Result<Vec<u8>, String> {
            use std::io::Read;
            let mut bytes = vec![];
            std::fs::File::open(&path)
                .map_err(|e| e.to_string())?
                .take(4 * 1024 * 1024 + 1)
                .read_to_end(&mut bytes)
                .map_err(|e| e.to_string())?;
            if bytes.len() > 4 * 1024 * 1024 {
                return Err("Choose an image of at most 4 MiB.".into());
            }
            viewer_core::signature_image_size(&bytes)?;
            Ok(bytes)
        })();
        match result {
            Ok(bytes) => match slint::Image::load_from_path(&path) {
                Ok(preview) => {
                    self.signature_reset(ui);
                    self.forms.signature_image = Some(bytes);
                    ui.set_signature_has_image(true);
                    ui.set_signature_preview(preview);
                    ui.set_signature_status("".into());
                    ui.set_signature_mode(2);
                    ui.set_signature_visible(true);
                }
                Err(e) => {
                    let message = e.to_string();
                    if ui.get_signature_visible() {
                        let locale = crate::i18n::locale_for_index(ui.get_form_locale());
                        ui.set_signature_status(crate::i18n::status(locale, &message).into());
                    } else {
                        self.form_error(ui, message);
                    }
                }
            },
            Err(e) => {
                if ui.get_signature_visible() {
                    let locale = crate::i18n::locale_for_index(ui.get_form_locale());
                    ui.set_signature_status(crate::i18n::status(locale, &e).into());
                } else {
                    self.form_error(ui, e);
                }
            }
        }
    }
    pub fn signature_pointer(&mut self, ui: &AppWindow, x: f32, y: f32, phase: i32) {
        if !ui.get_signature_visible() || ui.get_signature_mode() != 1 {
            return;
        }
        let p = [x.clamp(0., 1.), y.clamp(0., 1.)];
        if phase == 0 {
            self.forms.signature_pad.begin(p);
        }
        if phase == 1 {
            self.forms.signature_pad.extend(p);
        }
        self.signature_render(ui);
    }
    /// Redraws the drawn-signature preview and refreshes the Undo and Redo buttons.
    fn signature_render(&mut self, ui: &AppWindow) {
        ui.set_signature_can_undo(self.forms.signature_pad.can_undo());
        ui.set_signature_can_redo(self.forms.signature_pad.can_redo());
        ui.set_signature_has_strokes(!self.forms.signature_pad.strokes().is_empty());
        let mut pixels = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::new(420, 140);
        for pixel in pixels.make_mut_slice() {
            *pixel = slint::Rgba8Pixel {
                r: 251,
                g: 252,
                b: 254,
                a: 255,
            };
        }
        for line in self.forms.signature_pad.strokes() {
            for pair in line.windows(2) {
                let (x1, y1) = (pair[0][0] * 419., pair[0][1] * 139.);
                let (x2, y2) = (pair[1][0] * 419., pair[1][1] * 139.);
                let steps = ((x2 - x1).abs().max((y2 - y1).abs()).ceil() as usize).max(1);
                for step in 0..=steps {
                    let t = step as f32 / steps as f32;
                    let x = (x1 + (x2 - x1) * t) as i32;
                    let y = (y1 + (y2 - y1) * t) as i32;
                    for dx in -1..=1 {
                        for dy in -1..=1 {
                            if (0..420).contains(&(x + dx)) && (0..140).contains(&(y + dy)) {
                                pixels.make_mut_slice()[((y + dy) * 420 + x + dx) as usize] =
                                    slint::Rgba8Pixel {
                                        r: 12,
                                        g: 36,
                                        b: 80,
                                        a: 255,
                                    };
                            }
                        }
                    }
                }
            }
        }
        ui.set_signature_preview(slint::Image::from_rgba8(pixels));
    }
    pub(super) fn form_pointer(&mut self, ui: &AppWindow, x: f32, y: f32, phase: i32) {
        if ui.get_form_mode() == 0 || !ui.get_form_draw() || ui.get_file_busy() {
            return;
        }
        if phase == 3 {
            self.forms.draw = None;
            return;
        }
        let scale = self.viewport.zoom * 96. / 72.;
        if phase == 0 {
            self.forms.draw = self
                .viewport
                .layout
                .pages
                .iter()
                .enumerate()
                .find(|(_, p)| x >= p.x && y >= p.y && x <= p.x + p.width && y <= p.y + p.height)
                .map(|(i, p)| (i, (x - p.x) / scale, (y - p.y) / scale));
        }
        if matches!(phase, 0 | 1)
            && let Some((page, sx, sy)) = self.forms.draw
        {
            let p = self.viewport.layout.pages[page];
            let ex = ((x - p.x) / scale).clamp(0., p.width / scale);
            let ey = ((y - p.y) / scale).clamp(0., p.height / scale);
            ui.set_form_draft_x(p.x + sx.min(ex) * scale);
            ui.set_form_draft_y(p.y + sy.min(ey) * scale);
            ui.set_form_draft_w((ex - sx).abs() * scale);
            ui.set_form_draft_h((ey - sy).abs() * scale);
            ui.set_form_draft_visible(true);
        }
        if matches!(phase, 2 | 3) {
            ui.set_form_draft_visible(false);
        }
        if phase == 2
            && let Some((page, sx, sy)) = self.forms.draw.take()
        {
            let p = self.viewport.layout.pages[page];
            let ex = ((x - p.x) / scale).clamp(0., p.width / scale);
            let ey = ((y - p.y) / scale).clamp(0., p.height / scale);
            match self.selected_spec(ui, None) {
                Ok(mut spec) => {
                    spec.page = page;
                    spec.name = self.new_form_name(&spec.label, page);
                    spec.rect = TextRect {
                        left: sx.min(ex),
                        top: sy.min(ey),
                        right: sx.max(ex),
                        bottom: sy.max(ey),
                    };
                    if let Err(e) = spec.validate() {
                        self.form_error(ui, e);
                        return;
                    }
                    self.form_pending(page, spec.name.clone(), None, true);
                    self.form_submit(ui, FormEdit::Create(vec![spec]));
                }
                Err(e) => self.form_error(ui, e),
            }
        }
    }
    pub fn form_key_move(&mut self, ui: &AppWindow, index: i32, dx: f32, dy: f32, resize: bool) {
        if ui.get_form_mode() == 0 || ui.get_file_busy() {
            return;
        }
        let Some(f) = self
            .forms
            .records
            .values()
            .flatten()
            .nth(index as usize)
            .cloned()
        else {
            return;
        };
        if !f.authorable {
            return;
        }
        // The UI sends logical pixels. Scale them to PDF points so a keyboard
        // step stays visually consistent at every zoom level.
        let scale = self.viewport.zoom * 96. / 72.;
        let (dx, dy) = (dx / scale, dy / scale);
        let mut spec = f.spec;
        let mut r = spec.rect;
        if resize {
            r.right = (r.right + dx).max(r.left + 1.);
            r.bottom = (r.bottom + dy).max(r.top + 1.);
        } else {
            r.left += dx;
            r.right += dx;
            r.top += dy;
            r.bottom += dy;
        }
        spec.rect = r;
        if spec.validate().is_err() {
            return;
        }
        ui.set_form_draft_x(spec.rect.left * scale);
        ui.set_form_draft_y(spec.rect.top * scale);
        ui.set_form_draft_w((spec.rect.right - spec.rect.left) * scale);
        ui.set_form_draft_h((spec.rect.bottom - spec.rect.top) * scale);
        self.forms.pending = Some(PendingSelection {
            page: spec.page,
            name: spec.name.clone(),
            widget: Some(f.id.widget),
            id: Some(f.id),
            reveal: false,
            focus: false,
            handle_focus: Some(resize),
        });
        self.form_submit(ui, FormEdit::Update { id: f.id, spec });
    }
    pub fn form_drag(
        &mut self,
        ui: &AppWindow,
        index: i32,
        x: f32,
        y: f32,
        phase: i32,
        resize: bool,
    ) {
        if ui.get_form_mode() == 0 || ui.get_file_busy() {
            if phase == 0 && ui.get_form_mode() > 0 {
                self.form_select(ui, index);
            }
            return;
        }
        if phase == 0 {
            // Resolve the clicked field first so a deferred selection
            // (previous draft still committing) can never toggle it.
            let target = self
                .forms
                .records
                .values()
                .flatten()
                .nth(index as usize)
                .cloned();
            // A click that selects a field must never also drag it: only a
            // field that was already selected can be moved by this press.
            let was_selected = target
                .as_ref()
                .is_some_and(|f| self.forms.selected == Some(f.id));
            self.form_select(ui, index);
            // Clicking a checkbox or radio on the page toggles it directly.
            if !ui.get_file_busy()
                && let Some(f) = &target
                && self.forms.selected == Some(f.id)
                && f.editable
                && matches!(f.spec.kind, FieldKind::Checkbox | FieldKind::Radio)
            {
                let checked = f.value.text() == f.export_value;
                let text = if f.spec.kind == FieldKind::Checkbox && checked {
                    "Off".to_string()
                } else {
                    f.export_value.clone()
                };
                ui.set_form_checked(text != "Off");
                self.form_pending(f.spec.page, f.spec.name.clone(), Some(f.id.widget), false);
                self.form_submit(
                    ui,
                    FormEdit::SetValue {
                        id: f.id,
                        value: FormValue::Text(text),
                    },
                );
                return;
            }
            if was_selected
                && let Some(f) = self.selected_form()
                && f.authorable
                && target.as_ref().is_some_and(|t| t.id == f.id)
            {
                self.forms.drag = Some((f, x, y, resize));
            }
        }
        // A drag belongs to one field; events naming another field (or a
        // cancellation) end it without moving anything.
        if matches!(phase, 1..=3)
            && let Some((f, ..)) = &self.forms.drag
            && self
                .forms
                .records
                .values()
                .flatten()
                .nth(index as usize)
                .is_none_or(|t| t.id != f.id)
        {
            self.forms.drag = None;
            ui.set_form_draft_visible(false);
            return;
        }
        if phase == 3 {
            self.forms.drag = None;
        }
        if phase == 1
            && let Some((f, sx, sy, resize)) = &self.forms.drag
        {
            let p = self.viewport.layout.pages[f.spec.page];
            let scale = self.viewport.zoom * 96. / 72.;
            let (dx, dy) = ((x - *sx) / scale, (y - *sy) / scale);
            let mut r = f.spec.rect;
            if *resize {
                r.right += dx;
                r.bottom += dy;
            } else {
                r.left += dx;
                r.right += dx;
                r.top += dy;
                r.bottom += dy;
            }
            ui.set_form_draft_x(p.x + r.left * scale);
            ui.set_form_draft_y(p.y + r.top * scale);
            ui.set_form_draft_w((r.right - r.left).max(0.) * scale);
            ui.set_form_draft_h((r.bottom - r.top).max(0.) * scale);
            ui.set_form_draft_visible(true);
        }
        if matches!(phase, 2 | 3) {
            ui.set_form_draft_visible(false);
        }
        if phase == 2
            && let Some((f, sx, sy, resize)) = self.forms.drag.take()
        {
            let scale = self.viewport.zoom * 96. / 72.;
            let (dx, dy) = ((x - sx) / scale, (y - sy) / scale);
            if dx.abs() + dy.abs() < 1. {
                return;
            }
            let mut spec = f.spec;
            let r = &mut spec.rect;
            if resize {
                r.right += dx;
                r.bottom += dy;
            } else {
                r.left += dx;
                r.right += dx;
                r.top += dy;
                r.bottom += dy;
            }
            self.form_pending(spec.page, spec.name.clone(), None, false);
            self.form_submit(ui, FormEdit::Update { id: f.id, spec });
        }
    }
    pub(super) fn form_event(&mut self, ui: &AppWindow, event: &Event) -> bool {
        match event {
            Event::DetectionCacheCleared { files, error, .. } => {
                let locale = crate::i18n::locale_for_index(ui.get_form_locale());
                let message = if error.is_some() {
                    crate::i18n::cache_clear_failed(locale)
                } else {
                    crate::i18n::cache_cleared(locale, *files)
                };
                self.cache_message(ui, message);
                false
            }
            Event::SignatureInspected {
                document,
                operation,
                integrity,
            } if *document == self.document.document && *operation == self.editor.operation => {
                ui.set_file_busy(false);
                ui.set_file_message("".into());
                // Work a Forms event deferred while the check ran first, so the
                // selection and focus settle before the details dialog opens.
                self.apply_pending_selection(ui, None);
                self.apply_browser_focus_pending(ui);
                self.resume_pending_action(ui);
                self.show_signature_details(ui, integrity);
                true
            }
            Event::Signed {
                document,
                operation,
                path,
                integrity,
            } if *document == self.document.document && *operation == self.editor.operation => {
                ui.set_digital_signing(false);
                ui.set_digital_visible(false);
                ui.set_digital_status("".into());
                ui.set_digital_password("".into());
                ui.set_digital_certificate("".into());
                ui.set_digital_target("".into());
                ui.set_digital_reason("".into());
                ui.set_digital_location("".into());
                ui.set_digital_contact("".into());
                self.forms.certificate = None;
                self.forms.signed_target = None;
                self.forms.certificate_target = None;
                self.forms.certificate_pick_request = None;
                self.forms.target_pick_request = None;
                ui.set_file_busy(false);
                self.open(ui, path.clone());
                ui.set_file_message(
                    format!(
                        "Signature matches this PDF · {} · Certificate trust was not checked",
                        integrity.signer
                    )
                    .into(),
                );
                true
            }
            Event::DetectionProgress {
                document,
                operation,
                processed,
                total,
            } if *document == self.document.document && *operation == self.editor.operation => {
                let scope = self
                    .forms
                    .detection_scope
                    .as_deref()
                    .unwrap_or("selected pages");
                let message = format!("Scanning {scope}: {processed}/{total} pages.");
                ui.set_detection_status(
                    crate::i18n::status(
                        crate::i18n::locale_for_index(ui.get_form_locale()),
                        &message,
                    )
                    .into(),
                );
                false
            }
            Event::DetectionDone {
                document,
                operation,
                count,
                review_pages,
                cached_pages,
            } if *document == self.document.document && *operation == self.editor.operation => {
                ui.set_file_busy(false);
                ui.set_form_detecting(false);
                self.forms.review_pages = review_pages.iter().copied().collect();
                let scope = self
                    .forms
                    .detection_scope
                    .take()
                    .unwrap_or_else(|| "selected pages".into());
                let existing = self.forms.detection_existing;
                let scanned = self.forms.detection_pages.len().max(1);

                let cache_note = if *cached_pages >= scanned {
                    " Used saved results for all pages.".to_string()
                } else if *cached_pages > 0 {
                    format!(
                        " Used saved results for {} page{}.",
                        cached_pages,
                        if *cached_pages == 1 { "" } else { "s" }
                    )
                } else {
                    String::new()
                };
                let message = if *count == 0 {
                    if existing > 0 {
                        let amount = if self.forms.detection_existing_complete {
                            existing.to_string()
                        } else {
                            format!("at least {existing}")
                        };
                        format!(
                            "No new fields found on {scope}. {amount} existing {} kept. Draw one manually if needed.",
                            if existing == 1 {
                                "field is"
                            } else {
                                "fields are"
                            }
                        )
                    } else if scanned == 1 {
                        format!(
                            "No new fields found on {scope}. Draw one manually, or try scanning more pages."
                        )
                    } else {
                        format!(
                            "No new fields found on {scope}. Existing fields are kept; draw one manually if needed."
                        )
                    }
                } else {
                    let fields = if *count == 1 { "field" } else { "fields" };
                    let review = match review_pages.len() {
                        0 => String::new(),
                        1 => " 1 page needs review.".into(),
                        n => format!(" {n} pages need review."),
                    };
                    format!("Created {count} {fields} · {scope}.{review}")
                };
                let status = format!("{message}{cache_note}");
                ui.set_detection_status(status.clone().into());
                ui.set_form_status(
                    crate::i18n::status(
                        crate::i18n::locale_for_index(ui.get_form_locale()),
                        &status,
                    )
                    .into(),
                );
                if let Some(page) = review_pages.first() {
                    self.retry_form_page(*page);
                    self.navigate(ui, *page);
                    self.forms.wanted.clear();
                    // A review continuation that arrived during the scan
                    // takes precedence over a fresh queue-front review.
                    if self.forms.pending_action.is_none() {
                        self.forms.pending_action = Some("form-review".into());
                    }
                }
                // Detection clears busy without a FileDone. Resume a review
                // continuation that arrived while the scan was running.
                self.resume_pending_action(ui);
                true
            }
            Event::Changed { document, .. } if *document == self.document.document => {
                // Confirmed fields leave the review queue only after the engine
                // accepts the edit. Clear their catalog flags before the queue
                // is rebuilt, and do not restore a confirmed selection.
                match self.forms.confirmation.take() {
                    Some(Confirmation::InFlight(ids)) => {
                        for id in ids {
                            if let Some(field) = self.forms.browser.get_mut(&id) {
                                field.spec.review = false;
                            }
                            if self.forms.selected == Some(id) {
                                self.forms.selected = None;
                                ui.set_form_selected(false);
                            }
                        }
                    }
                    // A Chosen batch waits for its draft save. Keep it for
                    // the held confirm action.
                    other => self.forms.confirmation = other,
                }
                // A committed delete removes the fields from the checks and
                // the catalog at once. The fresh review scan supplies any
                // remaining fields, and a stale page cannot return to review.
                if let Some(deleted) = self.forms.deleting.take() {
                    // A pending selection can target a deleted field by id or
                    // by its shared name. Clear it before the page reloads, so a
                    // surviving radio sibling cannot take the selection. A
                    // new field can still be missing from the catalog, so also
                    // look in the loaded page records.
                    let pending_deleted = self.forms.pending.as_ref().is_some_and(|pending| {
                        if let Some(id) = pending.id {
                            return deleted.contains(&id);
                        }
                        deleted.iter().any(|id| {
                            self.forms
                                .browser
                                .get(id)
                                .or_else(|| {
                                    self.forms
                                        .records
                                        .values()
                                        .flatten()
                                        .find(|field| field.id == *id)
                                })
                                .is_some_and(|field| {
                                    field.spec.page == pending.page
                                        && field.spec.name == pending.name
                                })
                        })
                    });
                    self.forms
                        .browser_checked
                        .retain(|id| !deleted.contains(id));
                    for id in &deleted {
                        self.forms.browser.remove(id);
                    }
                    if self.forms.selected.is_some_and(|id| deleted.contains(&id)) {
                        self.forms.selected = None;
                        ui.set_form_selected(false);
                        self.forms.browser_focus_pending = None;
                    }
                    if pending_deleted {
                        self.forms.pending = None;
                        self.forms.pending_properties = None;
                    }
                }
                if self.forms.signature_pending {
                    self.forms.signature_pending = false;
                    ui.set_signature_visible(false);
                    self.signature_reset(ui);
                }
                let browser_target = self.forms.browser_pending.take();
                if browser_target.is_none()
                    && self.forms.pending.is_none()
                    && let Some(f) = self.selected_form()
                {
                    self.form_pending(f.spec.page, f.spec.name, Some(f.id.widget), false);
                }
                self.forms.records.clear();
                self.forms.wanted.clear();
                self.forms.failed_pages.clear();
                self.forms.selected = None;
                ui.set_form_selected(false);
                ui.set_form_value_preview("".into());
                ui.set_form_edit_focus_pending(false);
                // Keep the catalog as the merge base. A partial scan keeps
                // known fields from unloaded pages; a complete scan drops
                // removed ones. Its values are stale until a complete scan
                // supplies them.
                self.forms.browser_loaded = false;
                self.forms.browser_partial = false;
                self.forms.browser_truncated = false;
                self.forms.browser_unreadable = false;
                // Revision ids can return after undo. Force a fresh review
                // scan instead of reusing a request recorded for this id.
                self.forms.review_requested = None;
                self.rebuild_browser(ui);
                self.forms.last_surfaces.borrow_mut().clear();
                ui.set_form_surfaces(ModelRc::default());
                if let Some((id, rect)) = browser_target {
                    self.forms.pending = Some(PendingSelection {
                        page: id.page,
                        name: String::new(),
                        widget: None,
                        id: Some(id),
                        reveal: true,
                        focus: false,
                        handle_focus: None,
                    });
                    self.forms.wanted.clear();
                    self.form_zoom_to(ui, id.page, rect);
                    self.rebuild_browser(ui);
                }
                if self.forms.issues_shown {
                    // The list must show the new revision, so a field that is
                    // now fixed leaves the list at once.
                    self.forms.check_cancelled = false;
                    self.engine
                        .check_forms(self.document.document, self.editor.revision);
                    ui.set_form_checking(true);
                }
                true
            }
            Event::FormValues {
                document,
                revision,
                fields,
                complete,
                truncated,
            } if *document == self.document.document => {
                // The UI serializes requests, so this reply belongs to the
                // one exchange recorded here. Ignore any orphaned reply
                // instead of consuming another operation's pending target.
                if !self.forms.values_scan_active {
                    return true;
                }
                self.forms.values_scan_active = false;
                if *revision != self.editor.revision {
                    // An edit landed after the request. Ask again once for the
                    // new revision so the file never mixes revisions.
                    let mapping =
                        self.forms.field_map_save.is_some() || self.forms.field_map_load.is_some();
                    if mapping {
                        if !self.forms.field_map_stale {
                            self.forms.field_map_stale = true;
                            self.request_form_values();
                        } else {
                            self.forms.field_map_save = None;
                            self.forms.field_map_load = None;
                            self.form_error(
                                ui,
                                "The document changed while its field list was read. Try again.",
                            );
                        }
                    } else if !self.forms.values_stale {
                        self.forms.values_stale = true;
                        self.request_form_values();
                    } else {
                        self.forms.values_export = None;
                        self.forms.values_import = None;
                        self.form_error(
                            ui,
                            "The document changed while its values were read. Try again.",
                        );
                    }
                    return true;
                }
                self.forms.field_map_stale = false;
                self.forms.values_stale = false;
                self.forms.values_requested = false;
                self.forms.field_map_requested = false;
                if let Some(path) = self.forms.field_map_save.take() {
                    if *truncated {
                        self.form_error(
                            ui,
                            "The form has too many fields for one field list. Nothing was saved.",
                        );
                        return true;
                    }
                    if let Err(message) =
                        validate_export_destination(self.document.path.as_deref(), &path, "json")
                    {
                        self.form_error(ui, message);
                        return true;
                    }
                    let text = encode_field_map(fields);
                    let count = fields
                        .iter()
                        .filter(|field| layout_field(field) && field.spec.validate().is_ok())
                        .count();
                    let mut message = match write_export_atomic(&path, text.as_bytes()) {
                        Ok(()) => format!(
                            "Saved {} to {}.",
                            plural(count, "field", "fields"),
                            path.file_name().unwrap_or_default().to_string_lossy()
                        ),
                        Err(error) => {
                            self.form_error(
                                ui,
                                format!("Could not write {}: {error}", path.display()),
                            );
                            return true;
                        }
                    };
                    if count < fields.len() {
                        message.push_str(
                            " Password, multi-select, and unsupported fields are not saved.",
                        );
                    }
                    if !*complete {
                        message.push_str(" Some pages could not be read.");
                    }
                    self.form_error(ui, message);
                    return true;
                }
                if self.forms.field_map_load.is_some() {
                    if ui.get_file_busy() {
                        // Keep the layout until the current edit/save finishes;
                        // retry_deferred asks for fresh field records then.
                        self.forms.field_map_requested = false;
                        return true;
                    }
                    if *truncated || !*complete {
                        self.forms.field_map_load = None;
                        self.form_error(
                            ui,
                            "The whole form must be readable before a field list can be applied.",
                        );
                        return true;
                    }
                    if let Some(specs) = self.forms.field_map_load.take() {
                        self.apply_field_map(ui, specs, fields);
                        return true;
                    }
                }
                if let Some(path) = self.forms.values_export.take() {
                    if let Err(message) =
                        validate_export_destination(self.document.path.as_deref(), &path, "csv")
                    {
                        self.form_error(ui, message);
                        return true;
                    }
                    let rows = viewer_core::sheet::export_rows(fields);
                    let csv = viewer_core::sheet::export(fields);
                    if csv.len() > MAX_VALUES_FILE_BYTES as usize {
                        self.form_error(
                            ui,
                            "The values file is larger than the 4 MiB import limit; the destination was not changed.",
                        );
                        return true;
                    }
                    let mut message = match write_export_atomic(&path, csv.as_bytes()) {
                        Ok(()) => format!(
                            "Exported {} to {}.",
                            plural(rows, "value", "values"),
                            path.file_name().unwrap_or_default().to_string_lossy()
                        ),
                        Err(error) => {
                            self.form_error(
                                ui,
                                format!("Could not write {}: {error}", path.display()),
                            );
                            return true;
                        }
                    };
                    if !*complete {
                        message.push_str(" Some pages could not be read.");
                    }
                    if *truncated {
                        message.push_str(" The form has more fields than one file can hold.");
                    }
                    self.form_error(ui, message);
                } else if self.forms.values_import.is_some() {
                    if ui.get_file_busy() {
                        // Keep the file until the current edit/save finishes;
                        // retry_deferred asks for a fresh field list then.
                        return true;
                    }
                    let Some(text) = self.forms.values_import.take() else {
                        return true;
                    };
                    match viewer_core::sheet::import(fields, &text) {
                        Ok(plan) => {
                            self.form_error(ui, import_report(&plan, *truncated, *complete));
                            if !plan.values.is_empty() {
                                self.form_submit(ui, FormEdit::SetValues(plan.values));
                            }
                        }
                        Err(message) => self.form_error(ui, message),
                    }
                }
                true
            }
            Event::FormIssues {
                document,
                revision,
                issues,
                scanned,
                complete,
                truncated,
            } if *document == self.document.document => {
                if *revision != self.editor.revision {
                    // An edit landed after the request. A canceled check stops
                    // here; a closed check has nothing to retry.
                    if self.forms.check_cancelled {
                        self.forms.check_cancelled = false;
                        ui.set_form_checking(false);
                        return true;
                    }
                    if self.forms.check_action.is_some() || ui.get_form_checking() {
                        self.engine
                            .check_forms(self.document.document, self.editor.revision);
                    }
                    return true;
                }
                self.forms.check_cancelled = false;
                ui.set_form_checking(false);
                let check_owned_busy = self.forms.check_busy;
                self.forms.check_busy = false;
                if check_owned_busy {
                    ui.set_file_busy(false);
                }
                let held = self.forms.check_action.take();
                let mut problems = issues.clone();
                // Signing fills the selected signature field. It counts as
                // done for this check, and every other field must pass.
                // Signing fills the original signature field, so its issues count as
                // done for this check. Compare field identity because one field
                // may have several widget annotations.
                if held.as_deref() == Some("certificate-select")
                    && let Some(target) = self.forms.certificate_target
                {
                    problems.retain(|issue| issue.id.field != target.field);
                }
                if problems.is_empty() && held.is_some() && !*complete {
                    // The check could not read every page. Keep the save,
                    // print, or sign on hold and say why.
                    self.forms.issues.clear();
                    self.forms.issues_shown = true;
                    self.forms.check_action = held;
                    ui.set_form_issues(ModelRc::default());
                    ui.set_form_issue_focus(-1);
                    ui.set_form_check_action(
                        crate::i18n::action_label(
                            crate::i18n::locale_for_index(ui.get_form_locale()),
                            self.forms.check_action.as_deref(),
                        )
                        .into(),
                    );
                    ui.set_form_check_summary(
                        crate::i18n::status(
                            crate::i18n::locale_for_index(ui.get_form_locale()),
                            "The check could not read every page. The action is on hold. Continue only if you are sure.",
                        )
                        .into(),
                    );
                    self.open_form_panel(ui);
                    self.form_error(ui, "Some pages could not be read.");
                    ui.set_file_message("".into());
                    self.viewport.dirty = true;
                    // The check cleared busy without a FileDone. Resume a
                    // review continuation that arrived while it ran.
                    self.resume_pending_action(ui);
                    return true;
                }
                if problems.is_empty() {
                    self.forms.issues.clear();
                    self.forms.issues_shown = false;
                    ui.set_form_issues(ModelRc::default());
                    ui.set_form_issue_focus(-1);
                    ui.set_form_check_action("".into());
                    ui.set_form_check_summary(
                        crate::i18n::status(
                            crate::i18n::locale_for_index(ui.get_form_locale()),
                            &if *complete {
                                format!("The form is complete. Checked {scanned} pages.")
                            } else {
                                "No problems found on the pages that could be read.".to_string()
                            },
                        )
                        .into(),
                    );
                    ui.set_file_message("".into());
                    if let Some(action) = held {
                        self.forms.check_skipped = true;
                        self.action(ui, &action);
                        self.forms.check_skipped = false;
                    }
                    // The check cleared busy without a FileDone. Resume a
                    // review continuation that arrived while it ran.
                    self.resume_pending_action(ui);
                    return true;
                }
                self.forms.issues = problems;
                self.forms.issues_shown = true;
                self.forms.check_action = held;
                ui.set_file_message("".into());
                ui.set_form_check_action(
                    crate::i18n::action_label(
                        crate::i18n::locale_for_index(ui.get_form_locale()),
                        self.forms.check_action.as_deref(),
                    )
                    .into(),
                );
                // A gated save, print, or sign must show its problems even if
                // the reader started it with the form panel closed.
                if self.forms.check_action.is_some() {
                    self.open_form_panel(ui);
                }
                // Keep a panel the user closed closed; the list is there when
                // it is opened again.
                ui.set_form_issue_focus(-1);
                self.set_issue_rows(ui);
                ui.set_form_check_summary(
                    issue_summary(
                        crate::i18n::locale_for_index(ui.get_form_locale()),
                        &self.forms.issues,
                        *complete,
                        *truncated,
                    )
                    .into(),
                );
                self.viewport.dirty = true;
                // The check cleared busy without a FileDone. Resume a review
                // continuation that arrived while it ran.
                self.resume_pending_action(ui);
                true
            }
            Event::ReviewCount {
                document,
                revision,
                count,
                catalog,
                complete,
                truncated,
                pages,
            } if *document == self.document.document && *revision == self.editor.revision => {
                ui.set_form_review_count(*count as i32);
                ui.set_form_review_partial(!*complete);
                self.merge_browser_catalog(catalog, *complete && !*truncated, pages);
                self.forms.browser_loaded = true;
                self.forms.browser_partial = !*complete || *truncated;
                self.forms.browser_truncated = *truncated;
                self.forms.browser_unreadable = !*complete;
                self.rebuild_browser(ui);
                true
            }
            Event::Forms {
                document,
                revision,
                page,
                fields,
            } if *document == self.document.document
                && *revision == self.editor.revision
                && self.forms.wanted.contains(page) =>
            {
                // A successful response may still be in flight when an
                // earlier request for this page reports an error.
                self.forms.failed_pages.remove(page);
                self.forms.records.insert(*page, fields.clone());
                self.remember_values();
                if !self.forms.browser_loaded {
                    self.rebuild_browser(ui);
                }
                // Opening Form on a page with no fields starts detection for
                // that page once its (empty) field list is known.
                if self.forms.auto_detect_page == Some(*page) {
                    self.forms.auto_detect_page = None;
                    if fields.is_empty()
                        && ui.get_form_mode() > 0
                        && !ui.get_file_busy()
                        && ui.get_can_copy()
                        && ui.get_can_edit_forms()
                    {
                        self.start_detection_pages(ui, vec![*page], format!("page {}", page + 1));
                    }
                }
                self.apply_pending_selection(ui, Some(*page));
                if self.forms.browser_truncated {
                    self.set_review_controls(ui);
                }
                self.form_overlays(ui);
                if self.forms.pending.is_none()
                    && let Some(spec) = self.forms.pending_properties.take()
                    && let Some(f) = self.selected_form()
                {
                    self.form_pending(f.spec.page, f.spec.name, Some(f.id.widget), false);
                    self.form_submit(ui, FormEdit::Update { id: f.id, spec });
                    return true;
                }
                if self.forms.pending.is_none()
                    && let Some(unload) = self.forms.close_after_commit.take()
                    && self.request_close_kind(ui, unload)
                {
                    self.resume_window_close();
                }
                if self.forms.pending.is_none()
                    && let Some(path) = self.forms.open_after_commit.take()
                {
                    self.request_open(ui, path);
                }
                self.apply_browser_focus_pending(ui);
                // A review action can run after an edit on any page. The
                // action itself moves to the queue front, so waiting for the
                // front page here would leave the queue stuck.
                self.resume_pending_action(ui);
                true
            }
            Event::FileDone { document, .. } if *document == self.document.document => {
                // The file operation cleared busy after a Forms event may have
                // left the browser selection, focus, or review action waiting.
                self.apply_pending_selection(ui, None);
                self.apply_browser_focus_pending(ui);
                self.resume_pending_action(ui);
                false
            }
            Event::FileError {
                document, message, ..
            } if *document == self.document.document => {
                // A save or page read can fail after the browser row rebuilt.
                // Keep its focus request so the list takes keyboard focus back
                // instead of leaving the reader outside it.
                let browser_focus = self.forms.browser_focus_pending.take();
                let was_signing = ui.get_digital_signing();
                let was_signature_pending = std::mem::take(&mut self.forms.signature_pending);
                ui.set_form_detecting(false);
                ui.set_digital_signing(false);
                ui.set_form_checking(false);
                ui.set_form_check_action("".into());
                self.forms.check_action = None;
                self.forms.check_busy = false;
                self.forms.check_cancelled = false;
                self.forms.check_skipped = false;
                self.forms.values_requested = false;
                self.forms.field_map_requested = false;
                self.forms.pending_action = None;
                self.forms.confirmation = None;
                self.forms.pending = None;
                self.forms.browser_pending = None;
                self.forms.pending_properties = None;
                // A rejected delete keeps its checks and selected field for a
                // retry, because the document did not change.
                self.forms.deleting = None;
                self.forms.close_after_commit = None;
                self.forms.open_after_commit = None;
                self.forms.navigation = None;
                // Restore controls after a rejected toggle or choice operation.
                if let Some(index) = self
                    .forms
                    .records
                    .values()
                    .flatten()
                    .position(|f| Some(f.id) == self.forms.selected && !f.spec.kind.is_text())
                {
                    self.form_select_inner(ui, index as i32, false, false);
                }
                if ui.get_file_busy() {
                    // Keep the request for the next event that clears busy.
                    self.forms.browser_focus_pending = browser_focus;
                } else {
                    self.restore_browser_focus_after_failure(ui, browser_focus);
                }
                if was_signing && ui.get_digital_visible() {
                    let locale = crate::i18n::locale_for_index(ui.get_form_locale());
                    ui.set_digital_status(crate::i18n::status(locale, message).into());
                    ui.invoke_focus_digital_password();
                } else if was_signature_pending && ui.get_signature_visible() {
                    let locale = crate::i18n::locale_for_index(ui.get_form_locale());
                    ui.set_signature_status(crate::i18n::status(locale, message).into());
                } else if self.forms.detection_scope.take().is_some() {
                    ui.set_detection_status(message.as_str().into());
                    ui.set_form_status(
                        crate::i18n::status(
                            crate::i18n::locale_for_index(ui.get_form_locale()),
                            message,
                        )
                        .into(),
                    );
                } else if !ui.get_page_tools_visible() && ui.get_form_mode() > 0 {
                    self.form_error(ui, message.clone());
                }
                false
            }
            Event::ReaderError {
                document,
                operation,
                page,
                message,
            } if *document == self.document.document && *operation == "forms" => {
                // A failed form page read is a ReaderError, not a FileError.
                // Drop only continuations whose own target was this page.
                let review_failed = self.forms.pending_action.as_deref() == Some("form-review")
                    && page.is_some()
                    && self.forms.review_pages.front().copied() == *page;
                if let Some(failed_page) = *page {
                    if self.forms.review_pages.front() == Some(&failed_page) {
                        self.forms.review_pages.pop_front();
                    }
                    if review_failed {
                        self.forms.wanted.retain(|wanted| *wanted != failed_page);
                    }
                }
                let focus = self
                    .forms
                    .browser_focus_pending
                    .filter(|id| Some(id.page) == *page);
                if focus.is_some() {
                    self.forms.browser_focus_pending = None;
                }
                let pending_failed =
                    self.forms.pending.as_ref().map(|pending| pending.page) == *page;
                if pending_failed {
                    self.forms.pending = None;
                }
                if self
                    .forms
                    .browser_pending
                    .as_ref()
                    .is_some_and(|(id, _)| Some(id.page) == *page)
                {
                    self.forms.browser_pending = None;
                }
                if self
                    .forms
                    .pending_properties
                    .as_ref()
                    .is_some_and(|spec| Some(spec.page) == *page)
                {
                    self.forms.pending_properties = None;
                }
                let navigation_failed = self
                    .forms
                    .navigation
                    .is_some_and(|(_, target, _, _)| Some(target) == *page);
                if navigation_failed {
                    self.forms.navigation = None;
                }
                let page_action_failed = (navigation_failed
                    && self
                        .forms
                        .pending_action
                        .as_deref()
                        .is_some_and(holds_navigation_target))
                    || review_failed;
                if page_action_failed {
                    self.forms.pending_action = None;
                }
                if let Some(failed_page) = *page {
                    self.forms.failed_pages_epoch =
                        Some((self.document.document, self.editor.revision));
                    self.forms.failed_pages.insert(failed_page);
                }
                if ui.get_file_busy() {
                    if focus.is_some() {
                        self.forms.browser_focus_pending = focus;
                    }
                } else {
                    self.restore_browser_focus_after_failure(ui, focus);
                }
                self.set_review_controls(ui);
                self.form_error(ui, message.clone());
                review_failed
            }
            _ => false,
        }
    }
    /// Rebuild a debounced field search once its pause has passed. The
    /// application tick calls this; the query text is already up to date.
    pub(super) fn form_search_tick(&mut self, ui: &AppWindow) {
        if !self
            .forms
            .search_deadline
            .is_some_and(|deadline| Instant::now() >= deadline)
        {
            return;
        }
        self.forms.search_deadline = None;
        if ui.get_form_mode() > 0 {
            self.rebuild_browser(ui);
        }
    }
    pub(super) fn form_refresh(&mut self, ui: &AppWindow, pages: &[usize]) {
        if ui.get_form_mode() == 0 {
            return;
        }
        let page_count = ui.get_page_count().max(0) as usize;
        let epoch = (self.document.document, self.editor.revision);
        if self.forms.failed_pages_epoch != Some(epoch) {
            self.forms.failed_pages.clear();
            self.forms.failed_pages_epoch = Some(epoch);
        }
        self.clear_out_of_range_navigation(page_count);
        // One full-document count per revision; the engine answers asynchronously.
        let request = (self.document.document, self.editor.revision);
        if self.forms.review_requested != Some(request) {
            self.forms.review_requested = Some(request);
            self.engine.review_count(request.0, request.1);
        }
        if let Some((_, target, _, _)) = self.forms.navigation
            && self.forms.failed_pages.contains(&target)
        {
            self.forms.navigation = None;
            if self
                .forms
                .pending_action
                .as_deref()
                .is_some_and(|action| holds_navigation_target(action) || action == "form-review")
            {
                self.forms.pending_action = None;
            }
        }
        while self
            .forms
            .review_pages
            .front()
            .is_some_and(|page| *page >= page_count || self.forms.failed_pages.contains(page))
        {
            self.forms.review_pages.pop_front();
            if self.forms.pending_action.as_deref() == Some("form-review") {
                self.forms.pending_action = None;
                self.forms.navigation = None;
            }
        }
        let pending_page = self.forms.pending.as_ref().map(|pending| pending.page);
        let selected_page = self.forms.selected.map(|id| id.page);
        let mut wanted = pages
            .iter()
            .copied()
            .take(MAX_ACTIVE_FORM_PAGES)
            .collect::<Vec<_>>();
        // The active layout, a pending browser target, the review page, and a
        // waiting navigation target can be four different pages. The engine
        // budget has a spare slot for each extra, so request them first
        // without evicting an active page.
        let mut extra = Vec::new();
        if let Some(page) = self.pending_navigation_page(page_count)
            && !self.forms.failed_pages.contains(&page)
        {
            extra.push(page);
        }
        if let Some(page) = pending_page
            && !self.forms.failed_pages.contains(&page)
        {
            extra.push(page);
        }
        if let Some(front) = self.forms.review_pages.front().copied()
            && !self.forms.failed_pages.contains(&front)
        {
            extra.push(front);
        }
        for page in extra {
            if let Some(index) = wanted.iter().position(|candidate| *candidate == page) {
                wanted.remove(index);
            }
            wanted.insert(0, page);
        }
        wanted.truncate(pdf_engine::MAX_FORM_PAGES);
        debug_assert!(wanted.len() <= pdf_engine::MAX_FORM_PAGES);
        if wanted != self.forms.wanted {
            self.remember_values();
            self.forms
                .records
                .retain(|p, _| wanted.contains(p) || Some(*p) == selected_page);
            self.forms.wanted = wanted.clone();
            // `wanted` tracks intent, while persistent read failures are
            // retried only after retry_form_page clears their marker. Send an
            // empty request too so it cancels queued reads for pages that are
            // no longer wanted.
            let request = requestable_form_pages(&wanted, &self.forms.failed_pages);
            self.engine
                .form_pages(self.document.document, self.editor.revision, request);
        }
        // Truncated catalogs derive batch controls from loaded page records.
        // Refresh them after records are evicted as well as after they arrive.
        self.set_review_controls(ui);
        self.form_overlays(ui);
    }
    fn fit_form_page(&mut self, ui: &AppWindow) {
        if self.viewport.sizes.is_empty() || !ui.get_ready() {
            return;
        }
        self.viewport.fit_width = true;
        self.viewport.last_view_width = ui.get_view_width();
        ui.set_fit_page(false);
        if let Some(zoom) = self.viewport.compute_zoom(ui, "fit-width")
            && (zoom - self.viewport.zoom).abs() > 0.001
        {
            self.viewport.apply_zoom(
                ui,
                zoom,
                ui.get_view_width() / 2.0,
                ui.get_view_height() / 2.0,
            );
        }
    }

    pub fn form_draft_preview(&self, ui: &AppWindow) {
        let Some(id) = self.forms.selected else {
            return;
        };
        let draft = ui.get_form_value().trim().to_string();
        let blank = draft.is_empty();
        let copy = crate::i18n::text(crate::i18n::locale_for_index(ui.get_form_locale()));
        let value = if blank {
            copy.field_blank.to_string()
        } else if ui.get_form_password() {
            copy.field_hidden.to_string()
        } else {
            short_text(&draft)
        };
        let mut rows = ui.get_form_browser_rows().iter().collect::<Vec<_>>();
        let mut changed = false;
        for row in &mut rows {
            if row.kind == 1
                && row.field == id.field
                && row.widget == id.widget
                && row.page == id.page as i32
            {
                row.value = value.clone().into();
                row.blank = blank;
                changed = true;
            }
        }
        if changed {
            ui.set_form_browser_rows(ModelRc::new(VecModel::from(rows)));
            let mut visible = ui
                .get_form_browser_visible_rows()
                .iter()
                .collect::<Vec<_>>();
            let mut visible_changed = false;
            for row in &mut visible {
                if row.kind == 1
                    && row.field == id.field
                    && row.widget == id.widget
                    && row.page == id.page as i32
                {
                    row.value = value.clone().into();
                    row.blank = blank;
                    visible_changed = true;
                }
            }
            if visible_changed {
                ui.set_form_browser_visible_rows(ModelRc::new(VecModel::from(visible)));
            }
            update_browser_window(ui);
        }
    }

    fn form_overlays(&self, ui: &AppWindow) {
        let scale = self.viewport.zoom * 96. / 72.;
        // The page editor is positioned from these values. It lives outside
        // the repeated overlay model, so loading more pages never recreates
        // it and cannot scroll the document back to it.
        let selected = self.forms.selected.and_then(|id| {
            self.forms
                .records
                .values()
                .flatten()
                .enumerate()
                .find(|(_, f)| f.id == id)
                .and_then(|(index, f)| {
                    // In single or facing view, other pages have a zero-size
                    // entry. The field is not on screen, so it has no editor.
                    let p = self
                        .viewport
                        .layout
                        .pages
                        .get(f.spec.page)
                        .filter(|p| p.width > 0.0)?;
                    let r = f.spec.rect;
                    Some((
                        index as i32,
                        p.x + r.left * scale,
                        p.y + r.top * scale,
                        (r.right - r.left) * scale,
                        (r.bottom - r.top) * scale,
                    ))
                })
        });
        if selected.is_none() && ui.get_form_edit_focus_pending() {
            // The selected field left the layout (view mode or page change).
            // Drop a focus request that cannot be used now; a later restore
            // must not take focus.
            ui.set_form_edit_focus_pending(false);
        }
        ui.set_form_edit_index(selected.map_or(-1, |s| s.0));
        ui.set_form_edit_x(selected.map_or(0., |s| s.1));
        ui.set_form_edit_y(selected.map_or(0., |s| s.2));
        ui.set_form_edit_w(selected.map_or(0., |s| s.3));
        ui.set_form_edit_h(selected.map_or(0., |s| s.4));
        let copy = crate::i18n::text(crate::i18n::locale_for_index(ui.get_form_locale()));
        let surfaces = self
            .forms
            .records
            .values()
            .flatten()
            .enumerate()
            .filter_map(|(i, f)| {
                let p = self
                    .viewport
                    .layout
                    .pages
                    .get(f.spec.page)
                    .filter(|p| p.width > 0.0)?;
                let r = f.spec.rect;
                Some(FormSurface {
                    index: i as i32,
                    x: p.x + r.left * scale,
                    y: p.y + r.top * scale,
                    w: (r.right - r.left) * scale,
                    h: (r.bottom - r.top) * scale,
                    label: field_label(&f.spec.label, &f.spec.name, copy.field_fallback.as_str())
                        .into(),
                    selected: Some(f.id) == self.forms.selected,
                    review: f.spec.review,
                    locked: !f.editable,
                    kind: kind_index(f.spec.kind),
                })
            })
            .collect::<Vec<_>>();
        if *self.forms.last_surfaces.borrow() == surfaces {
            return;
        }
        *self.forms.last_surfaces.borrow_mut() = surfaces.clone();
        ui.set_form_surfaces(ModelRc::new(VecModel::from(surfaces)));
    }
    fn start_form_detection(&mut self, ui: &AppWindow) {
        let count = self.viewport.sizes.len();
        let scan_scope = ui.get_form_scan_scope();
        let pages = match scan_scope {
            0 => Ok(vec![
                self.viewport.current_page.min(count.saturating_sub(1)),
            ]),
            1 => viewer_core::parse_pages(ui.get_form_scan_pages().as_str(), count),
            _ => Ok((0..count).collect()),
        };
        let pages = match pages {
            Ok(p) if scan_scope != 1 || p.len() <= 100 => p,
            Ok(_) => {
                self.detection_error(ui, "Choose up to 100 pages at a time.");
                return;
            }
            Err(e) => {
                self.detection_error(ui, e);
                return;
            }
        };
        let scope = match scan_scope {
            0 => format!("page {}", pages[0] + 1),
            1 if pages.len() == 1 => format!("page {}", pages[0] + 1),
            1 => format!("pages {}", super::editing::page_ranges(&pages)),
            _ => "whole document".into(),
        };
        self.start_detection_pages(ui, pages, scope);
    }
    fn start_detection_pages(&mut self, ui: &AppWindow, pages: Vec<usize>, scope: String) {
        if pages.is_empty() {
            return;
        }
        // Remember the scope and the fields we already know about. Detection
        // never recreates existing fields, so a zero result with existing
        // fields needs to say that instead of just "0 fields".
        let language =
            crate::i18n::ocr_language(crate::i18n::locale_for_index(ui.get_form_locale()));
        self.forms.detection_pages = pages.clone();
        self.forms.detection_existing = pages
            .iter()
            .filter_map(|p| self.forms.records.get(p))
            .map(Vec::len)
            .sum();
        self.forms.detection_existing_complete =
            pages.iter().all(|p| self.forms.records.contains_key(p));
        if !ui.get_can_copy() || !ui.get_can_edit_forms() {
            self.detection_error(
                ui,
                "This PDF does not permit recognition and creation of fields.",
            );
            return;
        }
        if self.form_commit(ui) {
            if ui.get_file_busy() {
                self.forms.pending_action = Some("form-detect".into());
            } else {
                self.forms.pending_action = None;
                ui.set_detection_status("".into());
            }
            return;
        }
        self.editor.operation += 1;
        let accepted = self.engine.detect_fields_in(
            self.document.document,
            self.editor.revision,
            self.editor.operation,
            self.viewport.generation + 1,
            pages.clone(),
            language,
        );
        if accepted {
            self.forms.detection_language = language.to_string();
            ui.set_file_busy(true);
            ui.set_form_detecting(true);
            let message = format!("Scanning {scope} locally…");
            let localized = crate::i18n::status(
                crate::i18n::locale_for_index(ui.get_form_locale()),
                &message,
            );
            ui.set_detection_status(localized.clone().into());
            ui.set_form_status(localized.into());
            self.forms.detection_scope = Some(scope);
        } else {
            self.detection_error(ui, "Another operation is running. Try again.");
        }
    }
}

/// Resolve a page point to a field. A point inside a field wins over padding.
/// Later surfaces paint on top, so the last containing rectangle wins.
fn form_surface_at(surfaces: impl IntoIterator<Item = FormSurface>, x: f32, y: f32) -> Option<i32> {
    let mut inside = None;
    let mut padded = None;
    let mut padded_distance = f32::MAX;
    for field in surfaces {
        let left = field.x;
        let top = field.y;
        let right = field.x + field.w;
        let bottom = field.y + field.h;
        if x >= left && x <= right && y >= top && y <= bottom {
            inside = Some(field.index);
            continue;
        }
        if x >= left - 4.0 && x <= right + 4.0 && y >= top - 4.0 && y <= bottom + 4.0 {
            let cx = (left + right) * 0.5;
            let cy = (top + bottom) * 0.5;
            let distance = (x - cx).hypot(y - cy);
            if distance < padded_distance {
                padded_distance = distance;
                padded = Some(field.index);
            }
        }
    }
    inside.or(padded)
}

#[cfg(test)]
mod field_map_tests {
    use super::*;

    fn surface(index: i32, x: f32, y: f32, w: f32, h: f32) -> FormSurface {
        FormSurface {
            index,
            x,
            y,
            w,
            h,
            label: "".into(),
            selected: false,
            review: false,
            locked: false,
            kind: 0,
        }
    }

    #[test]
    fn form_surface_at_prefers_the_topmost_containing_field() {
        let fields = [
            surface(0, 40.0, 40.0, 100.0, 20.0),
            surface(1, 80.0, 40.0, 100.0, 20.0),
        ];
        assert_eq!(form_surface_at(fields.clone(), 90.0, 50.0), Some(1));
        assert_eq!(form_surface_at(fields, 50.0, 50.0), Some(0));
    }

    #[test]
    fn form_surface_at_keeps_an_interior_click_off_a_neighbours_padding() {
        let fields = [
            surface(0, 40.0, 40.0, 80.0, 20.0),
            surface(1, 122.0, 40.0, 16.0, 16.0),
        ];
        // Two pixels inside the text field, and inside the checkbox padding.
        assert_eq!(form_surface_at(fields, 118.0, 48.0), Some(0));
    }

    #[test]
    fn export_destination_cannot_replace_the_open_pdf_or_use_the_wrong_type() {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "pdfree-export-destination-{}-{stamp}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let open_pdf = dir.join("open.pdf");
        std::fs::write(&open_pdf, b"pdf").unwrap();
        let alias = dir.join(".").join("open.pdf");
        let csv = dir.join("values.csv");
        let json = dir.join("fields.json");
        let hard_link = dir.join("alias.csv");

        assert!(validate_export_destination(Some(&open_pdf), &open_pdf, "csv").is_err());
        assert!(validate_export_destination(Some(&open_pdf), &alias, "json").is_err());
        assert!(validate_export_destination(Some(&open_pdf), &json, "csv").is_err());
        assert!(validate_export_destination(Some(&open_pdf), &csv, "csv").is_ok());
        if std::fs::hard_link(&open_pdf, &hard_link).is_ok() {
            assert!(validate_export_destination(Some(&open_pdf), &hard_link, "csv").is_err());
        }

        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn import_report_names_fields_that_cannot_be_filled() {
        let plan = viewer_core::SheetImport {
            values: Vec::new(),
            unmatched: Vec::new(),
            blocked: vec![viewer_core::sheet::SheetProblem {
                line: 2,
                detail: "page 1 · Secret: the field is a password".into(),
            }],
            invalid: Vec::new(),
        };
        let text = import_report(&plan, false, true);
        assert!(text.contains("1 field cannot be filled"), "{text}");
        assert!(
            text.contains("line 2: page 1 · Secret: the field is a password"),
            "{text}"
        );
        assert!(!text.contains("did not match"), "{text}");
    }

    fn review_spec(label: &str, kind: FieldKind) -> FieldSpec {
        FieldSpec {
            page: 0,
            name: "field".into(),
            label: label.into(),
            kind,
            rect: TextRect {
                left: 0.,
                top: 0.,
                right: 100.,
                bottom: 20.,
            },
            required: false,
            read_only: false,
            options: vec![],
            group: String::new(),
            review: true,
            date_format: "YYYY-MM-DD".into(),
            number_format: "1,234.56".into(),
            currency: String::new(),
            decimals: 2,
        }
    }

    #[test]
    fn search_folds_case_and_accents() {
        assert_eq!(fold_text("Número de teléfono"), "numero de telefono");
        assert_eq!(fold_text("NÚMERO"), "numero");
        assert_eq!(fold_text("Numero\u{0301}"), "numero");
        assert_eq!(fold_text("\u{0218}tefan"), "\u{0219}tefan");
        assert_ne!(fold_text("stefan"), fold_text("\u{0218}tefan"));
        assert_eq!(fold_text("Ærø Ø"), "aero o");
        assert_eq!(fold_text("Straße"), "strasse");
    }

    #[test]
    fn review_navigation_uses_document_order_from_a_page_outside_the_queue() {
        assert_eq!(adjacent_review_page(&[2, 4], 1, false), Some(2));
        assert_eq!(adjacent_review_page(&[2, 4], 1, true), Some(4));
        assert_eq!(adjacent_review_page(&[2, 4], 3, false), Some(4));
        assert_eq!(adjacent_review_page(&[2, 4], 3, true), Some(2));
        assert_eq!(adjacent_review_page(&[2, 4], 5, false), Some(2));
        assert_eq!(adjacent_review_page(&[2, 4], 5, true), Some(4));
        assert_eq!(adjacent_review_page(&[2, 4], 2, false), Some(4));
        assert_eq!(adjacent_review_page(&[], 1, false), None);
    }

    #[test]
    fn review_suggestions_follow_whole_caption_words() {
        assert_eq!(
            suggested_kind(
                &review_spec("Date of birth", FieldKind::Text),
                viewer_core::Locale::EnUs
            ),
            Some(FieldKind::Date)
        );
        assert_eq!(
            suggested_kind(
                &review_spec("Signature of Member", FieldKind::Text),
                viewer_core::Locale::EnUs
            ),
            Some(FieldKind::VisualSignature)
        );
        assert_eq!(
            suggested_kind(
                &review_spec("Total amount due", FieldKind::Multiline),
                viewer_core::Locale::EnUs
            ),
            Some(FieldKind::Number)
        );
        // "Update" contains "date", but it is not the word "date".
        assert_eq!(
            suggested_kind(
                &review_spec("Update notes", FieldKind::Text),
                viewer_core::Locale::EnUs
            ),
            None
        );
        // Identifiers are not amounts, even though they contain "number".
        assert_eq!(
            suggested_kind(
                &review_spec("Phone number", FieldKind::Text),
                viewer_core::Locale::EnUs
            ),
            None
        );
        assert_eq!(
            suggested_kind(
                &review_spec("Account number", FieldKind::Text),
                viewer_core::Locale::EnUs
            ),
            None
        );
        // Only a reviewed plain text field gets a hint.
        assert_eq!(
            suggested_kind(
                &review_spec("Date", FieldKind::Date),
                viewer_core::Locale::EnUs
            ),
            None
        );
        let mut confirmed = review_spec("Date", FieldKind::Text);
        confirmed.review = false;
        assert_eq!(suggested_kind(&confirmed, viewer_core::Locale::EnUs), None);
        // Spanish captions use the same suggestion rules when the panel is
        // Spanish.
        assert_eq!(
            suggested_kind(
                &review_spec("Fecha de nacimiento", FieldKind::Text),
                viewer_core::Locale::EsEs
            ),
            Some(FieldKind::Date)
        );
        // "Lugar de nacimiento" is a place, not a date.
        assert_eq!(
            suggested_kind(
                &review_spec("Lugar de nacimiento", FieldKind::Text),
                viewer_core::Locale::EsEs
            ),
            None
        );
        assert_eq!(
            suggested_kind(
                &review_spec("Fecha de nacimiento", FieldKind::Text),
                viewer_core::Locale::EnUs
            ),
            None
        );
        assert_eq!(
            suggested_kind(
                &review_spec("Firma del socio", FieldKind::Text),
                viewer_core::Locale::EsEs
            ),
            Some(FieldKind::VisualSignature)
        );
        assert_eq!(
            suggested_kind(
                &review_spec("Importe total", FieldKind::Text),
                viewer_core::Locale::EsEs
            ),
            Some(FieldKind::Number)
        );
    }

    #[test]
    fn type_filter_matches_one_kind_and_both_signature_kinds() {
        assert!(kind_matches_filter(FieldKind::Text, 0));
        for (i, kind) in FieldKind::ALL.iter().enumerate() {
            let filter = i as i32 + 1;
            assert!(kind_matches_filter(*kind, filter));
            for other in FieldKind::ALL.iter().filter(|other| *other != kind) {
                assert!(!kind_matches_filter(*other, filter));
            }
        }
        assert!(kind_matches_filter(
            FieldKind::VisualSignature,
            KIND_FILTER_SIGNATURES
        ));
        assert!(kind_matches_filter(
            FieldKind::DigitalSignature,
            KIND_FILTER_SIGNATURES
        ));
        assert!(!kind_matches_filter(
            FieldKind::Text,
            KIND_FILTER_SIGNATURES
        ));
        assert!(!kind_matches_filter(FieldKind::Text, 99));
    }

    #[test]
    fn browser_values_stay_short_and_single_line() {
        assert_eq!(
            short_text(
                " one
  two "
            ),
            "one two"
        );
        let short = short_text(&"a".repeat(40));
        assert_eq!(short.chars().count(), 29);
        assert!(short.ends_with('…'));
    }

    #[test]
    fn partial_catalog_merge_keeps_known_fields_missing_from_the_scan() {
        let field = |id: FieldRef, name: &str, value: &str| FormField {
            id,
            spec: FieldSpec {
                page: id.page,
                name: name.into(),
                label: name.into(),
                kind: FieldKind::Text,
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
            },
            value: FormValue::Text(value.into()),
            export_values: vec![],
            export_value: String::new(),
            editable: true,
            signable: false,
            signed: false,
            authorable: false,
            reason: String::new(),
            detection: None,
            password: false,
            multi_select: false,
        };
        let evicted = FieldRef {
            field: 1,
            widget: 1,
            page: 0,
        };
        let scanned = FieldRef {
            field: 2,
            widget: 2,
            page: 1,
        };
        let known = BTreeMap::from([
            (evicted, field(evicted, "kept", "Preserved")),
            (scanned, field(scanned, "scanned", "Old value")),
        ]);
        let scan = vec![field(scanned, "scanned", "New scan value")];

        let partial = merge_catalog(known.clone(), &scan, false, &[1]);
        assert_eq!(partial.len(), 2, "a partial scan keeps known fields");
        assert_eq!(partial[&evicted].value.text(), "Preserved");
        assert_eq!(
            partial[&scanned].value.text(),
            "New scan value",
            "a scanned page value wins over the review scan"
        );

        let complete = merge_catalog(known.clone(), &scan, true, &[1]);
        assert_eq!(complete.len(), 1, "a complete scan drops removed fields");
        assert!(!complete.contains_key(&evicted));
        assert_eq!(complete[&scanned].value.text(), "New scan value");

        let partial_fresh = merge_catalog(known.clone(), &scan, false, &[1]);
        assert_eq!(
            partial_fresh.len(),
            2,
            "a partial scan keeps the missing field"
        );
        assert_eq!(partial_fresh[&evicted].value.text(), "Preserved");
        assert_eq!(
            partial_fresh[&scanned].value.text(),
            "New scan value",
            "a partial scan of a new revision supplies the value it reads"
        );

        let fresh = merge_catalog(known, &scan, true, &[1]);
        assert_eq!(
            fresh[&scanned].value.text(),
            "New scan value",
            "the first scan of a new revision supplies the value"
        );
    }

    #[test]
    fn empty_filter_treats_an_answered_radio_group_as_filled() {
        let radio = |label: &str, value: &str, group: &str| FormField {
            id: FieldRef {
                field: 1,
                widget: 1,
                page: 0,
            },
            spec: FieldSpec {
                page: 0,
                name: group.into(),
                label: label.into(),
                kind: FieldKind::Radio,
                rect: TextRect {
                    left: 20.,
                    top: 20.,
                    right: 36.,
                    bottom: 36.,
                },
                required: false,
                read_only: false,
                options: vec![],
                group: group.into(),
                review: false,
                date_format: "YYYY-MM-DD".into(),
                number_format: "1,234.56".into(),
                currency: String::new(),
                decimals: 2,
            },
            value: FormValue::Text(value.into()),
            export_values: vec![label.into()],
            export_value: label.into(),
            editable: true,
            signable: false,
            signed: false,
            authorable: false,
            reason: String::new(),
            detection: None,
            password: false,
            multi_select: false,
        };
        let yes = radio("Yes", "Yes", "choice");
        let no = radio("No", "Off", "choice");
        let mut far = radio("Maybe", "Off", "choice");
        far.spec.page = 1;
        let other = radio("Other", "Off", "other");
        let answered =
            answered_radio_groups(&[yes.clone(), no.clone(), far.clone(), other.clone()]);
        assert!(!blank_for_empty_filter(&yes, &answered));
        assert!(
            !blank_for_empty_filter(&no, &answered),
            "an unchosen member of an answered group is not a separate blank field"
        );
        assert!(
            !blank_for_empty_filter(&far, &answered),
            "a group stays filled across pages"
        );
        assert!(
            blank_for_empty_filter(&other, &answered),
            "an unanswered group is still blank"
        );

        let unanswered = answered_radio_groups(&[no.clone(), far.clone(), other.clone()]);
        assert!(blank_for_empty_filter(&no, &unanswered));
        assert!(blank_for_empty_filter(&far, &unanswered));
        assert!(blank_for_empty_filter(&other, &unanswered));

        let mut text = yes;
        text.spec.kind = FieldKind::Text;
        text.spec.group.clear();
        text.value = FormValue::Text("  ".into());
        assert!(
            blank_for_empty_filter(&text, &answered),
            "the radio rule must not change a blank text field"
        );
    }

    #[test]
    fn password_browser_values_are_hidden() {
        let copy = crate::i18n::text(viewer_core::Locale::EnUs);
        let field = FormField {
            id: FieldRef {
                field: 1,
                widget: 1,
                page: 0,
            },
            spec: FieldSpec {
                page: 0,
                name: "secret".into(),
                label: "Secret".into(),
                kind: FieldKind::Text,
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
            },
            value: FormValue::Text("secret value".into()),
            export_values: vec![],
            export_value: String::new(),
            editable: true,
            signable: false,
            signed: false,
            authorable: false,
            reason: String::new(),
            detection: None,
            password: true,
            multi_select: false,
        };
        assert_eq!(browser_value(&copy, &field), ("Hidden".into(), false));
        let mut blank = field;
        blank.value = FormValue::Text(String::new());
        assert_eq!(browser_value(&copy, &blank), ("Blank".into(), true));
    }

    #[test]
    fn saved_field_maps_keep_local_format_metadata() {
        let field = FormField {
            id: FieldRef {
                field: 1,
                widget: 1,
                page: 0,
            },
            spec: FieldSpec {
                page: 0,
                name: "total".into(),
                label: "Total".into(),
                kind: FieldKind::Number,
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
                date_format: "DD.MM.YYYY".into(),
                number_format: "1.234,56".into(),
                currency: "EUR".into(),
                decimals: 2,
            },
            value: FormValue::Text("1234.50".into()),
            export_values: vec![],
            export_value: "Yes".into(),
            editable: true,
            signable: false,
            signed: false,
            authorable: true,
            reason: String::new(),
            detection: None,
            password: false,
            multi_select: false,
        };
        let decoded = decode_field_map(&encode_field_map(&[field])).unwrap();
        assert_eq!(decoded[0].date_format, "DD.MM.YYYY");
        assert_eq!(decoded[0].number_format, "1.234,56");
        assert_eq!(decoded[0].currency, "EUR");
    }

    #[test]
    fn pdf_dates_format_only_when_well_formed() {
        assert_eq!(
            pdf_date_text("D:20261216231500Z"),
            "2026-12-16 23:15:00 UTC"
        );
        assert_eq!(pdf_date_text("D:20261216231500"), "2026-12-16 23:15:00");
        assert_eq!(
            pdf_date_text("D:20261216231500-08'00'"),
            "2026-12-16 23:15:00 (-08'00')"
        );
        for odd in [
            "D:20261216231500-not-a-zone",
            "D:20261216231500+5",
            "D:20261216231500X",
            "D:2026",
            "D:202612162315001Z",
            "",
            "yesterday",
        ] {
            assert_eq!(pdf_date_text(odd), odd);
        }
    }
}
