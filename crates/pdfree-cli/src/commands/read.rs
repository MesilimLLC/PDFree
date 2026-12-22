//! Read-only document commands.

use crate::cli::{InputArgs, OptionalPagesArgs, PagesArgs, SearchArgs};
use crate::input::{Source, select_pages};
use crate::reporting::{Done, Outcome, respond};
use pdfree_automation::{AutoError, AutomationSession, DocumentInfoResult, PageTextResult};
use serde::Serialize;

#[derive(Serialize)]
struct ProbeResult {
    #[serde(flatten)]
    info: DocumentInfoResult,
    /// The document was closed again; no session outlives the command.
    probe_only: bool,
}

#[derive(Serialize)]
struct TextResult {
    revision: u64,
    pages: Vec<PageTextResult>,
}

pub fn open(args: InputArgs) -> Outcome {
    query("open", &args, |session| {
        Ok(ProbeResult {
            info: session.info()?,
            probe_only: true,
        })
    })
}

pub fn info(args: InputArgs) -> Outcome {
    query("info", &args, AutomationSession::info)
}

pub fn text(args: PagesArgs) -> Outcome {
    query("text", &args.common, |session| {
        let pages = session.text(&select_pages(session, &args.pages)?)?;
        Ok(TextResult {
            revision: session.revision(),
            pages,
        })
    })
}

pub fn search(args: SearchArgs) -> Outcome {
    query("search", &args.common, |session| {
        session.search(&args.query, args.max_hits as usize)
    })
}

pub fn outlines(args: InputArgs) -> Outcome {
    query("outlines", &args, AutomationSession::outlines)
}

pub fn links(args: OptionalPagesArgs) -> Outcome {
    query("links", &args.common, |session| {
        session.links(optional_pages(session, args.pages.as_deref())?.as_deref())
    })
}

pub fn annotations(args: OptionalPagesArgs) -> Outcome {
    query("annotations", &args.common, |session| {
        session.annotations(optional_pages(session, args.pages.as_deref())?.as_deref())
    })
}

pub fn forms(args: InputArgs) -> Outcome {
    query("forms", &args, AutomationSession::forms)
}

/// Open the document, read one thing from it and report that.
pub fn query<T: Serialize>(
    command: &str,
    args: &InputArgs,
    read: impl FnOnce(&AutomationSession) -> Result<T, AutoError>,
) -> Outcome {
    query_inner(command, args, read, true)
}

/// `query` for operations that have effects outside the document, such as
/// printing. After a timeout the session is never leaked: it stages copies
/// whose cleanup is driven by the engine reaching a terminal state, and
/// forgetting the session would abandon them. Closing requests shutdown and
/// the print cancels at its next checkpoint instead, so the exit is still
/// bounded — just by cancellation responsiveness rather than nothing.
pub fn query_effect<T: Serialize>(
    command: &str,
    args: &InputArgs,
    read: impl FnOnce(&AutomationSession) -> Result<T, AutoError>,
) -> Outcome {
    query_inner(command, args, read, false)
}

fn query_inner<T: Serialize>(
    command: &str,
    args: &InputArgs,
    read: impl FnOnce(&AutomationSession) -> Result<T, AutoError>,
    leak_on_timeout: bool,
) -> Outcome {
    respond(command, Some(&args.source.input), || {
        let session = Source::try_from(args)?.open()?;
        let result = read(&session);
        if leak_on_timeout
            && result
                .as_ref()
                .is_err_and(|error| error.code == pdfree_protocol::ERR_TIMEOUT)
        {
            // Closing the session would wait for the work that timed out. The
            // process ends right after the report, and a read leaves nothing
            // to clean up.
            std::mem::forget(session);
        }
        Ok(Done::read(result?))
    })
}

fn optional_pages(
    session: &AutomationSession,
    range: Option<&str>,
) -> Result<Option<Vec<usize>>, AutoError> {
    range.map(|range| select_pages(session, range)).transpose()
}
