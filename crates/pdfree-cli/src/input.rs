//! Turning command-line arguments into validated inputs. Everything here runs
//! before a document is opened.

use crate::cli::{InputArgs, SourceArgs};
use pdfree_automation::{AutoError, AutomationSession, OpenOptions};
use pdfree_protocol::{EditOp, OpBatch, SignatureMarkWire};
use serde_json::Value;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Operations files hold instructions, not page content, so anything larger is
/// a mistake.
const MAX_OPS_BYTES: u64 = 16 * 1024 * 1024;

/// A checked but unopened input. The password is read before the path is
/// looked at, so a missing variable says nothing about the document.
pub struct Source {
    path: PathBuf,
    password: Option<String>,
    timeout: Duration,
}

impl Source {
    pub fn path(&self) -> &std::path::Path {
        &self.path
    }

    pub fn password(&self) -> Option<&str> {
        self.password.as_deref()
    }

    pub fn new(source: &SourceArgs, timeout_ms: u64) -> Result<Self, AutoError> {
        let password = source
            .password_env
            .as_deref()
            .map(load_secret_env)
            .transpose()?;
        let path = absolute(&source.input)?;
        if !has_extension(&path, &["pdf"]) {
            return Err(AutoError::invalid_input(
                "the input must be a file with the .pdf extension",
            ));
        }
        Ok(Self {
            path,
            password,
            timeout: Duration::from_millis(timeout_ms),
        })
    }

    pub fn open(self) -> Result<AutomationSession, AutoError> {
        let session = AutomationSession::open(OpenOptions {
            path: self.path,
            password: self.password,
            timeout: self.timeout,
            open_timeout: None,
        })?;
        // Every command reports and then ends the process. A close that
        // synchronously joined the engine would nullify a timeout by waiting
        // for the very work that outlived it, so the join always moves onto
        // the session's cleanup thread. Shutdown is still requested; nothing
        // is abandoned.
        session.detach_on_close();
        Ok(session)
    }
}

impl TryFrom<&InputArgs> for Source {
    type Error = AutoError;

    fn try_from(args: &InputArgs) -> Result<Self, AutoError> {
        Self::new(&args.source, args.limits.timeout_ms)
    }
}

/// Read a secret from the named environment variable. Errors never contain its
/// value, and they repeat the name only when such a variable exists: any other
/// name may be the secret itself, passed by mistake.
pub fn load_secret_env(name: &str) -> Result<String, AutoError> {
    let identifier = !name.is_empty()
        && !name.starts_with(|first: char| first.is_ascii_digit())
        && name
            .chars()
            .all(|character| character.is_ascii_alphanumeric() || character == '_');
    if !identifier {
        return Err(AutoError::invalid_input(
            "password options take the name of an environment variable (letters, digits and underscores), not a password",
        ));
    }
    // The variable's name is never repeated, not even when it is set: the
    // option exists to keep secrets off the command line, and a password
    // typed there by mistake is indistinguishable from a name. The caller
    // knows what they passed, so repeating it would only risk exposure.
    match std::env::var(name) {
        Ok(value) if value.is_empty() => Err(AutoError::invalid_input(
            "the environment variable named by the password option is empty",
        )),
        Ok(value) => Ok(value),
        Err(std::env::VarError::NotPresent) => Err(AutoError::invalid_input(
            "the environment variable named by the password option is not set",
        )),
        Err(std::env::VarError::NotUnicode(_)) => Err(AutoError::invalid_input(
            "the environment variable named by the password option is not valid Unicode",
        )),
    }
}

/// Resolve a path against the invocation's working directory. Reports are
/// JSON, so a path that is not Unicode could not be returned to the caller.
pub fn absolute(path: &Path) -> Result<PathBuf, AutoError> {
    if path.to_str().is_none() {
        return Err(AutoError::invalid_input("paths must be valid Unicode"));
    }
    let resolved = std::path::absolute(path)
        .map_err(|error| AutoError::invalid_input(format!("could not resolve a path: {error}")))?;
    // The working directory can add a part that is not Unicode.
    if resolved.to_str().is_none() {
        return Err(AutoError::invalid_input("paths must be valid Unicode"));
    }
    Ok(resolved)
}

