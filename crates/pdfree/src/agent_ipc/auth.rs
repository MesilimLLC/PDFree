//! The shared secret a client must present. It comes from the environment or
//! from a file only this user can read, and it never appears in a message.

use std::{fs, io::Write, path::Path};

const TOKEN_FILE: &str = "agent-token";
const TOKEN_BYTES: usize = 32;
/// The socket answers guesses quickly, so a very short token is not a secret.
const MIN_TOKEN_CHARS: usize = 16;

/// Use the environment's token, or the stored one, creating it if needed.
pub fn load_or_create_token(
    config_dir: Option<&Path>,
    env_value: Option<&str>,
) -> Result<String, String> {
    if let Some(token) = env_value.filter(|token| !token.is_empty()) {
        if token.chars().count() < MIN_TOKEN_CHARS || token.chars().any(char::is_control) {
            return Err(format!(
                "PDFREE_AGENT_TOKEN must have at least {MIN_TOKEN_CHARS} characters and no control characters."
            ));
        }
        return Ok(token.into());
    }
    let directory = config_dir.ok_or("The settings folder for the agent token was not found.")?;
    let path = directory.join(TOKEN_FILE);
    if let Some(token) = read_token(&path)? {
        return Ok(token);
    }
    fs::create_dir_all(directory)
        .map_err(|error| format!("Could not create the settings folder ({}).", error.kind()))?;
    let token = generate_token()?;
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = match options.open(&path) {
        Ok(file) => file,
        // Another PDFree window created it first. Use that one.
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
            return read_token(&path)?.ok_or_else(|| "The agent token file is missing.".into());
        }
        Err(error) => {
            return Err(format!(
                "Could not create the agent token file ({}).",
                error.kind()
            ));
        }
    };
    if let Err(error) = file
        .write_all(token.as_bytes())
        .and_then(|()| file.sync_all())
    {
        drop(file);
        // This run created the file, and it is not usable.
        let _ = fs::remove_file(&path);
        return Err(format!(
            "Could not write the agent token file ({}).",
            error.kind()
        ));
    }
    Ok(token)
}

/// `None` when there is no file. A file that is not a token is an error, so it
/// is never replaced behind the person's back.
fn read_token(path: &Path) -> Result<Option<String>, String> {
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => {
            return Err(format!(
                "Could not read the agent token file ({}).",
                error.kind()
            ));
        }
    };
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(path)
            .map_err(|error| format!("Could not check the agent token file ({}).", error.kind()))?
            .permissions()
            .mode();
        if mode & 0o077 != 0 {
            return Err(
                "Other users can open the agent token file. Delete it to create a new one.".into(),
            );
        }
    }
    std::str::from_utf8(&bytes)
        .ok()
        .map(str::trim)
        .filter(|token| {
            token.len() == TOKEN_BYTES * 2
                && token
                    .bytes()
                    .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
        })
        .map(|token| Some(token.into()))
        .ok_or_else(|| "The agent token file is not valid. Delete it to create a new one.".into())
}

fn generate_token() -> Result<String, String> {
    let mut bytes = [0u8; TOKEN_BYTES];
    getrandom::fill(&mut bytes)
        .map_err(|_| "The system could not provide random data for the agent token.".to_owned())?;
    Ok(bytes.iter().map(|byte| format!("{byte:02x}")).collect())
}

/// Compare without stopping at the first difference, so timing does not show
/// how much of a guess was right. The length is not hidden.
pub fn token_equals(expected: &str, supplied: &str) -> bool {
    let (expected, supplied) = (expected.as_bytes(), supplied.as_bytes());
    if expected.is_empty() || expected.len() != supplied.len() {
        return false;
    }
    let difference = expected
        .iter()
        .zip(supplied)
        .fold(0u8, |difference, (a, b)| {
            std::hint::black_box(difference | (a ^ b))
        });
    difference == 0
}
