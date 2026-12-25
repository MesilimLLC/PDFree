//! The command line. Secrets are only ever named by environment variable:
//! command lines are visible in process lists, so there is no password flag.

use clap::builder::{PossibleValuesParser, TypedValueParser};
use clap::error::{ContextKind, ContextValue, ErrorKind};
use clap::{ArgGroup, Args, CommandFactory, Parser, Subcommand, ValueEnum};
use std::ffi::OsString;
use std::path::PathBuf;

const PROGRAM: &str = "pdfree-cli";

#[derive(Debug, Parser)]
#[command(
    name = PROGRAM,
    version,
    about = "Machine-first PDF operations. Commands print one JSON report on stdout.",
    disable_help_subcommand = true
)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Command,
}

#[derive(Debug, Subcommand)]
pub enum Command {
    /// Report the version, commands and safety guarantees
    Capabilities,
    /// Print a JSON Schema
    Schema(SchemaArgs),
    /// Print the embedded agent guide
    Guide,
    /// Check that a PDF opens, and report the same facts as info
    Open(InputArgs),
    /// Report page count, page size, signature state and permissions
    Info(InputArgs),
    /// Extract text from pages
    Text(PagesArgs),
    /// Find text, ignoring case
    Search(SearchArgs),
    /// List the document outline
    Outlines(InputArgs),
    /// List links
    Links(OptionalPagesArgs),
    /// List notes and highlights
    Annotations(OptionalPagesArgs),
    /// List form fields and their values
    Forms(InputArgs),
    /// Render one page to a new PNG
    Render(RenderArgs),
    /// Apply a JSON batch of operations
    Edit(EditArgs),
    /// Copy the document to a new PDF
    SaveAs(SaveAsArgs),
    /// Rename the PDF within its folder
    Rename(RenameArgs),
    /// Copy pages to a new PDF
    Extract(ExtractArgs),
    /// Split the document into two new PDFs
    Split(SplitArgs),
    /// Detect form fields with offline OCR and write a new PDF
    DetectForms(DetectFormsArgs),
    /// Write a new PDF with an invisible OCR text layer on sparse pages
    MakeSearchable(MakeSearchableArgs),
    /// Sign a digital signature field into a new PDF
    Sign(SignArgs),
    /// Verify digital signatures
    Verify(InputArgs),
    /// Submit the document to the system printer
    Print(InputArgs),
    /// Delete cached form detection results from this user's cache folder
    ClearCache,
    /// Serve MCP over stdin and stdout until the client disconnects
    Mcp(McpArgs),
}

#[derive(Debug, Args)]
pub struct SchemaArgs {
    pub schema: SchemaName,
}

#[derive(Clone, Copy, Debug, ValueEnum)]
pub enum SchemaName {
    /// The envelope every command prints
    Report,
    /// The operations file read by edit
    Ops,
    /// The result of capabilities
    Capabilities,
}

#[derive(Debug, Args)]
pub struct SourceArgs {
    /// The PDF to work on
    #[arg(value_name = "PDF")]
    pub input: PathBuf,
    /// Environment variable holding the password that opens the PDF
    #[arg(long, value_name = "NAME")]
    pub password_env: Option<String>,
}

#[derive(Debug, Args)]
pub struct InputArgs {
    #[command(flatten)]
    pub source: SourceArgs,
    #[command(flatten)]
    pub limits: LimitArgs,
}

#[derive(Debug, Args)]
pub struct LimitArgs {
    /// Time limit for each step, in milliseconds
    #[arg(long, value_name = "MS", default_value_t = 20_000,
          value_parser = clap::value_parser!(u64).range(1..))]
    pub timeout_ms: u64,
}

#[derive(Debug, Args)]
pub struct PagesArgs {
    #[command(flatten)]
    pub common: InputArgs,
    /// Pages, counted from 1, such as 1-3,5
    #[arg(long, value_name = "RANGE")]
    pub pages: String,
}

#[derive(Debug, Args)]
pub struct OptionalPagesArgs {
    #[command(flatten)]
    pub common: InputArgs,
    /// Pages, counted from 1, such as 1-3,5; every page when omitted
    #[arg(long, value_name = "RANGE")]
    pub pages: Option<String>,
}

#[derive(Debug, Args)]
pub struct SearchArgs {
    #[command(flatten)]
    pub common: InputArgs,
    /// Text to find
    #[arg(long, value_name = "TEXT")]
    pub query: String,
    /// Stop after this many matches
    #[arg(long, value_name = "N", default_value_t = 1_000,
          value_parser = clap::value_parser!(u32).range(1..=10_000))]
    pub max_hits: u32,
}