fn has_extension(path: &Path, allowed: &[&str]) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            allowed
                .iter()
                .any(|allowed| extension.eq_ignore_ascii_case(allowed))
        })
}

/// Check a signing certificate as far as possible without its password.
pub fn certificate_file(path: &Path) -> Result<PathBuf, AutoError> {
    let certificate = absolute(path)?;
    if !has_extension(&certificate, &["p12", "pfx"]) {
        return Err(AutoError::invalid_input(
            "the certificate must be a PKCS#12 file with the .p12 or .pfx extension",
        ));
    }
    if !certificate.is_file() {
        return Err(AutoError::invalid_input(format!(
            "certificate {} is unavailable",
            certificate.display()
        )));
    }
    Ok(certificate)
}

/// Parse a page range against the open document. `parse_pages` returns
/// zero-based indices; automation takes 1-based pages.
pub fn select_pages(session: &AutomationSession, range: &str) -> Result<Vec<usize>, AutoError> {
    let total = session.info()?.pages as usize;
    Ok(viewer_core::parse_pages(range, total)
        .map_err(AutoError::invalid_input)?
        .into_iter()
        .map(|page| page + 1)
        .collect())
}

/// Read and validate an operations batch from a file, or from stdin for `-`.
/// Relative paths inside the batch resolve against the operations file's
/// folder, or the working directory when the batch comes from stdin.
pub fn load_ops(source: &Path, stdin: &mut impl Read) -> Result<OpBatch, AutoError> {
    let (bytes, base) = if source == Path::new("-") {
        (read_ops(stdin)?, absolute(Path::new("."))?)
    } else {
        let path = absolute(source)?;
        let mut file = std::fs::File::open(&path).map_err(|error| {
            AutoError::invalid_input(format!(
                "operations file {} is unavailable: {error}",
                path.display()
            ))
        })?;
        let base = path
            .parent()
            .map(Path::to_path_buf)
            .ok_or_else(|| AutoError::invalid_input("operations file has no folder"))?;
        (read_ops(&mut file)?, base)
    };
    let mut batch = parse_ops(&bytes)?;
    batch
        .validate()
        .map_err(|error| AutoError::invalid_input(error.to_string()))?;
    for path in batch_paths(&mut batch) {
        *path = absolute(&base.join(&*path))?;
    }
    Ok(batch)
}

/// Every file that a batch reads.
pub fn batch_paths(batch: &mut OpBatch) -> impl Iterator<Item = &mut PathBuf> {
    batch
        .operations
        .iter_mut()
        .flat_map(|operation| match operation {
            EditOp::InsertPdf { paths, .. } | EditOp::MergePdf { paths } => paths.iter_mut(),
            EditOp::PlaceVisualSignature {
                mark: SignatureMarkWire::ImagePath { path },
                ..
            } => std::slice::from_mut(path).iter_mut(),
            _ => Default::default(),
        })
}

fn read_ops(reader: &mut impl Read) -> Result<Vec<u8>, AutoError> {
    let mut bytes = Vec::new();
    reader
        .take(MAX_OPS_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| {
            AutoError::invalid_input(format!("could not read the operations JSON: {error}"))
        })?;
    if bytes.len() as u64 > MAX_OPS_BYTES {
        return Err(AutoError::invalid_input(
            "the operations JSON is larger than 16 MiB",
        ));
    }
    Ok(bytes)
}

/// Parse exactly one batch.
fn parse_ops(bytes: &[u8]) -> Result<OpBatch, AutoError> {
    // Windows editors and PowerShell often add a byte order mark.
    let bytes = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
    if let Ok(batch) = serde_json::from_slice(bytes) {
        return Ok(batch);
    }
    // Something is wrong. Parse in steps to say where.
    let value: Value = serde_json::from_slice(bytes).map_err(|error| {
        AutoError::invalid_input(format!(
            "the operations file is not one valid JSON document (line {}, column {})",
            error.line(),
            error.column()
        ))
    })?;
    // `Value` keeps only the last of two equal keys. A batch that parses here
    // but not above therefore contained a duplicate, and accepting it would
    // drop one of the two silently; a batch that fails here carries the
    // detailed reason.
    batch_from_value(value)?;
    Err(AutoError::invalid_input(
        "the operations JSON contains the same key twice in one object",
    ))
}

