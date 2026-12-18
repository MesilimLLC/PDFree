use crate::{OP_SCHEMA_VERSION, ProtocolError, parse_annotation_id, parse_field_id};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use viewer_core::{FieldKind, FieldSpec, FormValue, TextRect};

#[derive(Clone, Copy, Debug, Deserialize, JsonSchema, PartialEq, Serialize)]
pub struct RectWire {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

impl RectWire {
    pub fn validate(self) -> Result<(), ProtocolError> {
        if ![self.left, self.top, self.right, self.bottom]
            .iter()
            .all(|value| value.is_finite() && *value >= 0.0 && *value <= 100_000.0)
            || self.right <= self.left
            || self.bottom <= self.top
        {
            return Err(ProtocolError::invalid_input(
                "rectangles must use finite positive PDF points with right > left and bottom > top",
            ));
        }
        Ok(())
    }
}

impl TryFrom<RectWire> for TextRect {
    type Error = ProtocolError;

    fn try_from(value: RectWire) -> Result<Self, Self::Error> {
        value.validate()?;
        Ok(Self {
            left: value.left,
            top: value.top,
            right: value.right,
            bottom: value.bottom,
        })
    }
}

impl From<TextRect> for RectWire {
    fn from(value: TextRect) -> Self {
        Self {
            left: value.left,
            top: value.top,
            right: value.right,
            bottom: value.bottom,
        }
    }
}

#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum FormValueWire {
    Text { text: String },
    Selection { values: Vec<String> },
}

impl From<FormValueWire> for FormValue {
    fn from(value: FormValueWire) -> Self {
        match value {
            FormValueWire::Text { text } => Self::Text(text),
            FormValueWire::Selection { values } => Self::Selection(values),
        }
    }
}