#[derive(Debug, Args)]
pub struct RenderArgs {
    #[command(flatten)]
    pub common: InputArgs,
    /// Page, counted from 1
    #[arg(long, value_name = "N", value_parser = clap::value_parser!(u32).range(1..))]
    pub page: u32,
    /// Pixels per PDF point; 1.0 is 72 DPI
    #[arg(long, value_name = "X", default_value_t = 1.0)]
    pub scale: f32,
    /// Clockwise rotation in degrees
    #[arg(long, value_name = "DEGREES", default_value = "0",
          value_parser = PossibleValuesParser::new(["0", "90", "180", "270"])
              .try_map(|degrees| degrees.parse::<u16>()))]
    pub rotation: u16,
    /// PNG to create; it must not exist
    #[arg(long, value_name = "PNG")]
    pub output: PathBuf,
}

#[derive(Debug, Args)]
#[command(group = ArgGroup::new("destination").required(true).args(["output", "in_place"]))]
pub struct EditArgs {
    #[command(flatten)]
    pub common: InputArgs,
    /// Operations JSON file, or - to read it from stdin
    #[arg(long, value_name = "JSON")]
    pub ops: PathBuf,
    /// PDF to create; it must not exist
    #[arg(long, value_name = "PDF")]
    pub output: Option<PathBuf>,
    /// Replace the input PDF with the edited document
    #[arg(long)]
    pub in_place: bool,
}

#[derive(Debug, Args)]
pub struct SaveAsArgs {
    #[command(flatten)]
    pub common: InputArgs,
    /// PDF to create; it must not exist
    #[arg(long, value_name = "PDF")]
    pub output: PathBuf,
}

#[derive(Debug, Args)]
pub struct RenameArgs {
    #[command(flatten)]
    pub common: InputArgs,
    /// New filename, without a folder
    #[arg(long, value_name = "FILENAME")]
    pub name: String,
}

#[derive(Debug, Args)]
pub struct ExtractArgs {
    #[command(flatten)]
    pub common: InputArgs,
    /// Pages, counted from 1, such as 1-3,5
    #[arg(long, value_name = "RANGE")]
    pub pages: String,
    /// PDF to create; it must not exist
    #[arg(long, value_name = "PDF")]
    pub output: PathBuf,
}

#[derive(Debug, Args)]
pub struct SplitArgs {
    #[command(flatten)]
    pub common: InputArgs,
    /// Last page of the first part, counted from 1
    #[arg(long, value_name = "N", value_parser = clap::value_parser!(u32).range(1..))]
    pub after_page: u32,
    /// Existing folder that receives both parts
    #[arg(long, value_name = "DIR")]
    pub output_dir: PathBuf,
}

#[derive(Debug, Args)]
pub struct MakeSearchableArgs {
    #[command(flatten)]
    pub common: InputArgs,
    /// PDF to create; it must not exist
    #[arg(long, value_name = "PDF")]
    pub output: PathBuf,
    /// OCR language: eng or spa
    #[arg(long, value_name = "CODE", default_value = "eng")]
    pub language: String,
}

#[derive(Debug, Args)]
#[command(group = ArgGroup::new("scope").required(true).args(["pages", "document"]))]
pub struct DetectFormsArgs {
    #[command(flatten)]
    pub source: SourceArgs,
    /// Pages, counted from 1, such as 1-3,5
    #[arg(long, value_name = "RANGE")]
    pub pages: Option<String>,
    /// Scan every page
    #[arg(long)]
    pub document: bool,
    /// Add the detected fields to the output instead of only listing them
    #[arg(long)]
    pub confirm: bool,
    /// OCR language: eng or spa
    #[arg(long, value_name = "CODE", default_value = "eng")]
    pub language: String,
    /// PDF to create; it must not exist
    #[arg(long, value_name = "PDF")]
    pub output: PathBuf,
    /// Time limit for each step, in milliseconds; the whole scan is one step
    #[arg(long, value_name = "MS", default_value_t = 300_000,
          value_parser = clap::value_parser!(u64).range(1..))]
    pub timeout_ms: u64,
}

#[derive(Debug, Args)]
pub struct SignArgs {
    #[command(flatten)]
    pub common: InputArgs,
    /// Unsigned digital signature field, as listed by forms
    #[arg(long, value_name = "ID")]
    pub field_id: String,
    /// PKCS#12 certificate file (.p12 or .pfx)
    #[arg(long, value_name = "FILE")]
    pub certificate: PathBuf,
    /// Environment variable holding the certificate password
    #[arg(long, value_name = "NAME")]
    pub certificate_password_env: String,
    /// PDF to create; it must not exist
    #[arg(long, value_name = "PDF")]
    pub output: PathBuf,
}

