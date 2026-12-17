//! Read-only extraction of the signer certificate from a detached PDF CMS
//! signature. Nothing here validates trust; it only describes the certificate.
use cms::{
    cert::CertificateChoices,
    content_info::ContentInfo,
    signed_data::{SignedData, SignerIdentifier},
};
use der::{Decode, Encode};
use x509_cert::{Certificate, ext::pkix::SubjectKeyIdentifier, time::Time};

type Result<T> = std::result::Result<T, String>;

/// Facts read from the signer's certificate.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CertificateInfo {
    pub subject: String,
    pub issuer: String,
    pub serial: String,
    pub not_before: String,
    pub not_after: String,
    /// Lowercase SHA-256 of the DER certificate, empty where unsupported.
    pub sha256: String,
    /// The DER certificate, for export. It carries no private key.
    pub der: Vec<u8>,
}

fn time(value: &Time) -> String {
    let t = value.to_date_time();
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02} UTC",
        t.year(),
        t.month(),
        t.day(),
        t.hour(),
        t.minutes(),
        t.seconds()
    )
}

fn matches(cert: &Certificate, id: &SignerIdentifier) -> bool {
    match id {
        SignerIdentifier::IssuerAndSerialNumber(i) => {
            cert.tbs_certificate.issuer == i.issuer
                && cert.tbs_certificate.serial_number == i.serial_number
        }
        SignerIdentifier::SubjectKeyIdentifier(ski) => cert
            .tbs_certificate
            .get::<SubjectKeyIdentifier>()
            .ok()
            .flatten()
            .is_some_and(|(_, found)| found.0.as_bytes() == ski.0.as_bytes()),
    }
}

/// Parse the CMS and describe the certificate the first signer identifies.
/// `fingerprint` hashes the DER bytes with the platform's SHA-256.
pub(crate) fn signer_certificate(
    cms: &[u8],
    fingerprint: impl Fn(&[u8]) -> Option<[u8; 32]>,
) -> Result<CertificateInfo> {
    let info = ContentInfo::from_der(cms).map_err(|e| e.to_string())?;
    let data: SignedData = info
        .content
        .decode_as()
        .map_err(|_| "The signature is not CMS SignedData.".to_string())?;
    let signer = data
        .signer_infos
        .0
        .iter()
        .next()
        .ok_or("The signature names no signer.")?;
    let certificates: Vec<&Certificate> = data
        .certificates
        .as_ref()
        .ok_or("The signature embeds no certificates.")?
        .0
        .iter()
        .filter_map(|c| match c {
            CertificateChoices::Certificate(cert) => Some(cert),
            _ => None,
        })
        .collect();
    let missing = || "The signer certificate is not embedded in the signature.".to_string();
    let found = match certificates.iter().find(|cert| matches(cert, &signer.sid)) {
        Some(cert) => *cert,
        // An issuer encoded differently from the certificate's own still
        // names the same signer when exactly one certificate has its serial.
        None => match &signer.sid {
            SignerIdentifier::IssuerAndSerialNumber(i) => {
                let mut same = certificates
                    .iter()
                    .filter(|c| c.tbs_certificate.serial_number == i.serial_number);
                match (same.next(), same.next()) {
                    (Some(only), None) => *only,
                    _ => return Err(missing()),
                }
            }
            _ => return Err(missing()),
        },
    };
    let der = found.to_der().map_err(|e| e.to_string())?;
    let sha256 = fingerprint(&der)
        .map(|hash| {
            hash.iter()
                .map(|b| format!("{b:02x}"))
                .collect::<Vec<_>>()
                .join(":")
        })
        .unwrap_or_default();
    let tbs = &found.tbs_certificate;
    Ok(CertificateInfo {
        subject: tbs.subject.to_string(),
        issuer: tbs.issuer.to_string(),
        serial: tbs.serial_number.to_string(),
        not_before: time(&tbs.validity.not_before),
        not_after: time(&tbs.validity.not_after),
        sha256,
        der,
    })
}
