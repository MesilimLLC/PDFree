//! Incremental PDF signing. Private keys are imported into ephemeral platform memory.
use crate::signature_cert::CertificateInfo;
use mupdf::pdf::PdfDocument;
#[cfg(unix)]
use std::os::unix::fs::OpenOptionsExt;
use std::{
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    path::{Path, PathBuf},
    time::SystemTime,
};
use viewer_core::FieldRef;
type Result<T> = std::result::Result<T, String>;
fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}
const MAX_PDF: usize = 256 * 1024 * 1024;
const RESERVATION: usize = 32 * 1024;
/// Largest signed output PDFree can write (source limit plus the signature
/// reservation the signer adds). Inspection accepts the same bound.
pub(crate) const INSPECT_MAX_PDF: usize = MAX_PDF + RESERVATION * 4;

pub struct SecretPassword {
    wide: Vec<u16>,
    utf8: Vec<u8>,
}
impl SecretPassword {
    pub fn new(mut value: String) -> Self {
        let mut wide = Vec::with_capacity(value.len().saturating_add(1));
        wide.extend(value.encode_utf16());
        wide.push(0);
        let mut utf8 = Vec::with_capacity(value.len().saturating_add(1));
        utf8.extend_from_slice(value.as_bytes());
        utf8.push(0);
        unsafe {
            for byte in value.as_mut_vec() {
                std::ptr::write_volatile(byte, 0);
            }
        }
        Self { wide, utf8 }
    }

    #[cfg(any(target_os = "linux", target_os = "macos"))]
    fn as_utf8(&self) -> Result<&str> {
        let bytes = self
            .utf8
            .get(..self.utf8.len().saturating_sub(1))
            .ok_or("Invalid certificate password")?;
        if bytes.contains(&0) {
            return Err("Certificate passwords cannot contain NUL characters.".into());
        }
        std::str::from_utf8(bytes).map_err(|_| "Invalid certificate password".into())
    }
}
impl Drop for SecretPassword {
    fn drop(&mut self) {
        for ch in &mut self.wide {
            unsafe {
                std::ptr::write_volatile(ch, 0);
            }
        }
        for byte in &mut self.utf8 {
            unsafe {
                std::ptr::write_volatile(byte, 0);
            }
        }
        std::sync::atomic::compiler_fence(std::sync::atomic::Ordering::SeqCst);
    }
}
pub struct SigningRequest {
    pub field: FieldRef,
    pub certificate: PathBuf,
    pub target: PathBuf,
    pub password: SecretPassword,
    pub details: SigningDetails,
}
/// Optional text the signer attaches to the signature. All of it is a claim
/// by the signer, not something the certificate proves.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SigningDetails {
    pub reason: String,
    pub location: String,
    pub contact: String,
}
/// Longest signature detail text shown from a file; longer values are cut.
const MAX_DISPLAY_TEXT: usize = 1000;
impl SigningDetails {
    /// Maximum number of Unicode scalar values in each optional field after trimming.
    pub const MAX_FIELD_CHARACTERS: usize = 200;

    pub fn field_character_count(value: &str) -> usize {
        value.trim().chars().count()
    }

    /// Check the limits without keeping the trimmed copy, so a dialog can
    /// refuse bad text before it discards the password.
    pub fn validate(&self) -> Result<()> {
        self.validated().map(|_| ())
    }
    fn validated(&self) -> Result<Self> {
        let clean = |label: &str, value: &str| -> Result<String> {
            let limit = Self::MAX_FIELD_CHARACTERS;
            if Self::field_character_count(value) > limit {
                return Err(format!("{label} must be at most {limit} characters."));
            }
            let value = value.trim();
            if value.chars().any(char::is_control) {
                return Err(format!("{label} cannot contain control characters."));
            }
            // These would collide with the placeholders the signer locates by scanning.
            if value.contains("[0 2147483647 2147483647 2147483647]")
                || value.contains(&format!("<{}", "0".repeat(64)))
            {
                return Err(format!("{label} contains a reserved byte-range text."));
            }
            Ok(value.to_string())
        };
        Ok(Self {
            reason: clean("Reason", &self.reason)?,
            location: clean("Location", &self.location)?,
            contact: clean("Contact", &self.contact)?,
        })
    }
}
/// What a reader can learn from a signature without trusting it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SignatureDetails {
    pub reason: String,
    pub location: String,
    pub contact: String,
    /// The signer's own `/M` claim, shown as written.
    pub signing_time: String,
    pub certificate: Option<CertificateInfo>,
}
#[derive(Clone, Debug)]
pub struct SignatureIntegrity {
    pub signer: String,
    pub integrity_verified: bool,
    pub certificate_trust_evaluated: bool,
    pub details: SignatureDetails,
}
/// `D:YYYYMMDDHHmmSSZ` for the current UTC time.
fn pdf_date_now() -> Result<String> {
    let seconds = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_err(err)?
        .as_secs();
    let (days, rest) = ((seconds / 86_400) as i64, seconds % 86_400);
    // Civil-from-days (proleptic Gregorian), after Howard Hinnant.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    Ok(format!(
        "D:{year:04}{month:02}{day:02}{:02}{:02}{:02}Z",
        rest / 3_600,
        rest % 3_600 / 60,
        rest % 60
    ))
}
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct SourceStamp {
    length: u64,
    modified: SystemTime,
    digest: [u8; 32],
}
impl SourceStamp {
    /// Content digest captured at open. Detection uses it to reuse only
    /// results for the same file bytes.
    pub(crate) fn digest(&self) -> [u8; 32] {
        self.digest
    }
    pub fn read(path: &Path) -> Result<Self> {
        Self::read_snapshot(path).map(|(stamp, _)| stamp)
    }

