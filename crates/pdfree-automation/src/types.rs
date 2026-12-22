use pdfree_protocol::{Diagnostic, FieldSpecWire, FormValueWire, RectWire};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, Deserialize, JsonSchema, PartialEq, Serialize)]
pub struct PageSizeResult {
    pub width: f32,
    pub height: f32,
}

#[derive(Clone, Copy, Debug, Deserialize, JsonSchema, PartialEq, Serialize)]
pub struct DocumentCapabilities {
    pub can_form: bool,
    pub can_edit: bool,
    pub can_copy: bool,
    pub can_annotate: bool,
    pub can_assemble: bool,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Serialize)]
pub struct DocumentInfoResult {
    pub path: PathBuf,
    pub revision: u64,
    pub pages: u32,
    pub signed: bool,
    pub first_page: PageSizeResult,
    pub capabilities: DocumentCapabilities,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Serialize)]
pub struct PageTextResult {
    pub revision: u64,
    pub page: u32,
    pub text: String,
    pub glyph_count: usize,
    pub truncated: bool,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Serialize)]
pub struct SearchHitResult {
    pub page: u32,
    pub rects: Vec<RectWire>,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Serialize)]
pub struct SearchResult {
    pub revision: u64,
    pub query: String,
    pub hits: Vec<SearchHitResult>,
    pub hit_count: usize,
    pub scanned_pages: u32,
    pub total_pages: u32,
    pub truncated: bool,
    pub errors: usize,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum LinkDestinationWire {
    Internal { page: u32, x: f32, y: f32 },
    External { uri: String },
    Unsupported { action: String },
}

#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Serialize)]
pub struct OutlineEntryResult {
    pub title: String,
    pub depth: usize,
    pub destination: LinkDestinationWire,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Serialize)]
pub struct OutlinesResult {
    pub revision: u64,
    pub entries: Vec<OutlineEntryResult>,
    pub truncated: bool,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Serialize)]
pub struct PageLinkResult {
    pub bounds: RectWire,
    pub destination: LinkDestinationWire,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Serialize)]
pub struct LinksPageResult {
    pub page: u32,
    pub links: Vec<PageLinkResult>,
    pub truncated: bool,
    pub error: Option<String>,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Serialize)]
pub struct LinksResult {
    pub revision: u64,
    pub pages: Vec<LinksPageResult>,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Serialize)]
pub struct AnnotationResult {
    pub id: String,
    pub kind: String,
    pub page: u32,
    pub ordinal: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub x: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub y: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rects: Option<Vec<RectWire>>,
    pub rgb: [u8; 3],
    pub opacity: f32,
    pub editable: bool,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Serialize)]
pub struct AnnotationsPageResult {
    pub page: u32,
    pub annotations: Vec<AnnotationResult>,
    pub truncated: bool,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Serialize)]
pub struct AnnotationsResult {
    pub revision: u64,
    pub pages: Vec<AnnotationsPageResult>,
    pub unsupported_count: usize,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Serialize)]
pub struct DetectionConfidenceResult {
    pub score: f32,
    pub origin: RectWire,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Serialize)]
pub struct FormFieldResult {
    pub id: String,
    pub page: u32,
    pub field_xref: i32,
    pub widget_xref: i32,
    pub name: String,
    pub label: String,
    pub kind: pdfree_protocol::FieldKindWire,
    pub rect: RectWire,
    pub required: bool,
    pub read_only: bool,
    pub options: Vec<String>,
    pub group: String,
    pub review: bool,
    pub date_format: String,
    pub number_format: String,
    pub currency: String,
    pub decimals: u8,
    pub value: FormValueWire,
    pub export_values: Vec<String>,
    pub export_value: String,
    pub editable: bool,
    pub signable: bool,
    pub authorable: bool,
    pub reason: String,
    pub detection: Option<DetectionConfidenceResult>,
    pub password: bool,
    pub multi_select: bool,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Serialize)]
pub struct FormsResult {
    pub revision: u64,
    pub fields: Vec<FormFieldResult>,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Serialize)]
