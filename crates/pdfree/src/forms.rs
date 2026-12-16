use super::State;
use crate::{AppWindow, FormBrowserRow, FormIssueRow, FormOption, FormSurface, FormText};
use pdf_engine::FormValuesMode;
use pdf_engine::{EditCommand, Event};
use slint::{ComponentHandle, ModelRc, VecModel};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use viewer_core::{
    FieldKind, FieldRef, FieldSpec, FormEdit, FormField, FormIssue, FormProblem, FormValue, Layout,
    TextRect, clamp_zoom,
};

// The field browser opens on section grouping so related fields stay
// together even when they come from different pages. Page grouping remains
// available in the Group by control.
const FORM_BROWSER_GROUP_SECTION: i32 = 1;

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
    let value = serde_json::from_str::<serde_json::Value>(source)
        .map_err(|e| format!("The field list is not valid JSON: {e}"))?;
    if number(&value, "version") != Some(1.) {
        return Err("This field list uses an unsupported version.".into());
    }
    let fields = value
        .get("fields")
        .and_then(serde_json::Value::as_array)
        .ok_or("The field list has no fields array.")?;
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

#[derive(Default)]
pub(crate) struct Forms {
    pub(super) records: BTreeMap<usize, Vec<FormField>>,
    wanted: Vec<usize>,
    selected: Option<FieldRef>,
    pending: Option<PendingSelection>,
    pending_properties: Option<FieldSpec>,
    draw: Option<(usize, f32, f32)>,
    drag: Option<(FormField, f32, f32, bool)>,
    review_only: bool,
    pending_action: Option<String>,
    // (previous, page, pages remaining, review-only)
    navigation: Option<(bool, usize, usize, bool)>,
    blur: i32,
    close_after_commit: Option<bool>,
    open_after_commit: Option<std::path::PathBuf>,
    review_pages: std::collections::VecDeque<usize>,
    pub(super) detection_scope: Option<String>,
    // (document, revision) of the last full-document review count requested.
    review_requested: Option<(u64, u64)>,
    signature_strokes: Vec<Vec<[f32; 2]>>,
    signature_image: Option<Vec<u8>>,
    signature_pending: bool,
    // Page to auto-detect once its field records arrive after opening Form.
    auto_detect_page: Option<usize>,
    // Scope and pre-existing field count of the last detection run, so a run
    // that creates nothing can say why instead of only reporting zero.
    detection_pages: Vec<usize>,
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
    certificate_target: Option<FieldRef>,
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
    browser: BTreeMap<FieldRef, FormField>,
    browser_loaded: bool,
    browser_partial: bool,
    // The first complete review scan after a revision change supplies fresh
    // values; a partial scan leaves the flag set for the pages it missed.
    // A browser target chosen while a draft was being saved. The exact id
    // makes a name fallback unnecessary. Apply it after the new revision.
    browser_pending: Option<(FieldRef, TextRect)>,
}
impl State {
    pub(super) fn reset_forms(&mut self, ui: &AppWindow) {
        self.forms = Default::default();
        ui.set_form_draw(false);
        ui.set_form_draft_visible(false);
        ui.set_form_detecting(false);
        ui.set_detection_status("".into());
        ui.set_form_status("".into());
        ui.set_form_review_count(0);
        ui.set_form_review_partial(false);
        ui.set_signature_visible(false);
        ui.set_digital_visible(false);
        ui.set_digital_signing(false);
        ui.set_digital_password("".into());
        ui.set_document_signed(false);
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
        ui.set_form_browser_query("".into());
        ui.set_form_browser_filter(0);
        ui.set_form_browser_kind(0);
        ui.set_form_browser_group(FORM_BROWSER_GROUP_SECTION);
        ui.set_form_browser_summary("".into());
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
    fn form_error(&self, ui: &AppWindow, message: impl Into<String>) {
        let message = message.into();
        let locale = crate::i18n::locale_for_index(ui.get_form_locale());
        ui.set_form_status(crate::i18n::status(locale, &message).into());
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
        let locale = crate::i18n::locale_for_index(ui.get_form_locale());
        let copy = crate::i18n::text(locale);
        let all: Vec<FormField> = self.forms.browser.values().cloned().collect();
        let total = all.len();
        let mut kind_counts = [0usize; FieldKind::ALL.len()];
        for field in &all {
            kind_counts[kind_index(field.spec.kind) as usize] += 1;
        }
        ui.set_form_kind_filter_labels(ModelRc::new(VecModel::from(
            crate::i18n::kind_filter_labels(&copy, &kind_counts),
        )));
        let query = ui.get_form_browser_query().trim().to_lowercase();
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
        let mut shown = all
            .into_iter()
            .enumerate()
            .filter(|(_, field)| {
                let spec = &field.spec;
                let label = field_label(&spec.label, &spec.name, copy.field_fallback.as_str());
                let section = section_of(spec);
                let matches_query = query.is_empty()
                    || label.to_lowercase().contains(&query)
                    || spec.name.to_lowercase().contains(&query)
                    || section.to_lowercase().contains(&query);
                let matches_filter = match filter {
                    1 => blank_for_empty_filter(field, &answered_radio),
                    2 => spec.review,
                    3 => spec.required,
                    _ => true,
                };
                let matches_kind = kind_matches_filter(spec.kind, kind_filter);
                matches_query && matches_filter && matches_kind
            })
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
        let selected = self.forms.selected;
        let mut rows = Vec::new();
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
                rows.push(FormBrowserRow {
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
                });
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
            rows.push(FormBrowserRow {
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
            });
        }
        let summary = if total == 0 && !self.forms.browser_loaded {
            copy.fields_loading.to_string()
        } else if total == 0 {
            copy.fields_none.to_string()
        } else if shown.is_empty() {
            if self.forms.browser_loaded {
                copy.fields_empty.to_string()
            } else {
                format!("{} · {}", copy.fields_empty, copy.fields_loading)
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
        ui.set_form_browser_rows(ModelRc::new(VecModel::from(rows)));
        ui.set_form_browser_summary(summary.into());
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
        ui.set_form_handle_focus_kind(0);
        let id = FieldRef {
            field,
            widget,
            page: page as usize,
        };
        let Some(spec) = self.forms.browser.get(&id).map(|field| field.spec.clone()) else {
            return;
        };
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
            // The browser row keeps keyboard focus, so the panel does not
            // scroll to the editor and the list stays in view.
            self.form_select_inner(ui, record_index as i32, true, false);
        } else {
            if self.form_commit(ui) {
                if ui.get_file_busy() {
                    self.forms.browser_pending = Some((id, spec.rect));
                }
                self.rebuild_browser(ui);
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
        // Dates typed in a common variant format are corrected to the
        // field's format as the field loses focus.
        if f.spec.kind == FieldKind::Date
            && let Some(normalized) =
                viewer_core::normalize_date(ui.get_form_value().as_str(), &f.spec.date_format)
            && normalized != ui.get_form_value().as_str()
        {
            ui.set_form_value(normalized.into());
        }
        // Numbers shown with local grouping, a comma decimal or a currency
        // symbol return to the canonical form before they reach the PDF.
        if f.spec.kind == FieldKind::Number {
            let normalized = match viewer_core::normalize_number_value(
                ui.get_form_value().as_str(),
                &f.spec.number_format,
                f.spec.decimals,
            ) {
                Ok(normalized) => normalized,
                Err(error) => {
                    self.form_error(ui, error);
                    return true;
                }
            };
            if normalized != ui.get_form_value().as_str() {
                ui.set_form_value(normalized.into());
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
        if action == "form-language" {
            let locale = crate::i18n::locale_for_index(ui.get_form_locale());
            crate::i18n::apply(ui, locale);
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
            self.rebuild_browser(ui);
            return true;
        }
        // Search, filter, and grouping changes only rebuild the local list.
        if action == "form-browser-refresh" {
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
                self.forms.certificate_request = Some(self.document.document);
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
            self.engine.cancel_signing();
            self.forms.certificate_target = None;
            return true;
        }
        if !action.starts_with("form-") {
            if ui.get_form_mode() > 0 && self.form_commit(ui) {
                if ui.get_file_busy() {
                    self.forms.pending_action = Some(action.into());
                }
                return true;
            }
            if matches!(action, "annotate-note" | "annotate-highlight") {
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
        match action {
            "form-digital-cancel" => {
                ui.set_digital_visible(false);
                ui.set_digital_password("".into());
                self.forms.certificate = None;
                self.forms.signed_target = None;
                self.forms.certificate_target = None;
            }
            "form-digital-apply" => self.apply_digital_signature(ui),
            "form-sign-type" | "form-sign-draw" => {
                if let Some(f) = self.selected_form()
                    && f.spec.kind == FieldKind::VisualSignature
                    && f.editable
                {
                    self.signature_reset(ui);
                    ui.set_file_message("".into());
                    self.form_error(
                        ui,
                        if action == "form-sign-type" {
                            "Enter the visible signature text."
                        } else {
                            "Draw your visual signature in the preview."
                        },
                    );
                    ui.set_signature_mode(if action == "form-sign-type" { 0 } else { 1 });
                    ui.set_signature_visible(true);
                }
            }
            "form-sign-reset" => self.signature_reset(ui),
            "form-sign-cancel" => {
                ui.set_signature_visible(false);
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
                        0 => viewer_core::SignatureMark::Typed(ui.get_signature_text().to_string()),
                        1 => viewer_core::SignatureMark::Strokes(
                            self.forms.signature_strokes.clone(),
                        ),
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
                self.forms.review_only = false;
                self.forms.navigation = None;
                // One form mode: filling and authoring share mode 1. The
                // legacy "form-prepare" entry only arms field drawing.
                let opening = ui.get_form_mode() == 0;
                if opening {
                    // Opening the panel must not restore a field from an
                    // earlier session or page. A restored selection would
                    // recreate its editor and pull the view back to it.
                    self.forms.pending = None;
                    self.forms.pending_properties = None;
                    self.forms.pending_action = None;
                    self.forms.selected = None;
                    ui.set_form_selected(false);
                    ui.set_form_value_preview("".into());
                    ui.set_form_browser_query("".into());
                    ui.set_form_browser_filter(0);
                    ui.set_form_browser_kind(0);
                    ui.set_form_browser_group(FORM_BROWSER_GROUP_SECTION);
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
            }
            "form-close" => {
                if !self.form_commit_then(ui, action) {
                    self.forms.auto_detect_page = None;
                    self.forms.navigation = None;
                    self.forms.pending = None;
                    self.forms.selected = None;
                    ui.set_form_selected(false);
                    ui.set_form_value_preview("".into());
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
                    ui.set_form_browser_summary("".into());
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
                        self.forms.review_only = false;
                        self.forms.pending_action = None;
                        self.forms.navigation = Some((false, 0, self.viewport.sizes.len(), false));
                        self.form_error(ui, "");
                        self.navigate(ui, 0);
                        if self.forms.records.contains_key(&0) {
                            self.form_navigate(ui, false, true, false);
                        } else {
                            self.forms.wanted.clear();
                            self.forms.pending_action = Some("form-enter-next".into());
                        }
                    }
                }
            }
            "form-next" | "form-previous" | "form-review" => {
                if self.form_commit_then(ui, action) {
                    return true;
                }
                if action == "form-review" {
                    self.forms.review_only = true;
                    while let Some(page) = self.forms.review_pages.front().copied() {
                        if let Some(records) = self.forms.records.get(&page) {
                            if records.iter().any(|f| f.spec.review) {
                                break;
                            }
                            self.forms.review_pages.pop_front();
                        } else {
                            self.navigate(ui, page);
                            self.forms.wanted.clear();
                            self.forms.pending_action = Some("form-review".into());
                            return true;
                        }
                    }
                }
                if action == "form-review" {
                    if let Some(page) = self.forms.review_pages.front().copied() {
                        self.forms.navigation =
                            Some((false, page, self.forms.review_pages.len(), true));
                    }
                    self.form_navigate(ui, false, true, true);
                } else {
                    // Ordinary Tab/Previous/Next always walks every field
                    // in reading order; it also exits the review queue.
                    self.forms.review_only = false;
                    self.form_navigate(ui, action == "form-previous", false, false);
                }
            }

            "form-enter-next" | "form-enter-previous" => {
                let review = self.forms.navigation.is_some_and(|(.., r)| r);
                self.form_navigate(ui, action == "form-enter-previous", true, review);
            }

            "form-properties" => self.apply_form_properties(ui, false),
            "form-properties-confirm" => self.apply_form_properties(ui, true),
            "form-delete" => {
                if let Some(f) = self.selected_form() {
                    self.forms.selected = None;
                    self.form_submit(ui, FormEdit::Delete(f.id));
                }
            }
            "form-confirm" => {
                if let Some(f) = self.selected_form() {
                    self.forms.pending_action = Some("form-review".into());
                    self.form_submit(ui, FormEdit::Confirm(f.id));
                }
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
            }
            return;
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
        let pages = if review {
            self.forms.review_pages.iter().copied().collect::<Vec<_>>()
        } else {
            (0..ui.get_page_count().max(0) as usize).collect()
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
        let index = pages.iter().position(|p| *p == page).unwrap_or(0);
        let next = pages[if previous {
            (index + pages.len() - 1) % pages.len()
        } else {
            (index + 1) % pages.len()
        }];
        self.forms.navigation = Some((previous, next, remaining - 1, review));
        let action = if previous {
            "form-enter-previous"
        } else {
            "form-enter-next"
        };
        if self.forms.records.contains_key(&next) {
            self.form_navigate(ui, previous, true, review);
        } else {
            self.navigate(ui, next);
            self.forms.wanted.clear();
            // Page form records arrive asynchronously. Keep the traversal
            // action until that page's Forms event is handled, even if the
            // file worker has not marked itself busy yet.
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
        self.forms.signature_strokes.clear();
        self.forms.signature_image = None;
        ui.set_signature_text("".into());
        ui.set_signature_preview(slint::Image::default());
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
            ui.set_digital_target(format!("Output: {}", target.display()).into());
            self.forms.certificate = Some(certificate);
            self.forms.signed_target = Some(target);
            ui.set_digital_password("".into());
            ui.set_digital_visible(true);
        } else {
            self.forms.certificate_target = None;
        }
    }
    fn apply_digital_signature(&mut self, ui: &AppWindow) {
        if !self.certificate_can_import(ui) {
            return;
        }
        let (Some(f), Some(certificate), Some(target)) = (
            self.selected_form(),
            self.forms.certificate.take(),
            self.forms.signed_target.take(),
        ) else {
            self.forms.certificate_target = None;
            return;
        };
        self.forms.certificate_target = None;
        let password = pdf_engine::SecretPassword::new(ui.get_digital_password().to_string());
        ui.set_digital_password("".into());
        ui.set_digital_visible(false);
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
            },
        );
        if ok {
            ui.set_file_busy(true);
            ui.set_digital_signing(true);
            self.form_error(
                ui,
                "Signing the saved PDF locally and verifying the new output…",
            );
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
                    ui.set_signature_preview(preview);
                    ui.set_signature_mode(2);
                    ui.set_signature_visible(true);
                }
                Err(e) => self.form_error(ui, e.to_string()),
            },
            Err(e) => self.form_error(ui, e),
        }
    }
    pub fn signature_pointer(&mut self, ui: &AppWindow, x: f32, y: f32, phase: i32) {
        if !ui.get_signature_visible() || ui.get_signature_mode() != 1 {
            return;
        }
        let p = [x.clamp(0., 1.), y.clamp(0., 1.)];
        if phase == 0 && self.forms.signature_strokes.len() < 128 {
            self.forms.signature_strokes.push(vec![p]);
        }
        if phase == 1
            && self
                .forms
                .signature_strokes
                .iter()
                .map(Vec::len)
                .sum::<usize>()
                < 16_384
            && let Some(line) = self.forms.signature_strokes.last_mut()
            && line
                .last()
                .is_none_or(|last| (last[0] - p[0]).abs() + (last[1] - p[1]).abs() > 0.001)
        {
            line.push(p);
        }
        let mut pixels = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::new(420, 140);
        for pixel in pixels.make_mut_slice() {
            *pixel = slint::Rgba8Pixel {
                r: 251,
                g: 252,
                b: 254,
                a: 255,
            };
        }
        for line in &self.forms.signature_strokes {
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
            Event::Signed {
                document,
                operation,
                path,
                integrity,
            } if *document == self.document.document && *operation == self.editor.operation => {
                ui.set_digital_signing(false);
                ui.set_file_busy(false);
                self.open(ui, path.clone());
                ui.set_file_message(format!("Digital signature integrity verified · {} · certificate trust not evaluated",integrity.signer).into());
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
                ui.set_detection_status(
                    format!("Scanning {scope}: {processed}/{total} pages.").into(),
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
                    " Reused cached results; no page recognition was needed.".to_string()
                } else if *cached_pages > 0 {
                    format!(
                        " Reused cached results for {} page{}.",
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
                            "No new fields found on {scope}. Draw one manually, or try a broader scope."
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
                ui.set_detection_status(format!("{message}{cache_note}").into());
                if let Some(page) = review_pages.first() {
                    self.forms.review_only = true;
                    self.navigate(ui, *page);
                    self.forms.wanted.clear();
                    self.forms.pending_action = Some("form-review".into());
                }
                true
            }
            Event::Changed { document, .. } if *document == self.document.document => {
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
                    let mut message = match std::fs::write(&path, text) {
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
                    let mut message = match std::fs::write(&path, csv) {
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
                if self.forms.pending.is_some() && ui.get_form_mode() == 0 {
                    self.forms.pending = None;
                }
                if let Some(pending) = self.forms.pending.clone()
                    && ui.get_form_mode() > 0
                    && !ui.get_file_busy()
                    && *page == pending.page
                {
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
                    // The target page is loaded. If the field is gone, do
                    // not keep a pending selection that blocks later actions.
                    self.forms.pending = None;
                    // form_select_inner only navigates for reveal=true, so an
                    // internal restore loads its field without moving a reader
                    // who has scrolled away.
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
                let navigation_ready = self.forms.navigation.is_none_or(|(_, p, _, _)| p == *page);
                let review_ready = self.forms.pending_action.as_deref() != Some("form-review")
                    || self.forms.review_pages.front().is_none_or(|p| *p == *page);
                if self.forms.pending.is_none()
                    && review_ready
                    && navigation_ready
                    && let Some(action) = self.forms.pending_action.take()
                {
                    self.action(ui, &action);
                }
                true
            }
            Event::FileError {
                document, message, ..
            } if *document == self.document.document => {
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
                self.forms.signature_pending = false;
                self.forms.pending_action = None;
                self.forms.pending = None;
                self.forms.browser_pending = None;
                self.forms.pending_properties = None;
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
                if self.forms.detection_scope.take().is_some() {
                    ui.set_detection_status(message.as_str().into());
                } else if !ui.get_page_tools_visible() && ui.get_form_mode() > 0 {
                    self.form_error(ui, message.clone());
                }
                false
            }
            _ => false,
        }
    }
    pub(super) fn form_refresh(&mut self, ui: &AppWindow, pages: &[usize]) {
        if ui.get_form_mode() == 0 {
            return;
        }
        // One full-document count per revision; the engine answers asynchronously.
        let request = (self.document.document, self.editor.revision);
        if self.forms.review_requested != Some(request) {
            self.forms.review_requested = Some(request);
            self.engine.review_count(request.0, request.1);
        }
        // A commit's follow-up must survive a viewport move so deferred actions can resume.
        let pending_page = self.forms.pending.as_ref().map(|pending| pending.page);
        let mut wanted = pages.iter().copied().take(16).collect::<Vec<_>>();
        if let Some(page) = pending_page
            && !wanted.contains(&page)
        {
            if wanted.len() == 16 {
                wanted.pop();
            }
            wanted.push(page);
        }
        if wanted != self.forms.wanted {
            self.remember_values();
            let selected_page = self.forms.selected.map(|id| id.page);
            self.forms
                .records
                .retain(|p, _| wanted.contains(p) || Some(*p) == selected_page);
            self.forms.wanted = wanted.clone();
            self.engine
                .form_pages(self.document.document, self.editor.revision, wanted);
        }
        self.form_overlays(ui);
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
        let pages = match ui.get_form_scan_scope() {
            0 => Ok(vec![
                self.viewport.current_page.min(count.saturating_sub(1)),
            ]),
            1 => viewer_core::parse_pages(ui.get_form_scan_pages().as_str(), count),
            _ => Ok((0..count).collect()),
        };
        let pages = match pages {
            Ok(p) if p.len() <= 100 => p,
            Ok(_) => {
                ui.set_detection_status(
                    "Choose a range of at most 100 pages per detection run.".into(),
                );
                return;
            }
            Err(e) => {
                ui.set_detection_status(e.into());
                return;
            }
        };
        let scope = match ui.get_form_scan_scope() {
            0 => format!("page {}", pages[0] + 1),
            1 => format!("pages {}", super::editing::page_ranges(&pages)),
            _ => "whole document".into(),
        };
        self.start_detection_pages(ui, pages, scope);
    }
    fn start_detection_pages(&mut self, ui: &AppWindow, pages: Vec<usize>, scope: String) {
        if pages.is_empty() || pages.len() > 100 {
            return;
        }
        // Remember the scope and the fields we already know about. Detection
        // never recreates existing fields, so a zero result with existing
        // fields needs to say that instead of just "0 fields".
        self.forms.detection_pages = pages.clone();
        self.forms.detection_existing = pages
            .iter()
            .filter_map(|p| self.forms.records.get(p))
            .map(Vec::len)
            .sum();
        self.forms.detection_existing_complete =
            pages.iter().all(|p| self.forms.records.contains_key(p));
        if !ui.get_can_copy() || !ui.get_can_edit_forms() {
            ui.set_detection_status(
                "This PDF does not permit recognition and creation of fields.".into(),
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
        let accepted = self.engine.detect_fields(
            self.document.document,
            self.editor.revision,
            self.editor.operation,
            self.viewport.generation + 1,
            pages.clone(),
        );
        if accepted {
            ui.set_file_busy(true);
            ui.set_form_detecting(true);
            ui.set_detection_status(format!("Scanning {scope} locally…").into());
            self.forms.detection_scope = Some(scope);
        } else {
            ui.set_detection_status("Another operation is running. Try again.".into());
        }
    }
}

#[cfg(test)]
mod field_map_tests {
    use super::*;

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
}
