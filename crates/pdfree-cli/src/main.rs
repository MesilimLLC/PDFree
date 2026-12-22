//! `pdfree-cli`: a machine-first JSON command surface over
//! `pdfree-automation`.
//!
//! Every operational command writes exactly one JSON envelope and a newline to
//! stdout. `schema`, `guide`, `--help` and `--version` are the exceptions.

mod cli;
mod commands;
mod guide;
mod input;
mod mcp;
mod reporting;
mod run;

use std::ffi::OsString;

fn main() {
    std::process::exit(main_exit());
}

fn main_exit() -> i32 {
    // A panic must still produce one envelope, and its message could quote
    // document text, so the default hook's stderr report is suppressed.
    std::panic::set_hook(Box::new(|_| {}));
    let arguments: Vec<OsString> = std::env::args_os().collect();
    let command = cli::command_name(&arguments);
    let outcome = std::panic::catch_unwind(|| run::run_arguments(&arguments))
        .unwrap_or_else(|_| reporting::internal_error(&command));
    // A silent outcome writes nothing, so it must not touch the stdout lock:
    // the MCP server's last protocol write can still hold it behind a client
    // that stopped reading, and waiting for it here would hang the exit
    // beyond every grace period the server already spent.
    if matches!(outcome.body, reporting::Body::Silent) {
        return outcome.exit_code;
    }
    match reporting::write_outcome(&outcome, &mut std::io::stdout().lock()) {
        Ok(()) => outcome.exit_code,
        // Nobody is reading the report, so the exit code is all that is left.
        Err(_) => 1,
    }
}
