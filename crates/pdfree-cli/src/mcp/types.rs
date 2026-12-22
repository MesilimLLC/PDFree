//! Tool arguments, and results that have no equivalent in the automation
//! library. Doc comments become descriptions in the published schemas.

use pdfree_automation::{DocumentInfoResult, PageTextResult};
use pdfree_protocol::OpBatch;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::PathBuf;

#[derive(Deserialize, JsonSchema)]
pub struct NoInput {}

#[derive(Deserialize, JsonSchema)]
pub struct OpenInput {
    /// Absolute path of the PDF.
    pub path: PathBuf,
    /// Name of the environment variable, set for this server, that holds the
    /// password. Never the password itself.
    pub password_env: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
pub struct DocumentInput {
    /// Handle returned by pdfree_open.
    pub document: String,
}

#[derive(Deserialize, JsonSchema)]
pub struct PagesInput {
    /// Handle returned by pdfree_open.
    pub document: String,
    /// Pages, counted from 1, such as "1-3,5".
    pub pages: String,
}

#[derive(Deserialize, JsonSchema)]
pub struct OptionalPagesInput {
    /// Handle returned by pdfree_open.
    pub document: String,
    /// Pages, counted from 1, such as "1-3,5". Every page when omitted.
    pub pages: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
pub struct SearchInput {
    /// Handle returned by pdfree_open.
    pub document: String,
    /// Text to find, ignoring case.
    pub query: String,
    /// Stop after this many matches, from 1 to 10000.
    #[serde(default = "default_max_hits")]
    pub max_hits: u32,
}

fn default_max_hits() -> u32 {
    1_000
}

#[derive(Deserialize, JsonSchema)]
pub struct RenderInput {
    /// Handle returned by pdfree_open.
    pub document: String,
    /// Page, counted from 1.
    pub page: u32,
    /// Pixels per PDF point; 1.0 is 72 DPI.
    #[serde(default = "default_scale")]
    pub scale: f32,
    /// Clockwise rotation: 0, 90, 180 or 270.
    #[serde(default)]
    pub rotation: u16,
    /// Absolute path of the PNG to create. It must not exist.
    pub output: PathBuf,
}

fn default_scale() -> f32 {
    1.0
}

#[derive(Deserialize, JsonSchema)]
pub struct ApplyOpsInput {
    /// Handle returned by pdfree_open.
    pub document: String,
    /// The operations, applied in order as one undoable step. Paths inside
    /// them must be absolute.
    // Kept as JSON so that a bad operation is reported by its position.
    #[schemars(with = "OpBatch")]
    pub batch: Value,
}

#[derive(Deserialize, JsonSchema)]
pub struct OutputInput {
    /// Handle returned by pdfree_open.
    pub document: String,
    /// Absolute path of the PDF to create. It must not exist.
    pub output: PathBuf,
}

#[derive(Deserialize, JsonSchema)]
pub struct ExtractInput {
    /// Handle returned by pdfree_open.
    pub document: String,
    /// Pages, counted from 1, such as "1-3,5".
    pub pages: String,
    /// Absolute path of the PDF to create. It must not exist.
    pub output: PathBuf,
}

#[derive(Deserialize, JsonSchema)]
pub struct SplitInput {
    /// Handle returned by pdfree_open.
    pub document: String,
    /// Last page of the first part, counted from 1.
    pub after_page: u32,
    /// Absolute path of an existing folder. The parts are named after the
    /// document with -part-1 and -part-2, and neither may exist there.
    pub output_dir: PathBuf,
}

#[derive(Deserialize, JsonSchema)]
pub struct RenameInput {
    /// Handle returned by pdfree_open.
    pub document: String,
    /// New filename, without a folder.
    pub name: String,
}

#[derive(Deserialize, JsonSchema)]
pub struct DetectFormsInput {
    /// Handle returned by pdfree_open.
    pub document: String,
    /// Pages, counted from 1, such as "1-3,5". Every page when omitted.
    pub pages: Option<String>,
    /// Add the detected fields to the new PDF instead of only listing them.
    #[serde(default)]
    pub confirm: bool,
    /// OCR language: "eng" or "spa".
    #[serde(default = "default_language")]
    pub language: String,
    /// Absolute path of the PDF to create. It must not exist.
    pub output: PathBuf,
    /// Time limit for the scan in milliseconds, up to 3600000. At least five
    /// minutes when omitted.
    pub timeout_ms: Option<u64>,
}

fn default_language() -> String {
    "eng".to_owned()
}

#[derive(Deserialize, JsonSchema)]
pub struct SignInput {
    /// Handle returned by pdfree_open.
    pub document: String,
    /// Id of an unsigned digital signature field, from pdfree_forms.
    pub field_id: String,
    /// Absolute path of the PKCS#12 certificate file (.p12 or .pfx).
    pub certificate: PathBuf,
    /// Name of the environment variable, set for this server, that holds the
    /// certificate password. Never the password itself.
    pub certificate_password_env: String,
    /// Absolute path of the PDF to create. It must not exist.
    pub output: PathBuf,
}

#[derive(JsonSchema, Serialize)]
pub struct OpenResult {
    /// Handle for the other tools.
    pub document: String,
    #[serde(flatten)]
    pub info: DocumentInfoResult,
}

#[derive(JsonSchema, Serialize)]
pub struct CloseResult {
    pub document: String,
    pub closed: bool,
}

#[derive(JsonSchema, Serialize)]
pub struct TextResult {
    pub pages: Vec<PageTextResult>,
}
