//! Commands that need no document.

use crate::cli::{SchemaName, command_names};
use crate::reporting::{Done, Outcome, respond};
use schemars::JsonSchema;
use serde::Serialize;

#[derive(JsonSchema, Serialize)]
struct Capabilities {
    protocol_version: String,
    pdfree_version: String,
    engine: String,
    platform: String,
    /// Whether any command uses the network.
    network: bool,
    commands: Vec<String>,
    /// The `schema_version` an operations file must carry.
    operations_schema_version: u32,
    ocr_languages: Vec<String>,
    /// Whether this build includes the MCP server.
    mcp: bool,
    safety: Safety,
}

#[derive(JsonSchema, Serialize)]
struct Safety {
    /// Commands that create files refuse a path that already exists.
    new_outputs_no_overwrite: bool,
    /// The input is replaced only by `edit --in-place`.
    in_place_requires_explicit_flag: bool,
}

pub fn capabilities() -> Outcome {
    respond("capabilities", None, || {
        Ok(Done::read(Capabilities {
            protocol_version: pdfree_protocol::PROTOCOL_VERSION.to_owned(),
            pdfree_version: env!("CARGO_PKG_VERSION").to_owned(),
            engine: "mupdf".to_owned(),
            platform: std::env::consts::OS.to_owned(),
            network: false,
            commands: command_names(),
            operations_schema_version: pdfree_protocol::OP_SCHEMA_VERSION,
            ocr_languages: pdfree_automation::PACKAGED_OCR_LANGUAGES
                .map(str::to_owned)
                .to_vec(),
            mcp: false,
            safety: Safety {
                new_outputs_no_overwrite: true,
                in_place_requires_explicit_flag: true,
            },
        }))
    })
}

pub fn schema(name: SchemaName) -> Outcome {
    Outcome::json(match name {
        SchemaName::Report => pdfree_protocol::report_schema(),
        SchemaName::Ops => pdfree_protocol::ops_schema(),
        SchemaName::Capabilities => schemars::schema_for!(Capabilities).to_value(),
    })
}

pub fn guide() -> Outcome {
    Outcome::text(
        "pdfree-cli prints one JSON report per command. Run `pdfree-cli capabilities` first.\n\
         The MCP server is not part of this build.\n",
    )
}
