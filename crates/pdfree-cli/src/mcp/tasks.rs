//! Long operations as MCP tasks, for clients that support them.

use super::errors::operation_error;
use super::tools::{Shared, ToolSpec, execute};
use pdfree_protocol::ERR_CANCELLED;
use rmcp::model::{CallToolResult, JsonObject, Task};
use rmcp::task_manager::{TaskExit, TaskManager, TaskOptions};
use std::sync::Arc;

const POLL_INTERVAL_MS: u64 = 500;
/// rmcp stops a task at this age, which cancels its document, and keeps a
/// finished one for as long again. No operation comes near it: the longest
/// time limit a client can ask for is half of this.
const LIFETIME_MS: u64 = 2 * 60 * 60 * 1_000;

/// Run a tool as a task. It runs exactly as an ordinary call would; only the
/// way its result reaches the client differs.
pub fn spawn(
    tasks: &TaskManager,
    shared: Arc<Shared>,
    spec: Arc<ToolSpec>,
    arguments: JsonObject,
) -> Task {
    let options = TaskOptions::new()
        .with_poll_interval_ms(POLL_INTERVAL_MS)
        .with_ttl_ms(LIFETIME_MS);
    tasks.spawn(options, move |context| {
        Box::pin(async move {
            execute(shared, spec, arguments, context.cancelled())
                .await
                .map(CallToolResult::structured)
                .map_err(|error| {
                    // Another request can also cancel this document. Then this
                    // task failed; nobody cancelled it.
                    if error.code == ERR_CANCELLED && context.is_cancel_requested() {
                        TaskExit::Cancelled
                    } else {
                        TaskExit::Error(operation_error(error))
                    }
                })
        })
    })
}