    /// Stamp for a file that inspection can read, bounded by `INSPECT_MAX_PDF`
    /// so signed output above the source limit keeps its identity.
    pub(crate) fn read_for_inspection(path: &Path) -> Result<Self> {
        Self::read_snapshot_limited(path, INSPECT_MAX_PDF).map(|(stamp, _)| stamp)
    }

    /// Read one bounded byte snapshot and derive its stamp from exactly those
    /// bytes. The coordinator can open the returned bytes in MuPDF so its
    /// detection cache key cannot race a second path lookup.
    pub(crate) fn read_snapshot(path: &Path) -> Result<(Self, Vec<u8>)> {
        Self::read_snapshot_limited(path, MAX_PDF)
    }

    /// Like `read_snapshot`, with an explicit byte bound. Inspection uses
    /// `INSPECT_MAX_PDF` so signed output above the source limit is covered.
    pub(crate) fn read_snapshot_limited(path: &Path, max: usize) -> Result<(Self, Vec<u8>)> {
        let mut file = File::open(path).map_err(err)?;
        let before = file.metadata().map_err(err)?;
        if !before.is_file() {
            return Err("Signing requires a regular PDF file.".into());
        }
        if before.len() > max as u64 {
            return Err("The file exceeds the signing size limit.".into());
        }
        let mut bytes = Vec::with_capacity(before.len() as usize);
        Read::by_ref(&mut file)
            .take(max as u64 + 1)
            .read_to_end(&mut bytes)
            .map_err(err)?;
        if bytes.len() > max {
            return Err("The file exceeds the signing size limit.".into());
        }
        let after = file.metadata().map_err(err)?;
        let before_modified = before.modified().map_err(err)?;
        let modified = after.modified().map_err(err)?;
        if before.len() != after.len()
            || bytes.len() as u64 != after.len()
            || before_modified != modified
        {
            return Err("The source changed during inspection.".into());
        }
        let digest = platform::digest(&bytes)?;
        Ok((
            Self {
                length: bytes.len() as u64,
                modified,
                digest,
            },
            bytes,
        ))
    }
}
struct Staged(PathBuf);
impl Drop for Staged {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}
fn read_bounded(path: &Path, max: usize) -> Result<Vec<u8>> {
    let mut bytes = vec![];
    File::open(path)
        .map_err(err)?
        .take(max as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(err)?;
    if bytes.len() > max {
        return Err("The file exceeds the signing size limit.".into());
    }
    Ok(bytes)
}
struct PrivateBytes(Vec<u8>);
impl Drop for PrivateBytes {
    fn drop(&mut self) {
        for b in &mut self.0 {
            unsafe {
                std::ptr::write_volatile(b, 0);
            }
        }
        std::sync::atomic::compiler_fence(std::sync::atomic::Ordering::SeqCst);
    }
}
fn unique_match(bytes: &[u8], needle: &[u8]) -> Result<usize> {
    let mut matches = bytes
        .windows(needle.len())
        .enumerate()
        .filter(|(_, s)| *s == needle);
    let first = matches
        .next()
        .map(|(i, _)| i)
        .ok_or("Signature placeholder was not preserved by the PDF writer.")?;
    if matches.next().is_some() {
        return Err("Ambiguous signature placeholder.".into());
    }
    Ok(first)
}
fn reserve(
    doc: &mut PdfDocument,
    id: FieldRef,
    signer: &str,
    details: &SigningDetails,
) -> Result<()> {
    let mut field = doc.new_indirect(id.field, 0).map_err(err)?;
    if let Some(value) = field.get_dict_inheritable("V").map_err(err)?
        && !value.is_null().map_err(err)?
    {
        return Err("This signature field already has a value.".into());
    }
    if field.get_dict_inheritable("SV").map_err(err)?.is_some()
        || field.get_dict("Lock").map_err(err)?.is_some()
    {
        return Err("Signature seed values and field-lock policies are not supported yet.".into());
    }
    let mut signature=doc.new_object_from_str(&format!("<< /Type /Sig /Filter /Adobe.PPKLite /SubFilter /adbe.pkcs7.detached /ByteRange [0 2147483647 2147483647 2147483647] /Contents <{}> >>","00".repeat(RESERVATION))).map_err(err)?;
    signature
        .dict_put("Name", doc.new_string(signer).map_err(err)?)
        .map_err(err)?;
    signature
        .dict_put("M", doc.new_string(&pdf_date_now()?).map_err(err)?)
        .map_err(err)?;
    for (key, value) in [
        ("Reason", &details.reason),
        ("Location", &details.location),
        ("ContactInfo", &details.contact),
    ] {
        if !value.is_empty() {
            signature
                .dict_put(key, doc.new_string(value).map_err(err)?)
                .map_err(err)?;
        }
    }
    field
        .dict_put("V", doc.add_object(&signature).map_err(err)?)
        .map_err(err)?;
    Ok(())
}
fn ranges(bytes: &mut [u8]) -> Result<(usize, usize)> {
    let marker = b"[0 2147483647 2147483647 2147483647]";
    let start = unique_match(bytes, marker)?;
    let zero_prefix = format!("<{}", "0".repeat(64));
    let content = unique_match(bytes, zero_prefix.as_bytes())?;
    let end = content
        .checked_add(RESERVATION * 2 + 2)
        .ok_or("Invalid signature reservation")?;
    if end > bytes.len()
        || bytes[end - 1] != b'>'
        || !bytes[content + 1..end - 1].iter().all(|b| *b == b'0')
    {
        return Err("Invalid signature reservation encoding.".into());
    }
    let range = format!("[0 {content} {end} {}]", bytes.len() - end);
    if range.len() > marker.len() {
        return Err("Signature byte ranges exceed the reservation.".into());
    }
    bytes[start..start + marker.len()].fill(b' ');
    bytes[start..start + range.len()].copy_from_slice(range.as_bytes());
    Ok((content, end))
}
pub(crate) fn sign(
    source: &Path,
    document_password: Option<&str>,
    stamp: &SourceStamp,
    request: &SigningRequest,
    current: impl Fn() -> bool,
) -> Result<(PathBuf, SignatureIntegrity)> {
    if !current() {
        return Err("Signing cancelled.".into());
    }
    if request.target.exists() || fs::symlink_metadata(&request.target).is_ok() {
        return Err(
            "Choose a new output filename; signed output never replaces another file.".into(),
        );
    }
    if SourceStamp::read(source)? != *stamp {
        return Err("The PDF changed outside PDFree. Reopen and review it before signing.".into());
    }
    let original = read_bounded(source, MAX_PDF)?;
    if SourceStamp::read(source)? != *stamp {
        return Err("The PDF changed while being read. Reopen it before signing.".into());
    }
    if platform::digest(&original)? != stamp.digest {
        return Err("The PDF content changed after review. Reopen it before signing.".into());
    }
    // Sign the exact reviewed bytes, not a second potentially changed disk open.
    let mut doc = PdfDocument::from_bytes(&original).map_err(err)?;
    if doc.needs_password().map_err(err)?
        && !doc
            .authenticate(document_password.unwrap_or(""))
            .map_err(err)?
    {
        return Err("Could not authenticate the reviewed PDF.".into());
    }
    crate::forms::ensure_writable(&doc)?;
    if !crate::forms::permissions(&doc).contains(mupdf::pdf::Permission::FORM) {
        return Err("This PDF does not permit signing form fields.".into());
    }
    let field = crate::forms::locate(&doc, request.field)?;
    if !field.signable {
        return Err("Choose an unsigned, writable Digital Signature field.".into());
    }
    if field.reason.contains("Scripted") {
        return Err("Scripted signature fields are not supported.".into());
    }
    if !doc.can_be_saved_incrementally() {
        return Err(
            "This PDF requires repair before signing. Save a reviewed copy and reopen it first."
                .into(),
        );
    }
    let details = request.details.validated()?;
    let certificate = PrivateBytes(read_bounded(&request.certificate, 4 * 1024 * 1024)?);
    let signer = platform::Signer::new(&certificate.0, &request.password)?;
    if !current() {
        return Err("Signing cancelled.".into());
    }
    reserve(&mut doc, request.field, signer.name(), &details)?;
    let parent = request
        .target
        .parent()
        .ok_or("Choose a signed output folder")?;
    let stage = loop {
        let path = parent.join(format!(
            ".pdfree-sign-{}-{}.tmp",
            std::process::id(),
            SystemTime::now()
                .duration_since(SystemTime::UNIX_EPOCH)
                .map_err(err)?
                .as_nanos()
        ));
        let mut create = OpenOptions::new();
        create.write(true).create_new(true);
        #[cfg(unix)]
        create.mode(0o600);
        match create.open(&path) {
            Ok(mut file) => {
                let stage = Staged(path);
                file.write_all(&original).map_err(err)?;
                file.sync_all().map_err(err)?;
                break stage;
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(err(e)),
        }
    };
    let mut options = crate::files::options();
    options.set_incremental(true);
    doc.save_with_options(
        stage.0.to_str().ok_or("Output path is not Unicode")?,
        options,
    )
    .map_err(err)?;
    drop(doc);
    let mut bytes = read_bounded(&stage.0, MAX_PDF + RESERVATION * 4)?;
    if !bytes.starts_with(&original) {
        return Err(
            "PDF writer did not preserve the original revision; signing was cancelled.".into(),
        );
    }
    let (begin, end) = ranges(&mut bytes)?;
    let cms = signer.sign(&[&bytes[..begin], &bytes[end..]])?;
    if cms.len() > RESERVATION {
        return Err("The certificate chain exceeds the signature reservation.".into());
    }
    let hex = b"0123456789ABCDEF";
    for (i, b) in cms.iter().enumerate() {
        bytes[begin + 1 + i * 2] = hex[(b >> 4) as usize];
        bytes[begin + 2 + i * 2] = hex[(b & 15) as usize];
    }
    {
        // Reject a symlink swapped in for the reserved stage name between
        // creation and this write-back.
        let mut reopen = OpenOptions::new();
        reopen.write(true).truncate(true);
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        reopen.custom_flags(libc::O_NOFOLLOW);
        let mut file = reopen.open(&stage.0).map_err(err)?;
        file.write_all(&bytes).map_err(err)?;
        file.sync_all().map_err(err)?;
    }
    let integrity = verify_signature(&stage.0, request.field.field, document_password)?;
    if !integrity.integrity_verified {
        return Err("The signed output failed cryptographic verification.".into());
    }
    if !current() {
        return Err("Signing cancelled; no output was published.".into());
    }
    if SourceStamp::read(source)? != *stamp {
        return Err("The source changed during signing; no output was published.".into());
    }
    crate::files::move_no_replace(&stage.0, &request.target).map_err(err)?;
    Ok((request.target.clone(), integrity))
}
fn der_length(bytes: &[u8]) -> Result<usize> {
    if bytes.len() < 2 || bytes[0] != 0x30 {
        return Err("Invalid CMS signature.".into());
    }
    let first = bytes[1];
    let (header, length) = if first < 128 {
        (2, first as usize)
    } else {
        let count = (first & 127) as usize;
        if count == 0 || count > 4 || bytes.len() < 2 + count {
            return Err("Invalid CMS length.".into());
        }
        let mut n = 0usize;
        for b in &bytes[2..2 + count] {
            n = n
                .checked_mul(256)
                .and_then(|n| n.checked_add(*b as usize))
                .ok_or("CMS length overflow")?;
        }
        (2 + count, n)
    };
    let end = header + length;
    if end > bytes.len() {
        return Err("Truncated CMS signature.".into());
    }
    Ok(end)
}
pub fn verify_signature(
    path: &Path,
    field: i32,
    password: Option<&str>,
) -> Result<SignatureIntegrity> {
    let bytes = read_bounded(path, INSPECT_MAX_PDF)?;
    verify_signature_bytes(&bytes, field, password)
}

/// Verify a signature field using exactly `bytes`. Parsing (MuPDF) and the
/// cryptographic check both read the same snapshot, so a file replaced on disk
/// cannot be verified in place of the bytes the caller checked.
pub(crate) fn verify_signature_bytes(
    bytes: &[u8],
    field: i32,
    password: Option<&str>,
) -> Result<SignatureIntegrity> {
    if bytes.len() > INSPECT_MAX_PDF {
        return Err("The file exceeds the signing size limit.".into());
    }
    let mut doc = PdfDocument::from_bytes(bytes).map_err(err)?;
    if doc.needs_password().map_err(err)?
        && !doc.authenticate(password.unwrap_or("")).map_err(err)?
    {
        return Err("PDF could not be authenticated after the file operation".into());
    }
    let signature = doc
        .new_indirect(field, 0)
        .map_err(err)?
        .get_dict_inheritable("V")
        .map_err(err)?
        .ok_or("This signature field has not been signed.")?;
    let range = signature
        .get_dict("ByteRange")
        .map_err(err)?
        .ok_or("No signature byte ranges")?;
    if range.len().map_err(err)? != 4 {
        return Err("Only one contiguous detached PDF signature is supported.".into());
    }
    let mut r = [0usize; 4];
    for (i, n) in r.iter_mut().enumerate() {
        let value = range
            .get_array(i as i32)
            .map_err(err)?
            .ok_or("Invalid byte range")?
            .as_int()
            .map_err(err)?;
        *n = usize::try_from(value).map_err(|_| "Negative byte range")?;
    }
    let end = r[2].checked_add(r[3]);
    if r[0] != 0
        || r[1] >= r[2]
        || r[2] > bytes.len()
        || end.is_none_or(|end| end > bytes.len())
        || r[1] >= bytes.len()
        || bytes[r[1]] != b'<'
        || bytes[r[2] - 1] != b'>'
    {
        return Err(
            "Invalid signature coverage; the signature must cover the complete output.".into(),
        );
    }
    let cms = signature
        .get_dict("Contents")
        .map_err(err)?
        .ok_or("No signature contents")?
        .as_bytes()
        .map_err(err)?;
    // Bind the excluded range to this exact /Contents value. Otherwise a
    // crafted PDF could exclude unrelated mutable bytes from integrity checks.
    let raw = &bytes[r[1] + 1..r[2] - 1];
    if raw.len() != cms.len() * 2
        || !raw.as_chunks::<2>().0.iter().zip(&cms).all(|(hex, value)| {
            let digit = |b: u8| (b as char).to_digit(16);
            digit(hex[0])
                .zip(digit(hex[1]))
                .is_some_and(|(a, b)| ((a << 4) | b) as u8 == *value)
        })
    {
        return Err("Signature contents do not match the excluded byte range.".into());
    }
    // Only a structurally valid signature that stops short of the end of the
    // file is reported as changed after signing.
    if end != Some(bytes.len()) {
        return Err(
            "This file was changed after it was signed, so the signature no longer covers all of it.".into(),
        );
    }
    let end = der_length(&cms)?;
    if cms[end..].iter().any(|b| *b != 0) {
        return Err("Unexpected data after the CMS signature.".into());
    }
    let mut signer = platform::verify(&cms[..end], &[&bytes[..r[1]], &bytes[r[2]..]])?;
    if signer.is_empty() {
        signer = signature
            .get_dict("Name")
            .map_err(err)?
            .and_then(|name| name.as_string().ok())
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| "Certificate signer".into());
    }
    // Signed files can carry arbitrarily large text; keep what the details
    // panel shows bounded.
    let text = |key: &str| -> String {
        signature
            .get_dict(key)
            .ok()
            .flatten()
            .and_then(|value| value.as_string().ok())
            .map(|value| {
                value
                    .chars()
                    .filter(|c| !c.is_control())
                    .take(MAX_DISPLAY_TEXT)
                    .collect()
            })
            .unwrap_or_default()
    };
    let certificate =
        crate::signature_cert::signer_certificate(&cms[..end], |der| platform::digest(der).ok())
            .ok();
    Ok(SignatureIntegrity {
        signer,
        integrity_verified: true,
        certificate_trust_evaluated: false,
        details: SignatureDetails {
            reason: text("Reason"),
            location: text("Location"),
            contact: text("ContactInfo"),
            signing_time: text("M"),
            certificate,
        },
    })
}

#[cfg(windows)]
mod platform {
    use super::*;
    use std::ptr;
    use windows_sys::Win32::Security::Cryptography::*;
    pub(super) fn digest(bytes: &[u8]) -> Result<[u8; 32]> {
        let algorithm = [83_u16, 72, 65, 50, 53, 54, 0]; // SHA256
        let mut hash = [0_u8; 32];
        let mut length = 32;
        if unsafe {
            CryptHashCertificate2(
                algorithm.as_ptr(),
                0,
                ptr::null(),
                bytes.as_ptr(),
                bytes.len() as u32,
                hash.as_mut_ptr(),
                &mut length,
            )
        } == 0
            || length != 32
        {
            return Err("Could not hash the reviewed PDF.".into());
        }
        Ok(hash)
    }
    struct Store(HCERTSTORE);
    impl Drop for Store {
        fn drop(&mut self) {
            unsafe {
                CertCloseStore(self.0, 0);
            }
        }
    }
    struct Certificate(*mut CERT_CONTEXT);
    impl Drop for Certificate {
        fn drop(&mut self) {
            unsafe {
                CertFreeCertificateContext(self.0);
            }
        }
    }
    pub(super) struct Signer {
        certs: Vec<Certificate>,
        selected: usize,
        name: String,
        _store: Store,
    }
    fn display(cert: *const CERT_CONTEXT) -> String {
        unsafe {
            let len = CertGetNameStringW(
                cert,
                CERT_NAME_SIMPLE_DISPLAY_TYPE,
                0,
                ptr::null(),
                ptr::null_mut(),
                0,
            );
            let mut text = vec![0u16; len.min(4096) as usize];
            if text.is_empty() {
                return "Certificate signer".into();
            }
            CertGetNameStringW(
                cert,
                CERT_NAME_SIMPLE_DISPLAY_TYPE,
                0,
                ptr::null(),
                text.as_mut_ptr(),
                text.len() as u32,
            );
            String::from_utf16_lossy(
                &text[..text.iter().position(|n| *n == 0).unwrap_or(text.len())],
            )
        }
    }
    impl Signer {
        pub fn new(bytes: &[u8], password: &SecretPassword) -> Result<Self> {
            let blob = CRYPT_INTEGER_BLOB {
                cbData: bytes.len() as u32,
                pbData: bytes.as_ptr().cast_mut(),
            };
            // NO_PERSIST is mandatory: omitting it writes private keys to disk.
            let store = unsafe {
                PFXImportCertStore(
                    &blob,
                    password.wide.as_ptr(),
                    PKCS12_NO_PERSIST_KEY | PKCS12_ALWAYS_CNG_KSP,
                )
            };
            if store.is_null() {
                return Err("The certificate file or password could not be opened.".into());
            }
            let store = Store(store);
            let mut certs = vec![];
            let mut selected = None;
            let mut previous = ptr::null_mut();
            loop {
                let cert = unsafe { CertEnumCertificatesInStore(store.0, previous) };
                previous = cert;
                if cert.is_null() {
                    break;
                }
                if certs.len() >= 32 {
                    unsafe {
                        CertFreeCertificateContext(cert);
                    }
                    return Err("Certificate file contains too many certificates.".into());
                }
                let mut key = 0;
                let mut spec = 0;
                let mut free = 0;
                let has_key = unsafe {
                    CryptAcquireCertificatePrivateKey(
                        cert,
                        CRYPT_ACQUIRE_ALLOW_NCRYPT_KEY_FLAG
                            | CRYPT_ACQUIRE_SILENT_FLAG
                            | CRYPT_ACQUIRE_CACHE_FLAG
                            | CRYPT_ACQUIRE_NO_HEALING,
                        ptr::null(),
                        &mut key,
                        &mut spec,
                        &mut free,
                    )
                } != 0;
                if has_key {
                    if free != 0 {
                        unsafe {
                            if spec == CERT_NCRYPT_KEY_SPEC {
                                NCryptFreeObject(key);
                            } else {
                                CryptReleaseContext(key, 0);
                            }
                        }
                    }
                    if selected.is_some() {
                        unsafe {
                            CertFreeCertificateContext(cert);
                        }
                        return Err(
                            "Choose a PKCS#12 file containing exactly one signing key.".into()
                        );
                    }
                    if unsafe { CertVerifyTimeValidity(ptr::null(), (*cert).pCertInfo) } != 0 {
                        unsafe {
                            CertFreeCertificateContext(cert);
                        }
                        return Err("The signing certificate is expired or not yet valid.".into());
                    }
                    selected = Some(certs.len());
                }
                let duplicate = unsafe { CertDuplicateCertificateContext(cert) };
                if duplicate.is_null() {
                    unsafe {
                        CertFreeCertificateContext(cert);
                    }
                    return Err("Could not retain the signing certificate.".into());
                }
                certs.push(Certificate(duplicate));
            }
            let selected =
                selected.ok_or("No usable signing key was found in the certificate file.")?;
            let name = display(certs[selected].0);
            Ok(Self {
                certs,
                selected,
                name,
                _store: store,
            })
        }
        pub fn name(&self) -> &str {
            &self.name
        }
        pub fn sign(&self, data: &[&[u8]]) -> Result<Vec<u8>> {
            let mut certs = self.certs.iter().map(|c| c.0).collect::<Vec<_>>();
            let mut params = CRYPT_SIGN_MESSAGE_PARA {
                cbSize: std::mem::size_of::<CRYPT_SIGN_MESSAGE_PARA>() as u32,
                dwMsgEncodingType: PKCS_7_ASN_ENCODING | X509_ASN_ENCODING,
                pSigningCert: self.certs[self.selected].0,
                cMsgCert: certs.len() as u32,
                rgpMsgCert: certs.as_mut_ptr(),
                dwFlags: CRYPT_MESSAGE_SILENT_KEYSET_FLAG,
                ..Default::default()
            };
            params.HashAlgorithm.pszObjId = szOID_NIST_sha256.cast_mut();
            let pointers = data.iter().map(|d| d.as_ptr()).collect::<Vec<_>>();
            let lengths = data.iter().map(|d| d.len() as u32).collect::<Vec<_>>();
            let mut length = 0;
            if unsafe {
                CryptSignMessage(
                    &params,
                    1,
                    data.len() as u32,
                    pointers.as_ptr(),
                    lengths.as_ptr(),
                    ptr::null_mut(),
                    &mut length,
                )
            } == 0
            {
                return Err(format!(
                    "Could not prepare the digital signature: {}",
                    std::io::Error::last_os_error()
                ));
            }
            if length as usize > RESERVATION {
                return Err("The signing certificate chain is too large.".into());
            }
            let mut cms = vec![0; length as usize];
            if unsafe {
                CryptSignMessage(
                    &params,
                    1,
                    data.len() as u32,
                    pointers.as_ptr(),
                    lengths.as_ptr(),
                    cms.as_mut_ptr(),
                    &mut length,
                )
            } == 0
            {
                return Err(format!(
                    "Certificate signing failed: {}",
                    std::io::Error::last_os_error()
                ));
            }
            cms.truncate(length as usize);
            Ok(cms)
        }
    }
    pub(super) fn verify(cms: &[u8], data: &[&[u8]]) -> Result<String> {
        let params = CRYPT_VERIFY_MESSAGE_PARA {
            cbSize: std::mem::size_of::<CRYPT_VERIFY_MESSAGE_PARA>() as u32,
            dwMsgAndCertEncodingType: PKCS_7_ASN_ENCODING | X509_ASN_ENCODING,
            ..Default::default()
        };
        let pointers = data.iter().map(|d| d.as_ptr()).collect::<Vec<_>>();
        let lengths = data.iter().map(|d| d.len() as u32).collect::<Vec<_>>();
        let mut cert = ptr::null_mut();
        let valid = unsafe {
            CryptVerifyDetachedMessageSignature(
                &params,
                0,
                cms.as_ptr(),
                cms.len() as u32,
                data.len() as u32,
                pointers.as_ptr(),
                lengths.as_ptr(),
                &mut cert,
            )
        } != 0;
        let signer = if cert.is_null() {
            String::new()
        } else {
            let certificate = Certificate(cert);
            display(certificate.0)
        };
        if !valid {
            return Err("Digital signature integrity verification failed; the output may have been modified.".into());
        }
        Ok(signer)
    }
}
#[cfg(any(target_os = "linux", target_os = "macos"))]
mod platform {
    use super::*;
    use openssl::{
        asn1::Asn1Time,
        cms::{CMSOptions, CmsContentInfo},
        pkcs12::Pkcs12,
        pkey::{PKey, Private},
        stack::Stack,
        x509::{X509, X509Ref},
    };
    use std::cmp::Ordering;

    fn initialize_openssl() {
        // Detached engine cleanup can still be running when the caller exits.
        // OpenSSL's atexit cleanup frees global state under those threads and
        // can abort the process after a successful report. The OS reclaims the
        // process state at exit instead.
        static INIT: std::sync::Once = std::sync::Once::new();
        INIT.call_once(|| {
            // SAFETY: null requests the default initialization settings, and
            // `Once` serializes this process-wide initialization.
            unsafe {
                openssl_sys::OPENSSL_init_ssl(
                    openssl_sys::OPENSSL_INIT_LOAD_SSL_STRINGS
                        | openssl_sys::OPENSSL_INIT_NO_ATEXIT,
                    std::ptr::null(),
                );
            }
        });
    }

    unsafe extern "C" {
        fn pdfree_pkcs12_private_key_count(
            der: *const u8,
            der_len: usize,
            password: *const std::ffi::c_char,
        ) -> std::ffi::c_int;
        fn pdfree_cms_signer_common_name(
            der: *const u8,
            der_len: usize,
            output: *mut u8,
            output_len: usize,
        ) -> std::ffi::c_int;
    }

    fn join(data: &[&[u8]]) -> Result<Vec<u8>> {
        let length = data.iter().try_fold(0usize, |length, part| {
            length
                .checked_add(part.len())
                .ok_or("Signature data is too large")
        })?;
        let mut joined = Vec::with_capacity(length);
        for part in data {
            joined.extend_from_slice(part);
        }
        Ok(joined)
    }

    fn common_name(cert: &X509Ref) -> String {
        cert.subject_name()
            .entries_by_nid(openssl::nid::Nid::COMMONNAME)
            .next()
            .and_then(|entry| entry.data().to_string().ok())
            .filter(|name| !name.trim().is_empty())
            .unwrap_or_else(|| "Certificate signer".into())
    }

    pub(super) fn digest(bytes: &[u8]) -> Result<[u8; 32]> {
        initialize_openssl();
        Ok(openssl::sha::sha256(bytes))
    }

    pub(super) struct Signer {
        key: PKey<Private>,
        cert: X509,
        chain: Option<Stack<X509>>,
        name: String,
    }

    impl Signer {
        pub fn new(bytes: &[u8], password: &SecretPassword) -> Result<Self> {
            initialize_openssl();
            let password_text = password.as_utf8()?;
            let count = unsafe {
                pdfree_pkcs12_private_key_count(
                    bytes.as_ptr(),
                    bytes.len(),
                    password.utf8.as_ptr().cast(),
                )
            };
            if count < 0 {
                return Err("The certificate file or password could not be opened.".into());
            }
            if count == 0 {
                return Err("No usable signing key was found in the certificate file.".into());
            }
            if count != 1 {
                return Err("Choose a PKCS#12 file containing exactly one signing key.".into());
            }

            let parsed = Pkcs12::from_der(bytes)
                .and_then(|pfx| pfx.parse2(password_text))
                .map_err(|_| "The certificate file or password could not be opened.")?;
            let key = parsed
                .pkey
                .ok_or("No usable signing key was found in the certificate file.")?;
            let cert = parsed
                .cert
                .ok_or("No matching signing certificate was found in the certificate file.")?;
            let now = Asn1Time::days_from_now(0).map_err(err)?;
            if cert.not_before().compare(&now).map_err(err)? == Ordering::Greater
                || cert.not_after().compare(&now).map_err(err)? == Ordering::Less
            {
                return Err("The signing certificate is expired or not yet valid.".into());
            }
            if parsed.ca.as_ref().is_some_and(|chain| chain.len() >= 32) {
                return Err("Certificate file contains too many certificates.".into());
            }
            let name = common_name(&cert);
            Ok(Self {
                key,
                cert,
                chain: parsed.ca,
                name,
            })
        }

        pub fn name(&self) -> &str {
            &self.name
        }

        pub fn sign(&self, data: &[&[u8]]) -> Result<Vec<u8>> {
            let content = join(data)?;
            let cms = CmsContentInfo::sign(
                Some(&self.cert),
                Some(&self.key),
                self.chain.as_deref(),
                Some(&content),
                CMSOptions::DETACHED | CMSOptions::BINARY,
            )
            .map_err(err)?;
            cms.to_der().map_err(err)
        }
    }

    pub(super) fn verify(cms_der: &[u8], data: &[&[u8]]) -> Result<String> {
        initialize_openssl();
        let content = join(data)?;
        let mut cms = CmsContentInfo::from_der(cms_der).map_err(err)?;
        // NO_SIGNER_CERT_VERIFY keeps certificate-chain trust unevaluated (the
        // caller reports certificate_trust_evaluated: false). The signature is
        // still checked against the signer certificate embedded in the CMS, and
        // the structural lookup below fails unless exactly one signer and its
        // matching certificate are present, so a CMS without a signer cert is
        // rejected before this returns success.
        cms.verify(
            None,
            None,
            Some(&content),
            None,
            CMSOptions::BINARY | CMSOptions::NO_SIGNER_CERT_VERIFY,
        )
        .map_err(|_| {
            "Digital signature integrity verification failed; the output may have been modified."
                .to_string()
        })?;
        let mut name = vec![0; 4096];
        let length = unsafe {
            pdfree_cms_signer_common_name(
                cms_der.as_ptr(),
                cms_der.len(),
                name.as_mut_ptr(),
                name.len(),
            )
        };
        if length < 0 || length as usize > name.len() {
            return Err("Could not read the verified signing certificate subject.".into());
        }
        if length == 0 {
            return Ok("Certificate signer".into());
        }
        name.truncate(length as usize);
        String::from_utf8(name).map_err(|_| "Signing certificate name is not valid UTF-8".into())
    }
}

#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
mod platform {
    use super::*;
    pub(super) fn digest(bytes: &[u8]) -> Result<[u8; 32]> {
        // Digital signing is unavailable here. Detection still needs a stable
        // local file identity, so hash the bytes for its page cache.
        use std::hash::{Hash, Hasher};
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        bytes.hash(&mut hasher);
        let mut out = [0; 32];
        out[..8].copy_from_slice(&hasher.finish().to_le_bytes());
        out[8..16].copy_from_slice(&(bytes.len() as u64).to_le_bytes());
        Ok(out)
    }
    pub(super) struct Signer;
    impl Signer {
        pub fn new(_bytes: &[u8], _password: &SecretPassword) -> Result<Self> {
            Err("Certificate signing requires Windows, Linux, or macOS.".into())
        }
        pub fn name(&self) -> &str {
            ""
        }
        pub fn sign(&self, _data: &[&[u8]]) -> Result<Vec<u8>> {
            Err("Certificate signing requires Windows, Linux, or macOS.".into())
        }
    }
    pub(super) fn verify(_cms: &[u8], _data: &[&[u8]]) -> Result<String> {
        Err("Signature verification requires Windows, Linux, or macOS.".into())
    }
}

#[cfg(test)]
mod snapshot_tests {
    use super::*;

    #[test]
    fn snapshot_stamp_describes_the_returned_bytes_after_path_replacement() {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "pdfree-source-snapshot-{}-{stamp}.pdf",
            std::process::id()
        ));
        let mut source_a = PdfDocument::new();
        source_a.new_page((300., 300.)).unwrap();
        source_a.save(path.to_str().unwrap()).unwrap();
        let (snapshot_stamp, bytes) = SourceStamp::read_snapshot(&path).unwrap();
        let mut source_b = PdfDocument::new();
        source_b.new_page((300., 300.)).unwrap();
        source_b.new_page((300., 300.)).unwrap();
        source_b.save(path.to_str().unwrap()).unwrap();

        assert_eq!(snapshot_stamp.digest(), platform::digest(&bytes).unwrap());
        assert_ne!(snapshot_stamp, SourceStamp::read(&path).unwrap());
        let opened = PdfDocument::from_bytes(&bytes).unwrap();
        assert_eq!(opened.page_count().unwrap(), 1);
        let _ = fs::remove_file(path);
    }
}

#[cfg(all(test, any(windows, target_os = "linux", target_os = "macos")))]
mod tests {
    use super::*;
    #[test]
    fn source_stamp_detects_same_length_replacement_with_restored_mtime() {
        let path = std::env::temp_dir().join(format!("pdfree-stamp-{}.tmp", std::process::id()));
        let mut f = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
            .unwrap();
        f.write_all(b"reviewed source").unwrap();
        drop(f);
        let original = SourceStamp::read(&path).unwrap();
        let modified = fs::metadata(&path).unwrap().modified().unwrap();
        fs::write(&path, b"replaced source").unwrap();
        File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_times(std::fs::FileTimes::new().set_modified(modified))
            .unwrap();
        let changed = SourceStamp::read(&path).unwrap();
        fs::remove_file(path).unwrap();
        assert_ne!(original, changed);
    }
}
