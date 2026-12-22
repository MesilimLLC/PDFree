//! Disk cache for detected fields.
//!
//! The cache key is the source bytes digest and the OCR language. A cached
//! file holds only detected field descriptions: names, labels, boxes, options
//! and confidence. It never holds page pixels or full-page OCR text.
//!
//! Files live in a dedicated directory chosen by the app. Writes are atomic,
//! reads are bounded, and the directory is pruned to a fixed byte limit. A
//! corrupt or oversized file is removed and treated as a cache miss.

use crate::constants::{DETECTION_CACHE_FILE_BYTES, DETECTION_DISK_CACHE_BYTES};
use std::{
    collections::HashMap,
    fs,
    io::Read as IoRead,
    path::{Path, PathBuf},
    sync::{LazyLock, Mutex},
    time::{Duration, SystemTime},
};
use viewer_core::{DetectedField, DetectionConfidence, FieldKind, FieldSpec, TextRect};

pub(crate) type PageResults = HashMap<usize, Vec<DetectedField>>;

const MAGIC: &[u8; 8] = b"PDFREEDC";
// Bump VERSION when this file format changes. The build fingerprint in the
// path changes when detection rules or OCR model data change, so old results
// are ignored and pruned instead of being read as current.
const VERSION: u32 = 2;
const ANALYSIS_BUILD: &str = env!("PDFREE_DETECTION_BUILD");
const FILE_ROOT: &str = "pdfree-detection-";
const TEMP_PREFIX: &str = "pdfree-detection-tmp-";
const GENERATION_FILE: &str = "pdfree-detection-generation.bin";

fn cache_file_name(name: &str) -> bool {
    name.starts_with(TEMP_PREFIX)
        || name
            .strip_prefix(FILE_ROOT)
            .is_some_and(|rest| rest.starts_with('v') && rest.ends_with(".bin"))
}

pub(crate) struct ClearReport {
    pub(crate) files: usize,
    pub(crate) bytes: u64,
    pub(crate) failed: usize,
}
const MAX_PAGES: usize = crate::constants::DETECTION_CACHE_PAGES;
const MAX_FIELDS_PER_PAGE: usize = 512;
// The 8 MiB file cap is the real bound. Keep a separate field cap that is
// large enough for a document detected in several page ranges, but still
// rejects a corrupt count before allocating.
const MAX_FIELDS_TOTAL: usize = 100_000;
const MAX_NAME_BYTES: usize = 512;
const MAX_LABEL_BYTES: usize = 4096;
const MAX_OPTIONS: usize = 256;
const MAX_OPTION_BYTES: usize = 1024;
const MAX_GROUP_BYTES: usize = 512;
const MAX_FORMAT_BYTES: usize = 64;
const MAX_CURRENCY_BYTES: usize = 16;
const MAX_COORD: f32 = 1_000_000.0;

/// A bounded directory of cached page results.
pub(crate) struct DiskCache {
    dir: PathBuf,
    limit: u64,
    model: String,
    scan_generation: u64,
}

impl DiskCache {
    pub(crate) fn new(dir: PathBuf) -> Self {
        let cache = Self {
            dir,
            limit: DETECTION_DISK_CACHE_BYTES,
            model: String::new(),
            scan_generation: 0,
        };
        // Enforce the limit and remove stale temporary files at startup too,
        // not only after a successful write.
        cache.prune();
        cache
    }

    #[cfg(test)]
    fn with_limit(dir: PathBuf, limit: u64) -> Self {
        Self {
            dir,
            limit,
            model: String::new(),
            scan_generation: 0,
        }
    }

    fn path(&self, digest: &[u8; 32], language: &str) -> Result<PathBuf, String> {
        let language = language_code(language)?;
        Ok(self.dir.join(format!(
            "{FILE_ROOT}v{VERSION}-{ANALYSIS_BUILD}-{:016x}-{}-{language}-g{}.bin",
            stable_hash(&self.model),
            hex(digest),
            self.scan_generation
        )))
    }

    pub(crate) fn with_model(&self, model: &str, scan_generation: u64) -> Self {
        Self {
            dir: self.dir.clone(),
            limit: self.limit,
            model: model.into(),
            scan_generation,
        }
    }

    /// The shared clear generation. Reading it for every scan and again at
    /// every write is cheap compared with OCR, and avoids a process-local
    /// snapshot going stale while detection runs.
    pub(crate) fn current_generation(&self) -> u64 {
        let path = self.dir.join(GENERATION_FILE);
        let Ok(meta) = fs::metadata(&path) else {
            return 0;
        };
        if !meta.is_file() || meta.len() > 64 {
            return 0;
        }
        fs::read_to_string(path)
            .ok()
            .and_then(|text| text.trim().parse().ok())
            .unwrap_or(0)
    }

    /// Invalidate scans that started before a clear. The generation file is
    /// replaced atomically before cache files are removed; writers also check
    /// it after replacing their generation-specific file. Each clear writes a
    /// unique token rather than incrementing a counter: two processes clearing
    /// at once cannot collide on the same successor, and every in-flight scan
    /// keeps a stale generation either way.
    fn advance_generation(&self) -> std::io::Result<()> {
        static CLEAR_SEQUENCE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let sequence = CLEAR_SEQUENCE.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let next = (SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .map_or(1, |elapsed| elapsed.as_nanos() as u64)
            ^ (u64::from(std::process::id()) << 32)
            ^ sequence)
            | 1;
        replace_private(
            &self.dir,
            &self.dir.join(GENERATION_FILE),
            next.to_string().as_bytes(),
        )
    }

