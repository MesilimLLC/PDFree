//! Central dispatch. Handlers return an [`Outcome`]; only `main` writes it.

use crate::cli::{Cli, Command, command_name, parse_message};
use crate::commands::{advanced, mutate, read, utility};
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
        Command::Open(args) => read::open(args),
        Command::Info(args) => read::info(args),
        Command::Text(args) => read::text(args),
        Command::Search(args) => read::search(args),
        Command::Outlines(args) => read::outlines(args),
        Command::Links(args) => read::links(args),
        Command::Annotations(args) => read::annotations(args),
        Command::Forms(args) => read::forms(args),
        Command::Render(args) => mutate::render(args),
        Command::Edit(args) => mutate::edit(args),
        Command::SaveAs(args) => mutate::save_as(args),
        Command::Rename(args) => mutate::rename(args),
        Command::Extract(args) => mutate::extract(args),
        Command::Split(args) => mutate::split(args),
        Command::DetectForms(args) => advanced::detect_forms(args),
        Command::MakeSearchable(args) => mutate::make_searchable(args),
        Command::Sign(args) => advanced::sign(args),
        Command::Verify(args) => advanced::verify(args),
        Command::Print(args) => advanced::print(args),
        Command::ClearCache => advanced::clear_cache(),
        Command::Mcp(args) => crate::mcp::run(args),
    }
}
