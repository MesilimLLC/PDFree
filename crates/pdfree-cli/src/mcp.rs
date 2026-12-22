//! `pdfree-cli mcp`: the same document operations as the commands, offered to
//! one MCP client over stdin and stdout.
//!
//! Stdout belongs to the protocol from the moment the server starts, so
//! nothing in here may print to it.

mod config;
mod discovery;
mod errors;
mod prompts;
mod resources;
mod server;
mod sessions;
mod tasks;
mod tools;
mod tools_advanced;
mod tools_read;
mod tools_write;
mod types;

use crate::cli::McpArgs;
use crate::reporting::Outcome;
use config::McpPolicy;
use rmcp::ServiceExt;
use rmcp::service::ServerInitializeError;
use server::PdfreeMcpServer;
use std::panic::AssertUnwindSafe;
use std::sync::Arc;
use std::time::Duration;

/// How long operations that are still running get to stop at a safe point after
/// the client has gone.
const SHUTDOWN_GRACE: Duration = Duration::from_secs(10);

pub fn run(args: McpArgs) -> Outcome {
    // After startup a report envelope would corrupt the protocol stream, so
    // every ending is silent and only the exit code tells them apart.
    let served = std::panic::catch_unwind(AssertUnwindSafe(|| serve(McpPolicy::from(args))));
    Outcome::silent(i32::from(!matches!(served, Ok(Ok(())))))
}

fn serve(policy: McpPolicy) -> Result<(), ()> {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .map_err(|_| ())?;
    let server = PdfreeMcpServer::new(policy);
    let shared = Arc::clone(server.shared());
    let ended = runtime.block_on(async move {
        match server.serve(rmcp::transport::stdio()).await {
            Ok(running) => running.waiting().await.map(|_| ()).map_err(|_| ()),
            // The client left before saying anything.
            Err(ServerInitializeError::ConnectionClosed(_)) => Ok(()),
            Err(_) => Err(()),
        }
    });
    shared.sessions.cancel_all();
    runtime.shutdown_timeout(SHUTDOWN_GRACE);
    // Dropping an engine waits for its current native call, however long that
    // takes. The process is about to exit, so leave that to the system.
    std::mem::forget(shared);
    ended
}