    /// Load page results for one source. A missing, corrupt, oversized or
    /// incompatible file is a miss. A bad file is removed so it cannot be read
    /// again.
    pub(crate) fn load(&self, digest: &[u8; 32], language: &str) -> PageResults {
        let Ok(path) = self.path(digest, language) else {
            return PageResults::new();
        };
        let Ok(file) = fs::File::open(&path) else {
            return PageResults::new();
        };
        let Ok(meta) = file.metadata() else {
            return PageResults::new();
        };
        if !meta.is_file() || meta.len() > DETECTION_CACHE_FILE_BYTES {
            let _ = fs::remove_file(&path);
            return PageResults::new();
        }
        // Read at most one byte past the limit so a file that grows after the
        // metadata check cannot allocate more than the cap.
        use std::io::Read as _;
        let mut bytes = Vec::new();
        if (&file)
            .take(DETECTION_CACHE_FILE_BYTES + 1)
            .read_to_end(&mut bytes)
            .is_err()
        {
            return PageResults::new();
        }
        if bytes.len() as u64 > DETECTION_CACHE_FILE_BYTES {
            let _ = fs::remove_file(&path);
            return PageResults::new();
        }
        match decode(&bytes, digest, language) {
            Ok(pages) => pages,
            Err(_) => {
                let _ = fs::remove_file(&path);
                PageResults::new()
            }
        }
    }

    /// Write the merged page results for one source. Failures are ignored:
    /// a full disk or a read-only profile must never fail detection.
    pub(crate) fn store(&self, digest: &[u8; 32], language: &str, pages: &PageResults) {
        if pages.is_empty() {
            return;
        }
        let Ok(path) = self.path(digest, language) else {
            return;
        };
        let Ok(bytes) = encode(digest, language, pages) else {
            return;
        };
        if bytes.len() as u64 > DETECTION_CACHE_FILE_BYTES {
            return;
        }
        // Validate before and after the replace. The generation-specific file
        // name means a post-clear scan cannot collide with this stale write;
        // if the clear won the race, remove this file rather than leaving
        // cleared field descriptions behind.
        if self.current_generation() != self.scan_generation {
            return;
        }
        if replace_private(&self.dir, &path, &bytes).is_err() {
            return;
        }
        if self.current_generation() != self.scan_generation {
            let _ = fs::remove_file(&path);
            return;
        }
        self.prune();
    }

    /// Remove every cache file, including files from older formats. Other
    /// files in the directory are left alone.
    pub(crate) fn clear(&self) -> Result<ClearReport, String> {
        let generation_error = self.advance_generation().err();
        let entries = match fs::read_dir(&self.dir) {
            Ok(entries) => entries,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                if generation_error.is_some() {
                    return Err("Could not invalidate earlier detection scans.".into());
                }
                return Ok(ClearReport {
                    files: 0,
                    bytes: 0,
                    failed: 0,
                });
            }
            Err(_) => return Err("Could not read the detection cache directory.".into()),
        };
        let mut report = ClearReport {
            files: 0,
            bytes: 0,
            failed: 0,
        };
        for entry in entries {
            let Ok(entry) = entry else {
                report.failed += 1;
                continue;
            };
            let name = entry.file_name().to_string_lossy().into_owned();
            if !cache_file_name(&name) {
                continue;
            }
            let size = entry.metadata().map(|meta| meta.len()).unwrap_or(0);
            match fs::remove_file(entry.path()) {
                Ok(()) => {
                    report.files += 1;
                    report.bytes += size;
                }
                Err(_) => report.failed += 1,
            }
        }
        if generation_error.is_some() {
            return Err("Could not invalidate earlier detection scans.".into());
        }
        Ok(report)
    }

    /// Keep total cache size at or below the limit. Oldest files go first.
    /// Stale temporary files from a crash are removed after one hour.
    fn prune(&self) {
        let Ok(entries) = fs::read_dir(&self.dir) else {
            return;
        };
        let mut files = Vec::new();
        let mut total = 0u64;
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if !cache_file_name(&name) {
                continue;
            }
            let Ok(meta) = entry.metadata() else {
                continue;
            };
            if !meta.is_file() {
                continue;
            }
            if name.starts_with(TEMP_PREFIX) {
                let stale = meta
                    .modified()
                    .ok()
                    .and_then(|time| time.elapsed().ok())
                    .is_some_and(|age| age > Duration::from_secs(60 * 60));
                if stale && fs::remove_file(entry.path()).is_ok() {
                    continue;
                }
            }
            // Temporary and older files still count toward the limit. They
            // hold field descriptions too, so they must not escape the cap.
            total = total.saturating_add(meta.len());
            files.push((
                entry.path(),
                meta.len(),
                meta.modified().unwrap_or(SystemTime::UNIX_EPOCH),
            ));
        }
        files.sort_by_key(|(_, _, modified)| *modified);
        for (path, size, _) in files {
            if total <= self.limit {
                break;
            }
            if fs::remove_file(path).is_ok() {
                total = total.saturating_sub(size);
            }
        }
    }
}

#[cfg(windows)]
mod windows_private {
    use std::mem::size_of;
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;
    use windows_sys::Win32::Foundation::{CloseHandle, ERROR_SUCCESS, HANDLE};
    use windows_sys::Win32::Security::Authorization::{SE_FILE_OBJECT, SetNamedSecurityInfoW};
    use windows_sys::Win32::Security::{
        ACCESS_ALLOWED_ACE, ACL, ACL_REVISION, AddAccessAllowedAceEx, CONTAINER_INHERIT_ACE,
        DACL_SECURITY_INFORMATION, GetLengthSid, GetTokenInformation, InitializeAcl,
        OBJECT_INHERIT_ACE, PROTECTED_DACL_SECURITY_INFORMATION, TOKEN_QUERY, TOKEN_USER,
        TokenUser,
    };
    use windows_sys::Win32::Storage::FileSystem::FILE_ALL_ACCESS;
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