/// Read a batch from parsed JSON. serde quotes the values it rejects, and those
/// can be document text, so errors only say where the problem is and, for a
/// missing field, which field it is.
pub fn batch_from_value(value: Value) -> Result<OpBatch, AutoError> {
    let bad_operation = value
        .get("operations")
        .and_then(Value::as_array)
        .and_then(|operations| {
            operations
                .iter()
                .enumerate()
                .find_map(|(index, operation)| {
                    serde_json::from_value::<EditOp>(operation.clone())
                        .err()
                        .map(|error| (format!("operations[{index}]"), error))
                })
        });
    let (place, error) = match bad_operation {
        Some(problem) => problem,
        None => match serde_json::from_value(value) {
            // Tool arguments arrive as values rather than text, so there is
            // no earlier typed parse to disagree with this one: a batch that
            // matches the schema is a success here.
            Ok(batch) => return Ok(batch),
            Err(error) => ("the operations document".to_owned(), error),
        },
    };
    let error = error.to_string();
    let reason = if error.starts_with("missing field `") {
        error.as_str()
    } else {
        "does not match the schema"
    };
    Err(AutoError::invalid_input(format!(
        "{place}: {reason}; see pdfree-cli schema ops"
    )))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn schema_errors_name_the_operation_without_quoting_its_values() {
        let error = parse_ops(
            br#"{"schema_version":1,"operations":[{"type":"undo"},{"type":"add_note","page":"private text","x":1,"y":1,"text":"n"}]}"#,
        )
        .unwrap_err();
        assert!(error.message.contains("operations[1]"), "{error}");
        assert!(!error.message.contains("private text"), "{error}");

        let error = parse_ops(
            br#"{"schema_version":1,"operations":[{"type":"add_note","page":1,"x":1,"y":1}]}"#,
        )
        .unwrap_err();
        assert!(error.message.contains("missing field `text`"), "{error}");
    }

    #[test]
    fn a_byte_order_mark_is_accepted_and_trailing_json_is_not() {
        let batch = r#"{"schema_version":1,"operations":[{"type":"undo"}]}"#;
        assert!(parse_ops(format!("\u{feff}{batch}").as_bytes()).is_ok());
        let error = parse_ops(format!("{batch}{batch}").as_bytes()).unwrap_err();
        assert_eq!(error.code, "invalid_input");
    }

    #[test]
    fn a_valid_batch_parses_from_tool_arguments() {
        // The MCP server hands over parsed JSON, so this path is the only
        // parse a tool call ever gets. It must accept what the file path
        // accepts — a regression here rejects every batch with the duplicate
        // key error, because only that path knows why the two parses differ.
        let value: Value = serde_json::from_str(
            r#"{"schema_version":1,"operations":[{"type":"undo"},{"type":"redo"}]}"#,
        )
        .unwrap();
        let batch = batch_from_value(value).unwrap();
        assert_eq!(batch.operations.len(), 2);
    }

    #[test]
    fn repeated_keys_are_rejected_instead_of_dropping_operations() {
        for batch in [
            r#"{"schema_version":1,"operations":[{"type":"undo"}],"operations":[{"type":"redo"}]}"#,
            r#"{"schema_version":1,"operations":[{"type":"delete_pages","pages":[1],"pages":[2]}]}"#,
        ] {
            let error = parse_ops(batch.as_bytes()).unwrap_err();
            assert_eq!(error.code, "invalid_input");
            assert!(error.message.contains("twice"), "{error}");
        }
    }

    #[test]
    fn oversized_operations_are_rejected() {
        let error = read_ops(&mut std::io::repeat(b' ')).unwrap_err();
        assert_eq!(error.code, "invalid_input");
    }
}
