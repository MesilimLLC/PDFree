//! Opt-in control socket for local agents. The GUI listens only when it is
//! started with an explicit mode, and every connection must present a token
//! before anything else is answered.
//!
//! Socket threads parse, authenticate and authorize. Only the UI thread owns
//! the window, so accepted requests reach it through a queue.

mod actions;
mod auth;
mod config;
mod protocol;
mod server;
mod state;
mod ui_bridge;

#[cfg(test)]
mod tests;

pub use config::{USAGE, prepare, requested_mode};
pub use protocol::IpcMode;
pub use server::{AgentIpcServer, start};
pub use ui_bridge::start_ipc_timer;

#[cfg(test)]
pub(crate) use {
    protocol::{IpcMethod, ValidatedRequest},
    server::{GuiIpcJob, JobClaim},
    ui_bridge::{drain_ipc_jobs, snapshot},
};