impl From<&FormValue> for FormValueWire {
    fn from(value: &FormValue) -> Self {
        match value {
            FormValue::Text(text) => Self::Text { text: text.clone() },
            FormValue::Selection(values) => Self::Selection {
                values: values.clone(),
            },
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, JsonSchema, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FieldKindWire {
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

impl From<FieldKindWire> for FieldKind {
    fn from(value: FieldKindWire) -> Self {
        match value {
            FieldKindWire::Text => Self::Text,
            FieldKindWire::Multiline => Self::Multiline,
            FieldKindWire::Date => Self::Date,
            FieldKindWire::Number => Self::Number,
            FieldKindWire::Checkbox => Self::Checkbox,
            FieldKindWire::Radio => Self::Radio,
            FieldKindWire::Dropdown => Self::Dropdown,
            FieldKindWire::List => Self::List,
            FieldKindWire::VisualSignature => Self::VisualSignature,
            FieldKindWire::DigitalSignature => Self::DigitalSignature,
        }
    }
}

impl From<FieldKind> for FieldKindWire {
    fn from(value: FieldKind) -> Self {
        match value {
            FieldKind::Text => Self::Text,
            FieldKind::Multiline => Self::Multiline,
            FieldKind::Date => Self::Date,
            FieldKind::Number => Self::Number,
            FieldKind::Checkbox => Self::Checkbox,
            FieldKind::Radio => Self::Radio,
            FieldKind::Dropdown => Self::Dropdown,
            FieldKind::List => Self::List,
            FieldKind::VisualSignature => Self::VisualSignature,
            FieldKind::DigitalSignature => Self::DigitalSignature,
        }
    }
}

fn default_date_format() -> String {
    "YYYY-MM-DD".to_owned()
}

fn default_number_format() -> String {
    "1,234.56".to_owned()
}

fn default_decimals() -> u8 {
    2
}

#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Serialize)]
pub struct FieldSpecWire {
    pub page: u32,
    pub name: String,
    pub kind: FieldKindWire,
    pub rect: RectWire,
    #[serde(default)]
    pub label: Option<String>,
    #[serde(default)]
    pub required: bool,
    #[serde(default)]
    pub read_only: bool,
    #[serde(default)]
    pub options: Vec<String>,
    #[serde(default)]
    pub group: String,
    #[serde(default)]
    pub review: bool,
    #[serde(default = "default_date_format")]
    pub date_format: String,
    #[serde(default = "default_number_format")]
    pub number_format: String,
    #[serde(default)]
    pub currency: String,
    #[serde(default = "default_decimals")]
    pub decimals: u8,
}

impl TryFrom<FieldSpecWire> for FieldSpec {
    type Error = ProtocolError;

    fn try_from(value: FieldSpecWire) -> Result<Self, Self::Error> {
        if value.page == 0 {
            return Err(ProtocolError::invalid_input(
                "field spec pages are 1-based and must be positive",
            ));
        }
        let rect = TextRect::try_from(value.rect)?;
        let spec = Self {
            page: usize::try_from(value.page - 1).map_err(|_| {
                ProtocolError::invalid_input("field page is outside the supported range")
            })?,
            name: value.name.clone(),
            label: value.label.unwrap_or(value.name),
            kind: value.kind.into(),
            rect,
            required: value.required,
            read_only: value.read_only,
            options: value.options,
            group: value.group,
            review: value.review,
            date_format: value.date_format,
            number_format: value.number_format,
            currency: value.currency,
            decimals: value.decimals,
        };
        spec.validate().map_err(ProtocolError::invalid_input)?;
        Ok(spec)
    }
}

impl From<&FieldSpec> for FieldSpecWire {
    fn from(value: &FieldSpec) -> Self {
        Self {
            page: u32::try_from(value.page + 1).unwrap_or(u32::MAX),
            name: value.name.clone(),
            kind: value.kind.into(),
            rect: value.rect.into(),
            label: Some(value.label.clone()),
            required: value.required,
            read_only: value.read_only,
            options: value.options.clone(),
            group: value.group.clone(),
            review: value.review,
            date_format: value.date_format.clone(),
            number_format: value.number_format.clone(),
            currency: value.currency.clone(),
            decimals: value.decimals,
        }
    }
}

#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SignatureMarkWire {
    Typed { text: String },
    Strokes { strokes: Vec<Vec<[f32; 2]>> },
    ImagePath { path: PathBuf },
    Clear,
}

impl SignatureMarkWire {
    pub fn validate_shape(&self) -> Result<(), ProtocolError> {
        match self {
            Self::Typed { text } => {
                if text.trim().is_empty() || text.len() > 512 || text.chars().any(char::is_control)
                {
                    return Err(ProtocolError::invalid_input(
                        "typed signatures must contain 1-512 bytes without control characters",
                    ));
                }
            }
            Self::Strokes { strokes } => {
                let points = strokes.iter().map(Vec::len).sum::<usize>();
                if strokes.len() > 128
                    || points > 16_384
                    || !strokes.iter().any(|stroke| stroke.len() >= 2)
                    || strokes.iter().flatten().any(|point| {
                        !point[0].is_finite()
                            || !point[1].is_finite()
                            || !(0.0..=1.0).contains(&point[0])
                            || !(0.0..=1.0).contains(&point[1])
                    })
                {
                    return Err(ProtocolError::invalid_input(
                        "signature strokes must use normalized coordinates, include a two-point stroke, and stay within engine limits",
                    ));
                }
            }
            Self::ImagePath { path } => {
                let valid = path
                    .extension()
                    .and_then(|extension| extension.to_str())
                    .is_some_and(|extension| {
                        matches!(
                            extension.to_ascii_lowercase().as_str(),
                            "png" | "jpg" | "jpeg"
                        )
                    });
                if !valid {
                    return Err(ProtocolError::invalid_input(
                        "signature image_path must reference a PNG or JPEG image",
                    ));
                }
            }
            Self::Clear => {}
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum EditOp {
    AddNote {
        page: u32,
        x: f32,
        y: f32,
        text: String,
    },
    UpdateNote {
        annotation_id: String,
        text: String,
    },
    DeleteAnnotation {
        annotation_id: String,
    },
    AddHighlight {
        page: u32,
        rects: Vec<RectWire>,
        /// Creation-time sRGB color bytes. Omitted uses the viewer default;
        /// supplying it avoids a separate recolor edit and its extra undo step.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        rgb: Option<[u8; 3]>,
        /// Creation-time opacity in the engine's inclusive 0.1-1.0 range.
        /// Omitted uses the viewer default.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        opacity: Option<f32>,
    },
    SetHighlightColor {
        annotation_id: String,
        rgb: [u8; 3],
    },
    SetFieldValue {
        field_id: String,
        value: FormValueWire,
    },
    CreateField {
        spec: FieldSpecWire,
    },
    UpdateField {
        field_id: String,
        spec: FieldSpecWire,
    },
    DeleteField {
        field_id: String,
    },
    ConfirmField {
        field_id: String,
    },
    RotatePages {
        pages: Vec<u32>,
        degrees: i32,
    },
    MovePage {
        page: u32,
        to: u32,
    },
    DeletePages {
        pages: Vec<u32>,
    },
    InsertBlank {
        after_page: u32,
    },
    InsertPdf {
        after_page: u32,
        paths: Vec<PathBuf>,
    },
    MergePdf {
        paths: Vec<PathBuf>,
    },
    PlaceVisualSignature {
        field_id: String,
        mark: SignatureMarkWire,
    },
    Undo,
    Redo,
}

impl EditOp {
    pub fn is_history_control(&self) -> bool {
        matches!(self, Self::Undo | Self::Redo)
    }

    pub fn validate_static(&self) -> Result<(), ProtocolError> {
        let positive_page = |page: u32, name: &str| {
            if page == 0 {
                Err(ProtocolError::invalid_input(format!(
                    "{name} pages are 1-based and must be positive"
                )))
            } else {
                Ok(())
            }
        };
        match self {
            Self::AddNote { page, x, y, text } => {
                positive_page(*page, "note")?;
                if !x.is_finite()
                    || !y.is_finite()
                    || *x < 0.0
                    || *y < 0.0
                    || *x > 100_000.0
                    || *y > 100_000.0
                    || text.trim().is_empty()
                    || text.len() > 16_384
                    || text.contains('\0')
                {
                    return Err(ProtocolError::invalid_input(
                        "notes need a valid page position and 1-16,384 UTF-8 bytes of text",
                    ));
                }
            }
            Self::UpdateNote {
                annotation_id,
                text,
            } => {
                parse_annotation_id(annotation_id)?;
                if text.trim().is_empty() || text.len() > 16_384 || text.contains('\0') {
                    return Err(ProtocolError::invalid_input(
                        "updated notes need 1-16,384 UTF-8 bytes of text",
                    ));
                }
            }
            Self::DeleteAnnotation { annotation_id }
            | Self::SetHighlightColor { annotation_id, .. } => {
                parse_annotation_id(annotation_id)?;
            }
            Self::AddHighlight {
                page,
                rects,
                opacity,
                ..
            } => {
                positive_page(*page, "highlight")?;
                if rects.is_empty() || rects.len() > 1_000 {
                    return Err(ProtocolError::invalid_input(
                        "highlights require 1-1,000 rectangles",
                    ));
                }
                for rect in rects {
                    rect.validate()?;
                }
                if let Some(opacity) = opacity
                    && (!opacity.is_finite()
                        || !viewer_core::HIGHLIGHT_OPACITY_RANGE.contains(opacity))
                {
                    return Err(ProtocolError::invalid_input(
                        "highlight opacity must be finite within 0.1-1.0",
                    ));
                }
            }
            Self::SetFieldValue { field_id, .. }
            | Self::DeleteField { field_id }
            | Self::ConfirmField { field_id } => {
                parse_field_id(field_id)?;
            }
            Self::CreateField { spec } => {
                FieldSpec::try_from(spec.clone())?;
            }
            Self::UpdateField { field_id, spec } => {
                parse_field_id(field_id)?;
                FieldSpec::try_from(spec.clone())?;
            }
            Self::RotatePages { pages, degrees } => {
                if pages.is_empty() || pages.contains(&0) {
                    return Err(ProtocolError::invalid_input(
                        "rotate_pages requires positive 1-based page numbers",
                    ));
                }
                if *degrees == 0 || *degrees % 90 != 0 {
                    return Err(ProtocolError::invalid_input(
                        "rotate_pages degrees must be a nonzero multiple of 90",
                    ));
                }
            }
            Self::MovePage { page, to } => {
                positive_page(*page, "move_page")?;
                positive_page(*to, "move_page destination")?;
            }
            Self::DeletePages { pages } => {
                if pages.is_empty() || pages.contains(&0) {
                    return Err(ProtocolError::invalid_input(
                        "delete_pages requires positive 1-based page numbers",
                    ));
                }
            }
            Self::InsertBlank { .. } => {}
            Self::InsertPdf { paths, .. } | Self::MergePdf { paths } => {
                if paths.is_empty() || paths.len() > 16 {
                    return Err(ProtocolError::invalid_input(
                        "PDF insertion/merging accepts 1-16 input PDFs",
                    ));
                }
            }
            Self::PlaceVisualSignature { field_id, mark } => {
                parse_field_id(field_id)?;
                mark.validate_shape()?;
            }
            Self::Undo | Self::Redo => {}
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Serialize)]
pub struct OpBatch {
    pub schema_version: u32,
    pub operations: Vec<EditOp>,
}

impl OpBatch {
    pub fn validate(&self) -> Result<(), ProtocolError> {
        if self.schema_version != OP_SCHEMA_VERSION {
            return Err(ProtocolError::invalid_input(format!(
                "unsupported schema_version {}; expected {}",
                self.schema_version, OP_SCHEMA_VERSION
            )));
        }
        if self.operations.is_empty() {
            return Err(ProtocolError::invalid_input(
                "operations must contain at least one operation",
            ));
        }
        if self.operations.iter().any(EditOp::is_history_control) && self.operations.len() != 1 {
            return Err(ProtocolError::invalid_input(
                "undo/redo operations must be the sole operation in a batch",
            ));
        }
        for operation in &self.operations {
            operation.validate_static()?;
        }
        Ok(())
    }
}