    /// Replace the object's DACL with one entry for the current user, so
    /// other local accounts cannot read cached document metadata. A directory
    /// gets an inheritable entry; a file gets an explicit entry.
    pub(super) fn protect(path: &Path, directory: bool) -> std::io::Result<()> {
        let mut token: HANDLE = std::ptr::null_mut();
        if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) } == 0 {
            return Err(std::io::Error::last_os_error());
        }
        let result = protect_with_token(path, directory, token);
        unsafe {
            CloseHandle(token);
        }
        result
    }

    fn protect_with_token(path: &Path, directory: bool, token: HANDLE) -> std::io::Result<()> {
        let mut length = 0u32;
        unsafe {
            GetTokenInformation(token, TokenUser, std::ptr::null_mut(), 0, &mut length);
        }
        if length == 0 {
            return Err(std::io::Error::last_os_error());
        }
        let mut info = vec![0u64; length.div_ceil(8) as usize];
        if unsafe {
            GetTokenInformation(
                token,
                TokenUser,
                info.as_mut_ptr().cast(),
                length,
                &mut length,
            )
        } == 0
        {
            return Err(std::io::Error::last_os_error());
        }
        let user = unsafe { &*info.as_ptr().cast::<TOKEN_USER>() };
        let sid = user.User.Sid;
        let sid_length = unsafe { GetLengthSid(sid) } as usize;
        if sid_length == 0 {
            return Err(std::io::Error::last_os_error());
        }
        let acl_length =
            size_of::<ACL>() + size_of::<ACCESS_ALLOWED_ACE>() - size_of::<u32>() + sid_length;
        let mut acl_storage = vec![0u64; acl_length.div_ceil(8)];
        let acl = acl_storage.as_mut_ptr().cast::<ACL>();
        if unsafe { InitializeAcl(acl, acl_length as u32, ACL_REVISION) } == 0 {
            return Err(std::io::Error::last_os_error());
        }
        let flags = if directory {
            CONTAINER_INHERIT_ACE | OBJECT_INHERIT_ACE
        } else {
            0
        };
        if unsafe { AddAccessAllowedAceEx(acl, ACL_REVISION, flags, FILE_ALL_ACCESS, sid) } == 0 {
            return Err(std::io::Error::last_os_error());
        }
        let wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
        let code = unsafe {
            SetNamedSecurityInfoW(
                wide.as_ptr(),
                SE_FILE_OBJECT,
                DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                acl,
                std::ptr::null(),
            )
        };
        if code != ERROR_SUCCESS {
            return Err(std::io::Error::from_raw_os_error(code as i32));
        }
        Ok(())
    }
}

fn create_private_dir(dir: &Path) -> std::io::Result<()> {
    fs::create_dir_all(dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if let Ok(meta) = fs::metadata(dir) {
            let mut permissions = meta.permissions();
            permissions.set_mode(0o700);
            let _ = fs::set_permissions(dir, permissions);
        }
    }
    #[cfg(windows)]
    windows_private::protect(dir, true)?;
    Ok(())
}

fn replace_private(dir: &Path, path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    create_private_dir(dir)?;
    let temp = dir.join(format!(
        "{TEMP_PREFIX}{}-{}.tmp",
        std::process::id(),
        SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .map_or(0, |time| time.as_nanos())
    ));
    if let Err(error) = write_private(&temp, bytes) {
        let _ = fs::remove_file(&temp);
        return Err(error);
    }
    // std::fs::rename replaces an existing destination atomically on both
    // Unix and Windows, so the generation marker is never missing mid-swap.
    fs::rename(&temp, path).inspect_err(|_| {
        let _ = fs::remove_file(&temp);
    })
}

#[cfg(unix)]
fn write_private(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::{io::Write, os::unix::fs::OpenOptionsExt};
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(path)?;
    file.write_all(bytes)
}

#[cfg(windows)]
fn write_private(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    fs::write(path, bytes)?;
    windows_private::protect(path, false)
}

#[cfg(not(any(unix, windows)))]
fn write_private(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    fs::write(path, bytes)
}

fn checksum(bytes: &[u8]) -> u32 {
    let mut hash = 0x811c_9dc5u32;
    for byte in bytes {
        hash ^= u32::from(*byte);
        hash = hash.wrapping_mul(0x0100_0193);
    }
    hash
}

fn language_code(language: &str) -> Result<u8, String> {
    match language {
        "eng" => Ok(0),
        "spa" => Ok(1),
        _ => Err("Unknown cache language.".into()),
    }
}

/// Length, modification time, and inode change time stand in for a file's
/// content between reads. Change time cannot be set from userspace, so a
/// timestamp-preserving copy still forces a fresh hash on Unix. A rewrite
/// that preserves all three is the one change this cannot see; every
/// ordinary write updates the stamps and forces a fresh hash.
type FileStamp = Option<(u64, i64, i64)>;

fn file_stamp(path: &Path) -> FileStamp {
    let meta = fs::metadata(path).ok().filter(|meta| meta.is_file())?;
    let modified = meta
        .modified()
        .ok()?
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |time| time.as_nanos() as i64);
    #[cfg(unix)]
    let changed = {
        use std::os::unix::fs::MetadataExt;
        meta.ctime()
            .saturating_mul(1_000_000_000)
            .saturating_add(meta.ctime_nsec())
    };
    #[cfg(not(unix))]
    let changed = 0;
    Some((meta.len(), modified, changed))
}

fn memo_lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|error| error.into_inner())
}

type FileIdentityCache = HashMap<PathBuf, (FileStamp, Option<String>)>;

// `model_identity` runs at scan start and again when the run ends, so every
// detection pays for these reads twice. Memoizing by file stamp keeps repeat
// calls cheap while a replaced model or worker still produces a new identity.
static FILE_IDENTITIES: LazyLock<Mutex<FileIdentityCache>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

fn file_identity(path: &Path) -> Option<String> {
    let stamp = file_stamp(path);
    if let Some(hash) = memo_lock(&FILE_IDENTITIES)
        .get(path)
        .filter(|(cached, _)| *cached == stamp)
        .map(|(_, hash)| hash.clone())
    {
        return hash;
    }
    let hash = hash_file_identity(path);
    memo_lock(&FILE_IDENTITIES).insert(path.to_path_buf(), (stamp, hash.clone()));
    hash
}

fn hash_file_identity(path: &Path) -> Option<String> {
    let mut file = fs::File::open(path).ok()?;
    if !file.metadata().ok()?.is_file() {
        return None;
    }
    // Model and worker files are small compared with one OCR page. Hash the
    // bytes so replacing a file in place cannot keep the old cache identity
    // merely because its size and timestamp match.
    let mut hash = 0xcbf29ce484222325u64;
    let mut len = 0u64;
    let mut buffer = [0u8; 64 * 1024];
    loop {
        let count = file.read(&mut buffer).ok()?;
        if count == 0 {
            break;
        }
        len = len.saturating_add(count as u64);
        for byte in &buffer[..count] {
            hash ^= u64::from(*byte);
            hash = hash.wrapping_mul(0x100000001b3);
        }
    }
    Some(format!("{len}-{hash:016x}"))
}

