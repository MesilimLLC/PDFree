//! Documentation and schemas a client can read. Everything is built into the
//! executable; nothing is read from disk.

use rmcp::ErrorData;
use rmcp::model::{ReadResourceResult, Resource, ResourceContents};

const MARKDOWN: &str = "text/markdown";
const JSON: &str = "application/json";

const QUICKSTART: &str = r#"# PDFree over MCP

1. Open a file. The path must be absolute.

   `pdfree_open {"path": "/work/input.pdf"}` returns `{"document": "doc-1", "pages": 12, ...}`.

2. Read it. Pages count from 1.

   `pdfree_text {"document": "doc-1", "pages": "1-3"}`

3. Change it. A batch applies completely or not at all, and stays in memory.

   `pdfree_apply_ops {"document": "doc-1", "batch": {"schema_version": 1, "operations": [{"type": "add_note", "page": 1, "x": 72, "y": 72, "text": "Please check"}]}}`

   The resource `pdfree://schema/ops` describes every operation. `pdfree_undo` takes a batch back.

4. Write the result to a new file. Existing files are never overwritten.

   `pdfree_save_as {"document": "doc-1", "output": "/work/edited.pdf"}`

5. Close it. Unsaved edits are discarded.

   `pdfree_close {"document": "doc-1"}`

When a call fails, `error.data.code` says why and `error.data.retryable` says whether trying again can help. `pdfree_capabilities` lists the tools and limits of this server.
"#;

struct Entry {
    uri: &'static str,
    name: &'static str,
    description: &'static str,
    mime_type: &'static str,
    text: fn() -> String,
}

const ENTRIES: [Entry; 4] = [
    Entry {
        uri: "pdfree://guide/quickstart",
        name: "Quickstart",
        description: "The usual sequence of tool calls, with examples.",
        mime_type: MARKDOWN,
        text: || QUICKSTART.to_owned(),
    },
    Entry {
        uri: "pdfree://schema/report",
        name: "Report schema",
        description: "JSON Schema of the reports that the pdfree-cli commands print, including the error body used here.",
        mime_type: JSON,
        text: || pdfree_protocol::report_schema().to_string(),
    },
    Entry {
        uri: "pdfree://schema/ops",
        name: "Operations schema",
        description: "JSON Schema of the batch that pdfree_apply_ops takes.",
        mime_type: JSON,
        text: || pdfree_protocol::ops_schema().to_string(),
    },
    Entry {
        uri: "pdfree://agent-skill",
        name: "Agent skill",
        description: "Guide to PDFree for agents, written for the command line.",
        mime_type: MARKDOWN,
        text: || crate::guide::guide_text().to_owned(),
    },
];

pub fn list() -> Vec<Resource> {
    ENTRIES
        .iter()
        .map(|entry| {
            Resource::new(entry.uri, entry.name)
                .with_description(entry.description)
                .with_mime_type(entry.mime_type)
        })
        .collect()
}

pub fn read(uri: &str) -> Result<ReadResourceResult, ErrorData> {
    let entry = ENTRIES
        .iter()
        .find(|entry| entry.uri == uri)
        .ok_or_else(|| {
            ErrorData::resource_not_found(
                "this server has no such resource; resources/list has the ones it does",
                None,
            )
        })?;
    Ok(ReadResourceResult::new(vec![
        ResourceContents::text((entry.text)(), entry.uri).with_mime_type(entry.mime_type),
    ]))
}
