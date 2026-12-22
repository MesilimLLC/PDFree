//! Turning the socket on. Nothing listens unless a mode was asked for.

use super::{
    auth::load_or_create_token,
    protocol::{IpcMode, parse_mode},
};
use std::path::Path;

pub const USAGE: &str = "\
Agent control (off by default; also \"Agent control\u{2026}\" in the Command Deck):
  --agent-ipc[=off|read|control|full]  let a local agent connect; no value means control
  PDFREE_AGENT_IPC                 the same setting; the option wins, and both beat the saved one
  PDFREE_AGENT_SOCKET              socket name to use instead of pdfree-agent-<user>
  PDFREE_AGENT_TOKEN               token to require instead of the stored one";

const MAX_SOCKET_NAME: usize = 100;

/// It has no `Debug` output, because it holds the token.
pub struct AgentIpcConfig {
    pub mode: IpcMode,
    pub socket_name: String,
    pub token: String,
}

/// The mode to start with, if any: the option, else the environment, else the
/// saved setting. "off" overrides a saved mode. An empty environment value
/// counts as unset.
pub fn requested_mode(
    args_mode: Option<&str>,
    env_mode: Option<&str>,
    saved: Option<IpcMode>,
) -> Result<Option<IpcMode>, String> {
    match args_mode.or(env_mode.filter(|mode| !mode.is_empty())) {
        None => Ok(saved),
        Some("off") => Ok(None),
        Some(mode) => parse_mode(mode)
            .map(Some)
            .map_err(|_| "The agent IPC mode must be off, read, control or full.".into()),
    }
}

/// The mode the person saved. Anything missing or unrecognized is off.
pub fn saved_mode(file: Option<&Path>) -> Option<IpcMode> {
    let text = std::fs::read_to_string(file?).ok()?;
    parse_mode(text.trim()).ok()
}

/// Save the mode, or report that it could not be saved.
pub fn save_mode(file: Option<&Path>, mode: Option<IpcMode>) -> std::io::Result<()> {
    let file = file.ok_or(std::io::ErrorKind::NotFound)?;
    if let Some(folder) = file.parent() {
        std::fs::create_dir_all(folder)?;
    }
    // Replaced whole, so two windows saving at once, or a crash, cannot leave
    // a mix of two values.
    let draft = file.with_extension(format!("{}.tmp", std::process::id()));
    std::fs::write(&draft, mode.map_or("off", IpcMode::name))
        .and_then(|()| std::fs::rename(&draft, file))
        .inspect_err(|_| {
            let _ = std::fs::remove_file(&draft);
        })
}

/// Everything the server needs, once a mode was asked for.
pub fn prepare(
    mode: IpcMode,
    socket_override: Option<&str>,
    user: Option<&str>,
    token_env: Option<&str>,
    token_dir: Option<&Path>,
) -> Result<AgentIpcConfig, String> {
    Ok(AgentIpcConfig {
        mode,
        socket_name: socket_name(socket_override, user)?,
        token: load_or_create_token(token_dir, token_env)?,
    })
}

fn allowed_in_name(character: char) -> bool {
    character.is_ascii_alphanumeric() || matches!(character, '-' | '_' | '.')
}

/// An override is used as given or refused, so a client never has to guess the
/// name made from it. The user name is adapted instead.
pub fn socket_name(override_name: Option<&str>, user: Option<&str>) -> Result<String, String> {
    if let Some(name) = override_name.filter(|name| !name.is_empty()) {
        if name.len() > MAX_SOCKET_NAME || !name.chars().all(allowed_in_name) {
            return Err(
                "PDFREE_AGENT_SOCKET can have at most 100 letters, digits, dots, dashes and underscores."
                    .into(),
            );
        }
        return Ok(name.into());
    }
    let user: String = user
        .unwrap_or_default()
        .chars()
        .filter(|character| allowed_in_name(*character))
        .take(64)
        .collect();
    let user = if user.is_empty() { "user" } else { &user };
    Ok(format!("pdfree-agent-{user}"))
}
