//! Central dispatch. Handlers return an [`Outcome`]; only `main` writes it.

use crate::cli::{Cli, Command, command_name, parse_message};
use crate::commands::utility;
use crate::reporting::{Outcome, usage_error};
use clap::Parser;
use clap::error::ErrorKind;
use std::ffi::OsString;

pub fn run_arguments(arguments: &[OsString]) -> Outcome {
    match Cli::try_parse_from(arguments) {
        Ok(cli) => run(cli),
        Err(error)
            if matches!(
                error.kind(),
                ErrorKind::DisplayHelp | ErrorKind::DisplayVersion
            ) =>
        {
            Outcome::text(error.render().to_string())
        }
        Err(error) => usage_error(&command_name(arguments), parse_message(&error)),
    }
}

pub fn run(cli: Cli) -> Outcome {
    match cli.command {
        Command::Capabilities => utility::capabilities(),
        Command::Schema(args) => utility::schema(args.schema),
        Command::Guide => utility::guide(),
        _ => usage_error("pdfree-cli", "this command is not available yet"),
    }
}
