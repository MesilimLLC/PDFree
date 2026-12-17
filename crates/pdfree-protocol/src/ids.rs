use std::error::Error;
use std::fmt::{Display, Formatter};

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProtocolError {
    pub code: &'static str,
    pub message: String,
}

impl ProtocolError {
    pub fn invalid_input(message: impl Into<String>) -> Self {
        Self {
            code: crate::ERR_INVALID_INPUT,
            message: message.into(),
        }
    }
}

impl Display for ProtocolError {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.message)
    }
}

impl Error for ProtocolError {}

fn parse_u32_digits(text: &str, name: &str) -> Result<u32, ProtocolError> {
    if text.is_empty() || !text.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(ProtocolError::invalid_input(format!(
            "{name} must be a decimal integer"
        )));
    }
    text.parse::<u32>().map_err(|_| {
        ProtocolError::invalid_input(format!("{name} is outside the supported integer range"))
    })
}

/// Parse an annotation identity of the form `<page-1-based>:<ordinal>`.
pub fn parse_annotation_id(text: &str) -> Result<(u32, u32), ProtocolError> {
    let parts: Vec<_> = text.split(':').collect();
    if parts.len() != 2 {
        return Err(ProtocolError::invalid_input(
            "annotation_id must use the form <page>:<ordinal>",
        ));
    }
    let page = parse_u32_digits(parts[0], "annotation page")?;
    let ordinal = parse_u32_digits(parts[1], "annotation ordinal")?;
    if page == 0 {
        return Err(ProtocolError::invalid_input(
            "annotation page numbers are 1-based and must be positive",
        ));
    }
    Ok((page, ordinal))
}

/// Parse a field identity of the form `<page-1-based>:<field-xref>:<widget-xref>`.
pub fn parse_field_id(text: &str) -> Result<(u32, u32, u32), ProtocolError> {
    let parts: Vec<_> = text.split(':').collect();
    if parts.len() != 3 {
        return Err(ProtocolError::invalid_input(
            "field_id must use the form <page>:<field-xref>:<widget-xref>",
        ));
    }
    let page = parse_u32_digits(parts[0], "field page")?;
    let field = parse_u32_digits(parts[1], "field xref")?;
    let widget = parse_u32_digits(parts[2], "widget xref")?;
    if page == 0 || field == 0 || widget == 0 {
        return Err(ProtocolError::invalid_input(
            "field identity components must be positive; pages are 1-based",
        ));
    }
    Ok((page, field, widget))
}
