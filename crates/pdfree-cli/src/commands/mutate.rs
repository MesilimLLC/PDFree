//! Commands that write files. Output rules are checked before the document is
//! opened, so a rejected command has no effect.

use crate::cli::{
    EditArgs, ExtractArgs, MakeSearchableArgs, RenameArgs, RenderArgs, SaveAsArgs, SplitArgs,
};
use crate::input::{Source, absolute, load_ops, select_pages};
use crate::reporting::{Done, Failure, Outcome, respond};
use pdfree_automation::{AutoError, MutationResult, OutputResult, validate_new_output};
use pdfree_protocol::Diagnostic;
use serde::Serialize;
use std::path::{Path, PathBuf};

#[derive(Serialize)]
struct EditResult {
    #[serde(flatten)]
    mutation: MutationResult,
    action: String,
    bytes: u64,
}

pub fn render(args: RenderArgs) -> Outcome {
    respond("render", Some(&args.common.source.input), || {
        let source = Source::try_from(&args.common)?;
        let output = new_output(&args.output, "png")?;
        let result =
            source
                .open()?
                .render_page(args.page as usize, args.scale, args.rotation, &output)?;
        Ok(Done {
            output: Some(result.output.clone()),
            result,
        })
    })
}

pub fn edit(args: EditArgs) -> Outcome {
    respond("edit", Some(&args.common.source.input), || {
        let source = Source::try_from(&args.common)?;
        // clap guarantees exactly one of --output and --in-place.
        let output = args
            .output
            .as_deref()
            .map(|output| new_output(output, "pdf"))
            .transpose()?;
        let batch = load_ops(&args.ops, &mut std::io::stdin().lock())?;

        let session = source.open()?;
        let mut mutation = session.apply_ops(&batch)?;
        let saved = match &output {
            Some(output) => session.save_as(output),
            None => session.save(),
        };
        match saved {
            Ok(saved) => {
                mutation.dirty = false;
                Ok(Done {
                    output: Some(saved.output),
                    result: EditResult {
                        mutation,
                        action: saved.action,
                        bytes: saved.bytes,
                    },
                })
            }
            Err(error) => Err(edited_but_not_saved(
                mutation,
                error,
                session.is_outcome_unknown(),
            )),
        }
    })
}

/// The edit worked in memory and writing it failed. The caller can fix the
/// output and run the command again, except when the write's outcome is
/// unknown — after a timeout, a disconnect, or a recovery failure — because
/// then the file may have been written, and a second in-place edit would
/// apply twice. The session tracks that state itself; keying on the timeout
/// error code alone would miss the other ways it happens.
fn edited_but_not_saved(
    mut mutation: MutationResult,
    error: AutoError,
    outcome_unknown: bool,
) -> Failure {
    let mut diagnostics = std::mem::take(&mut mutation.diagnostics);
    diagnostics.push(if outcome_unknown {
        Diagnostic::warning(
            "mutation_applied_output_unknown",
            "The operations were applied in memory, but the result may or may not have been saved. Check the file before running this again.",
        )
    } else {
        Diagnostic::warning(
            "mutation_applied_output_failed",
            "The operations were applied in memory, but the result was not saved.",
        )
    });
    Failure {
        error: Box::new(error),
        result: Some(serde_json::json!({ "partial": mutation })),
        diagnostics,
    }
}

pub fn make_searchable(args: MakeSearchableArgs) -> Outcome {
    respond("make-searchable", Some(&args.common.source.input), || {
        pdfree_automation::validate_ocr_language(&args.language)?;
        let source = Source::try_from(&args.common)?;
        let output = new_output(&args.output, "pdf")?;
        let pages = pdfree_automation::write_searchable_copy_with_cancel(
            source.path(),
            &output,
            &args.language,
            source.password(),
            &std::sync::atomic::AtomicBool::new(false),
        )
        .map_err(AutoError::engine)?;
        Ok(Done {
            output: Some(output.clone()),
            result: serde_json::json!({
                "pages_with_text_layer": pages,
                "language": args.language,
            }),
        })
    })
}

