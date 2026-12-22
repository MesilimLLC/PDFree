//! What this server process allows, fixed when it starts.

use crate::cli::McpArgs;

pub struct McpPolicy {
    pub read_only: bool,
    pub allow_in_place_save: bool,
    pub allow_rename: bool,
    pub allow_signing: bool,
    pub allow_print: bool,
    pub max_docs: usize,
    pub timeout_ms: u64,
}

/// When a tool exists at all. A tool that is not allowed is neither listed nor
/// callable.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Gate {
    Always,
    /// Every mode except `--read-only`.
    Writes,
    InPlaceSave,
    Rename,
    Signing,
    Print,
}

impl McpPolicy {
    pub fn allows(&self, gate: Gate) -> bool {
        match gate {
            Gate::Always => true,
            Gate::Writes => !self.read_only,
            Gate::InPlaceSave => self.allow_in_place_save,
            Gate::Rename => self.allow_rename,
            Gate::Signing => self.allow_signing,
            Gate::Print => self.allow_print,
        }
    }
}

/// clap has already checked the ranges and refused `--read-only` together with
/// any `--allow-*` flag.
impl From<McpArgs> for McpPolicy {
    fn from(args: McpArgs) -> Self {
        Self {
            read_only: args.read_only,
            allow_in_place_save: args.allow_in_place_save,
            allow_rename: args.allow_rename,
            allow_signing: args.allow_signing,
            allow_print: args.allow_print,
            max_docs: usize::from(args.max_docs),
            timeout_ms: args.limits.timeout_ms,
        }
    }
}
