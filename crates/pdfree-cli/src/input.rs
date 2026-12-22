//! Turning command-line arguments into validated inputs. Everything here runs
//! before a document is opened.

use crate::cli::{InputArgs, SourceArgs};
use pdfree_automation::{AutoError, AutomationSession, OpenOptions};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// A checked but unopened input. The password is read before the path is
/// looked at, so a missing variable says nothing about the document.
pub struct Source {
    path: PathBuf,
    password: Option<String>,
    timeout: Duration,
}

impl Source {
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
        AutomationSession::open(OpenOptions {
            path: self.path,
            password: self.password,
            timeout: self.timeout,
            open_timeout: None,
        })
    }
}

impl TryFrom<&InputArgs> for Source {
    type Error = AutoError;

    fn try_from(args: &InputArgs) -> Result<Self, AutoError> {
        Self::new(&args.source, args.limits.timeout_ms)
    }
}

/// Read a secret from the named environment variable. Errors name the variable
/// and never its value. A name that is not identifier-shaped is not repeated
/// either: it may be the secret itself, passed by mistake.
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
    let problem = |what: &str| {
        AutoError::with_details(
            pdfree_protocol::ERR_INVALID_INPUT,
            format!("environment variable {name} {what}"),
            false,
            serde_json::json!({ "environment_variable": name }),
        )
    };
    match std::env::var(name) {
        Ok(value) if value.is_empty() => Err(problem("is empty")),
        Ok(value) => Ok(value),
        Err(std::env::VarError::NotPresent) => Err(problem("is not set")),
        Err(std::env::VarError::NotUnicode(_)) => Err(problem("is not valid Unicode")),
    }
}

/// Resolve a path against the invocation's working directory. Reports are
/// JSON, so a path that is not Unicode could not be returned to the caller.
pub fn absolute(path: &Path) -> Result<PathBuf, AutoError> {
    if path.to_str().is_none() {
        return Err(AutoError::invalid_input("paths must be valid Unicode"));
    }
    std::path::absolute(path)
        .map_err(|error| AutoError::invalid_input(format!("could not resolve a path: {error}")))
}

pub fn has_extension(path: &Path, allowed: &[&str]) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            allowed
                .iter()
                .any(|allowed| extension.eq_ignore_ascii_case(allowed))
        })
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