fn traineddata_identity(tessdata: &Path, code: &str) -> Option<String> {
    file_identity(&tessdata.join(format!("{code}.traineddata")))
}

#[cfg(any(test, not(windows)))]
fn parse_list_langs_tessdata(output: &str) -> Option<PathBuf> {
    let line = output.lines().next()?;
    let start = line.find('"')? + 1;
    let end = line[start..].find('"')? + start;
    let path = &line[start..end];
    (!path.is_empty()).then_some(PathBuf::from(path))
}

#[cfg(not(windows))]
type SystemTesseractKey = (
    PathBuf,
    PathBuf,
    FileStamp,
    Option<std::ffi::OsString>,
    Option<std::ffi::OsString>,
);
#[cfg(not(windows))]
type SystemTesseractCache = HashMap<SystemTesseractKey, Option<(PathBuf, String)>>;

#[cfg(not(windows))]
static SYSTEM_TESSERACT: LazyLock<Mutex<SystemTesseractCache>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

/// Ask the same system executable detection uses where its default tessdata
/// directory is, and identify that executable's version. Linux packages
/// normally use the system Tesseract runtime when no private model directory
/// is installed. The probe spawns the executable twice, so its result is
/// memoized until the resolved binary, tessdata override, or PATH changes.
#[cfg(not(windows))]
fn system_tesseract_runtime(private_dir: &Path) -> Option<(PathBuf, String)> {
    let packaged = private_dir.join("tesseract");
    let executable = if packaged.is_file() {
        Some(packaged)
    } else {
        path_executable("tesseract")
    };
    let key = (
        private_dir.to_path_buf(),
        executable.clone().unwrap_or_default(),
        executable.as_deref().and_then(file_stamp),
        std::env::var_os("TESSDATA_PREFIX"),
        std::env::var_os("PATH"),
    );
    if let Some(result) = memo_lock(&SYSTEM_TESSERACT).get(&key) {
        return result.clone();
    }
    let result = system_tesseract_runtime_uncached(executable);
    memo_lock(&SYSTEM_TESSERACT).insert(key, result.clone());
    result
}

/// Run a short-lived probe with a deadline. A broken OCR install must not be
/// able to hold the coordinator loop open forever; on timeout the child is
/// killed and the probe reports failure so detection continues without
/// persistent reuse.
#[cfg(not(windows))]
fn probe_output(
    command: &mut std::process::Command,
    timeout: Duration,
) -> Option<std::process::Output> {
    use std::process::Stdio;
    let mut child = command
        // The parent's stdin can be a protocol stream that belongs to it alone.
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .ok()?;
    let deadline = std::time::Instant::now() + timeout;
    loop {
        match child.try_wait() {
            Ok(Some(_)) => return child.wait_with_output().ok(),
            Ok(None) if std::time::Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(10));
            }
            Ok(None) | Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
}

#[cfg(not(windows))]
fn system_tesseract_runtime_uncached(executable: Option<PathBuf>) -> Option<(PathBuf, String)> {
    let command = executable
        .clone()
        .unwrap_or_else(|| PathBuf::from("tesseract"));
    let output = probe_output(
        std::process::Command::new(&command).arg("--list-langs"),
        Duration::from_secs(2),
    )?;
    if !output.status.success() {
        return None;
    }
    let tessdata = std::env::var_os("TESSDATA_PREFIX")
        .map(PathBuf::from)
        .filter(|dir| dir.is_dir())
        .or_else(|| parse_list_langs_tessdata(&String::from_utf8_lossy(&output.stdout)))?;
    let version = tesseract_version(&command)?;
    let worker = if let Some(executable) = executable {
        format!("{}-{version}", file_identity(&executable)?)
    } else {
        version
    };
    Some((tessdata, worker))
}

#[cfg(not(windows))]
fn path_executable(name: &str) -> Option<PathBuf> {
    let paths = std::env::var_os("PATH")?;
    std::env::split_paths(&paths)
        .map(|dir| dir.join(name))
        .find(|path| {
            if !path.is_file() {
                return false;
            }
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                path.metadata()
                    .map(|meta| meta.permissions().mode() & 0o111 != 0)
                    .unwrap_or(false)
            }
            #[cfg(not(unix))]
            {
                true
            }
        })
}

#[cfg(not(windows))]
static TESSERACT_VERSIONS: LazyLock<Mutex<FileIdentityCache>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

#[cfg(not(windows))]
fn tesseract_version(executable: &Path) -> Option<String> {
    // A bare command name resolves through PATH at spawn time; stamp the
    // resolved binary so changing PATH cannot serve a stale version.
    let stamp_source = if executable.components().count() > 1 {
        executable.to_path_buf()
    } else {
        path_executable(&executable.to_string_lossy()).unwrap_or_else(|| executable.to_path_buf())
    };
    let stamp = file_stamp(&stamp_source);
    if let Some(version) = memo_lock(&TESSERACT_VERSIONS)
        .get(executable)
        .filter(|(cached, _)| *cached == stamp)
        .map(|(_, version)| version.clone())
    {
        return version;
    }
    let version = run_tesseract_version(executable);
    memo_lock(&TESSERACT_VERSIONS).insert(executable.to_path_buf(), (stamp, version.clone()));
    version
}

#[cfg(not(windows))]
fn run_tesseract_version(executable: &Path) -> Option<String> {
    let output = probe_output(
        std::process::Command::new(executable).arg("--version"),
        Duration::from_secs(2),
    )?;
    if !output.status.success() {
        return None;
    }
    let version_line = |bytes: &[u8]| {
        String::from_utf8_lossy(bytes)
            .lines()
            .next()
            .filter(|line| !line.trim().is_empty())
            .map(|line| line.trim().to_string())
    };
    version_line(&output.stdout).or_else(|| version_line(&output.stderr))
}

