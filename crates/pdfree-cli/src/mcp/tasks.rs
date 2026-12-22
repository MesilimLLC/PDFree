//! Long operations as MCP tasks, for clients that support them.

use super::errors::operation_error;
use super::tools::{Shared, ToolSpec, execute};
use pdfree_automation::AutoError;
use pdfree_protocol::ERR_CANCELLED;
use rmcp::model::{CallToolResult, JsonObject, Task};
use rmcp::task_manager::{TaskExit, TaskManager, TaskOptions};
use std::sync::Arc;
use std::time::Duration;

const POLL_INTERVAL_MS: u64 = 500;
/// No task lives longer than this. rmcp's own TTL enforcement only sweeps
/// when the client touches the task manager again, so the timeout below is
/// what actually stops the operation: dropping the timed-out future cancels
/// the document cooperatively, exactly as a client cancellation would. No
/// operation comes near the limit in practice — the longest time limit a
/// client can ask for is half of this.
const LIFETIME_MS: u64 = 2 * 60 * 60 * 1_000;
/// How much longer the SDK task may live than the operation inside it. rmcp
/// counts its TTL from task creation while the timeout starts when the
/// closure runs, so without a grace the expiry sweep could fire first and
/// store its generic error instead of the structured timeout.
const TTL_GRACE_MS: u64 = 60_000;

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
        .with_ttl_ms(LIFETIME_MS + TTL_GRACE_MS);
    tasks.spawn(options, move |context| {
        Box::pin(async move {
            let work = execute(shared, spec, arguments, context.cancelled());
            let finished = tokio::time::timeout(Duration::from_millis(LIFETIME_MS), work).await;
            match finished {
                Ok(result) => result.map(CallToolResult::structured).map_err(|error| {
                    // Another request can also cancel this document. Then this
                    // task failed; nobody cancelled it.
                    if error.code == ERR_CANCELLED && context.is_cancel_requested() {
                        TaskExit::Cancelled
                    } else {
                        TaskExit::Error(operation_error(error))
                    }
                }),
                Err(_) => Err(TaskExit::Error(operation_error(AutoError::timeout(
                    "the operation reached the server's two-hour limit for one task",
                )))),
            }
        })
    })
}