pub struct RenderResult {
    pub revision: u64,
    pub page: u32,
    pub output: PathBuf,
    pub width: u32,
    pub height: u32,
    pub scale: f32,
    pub rotation: u16,
    pub bytes: u64,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Serialize)]
pub struct MutationResult {
    pub revision: u64,
    pub dirty: bool,
    pub can_undo: bool,
    pub can_redo: bool,
    pub focus_page: Option<u32>,
    pub changed_pages: Vec<u32>,
    pub operation_count: usize,
    #[serde(default)]
    pub diagnostics: Vec<Diagnostic>,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Serialize)]
pub struct OutputResult {
    pub output: PathBuf,
    pub action: String,
    pub bytes: u64,
    pub revision: u64,
    #[serde(default)]
    pub diagnostics: Vec<Diagnostic>,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Serialize)]
pub struct SplitFileResult {
    pub path: PathBuf,
    pub bytes: u64,
    /// External 1-based page numbers of the source document in this part,
    /// deterministic in page order.
    pub pages: Vec<u32>,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Serialize)]
pub struct SplitResult {
    pub directory: PathBuf,
    pub files: Vec<SplitFileResult>,
    pub revision: u64,
    #[serde(default)]
    pub diagnostics: Vec<Diagnostic>,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Serialize)]
pub struct DetectedFieldResult {
    pub spec: FieldSpecWire,
    pub confidence: DetectionConfidenceResult,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Serialize)]
pub struct DetectFormsResult {
    pub revision: u64,
    pub candidates: Vec<DetectedFieldResult>,
    pub installed: bool,
    pub review_pages: Vec<u32>,
    pub processed_pages: Vec<u32>,
    /// Pages answered from the unchanged-file detection cache instead of a
    /// fresh OCR scan.
    pub cached_pages: u32,
    /// The OCR language the scan used.
    pub language: String,
    pub cancelled: bool,
    pub output: PathBuf,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Serialize)]
pub struct ClearCacheResult {
    pub directory: PathBuf,
    /// Cached files deleted.
    pub files: u64,
    pub bytes: u64,
    /// Why some cached data could not be removed, if any.
    pub error: Option<String>,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Serialize)]
pub struct SignResult {
    pub output: PathBuf,
    pub field_id: String,
    pub signer: String,
    pub integrity_verified: bool,
    pub certificate_trust_evaluated: bool,
    pub bytes: u64,
    pub revision: u64,
}

/// Facts read from the signer's certificate. All of it describes the
/// certificate only; nothing here validates trust. The DER bytes are not
/// serialized into reports — certificate export is a separate concern.
#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Serialize)]
pub struct SignatureCertificateResult {
    pub subject: String,
    pub issuer: String,
    pub serial: String,
    pub not_before: String,
    pub not_after: String,
    pub sha256: String,
}

/// Signer-attached text and certificate facts of one verified signature.
/// Everything here is a claim by the signer, not something verification proves.
#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Serialize)]
pub struct SignatureVerificationDetails {
    pub reason: String,
    pub location: String,
    pub contact: String,
    /// The signer's own `/M` claim, as written in the file.
    pub signing_time: String,
    pub certificate: Option<SignatureCertificateResult>,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Serialize)]
pub struct SignatureVerificationResult {
    pub field_id: String,
    pub signer: String,
    pub integrity_verified: bool,
    pub certificate_trust_evaluated: bool,
    pub error: Option<String>,
    /// Present when the cryptographic verification itself could run; absent
    /// on the per-field error path.
    pub details: Option<SignatureVerificationDetails>,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Serialize)]
pub struct VerifyResult {
    pub document_signed: bool,
    pub signatures: Vec<SignatureVerificationResult>,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Serialize)]
pub struct PrintResult {
    pub submitted: bool,
    pub platform: String,
    pub copy_path: Option<PathBuf>,
    pub diagnostics: Vec<Diagnostic>,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Serialize)]
pub struct PrintSubmission {
    pub submitted: bool,
    pub platform: String,
    pub async_handoff: bool,
    pub message: Option<String>,
}