fn unidentified_runtime_identity() -> String {
    static IDENTITY: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    IDENTITY
        .get_or_init(|| {
            format!(
                "unidentified-{}-{}",
                std::process::id(),
                SystemTime::now()
                    .duration_since(SystemTime::UNIX_EPOCH)
                    .map_or(0, |elapsed| elapsed.as_nanos())
            )
        })
        .clone()
}

/// The effective OCR worker and language model selected for one scan.
/// `persistent` is false when that runtime cannot be identified reliably;
/// those results may be reused in memory but must not be written to disk.
#[derive(Clone, PartialEq)]
pub(crate) struct ModelIdentity {
    pub(crate) key: String,
    pub(crate) persistent: bool,
}

fn volatile_model_identity(code: &str) -> ModelIdentity {
    ModelIdentity {
        key: format!("{code}-{}", unidentified_runtime_identity()),
        persistent: false,
    }
}

/// Identify the OCR runtime detection will select for one language. The build
/// fingerprint covers the pinned lock, but `PDFREE_OCR_DIR` can replace the
/// worker or models without a rebuild. On Linux a missing private model means
/// detection falls back to the system runtime, so identify that model too.
pub(crate) fn model_identity(language: &str) -> ModelIdentity {
    let code = if language == "spa" { "spa" } else { "eng" };
    let dir = std::env::var_os("PDFREE_OCR_DIR")
        .map(PathBuf::from)
        .or_else(|| {
            std::env::current_exe()
                .ok()
                .and_then(|exe| exe.parent().map(|parent| parent.join("ocr")))
        })
        .unwrap_or_default();
    if dir.as_os_str().is_empty() {
        return volatile_model_identity(code);
    }
    let private_tessdata = dir.join("tessdata");
    if let Some(model) = traineddata_identity(&private_tessdata, code) {
        #[cfg(windows)]
        let executable = dir.join("tesseract.exe");
        #[cfg(not(windows))]
        let executable = {
            let packaged = dir.join("tesseract");
            if packaged.is_file() {
                packaged
            } else {
                path_executable("tesseract").unwrap_or_else(|| PathBuf::from("tesseract"))
            }
        };
        let worker = if executable.is_file() {
            file_identity(&executable)
        } else {
            #[cfg(not(windows))]
            {
                tesseract_version(&executable)
            }
            #[cfg(windows)]
            {
                None
            }
        };
        if let Some(worker) = worker {
            return ModelIdentity {
                key: format!("private-{code}-{model}-{worker}"),
                persistent: true,
            };
        }
        return volatile_model_identity(code);
    }
    #[cfg(not(windows))]
    if let Some((tessdata, version)) = system_tesseract_runtime(&dir) {
        let model = traineddata_identity(&tessdata, code).unwrap_or_else(|| "missing".into());
        return ModelIdentity {
            key: format!("system-{code}-{model}-{version}"),
            persistent: true,
        };
    }
    volatile_model_identity(code)
}

fn stable_hash(text: &str) -> u64 {
    // FNV-1a is deterministic across platforms and process restarts. The model
    // identity is not secret; the hash only keeps cache file names bounded.
    let mut hash = 0xcbf29ce484222325u64;
    for byte in text.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash
}

fn hex(digest: &[u8; 32]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut text = String::with_capacity(64);
    for byte in digest {
        text.push(DIGITS[(byte >> 4) as usize] as char);
        text.push(DIGITS[(byte & 0x0f) as usize] as char);
    }
    text
}

fn encode(digest: &[u8; 32], language: &str, pages: &PageResults) -> Result<Vec<u8>, String> {
    if pages.len() > MAX_PAGES {
        return Err("Too many cached pages.".into());
    }
    let fields: usize = pages.values().map(Vec::len).sum();
    if fields > MAX_FIELDS_TOTAL {
        return Err("Too many cached fields.".into());
    }
    let mut out = Vec::new();
    out.extend_from_slice(MAGIC);
    put_u32(&mut out, VERSION);
    out.push(language_code(language)?);
    out.extend_from_slice(digest);
    put_u32(&mut out, pages.len() as u32);
    let mut pages: Vec<_> = pages.iter().collect();
    pages.sort_by_key(|(page, _)| **page);
    for (page, fields) in pages {
        if fields.len() > MAX_FIELDS_PER_PAGE {
            return Err("Too many cached fields on one page.".into());
        }
        if *page >= crate::constants::MAX_PAGES {
            return Err("Page number too large.".into());
        }
        put_u32(
            &mut out,
            u32::try_from(*page).map_err(|_| "Page number too large.")?,
        );
        put_u32(&mut out, fields.len() as u32);
        for field in fields {
            encode_field(&mut out, field)?;
        }
    }
    let sum = checksum(&out);
    put_u32(&mut out, sum);
    Ok(out)
}

fn encode_field(out: &mut Vec<u8>, field: &DetectedField) -> Result<(), String> {
    let spec = &field.spec;
    put_string(out, &spec.name, MAX_NAME_BYTES)?;
    put_string(out, &spec.label, MAX_LABEL_BYTES)?;
    out.push(kind_code(spec.kind));
    put_rect(out, &spec.rect)?;
    out.push(u8::from(spec.required));
    out.push(u8::from(spec.read_only));
    if spec.options.len() > MAX_OPTIONS {
        return Err("Too many field options.".into());
    }
    put_u32(out, spec.options.len() as u32);
    for option in &spec.options {
        put_string(out, option, MAX_OPTION_BYTES)?;
    }
    put_string(out, &spec.group, MAX_GROUP_BYTES)?;
    out.push(u8::from(spec.review));
    put_string(out, &spec.date_format, MAX_FORMAT_BYTES)?;
    put_string(out, &spec.number_format, MAX_FORMAT_BYTES)?;
    put_string(out, &spec.currency, MAX_CURRENCY_BYTES)?;
    out.push(spec.decimals);
    put_f32(out, field.confidence.score)?;
    put_rect(out, &field.confidence.origin)?;
    Ok(())
}

