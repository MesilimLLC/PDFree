//! Owned form contracts. Native object identities are valid only in their stamped revision.
use crate::TextRect;
use crate::format::{
    Locale, format_number, is_currency, is_date_format, is_number_format, normalize_date,
    normalize_number_value,
};
use std::collections::HashSet;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FieldKind {
    Text,
    Multiline,
    Date,
    Number,
    Checkbox,
    Radio,
    Dropdown,
    List,
    VisualSignature,
    DigitalSignature,
}
impl FieldKind {
    pub const ALL: [Self; 10] = [
        Self::Text,
        Self::Multiline,
        Self::Date,
        Self::Number,
        Self::Checkbox,
        Self::Radio,
        Self::Dropdown,
        Self::List,
        Self::VisualSignature,
        Self::DigitalSignature,
    ];
    pub fn label(self) -> &'static str {
        match self {
            Self::Text => "Text",
            Self::Multiline => "Multi-line text",
            Self::Date => "Date",
            Self::Number => "Number",
            Self::Checkbox => "Checkbox",
            Self::Radio => "Radio button",
            Self::Dropdown => "Dropdown",
            Self::List => "List",
            Self::VisualSignature => "Visual signature",
            Self::DigitalSignature => "Digital signature",
        }
    }
    pub fn is_text(self) -> bool {
        matches!(
            self,
            Self::Text | Self::Multiline | Self::Date | Self::Number
        )
    }
}
#[derive(Clone, Debug, PartialEq)]
pub struct FieldSpec {
    pub page: usize,
    pub name: String,
    pub label: String,
    pub kind: FieldKind,
    pub rect: TextRect,
    pub required: bool,
    pub read_only: bool,
    pub options: Vec<String>,
    pub group: String,
    pub review: bool,
    pub date_format: String,
    pub number_format: String,
    pub currency: String,
    pub decimals: u8,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FormValue {
    Text(String),
    Selection(Vec<String>),
}
impl FormValue {
    pub fn text(&self) -> String {
        match self {
            Self::Text(s) => s.clone(),
            Self::Selection(v) => v.join("\n"),
        }
    }
    pub fn is_empty(&self) -> bool {
        match self {
            Self::Text(s) => s.is_empty(),
            Self::Selection(v) => v.is_empty(),
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct FieldRef {
    pub field: i32,
    pub widget: i32,
    pub page: usize,
}
#[derive(Clone, Debug, PartialEq)]
pub struct FormField {
    pub id: FieldRef,
    pub spec: FieldSpec,
    pub value: FormValue,
    pub export_values: Vec<String>,
    pub export_value: String,
    pub editable: bool,
    pub signable: bool,
    /// A signature field that already holds a signature value.
    pub signed: bool,
    pub authorable: bool,
    pub reason: String,
    pub detection: Option<DetectionConfidence>,
    pub password: bool,
    pub multi_select: bool,
}
impl FormField {
    pub fn is_empty(&self) -> bool {
        self.value.is_empty()
            || (matches!(self.spec.kind, FieldKind::Checkbox | FieldKind::Radio)
                && self.value.text() == "Off")
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FormProblem {
    MissingRequired,
    InvalidValue,
}
impl FormProblem {
    /// Short status for an issue row. The detail says how to fix it.
    pub fn label(self) -> &'static str {
        match self {
            Self::MissingRequired => "Required field is empty",
            Self::InvalidValue => "Value is not valid",
        }
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FormIssue {
    /// The exact widget and its page. Radio group members share a name, so a
    /// name alone cannot tell them apart.
    pub id: FieldRef,
    pub name: String,
    pub label: String,
    pub problem: FormProblem,
    /// Why the value is not valid. Empty for a missing required field.
    pub detail: String,
}
/// Problems that keep the form on one page from being complete, in field
/// order. A field the reader cannot edit cannot be filled or fixed.
/// An invalid value is reported as invalid, not also as missing.
pub fn page_issues(fields: &[FormField]) -> Vec<FormIssue> {
    let mut issues = Vec::new();
    let mut seen = std::collections::BTreeSet::<i32>::new();
    for f in fields {
        if f.spec.read_only || (!f.editable && !f.signable) || !seen.insert(f.id.field) {
            continue;
        }
        let empty = f.is_empty() || f.value.text().trim().is_empty();
        if f.spec.required && empty {
            issues.push(FormIssue {
                id: f.id,
                name: f.spec.name.clone(),
                label: f.spec.label.clone(),
                problem: FormProblem::MissingRequired,
                detail: String::new(),
            });
        } else if let Err(detail) = validate_field_value(f) {
            issues.push(FormIssue {
                id: f.id,
                name: f.spec.name.clone(),
                label: f.spec.label.clone(),
                problem: FormProblem::InvalidValue,
                detail,
            });
        }
    }
    issues
}
/// Validate a widget against the values the engine will actually accept.
/// PDF choice fields may show display strings that differ from their export
/// values, so validate against export_values when present.
pub fn validate_field_value(field: &FormField) -> Result<(), String> {
    let options = (!field.export_values.is_empty()).then_some(field.export_values.as_slice());
    field
        .spec
        .validate_value_with_options(&field.value, options)
}

/// Detection scores below this value need review. A field can also need
/// review when its caption is weak, whatever its score.
pub const REVIEW_SCORE_THRESHOLD: f32 = 0.9;
#[derive(Clone, Debug, PartialEq)]
pub struct DetectionConfidence {
    pub score: f32,
    pub origin: TextRect,
}
#[derive(Clone, Debug, PartialEq)]
pub struct DetectedField {
    pub spec: FieldSpec,
    pub confidence: DetectionConfidence,
}
#[derive(Clone, Debug, PartialEq)]
pub enum FormEdit {
    SetVisualSignature {
        id: FieldRef,
        mark: SignatureMark,
    },
    SetValue {
        id: FieldRef,
        value: FormValue,
    },
    /// Set several values as one edit, so the whole import is one undo step.
    SetValues(Vec<FormValueEdit>),
    Create(Vec<FieldSpec>),
    CreateDetected(Vec<DetectedField>),
    Update {
        id: FieldRef,
        spec: FieldSpec,
    },
    Delete(FieldRef),
    /// Delete several fields as one edit, so the whole selection is one undo step.
    DeleteMany(Vec<FieldRef>),
    Confirm(FieldRef),
    /// Clear the review mark on several reviewed fields as one edit.
    ConfirmAll(Vec<FieldRef>),
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FormValueEdit {
    pub id: FieldRef,
    pub value: FormValue,
}
/// Bundled fonts for typed visual signatures. All are SIL Open Font License 1.1.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SignatureFont {
    #[default]
    Caveat,
    MrDeHaviland,
    MrsSaintDelafield,
    DrSugiyama,
    MrDafoe,
    MonsieurLaDoulaise,
}

impl SignatureFont {
    pub const ALL: [Self; 6] = [
        Self::Caveat,
        Self::MrDeHaviland,
        Self::MrsSaintDelafield,
        Self::DrSugiyama,
        Self::MrDafoe,
        Self::MonsieurLaDoulaise,
    ];

    /// The font for a picker index. Unknown indices fall back to Caveat.
    pub fn from_index(index: i32) -> Self {
        usize::try_from(index)
            .ok()
            .and_then(|i| Self::ALL.get(i).copied())
            .unwrap_or_default()
    }

    pub fn index(self) -> i32 {
        Self::ALL.iter().position(|f| *f == self).unwrap_or(0) as i32
    }

    /// Family name shown in the picker and registered by the UI.
    pub fn family(self) -> &'static str {
        match self {
            Self::Caveat => "Caveat",
            Self::MrDeHaviland => "Mr De Haviland",
            Self::MrsSaintDelafield => "Mrs Saint Delafield",
            Self::DrSugiyama => "Dr Sugiyama",
            Self::MrDafoe => "Mr Dafoe",
            Self::MonsieurLaDoulaise => "Monsieur La Doulaise",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum SignatureMark {
    Empty,
    Typed(String, SignatureFont),
    Strokes(Vec<Vec<[f32; 2]>>),
    Image(Vec<u8>),
}
pub fn signature_image_size(data: &[u8]) -> Result<(u32, u32), String> {
    let size =
        if data.len() >= 24 && data.starts_with(b"\x89PNG\r\n\x1a\n") && &data[12..16] == b"IHDR" {
            Some((
                u32::from_be_bytes(data[16..20].try_into().unwrap()),
                u32::from_be_bytes(data[20..24].try_into().unwrap()),
            ))
        } else if data.starts_with(&[0xff, 0xd8]) {
            let mut at = 2;
            let mut size = None;
            while at + 4 <= data.len() {
                if data[at] != 0xff {
                    break;
                }
                let marker = data[at + 1];
                at += 2;
                if marker == 0xff {
                    at -= 1;
                    continue;
                }
                if matches!(marker, 0xd8..=0xda) {
                    break;
                }
                let length = u16::from_be_bytes([data[at], data[at + 1]]) as usize;
                if length < 2 || at + length > data.len() {
                    break;
                }
                if matches!(marker,0xc0..=0xc3|0xc5..=0xc7|0xc9..=0xcb|0xcd..=0xcf) && length >= 8 {
                    size = Some((
                        u16::from_be_bytes([data[at + 5], data[at + 6]]) as u32,
                        u16::from_be_bytes([data[at + 3], data[at + 4]]) as u32,
                    ));
                    break;
                }
                at += length;
            }
            size
        } else {
            None
        };
    let (w, h) = size.ok_or("Choose a valid PNG or JPEG signature image.")?;
    if w == 0 || h == 0 || w > 8192 || h > 8192 || u64::from(w) * u64::from(h) > 16_000_000 {
        return Err("Signature image dimensions exceed the safe limit.".into());
    }
    Ok((w, h))
}
impl FieldSpec {
    pub fn validate(&self) -> Result<(), String> {
        let r = &self.rect;
        if ![r.left, r.top, r.right, r.bottom]
            .iter()
            .all(|x| x.is_finite() && *x >= 0. && *x <= 100_000.)
            || r.right - r.left < 3.
            || r.bottom - r.top < 3.
        {
            return Err("Draw a field at least 3 PDF points wide and high.".into());
        }
        if self.name.trim().is_empty()
            || self.name.len() > 512
            || self.name.chars().any(|c| c.is_control() || c == '.')
            || self.label.len() > 4096
            || self.label.contains('\0')
        {
            return Err(
                "Use a field name of 1–512 bytes without dots or control characters.".into(),
            );
        }
        if self.decimals > 12
            || !is_date_format(&self.date_format)
            || !is_number_format(&self.number_format)
            || !is_currency(&self.currency)
        {
            return Err(
                "Choose a supported date, number or currency format and 0–12 decimal places."
                    .into(),
            );
        }
        if self.options.len() > 256
            || self
                .options
                .iter()
                .any(|s| s.is_empty() || s.len() > 1024 || s.contains('\0'))
            || self.options.iter().collect::<HashSet<_>>().len() != self.options.len()
        {
            return Err("Choice options must be distinct nonempty values (maximum 256).".into());
        }
        if matches!(self.kind, FieldKind::Dropdown | FieldKind::List) && self.options.is_empty() {
            return Err("Add at least one choice option.".into());
        }
        if self.kind == FieldKind::Radio
            && (self.group.trim().is_empty()
                || self.group.len() > 512
                || self.group.contains(['.', '\0']))
        {
            return Err("Radio buttons need a group name without dots.".into());
        }
        Ok(())
    }
    pub fn validate_value(&self, value: &FormValue) -> Result<(), String> {
        self.validate_value_with_options(value, None)
    }

    /// Validate with the option values a caller will actually accept, such as
    /// a PDF choice field's export values.
    pub fn validate_value_with_options(
        &self,
        value: &FormValue,
        options: Option<&[String]>,
    ) -> Result<(), String> {
        let text = value.text();
        if text.len() > 16_384 || text.contains('\0') {
            return Err("Field values are limited to 16,384 UTF-8 bytes.".into());
        }
        if text.is_empty() {
            return Ok(());
        }
        match self.kind {
            FieldKind::Number => {
                normalize_number_value(&text, &self.number_format, self.decimals)?;
            }
            FieldKind::Date => {
                if normalize_date(&text, &self.date_format).is_none() {
                    return Err(format!(
                        "Enter a date as {} (for example {}).",
                        self.date_format,
                        date_example(&self.date_format)
                    ));
                }
            }
            FieldKind::Dropdown | FieldKind::List => {
                let selected = match value {
                    FormValue::Text(s) => vec![s.clone()],
                    FormValue::Selection(v) => v.clone(),
                };
                let options = options.unwrap_or(&self.options);
                if selected
                    .iter()
                    .any(|s| !s.is_empty() && !options.contains(s))
                {
                    return Err("Select values from the field's options.".into());
                }
            }
            _ => {}
        }
        Ok(())
    }
}

fn date_example(format: &str) -> &'static str {
    match format {
        "MM/DD/YYYY" => "12/31/2026",
        "DD/MM/YYYY" => "31/12/2026",
        "DD.MM.YYYY" => "31.12.2026",
        _ => "2026-12-31",
    }
}

/// Render a number for display in a form panel or a printed summary.
pub fn display_number(value: &str, spec: &FieldSpec, locale: Locale) -> String {
    let shown = if spec.currency.is_empty() {
        format_number(value, &spec.number_format, "", locale)
    } else {
        crate::format::format_currency_in_with_decimals(
            value,
            &spec.currency,
            &spec.number_format,
            locale,
            spec.decimals,
        )
    };
    // Never replace an existing but malformed value with an empty draft: the
    // user must see the value that needs correction.
    if shown.is_empty() && !value.trim().is_empty() {
        value.to_string()
    } else {
        shown
    }
}