#[derive(Debug, Args)]
pub struct McpArgs {
    /// Offer only tools that create no files and change no document
    #[arg(long, conflicts_with_all = [
        "allow_in_place_save", "allow_rename", "allow_signing", "allow_print",
    ])]
    pub read_only: bool,
    /// Offer pdfree_save, which replaces the opened PDF
    #[arg(long)]
    pub allow_in_place_save: bool,
    /// Offer pdfree_rename, which moves the opened PDF
    #[arg(long)]
    pub allow_rename: bool,
    /// Offer pdfree_sign
    #[arg(long)]
    pub allow_signing: bool,
    /// Offer pdfree_print, which uses the default printer
    #[arg(long)]
    pub allow_print: bool,
    /// Documents that can be open at once, from 1 to 16
    #[arg(long, value_name = "N", default_value_t = 4,
          value_parser = clap::value_parser!(u8).range(1..=16))]
    pub max_docs: u8,
    #[command(flatten)]
    pub limits: LimitArgs,
}

/// Every command name, read from the command tree so it cannot drift.
pub fn command_names() -> Vec<String> {
    Cli::command()
        .get_subcommands()
        .map(|command| command.get_name().to_owned())
        .collect()
}

/// The command a report is about, known even when parsing fails. Anything that
/// is not a real command name is left out rather than echoed.
pub fn command_name(arguments: &[OsString]) -> String {
    arguments
        .get(1)
        .and_then(|argument| argument.to_str())
        .and_then(|argument| command_names().into_iter().find(|name| name == argument))
        .unwrap_or_else(|| PROGRAM.to_owned())
}

/// Explain a parse failure in one line. clap's own text quotes the offending
/// value, which could be a password typed in the wrong place, so only names
/// this program defines, or the name part of an unknown flag, are repeated.
pub fn parse_message(error: &clap::Error) -> String {
    let argument = || match error.get(ContextKind::InvalidArg) {
        Some(ContextValue::String(name)) => Some(name.clone()),
        Some(ContextValue::Strings(names)) => Some(names.join(", ")),
        _ => None,
    };
    match error.kind() {
        // Not repeated: a stray password can also start with dashes.
        ErrorKind::UnknownArgument => {
            "unknown option or unexpected argument; add --help to see what this command accepts"
                .to_owned()
        }
        ErrorKind::InvalidValue | ErrorKind::ValueValidation => {
            let mut message = match argument() {
                Some(name) => format!("invalid value for {name}"),
                None => "invalid option value".to_owned(),
            };
            if let Some(ContextValue::Strings(values)) = error.get(ContextKind::ValidValue)
                && !values.is_empty()
            {
                message.push_str(&format!("; use one of: {}", values.join(", ")));
            }
            message
        }
        ErrorKind::MissingRequiredArgument => match argument() {
            Some(names) => format!("missing required arguments: {names}"),
            None => "missing required arguments".to_owned(),
        },
        ErrorKind::ArgumentConflict => {
            let other = match error.get(ContextKind::PriorArg) {
                Some(ContextValue::String(name)) => Some(name.clone()),
                Some(ContextValue::Strings(names)) => Some(names.join(", ")),
                _ => None,
            };
            match (argument(), other) {
                (Some(name), Some(other)) if name == other => {
                    format!("{name} can be given only once")
                }
                (Some(name), Some(other)) => format!("{name} cannot be used with {other}"),
                _ => "conflicting arguments".to_owned(),
            }
        }
        ErrorKind::InvalidSubcommand => {
            "unknown command; run pdfree-cli capabilities to list commands".to_owned()
        }
        ErrorKind::MissingSubcommand | ErrorKind::DisplayHelpOnMissingArgumentOrSubcommand => {
            "a command is required; run pdfree-cli capabilities to list commands".to_owned()
        }
        ErrorKind::InvalidUtf8 => "arguments must be valid Unicode".to_owned(),
        _ => "invalid command line".to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_command_tree_is_consistent() {
        Cli::command().debug_assert();
    }

    #[test]
    fn no_option_accepts_a_password_value() {
        for command in Cli::command().get_subcommands() {
            for argument in command.get_arguments() {
                let id = argument.get_id().as_str();
                assert!(
                    !id.contains("password") || id.ends_with("_env"),
                    "{} takes a secret through {id}",
                    command.get_name()
                );
            }
        }
    }
}