fn decode(bytes: &[u8], digest: &[u8; 32], language: &str) -> Result<PageResults, String> {
    if bytes.len() < 4 {
        return Err("Cache file is truncated.".into());
    }
    let (bytes, sum) = bytes.split_at(bytes.len() - 4);
    let expected = u32::from_le_bytes(
        sum.try_into()
            .map_err(|_| "Cache checksum is truncated.".to_string())?,
    );
    if checksum(bytes) != expected {
        return Err("Cache checksum does not match.".into());
    }
    let mut read = Read::new(bytes);
    if read.take(MAGIC.len())? != MAGIC {
        return Err("Bad cache marker.".into());
    }
    if read.u32()? != VERSION {
        return Err("Unsupported cache version.".into());
    }
    if read.u8()? != language_code(language)? {
        return Err("Cache language does not match.".into());
    }
    if read.take(32)? != digest.as_slice() {
        return Err("Cache source does not match.".into());
    }
    let page_count = read.u32()? as usize;
    if page_count > MAX_PAGES {
        return Err("Too many cached pages.".into());
    }
    let mut pages = PageResults::new();
    let mut fields = 0usize;
    for _ in 0..page_count {
        let page = read.u32()? as usize;
        if page >= crate::constants::MAX_PAGES {
            return Err("Cached page number is out of range.".into());
        }
        let count = read.u32()? as usize;
        fields = fields.saturating_add(count);
        if count > MAX_FIELDS_PER_PAGE || fields > MAX_FIELDS_TOTAL {
            return Err("Too many cached fields.".into());
        }
        let mut list = Vec::with_capacity(count);
        for _ in 0..count {
            list.push(decode_field(&mut read, page)?);
        }
        if pages.insert(page, list).is_some() {
            return Err("Duplicate cached page.".into());
        }
    }
    if read.remaining() != 0 {
        return Err("Trailing cache data.".into());
    }
    Ok(pages)
}

fn decode_field(read: &mut Read<'_>, page: usize) -> Result<DetectedField, String> {
    let name = read.string(MAX_NAME_BYTES)?;
    let label = read.string(MAX_LABEL_BYTES)?;
    let kind = kind_from(read.u8()?)?;
    let rect = read.rect()?;
    let required = read.bool()?;
    let read_only = read.bool()?;
    let option_count = read.u32()? as usize;
    if option_count > MAX_OPTIONS {
        return Err("Too many field options.".into());
    }
    let mut options = Vec::with_capacity(option_count);
    for _ in 0..option_count {
        options.push(read.string(MAX_OPTION_BYTES)?);
    }
    let group = read.string(MAX_GROUP_BYTES)?;
    let review = read.bool()?;
    let date_format = read.string(MAX_FORMAT_BYTES)?;
    let number_format = read.string(MAX_FORMAT_BYTES)?;
    let currency = read.string(MAX_CURRENCY_BYTES)?;
    let decimals = read.u8()?;
    if decimals > 12 {
        return Err("Invalid decimal places.".into());
    }
    let score = read.f32()?;
    if !(0.0..=1.0).contains(&score) {
        return Err("Invalid confidence score.".into());
    }
    let origin = read.rect()?;
    Ok(DetectedField {
        spec: FieldSpec {
            page,
            name,
            label,
            kind,
            rect,
            required,
            read_only,
            options,
            group,
            review,
            date_format,
            number_format,
            currency,
            decimals,
        },
        confidence: DetectionConfidence { score, origin },
    })
}

fn kind_code(kind: FieldKind) -> u8 {
    match kind {
        FieldKind::Text => 0,
        FieldKind::Multiline => 1,
        FieldKind::Date => 2,
        FieldKind::Number => 3,
        FieldKind::Checkbox => 4,
        FieldKind::Radio => 5,
        FieldKind::Dropdown => 6,
        FieldKind::List => 7,
        FieldKind::VisualSignature => 8,
        FieldKind::DigitalSignature => 9,
    }
}

fn kind_from(code: u8) -> Result<FieldKind, String> {
    Ok(match code {
        0 => FieldKind::Text,
        1 => FieldKind::Multiline,
        2 => FieldKind::Date,
        3 => FieldKind::Number,
        4 => FieldKind::Checkbox,
        5 => FieldKind::Radio,
        6 => FieldKind::Dropdown,
        7 => FieldKind::List,
        8 => FieldKind::VisualSignature,
        9 => FieldKind::DigitalSignature,
        _ => return Err("Unknown field kind.".into()),
    })
}

fn put_u32(out: &mut Vec<u8>, value: u32) {
    out.extend_from_slice(&value.to_le_bytes());
}

fn put_f32(out: &mut Vec<u8>, value: f32) -> Result<(), String> {
    if !value.is_finite() {
        return Err("Invalid number in cached field.".into());
    }
    out.extend_from_slice(&value.to_le_bytes());
    Ok(())
}

fn put_rect(out: &mut Vec<u8>, rect: &TextRect) -> Result<(), String> {
    if rect.left > rect.right || rect.top > rect.bottom {
        return Err("Invalid box in cached field.".into());
    }
    put_f32(out, rect.left)?;
    put_f32(out, rect.top)?;
    put_f32(out, rect.right)?;
    put_f32(out, rect.bottom)
}

fn put_string(out: &mut Vec<u8>, value: &str, limit: usize) -> Result<(), String> {
    if value.len() > limit {
        return Err("Cached text is too long.".into());
    }
    put_u32(out, value.len() as u32);
    out.extend_from_slice(value.as_bytes());
    Ok(())
}