pub fn save_as(args: SaveAsArgs) -> Outcome {
    respond("save-as", Some(&args.common.source.input), || {
        let source = Source::try_from(&args.common)?;
        let output = new_output(&args.output, "pdf")?;
        Ok(wrote(source.open()?.save_as(&output)?))
    })
}

pub fn rename(args: RenameArgs) -> Outcome {
    respond("rename", Some(&args.common.source.input), || {
        let source = Source::try_from(&args.common)?;
        viewer_core::validate_pdf_name(&args.name).map_err(AutoError::invalid_input)?;
        // A session works on the file behind a link, so renaming would move
        // that file and leave the link broken.
        if absolute(&args.common.source.input)?.is_symlink() {
            return Err(AutoError::invalid_input(
                "the input is a symbolic link; rename the file it points to",
            )
            .into());
        }
        Ok(wrote(source.open()?.rename(&args.name)?))
    })
}

pub fn extract(args: ExtractArgs) -> Outcome {
    respond("extract", Some(&args.common.source.input), || {
        let source = Source::try_from(&args.common)?;
        let output = new_output(&args.output, "pdf")?;
        let session = source.open()?;
        let pages = select_pages(&session, &args.pages)?;
        Ok(wrote(session.extract(&pages, &output)?))
    })
}

pub fn split(args: SplitArgs) -> Outcome {
    respond("split", Some(&args.common.source.input), || {
        let source = Source::try_from(&args.common)?;
        let directory = absolute(&args.output_dir)?;
        if !directory.is_dir() {
            return Err(AutoError::invalid_input(format!(
                "output directory does not exist: {}",
                directory.display()
            ))
            .into());
        }
        let result = source.open()?.split(args.after_page as usize, &directory)?;
        Ok(Done {
            output: Some(result.directory.clone()),
            result,
        })
    })
}

/// Resolve an output path and require that nothing is there yet.
pub fn new_output(path: &Path, extension: &str) -> Result<PathBuf, AutoError> {
    let output = absolute(path)?;
    validate_new_output(&output, extension)?;
    Ok(output)
}

fn wrote(result: OutputResult) -> Done<OutputResult> {
    Done {
        output: Some(result.output.clone()),
        result,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failed_save_still_reports_the_edit() {
        let failure = edited_but_not_saved(
            MutationResult {
                revision: 1,
                dirty: true,
                can_undo: true,
                can_redo: false,
                focus_page: None,
                changed_pages: vec![2],
                operation_count: 1,
                diagnostics: vec![Diagnostic::warning("not_secure_redaction", "careful")],
            },
            AutoError::output_exists("output already exists"),
            false,
        );
        assert_eq!(failure.error.code, "output_exists");
        let codes: Vec<_> = failure
            .diagnostics
            .iter()
            .map(|diagnostic| diagnostic.code.as_str())
            .collect();
        assert_eq!(
            codes,
            ["not_secure_redaction", "mutation_applied_output_failed"]
        );
        let result = failure.result.unwrap();
        assert_eq!(result["partial"]["revision"], 1);
        assert_eq!(result["partial"]["dirty"], true);
    }

    #[test]
    fn a_save_whose_outcome_is_unknown_is_not_called_unsaved() {
        let failure = edited_but_not_saved(
            MutationResult {
                revision: 1,
                dirty: true,
                can_undo: true,
                can_redo: false,
                focus_page: None,
                changed_pages: Vec::new(),
                operation_count: 1,
                diagnostics: Vec::new(),
            },
            AutoError::timeout("timed out"),
            true,
        );
        assert_eq!(
            failure.diagnostics[0].code,
            "mutation_applied_output_unknown"
        );
    }

    #[test]
    fn a_timeout_with_a_known_outcome_is_called_unsaved() {
        // The error code alone does not decide: a timeout before anything was
        // dispatched is a known outcome, so the session reports it clear.
        let failure = edited_but_not_saved(
            MutationResult {
                revision: 1,
                dirty: true,
                can_undo: true,
                can_redo: false,
                focus_page: None,
                changed_pages: Vec::new(),
                operation_count: 1,
                diagnostics: Vec::new(),
            },
            AutoError::timeout("timed out"),
            false,
        );
        assert_eq!(
            failure.diagnostics[0].code,
            "mutation_applied_output_failed"
        );
    }
}