struct Read<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> Read<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, pos: 0 }
    }

    fn remaining(&self) -> usize {
        self.bytes.len().saturating_sub(self.pos)
    }

    fn take(&mut self, count: usize) -> Result<&'a [u8], String> {
        let end = self
            .pos
            .checked_add(count)
            .ok_or_else(|| "Cache size overflow.".to_string())?;
        let value = self
            .bytes
            .get(self.pos..end)
            .ok_or_else(|| "Cache file is truncated.".to_string())?;
        self.pos = end;
        Ok(value)
    }

    fn u8(&mut self) -> Result<u8, String> {
        Ok(self.take(1)?[0])
    }

    fn bool(&mut self) -> Result<bool, String> {
        match self.u8()? {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err("Invalid boolean in cache.".into()),
        }
    }

    fn u32(&mut self) -> Result<u32, String> {
        let bytes: [u8; 4] = self
            .take(4)?
            .try_into()
            .map_err(|_| "Cache file is truncated.".to_string())?;
        Ok(u32::from_le_bytes(bytes))
    }

    fn f32(&mut self) -> Result<f32, String> {
        let bytes: [u8; 4] = self
            .take(4)?
            .try_into()
            .map_err(|_| "Cache file is truncated.".to_string())?;
        let value = f32::from_le_bytes(bytes);
        if !value.is_finite() || value.abs() > MAX_COORD {
            return Err("Invalid number in cache.".into());
        }
        Ok(value)
    }

    fn rect(&mut self) -> Result<TextRect, String> {
        let rect = TextRect {
            left: self.f32()?,
            top: self.f32()?,
            right: self.f32()?,
            bottom: self.f32()?,
        };
        if rect.left > rect.right || rect.top > rect.bottom {
            return Err("Invalid box in cache.".into());
        }
        Ok(rect)
    }

    fn string(&mut self, limit: usize) -> Result<String, String> {
        let len = self.u32()? as usize;
        if len > limit {
            return Err("Cached text is too long.".into());
        }
        let bytes = self.take(len)?;
        String::from_utf8(bytes.to_vec()).map_err(|_| "Cached text is not UTF-8.".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static NEXT: AtomicUsize = AtomicUsize::new(0);

    struct TempCache {
        path: PathBuf,
    }

    impl TempCache {
        fn new(limit: u64) -> (Self, DiskCache) {
            let path = std::env::temp_dir().join(format!(
                "pdfree-detection-cache-test-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            let cache = DiskCache::with_limit(path.clone(), limit);
            (Self { path }, cache)
        }
    }

    impl Drop for TempCache {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.path);
        }
    }

    fn digest(byte: u8) -> [u8; 32] {
        [byte; 32]
    }

    #[test]
    fn cache_path_includes_the_runtime_model_identity() {
        let (_temp, cache) = TempCache::new(1024);
        let other = DiskCache {
            dir: cache.dir.clone(),
            limit: cache.limit,
            model: "different-model".into(),
            scan_generation: cache.scan_generation,
        };
        assert_ne!(
            cache.path(&digest(1), "eng").unwrap(),
            other.path(&digest(1), "eng").unwrap()
        );
    }

    #[test]
    fn list_langs_output_identifies_the_system_tessdata_directory() {
        assert_eq!(
            parse_list_langs_tessdata(
                "List of available languages in \"/usr/share/tesseract-ocr/5/tessdata/\" (2):\neng\nspa\n"
            ),
            Some(PathBuf::from("/usr/share/tesseract-ocr/5/tessdata/"))
        );
        assert_eq!(parse_list_langs_tessdata("eng\nspa\n"), None);
    }

    fn field(page: usize, label: &str, kind: FieldKind) -> DetectedField {
        DetectedField {
            spec: FieldSpec {
                page,
                name: format!("field_{page}"),
                label: label.into(),
                kind,
                rect: TextRect {
                    left: 10.,
                    top: 20.,
                    right: 110.,
                    bottom: 40.,
                },
                required: true,
                read_only: false,
                options: vec!["One".into(), "Two".into()],
                group: "Group".into(),
                review: true,
                date_format: "YYYY-MM-DD".into(),
                number_format: "1,234.56".into(),
                currency: "EUR".into(),
                decimals: 2,
            },
            confidence: DetectionConfidence {
                score: 0.75,
                origin: TextRect {
                    left: 9.,
                    top: 19.,
                    right: 111.,
                    bottom: 41.,
                },
            },
        }
    }

    fn pages(fields: Vec<DetectedField>) -> PageResults {
        let mut pages = PageResults::new();
        for field in fields {
            pages.entry(field.spec.page).or_default().push(field);
        }
        pages
    }

    #[test]
    fn cache_round_trip_keeps_a_thousand_pages() {
        let (_temp, cache) = TempCache::new(DETECTION_DISK_CACHE_BYTES);
        let source = digest(9);
        let original = pages(
            (0..1_000)
                .map(|page| field(page, &format!("Name {page}"), FieldKind::Text))
                .collect(),
        );
        cache.store(&source, "eng", &original);
        let loaded = cache.load(&source, "eng");
        assert_eq!(loaded.len(), 1_000);
        assert_eq!(
            loaded.get(&999).and_then(|fields| fields.first()),
            original.get(&999).and_then(|fields| fields.first()),
            "the last page must survive the round trip"
        );
    }

    #[test]
    fn cache_round_trip_accepts_the_largest_page_count() {
        let (_temp, cache) = TempCache::new(DETECTION_DISK_CACHE_BYTES);
        let source = digest(10);
        let original = (0..MAX_PAGES).map(|page| (page, Vec::new())).collect();
        cache.store(&source, "eng", &original);
        let loaded = cache.load(&source, "eng");
        assert_eq!(loaded.len(), MAX_PAGES);
        assert!(loaded.contains_key(&(MAX_PAGES - 1)));
    }

    #[test]
    fn cache_round_trip_preserves_fields_and_checks_language() {
        let (_temp, cache) = TempCache::new(DETECTION_DISK_CACHE_BYTES);
        let source = digest(7);
        let original = pages(vec![field(0, "Name", FieldKind::Text)]);
        cache.store(&source, "eng", &original);
        assert_eq!(cache.load(&source, "eng"), original);
        assert!(cache.load(&source, "spa").is_empty());
        assert!(cache.load(&digest(8), "eng").is_empty());
    }

    #[test]
    fn corrupt_and_oversized_files_are_ignored_and_removed() {
        let (_temp, cache) = TempCache::new(DETECTION_DISK_CACHE_BYTES);
        let source = digest(3);
        cache.store(
            &source,
            "eng",
            &pages(vec![field(0, "Date", FieldKind::Date)]),
        );
        let path = cache.path(&source, "eng").unwrap();
        fs::write(&path, b"not a cache").unwrap();
        assert!(cache.load(&source, "eng").is_empty());
        assert!(!path.exists(), "a corrupt file must not be read again");

        // A bit flip inside a structurally valid file must fail the checksum.
        cache.store(
            &source,
            "eng",
            &pages(vec![field(0, "Date", FieldKind::Date)]),
        );
        let mut bytes = fs::read(&path).unwrap();
        let middle = bytes.len() / 2;
        bytes[middle] ^= 0xff;
        fs::write(&path, bytes).unwrap();
        assert!(cache.load(&source, "eng").is_empty());
        assert!(!path.exists());

        // A file above the per-source size limit is never parsed.
        fs::write(&path, vec![0u8; DETECTION_CACHE_FILE_BYTES as usize + 1]).unwrap();
        assert!(cache.load(&source, "eng").is_empty());
        assert!(!path.exists());
    }

    #[test]
    fn size_limit_prunes_the_oldest_files() {
        let (temp, cache) = TempCache::new(900);
        for index in 1..=6u8 {
            cache.store(
                &digest(index),
                "eng",
                &pages(vec![field(0, &"x".repeat(200), FieldKind::Text)]),
            );
            std::thread::sleep(Duration::from_millis(5));
        }
        let total: u64 = fs::read_dir(&temp.path)
            .unwrap()
            .flatten()
            .map(|entry| entry.metadata().unwrap().len())
            .sum();
        assert!(total <= 900, "cache used {total} bytes");
        assert!(total > 0, "the newest file must remain");
        assert!(cache.path(&digest(6), "eng").unwrap().exists());
        assert!(!cache.path(&digest(1), "eng").unwrap().exists());
    }

    #[test]
    fn temporary_files_count_toward_the_limit() {
        let (temp, cache) = TempCache::new(900);
        fs::create_dir_all(&temp.path).unwrap();
        let stale = temp.path.join(format!("{TEMP_PREFIX}crashed.tmp"));
        fs::write(&stale, vec![0u8; 800]).unwrap();
        fs::File::options()
            .write(true)
            .open(&stale)
            .unwrap()
            .set_times(
                fs::FileTimes::new().set_modified(SystemTime::now() - Duration::from_secs(30 * 60)),
            )
            .unwrap();
        cache.store(
            &digest(1),
            "eng",
            &pages(vec![field(0, "Name", FieldKind::Text)]),
        );
        assert!(
            !stale.exists(),
            "temporary data must not escape the size limit"
        );
        assert!(cache.path(&digest(1), "eng").unwrap().exists());
    }

    #[test]
    fn clear_removes_cache_files_but_not_unknown_files() {
        let (temp, cache) = TempCache::new(DETECTION_DISK_CACHE_BYTES);
        cache.store(
            &digest(1),
            "eng",
            &pages(vec![field(0, "Name", FieldKind::Text)]),
        );
        fs::create_dir_all(&temp.path).unwrap();
        let keep = temp.path.join("notes.txt");
        fs::write(&keep, b"keep").unwrap();
        let prefixed_keep = temp.path.join("pdfree-detection-notes.txt");
        fs::write(&prefixed_keep, b"keep").unwrap();
        // Crash leftovers and Windows backups use the temporary prefix and
        // are cache files too, so Clear cache must remove them.
        let stale_temp = temp.path.join(format!("{TEMP_PREFIX}crashed.tmp"));
        fs::write(&stale_temp, b"temp").unwrap();
        let stale_backup = temp.path.join(format!("{TEMP_PREFIX}crashed.bak"));
        fs::write(&stale_backup, b"backup").unwrap();
        let report = cache.clear().unwrap();
        assert_eq!(report.files, 3);
        assert!(report.bytes > 0);
        assert_eq!(report.failed, 0);
        assert!(keep.exists());
        assert!(prefixed_keep.exists());
        assert!(!stale_temp.exists());
        assert!(!stale_backup.exists());
        assert!(cache.load(&digest(1), "eng").is_empty());
        let report = cache.clear().unwrap();
        assert_eq!(report.files, 0);
        assert_eq!(report.failed, 0);
    }

    #[test]
    fn clear_invalidates_scans_started_before_it() {
        let (_temp, cache) = TempCache::new(DETECTION_DISK_CACHE_BYTES);
        let source = digest(11);
        let original = pages(vec![field(0, "Name", FieldKind::Text)]);
        cache.store(&source, "eng", &original);
        assert_eq!(cache.load(&source, "eng"), original);

        cache.clear().unwrap();
        assert_ne!(cache.current_generation(), 0);
        // This object still carries generation zero, like a scan that started
        // before the clear. Even newly recognized pages from that scan must
        // not recreate persistent cache entries.
        cache.store(&source, "eng", &original);
        assert!(cache.load(&source, "eng").is_empty());
        assert!(!cache.path(&source, "eng").unwrap().exists());

        // A scan that starts after the clear uses the new generation and can
        // populate the cache normally.
        let after = cache.with_model(&cache.model, cache.current_generation());
        assert_ne!(
            cache.path(&source, "eng").unwrap(),
            after.path(&source, "eng").unwrap()
        );
        after.store(&source, "eng", &original);
        assert_eq!(after.load(&source, "eng"), original);
    }

    #[test]
    fn clear_reports_files_that_cannot_be_removed() {
        let (_temp, cache) = TempCache::new(DETECTION_DISK_CACHE_BYTES);
        cache.store(
            &digest(1),
            "eng",
            &pages(vec![field(0, "Name", FieldKind::Text)]),
        );
        // A directory with a cache name cannot be removed as a file. It stands
        // in for a locked or read-only cache entry.
        let blocked = cache.path(&digest(2), "eng").unwrap();
        fs::create_dir_all(&blocked).unwrap();
        let report = cache.clear().unwrap();
        assert_eq!(report.files, 1);
        assert_eq!(report.failed, 1);
        assert!(blocked.is_dir());
        fs::remove_dir_all(blocked).unwrap();
    }

    #[test]
    fn oversized_text_is_not_written() {
        let (temp, cache) = TempCache::new(DETECTION_DISK_CACHE_BYTES);
        cache.store(
            &digest(1),
            "eng",
            &pages(vec![field(
                0,
                &"x".repeat(MAX_LABEL_BYTES + 1),
                FieldKind::Text,
            )]),
        );
        assert_eq!(
            fs::read_dir(&temp.path).map_or(0, |entries| entries.count()),
            0
        );
    }
}
