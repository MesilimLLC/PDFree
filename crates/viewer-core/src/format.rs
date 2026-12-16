//! Local date, number and currency formats for form values.
//!
//! A form keeps canonical values: dates in the field's chosen date pattern and
//! numbers with `.` as the decimal separator. These helpers accept what a
//! person types with their local separators and render values for display.
use std::fmt::Write as _;

/// A display locale. The language name is used in the form panel; the
/// separators and currency placement follow common local conventions.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Locale {
    #[default]
    EnUs,
    EnGb,
    DeDe,
    FrFr,
    EsEs,
}

impl Locale {
    pub const ALL: [Self; 5] = [Self::EnUs, Self::EnGb, Self::DeDe, Self::FrFr, Self::EsEs];

    pub fn code(self) -> &'static str {
        match self {
            Self::EnUs => "en-US",
            Self::EnGb => "en-GB",
            Self::DeDe => "de-DE",
            Self::FrFr => "fr-FR",
            Self::EsEs => "es-ES",
        }
    }

    /// Name written in the language itself.
    pub fn label(self) -> &'static str {
        match self {
            Self::EnUs => "English (United States)",
            Self::EnGb => "English (United Kingdom)",
            Self::DeDe => "Deutsch",
            Self::FrFr => "Français",
            Self::EsEs => "Español",
        }
    }

    pub fn from_code(code: &str) -> Self {
        Self::ALL
            .into_iter()
            .find(|locale| locale.code().eq_ignore_ascii_case(code.trim()))
            .unwrap_or_default()
    }

    /// Local date order. Values use this pattern when a new date field starts.
    pub fn date_format(self) -> &'static str {
        match self {
            Self::EnUs => "MM/DD/YYYY",
            Self::EnGb | Self::FrFr | Self::EsEs => "DD/MM/YYYY",
            Self::DeDe => "DD.MM.YYYY",
        }
    }

    /// Separators used for plain numbers in this locale.
    pub fn number_format(self) -> &'static str {
        match self {
            Self::EnUs | Self::EnGb => "1,234.56",
            Self::DeDe | Self::EsEs => "1.234,56",
            Self::FrFr => "1 234,56",
        }
    }

    pub fn currency(self) -> &'static str {
        match self {
            Self::EnUs => "USD",
            Self::EnGb => "GBP",
            Self::DeDe | Self::FrFr | Self::EsEs => "EUR",
        }
    }

    pub fn decimal_separator(self) -> char {
        if matches!(self, Self::DeDe | Self::FrFr | Self::EsEs) {
            ','
        } else {
            '.'
        }
    }

    fn currency_after(self) -> bool {
        matches!(self, Self::DeDe | Self::FrFr | Self::EsEs)
    }
}

/// Date patterns offered for a date field. ISO stays first because it sorts.
pub const DATE_FORMATS: [&str; 4] = ["YYYY-MM-DD", "MM/DD/YYYY", "DD/MM/YYYY", "DD.MM.YYYY"];
/// Number patterns offered in field properties.
pub const NUMBER_FORMATS: [&str; 5] = ["1234.56", "1,234.56", "1.234,56", "1 234,56", "1'234.56"];
pub const CURRENCIES: [&str; 5] = ["", "USD", "EUR", "GBP", "JPY"];

pub fn is_date_format(format: &str) -> bool {
    DATE_FORMATS.contains(&format)
}

pub fn is_number_format(format: &str) -> bool {
    NUMBER_FORMATS.contains(&format)
}

pub fn is_currency(currency: &str) -> bool {
    CURRENCIES.contains(&currency)
}

fn separators(format: &str) -> (char, char) {
    match format {
        "1.234,56" | "1 234,56" => (',', if format == "1 234,56" { ' ' } else { '.' }),
        "1'234.56" => ('.', '\''),
        _ => ('.', ','),
    }
}

fn currency_symbol(currency: &str) -> &str {
    match currency {
        "USD" => "$",
        "EUR" => "€",
        "GBP" => "£",
        "JPY" => "¥",
        other => other,
    }
}

/// Convert typed text to the canonical number stored in the document.
///
/// Accepts the field's configured separators, the other common decimal
/// convention, spaces/apostrophes as grouping, a leading sign, and a currency
/// symbol or ISO code before or after the number. Rejects more fractional
/// digits than the field allows. Values are kept exact as digits, so money
/// never passes through binary floating point.
pub fn normalize_number(input: &str, format: &str, decimals: u8) -> Result<String, String> {
    let error = || {
        format!(
            "Enter a number with at most {} decimal places; use {} as the decimal separator.",
            decimals,
            separators(format).0
        )
    };
    let text = input.trim().replace(['\u{2212}', '\u{2013}'], "-");
    if text.is_empty() {
        return Ok(String::new());
    }
    let (negative, unsigned) = if let Some(rest) = text.trim().strip_prefix('-') {
        (true, rest)
    } else if let Some(rest) = text.trim().strip_prefix('+') {
        (false, rest)
    } else {
        (false, text.trim())
    };
    // Currency belongs at an edge of the amount, not inside its digits.
    let mut text = unsigned.trim();
    for code in ["USD", "EUR", "GBP", "JPY"] {
        if text
            .get(..code.len())
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case(code))
        {
            text = text[code.len()..].trim();
            break;
        }
        if let Some(start) = text.len().checked_sub(code.len())
            && text
                .get(start..)
                .is_some_and(|suffix| suffix.eq_ignore_ascii_case(code))
        {
            text = text[..start].trim();
            break;
        }
    }
    if let Some(first) = text.chars().next()
        && matches!(first, '$' | '€' | '£' | '¥')
    {
        text = text[first.len_utf8()..].trim();
    } else if let Some(last) = text.chars().next_back()
        && matches!(last, '$' | '€' | '£' | '¥')
    {
        text = text[..text.len() - last.len_utf8()].trim();
    }
    if text.is_empty()
        || text.contains(['-', '+'])
        || text.chars().any(|c| {
            !c.is_ascii_digit() && !matches!(c, '.' | ',' | '\'' | ' ' | '\u{a0}' | '\u{202f}')
        })
        || text.contains(['$', '€', '£', '¥'])
        || ["USD", "EUR", "GBP", "JPY"]
            .iter()
            .any(|code| text.to_ascii_uppercase().contains(code))
    {
        return Err(error());
    }
    let text = text
        .chars()
        .map(|c| {
            if matches!(c, '\u{a0}' | '\u{202f}') {
                ' '
            } else {
                c
            }
        })
        .collect::<String>();
    let text = text.as_str();

    let (decimal, group) = separators(format);
    let dots = text.matches('.').count();
    let commas = text.matches(',').count();
    let decimal_at = if dots > 0 && commas > 0 {
        // The right-most separator is the decimal marker.
        match (text.rfind('.'), text.rfind(',')) {
            (Some(dot), Some(comma)) if dot > comma => Some(('.', dot)),
            (Some(_), Some(comma)) => Some((',', comma)),
            _ => None,
        }
    } else if decimal == '.' && dots == 1 && commas == 0 {
        Some(('.', text.rfind('.').unwrap_or(0)))
    } else if decimal == ',' && commas == 1 && dots == 0 {
        Some((',', text.rfind(',').unwrap_or(0)))
    } else if decimal == '.' && commas == 1 && dots == 0 {
        // A configured grouping separator wins over an ambiguous decimal
        // reading: the editor prints 1234 as "1,234" and must read that same
        // string back as 1234, even when three decimal places are allowed.
        let grouped = group == ',' && valid_grouping(text, ',');
        let after = text.len() - text.rfind(',').unwrap_or(0) - 1;
        (!grouped && after > 0 && after <= decimals as usize)
            .then(|| (',', text.rfind(',').unwrap_or(0)))
    } else if decimal == ',' && dots == 1 && commas == 0 {
        // A dot can be a local decimal marker when the digits after it fit.
        // This also keeps canonical values with three fractional digits exact.
        let grouped = group == '.' && valid_grouping(text, '.');
        let after = text.len() - text.rfind('.').unwrap_or(0) - 1;
        (!grouped && after > 0 && after <= decimals as usize)
            .then(|| ('.', text.rfind('.').unwrap_or(0)))
    } else {
        None
    };
    // Grouping separators must sit between complete three-digit groups. The
    // decimal marker may occur once; the fractional part is digits only.
    if let Some((decimal, index)) = decimal_at
        && text[index + decimal.len_utf8()..]
            .chars()
            .any(|c| !c.is_ascii_digit())
    {
        return Err(error());
    }
    let whole_end = decimal_at.map(|(_, index)| index).unwrap_or(text.len());
    let whole_text = &text[..whole_end];
    let mut group_chars = whole_text.chars().filter(|c| !c.is_ascii_digit());
    if let Some(separator) = group_chars.next() {
        if group_chars.any(|c| c != separator) {
            return Err(error());
        }
        let mut groups = whole_text.split(separator);
        let first = groups.next().unwrap_or("");
        if !(1..=3).contains(&first.len())
            || groups.any(|group| group.len() != 3 || !group.bytes().all(|b| b.is_ascii_digit()))
            || first.is_empty()
            || first.starts_with('0')
            || !first.bytes().all(|b| b.is_ascii_digit())
        {
            return Err(error());
        }
    }
    let mut whole = String::new();
    let mut fraction = String::new();
    let mut in_fraction = false;
    let mut seen_decimal = false;
    for (index, c) in text.char_indices() {
        if Some((c, index)) == decimal_at {
            if seen_decimal {
                return Err(error());
            }
            seen_decimal = true;
            in_fraction = true;
            continue;
        }
        if c.is_ascii_digit() {
            if in_fraction {
                fraction.push(c);
            } else {
                whole.push(c);
            }
            continue;
        }
        if matches!(c, '.' | ',' | '\'' | ' ') {
            // The configured decimal marker may be the one chosen above.
            if Some(c) == decimal_at.map(|(c, _)| c) && !in_fraction {
                in_fraction = true;
                seen_decimal = true;
                continue;
            }
            if c == group || c == ' ' || c == '\'' || c == '.' || c == ',' {
                continue;
            }
        }
        return Err(error());
    }
    if whole.is_empty() && fraction.is_empty() {
        return Err(error());
    }
    if fraction.len() > decimals as usize {
        return Err(error());
    }
    let whole = whole.trim_start_matches('0');
    let whole = if whole.is_empty() { "0" } else { whole };
    let mut out = String::new();
    if negative {
        out.push('-');
    }
    out.push_str(whole);
    if !fraction.is_empty() {
        out.push('.');
        out.push_str(&fraction);
    }
    Ok(out)
}

/// Render a canonical value with the field's number pattern. If `currency` is
/// set, add its symbol in the position used by `locale`.
pub fn format_number(value: &str, format: &str, currency: &str, locale: Locale) -> String {
    let text = value.trim();
    if text.is_empty() {
        return String::new();
    }
    // Stored values are canonical. If this is an older locally formatted
    // value, normalize it once and format that accepted result.
    let Ok(canonical) =
        normalize_canonical_number(text, 12).or_else(|_| normalize_number(text, format, 12))
    else {
        // Preserve malformed values exactly; displaying a shortened guess
        // could turn an untouched draft into a destructive edit.
        return value.into();
    };
    let negative = canonical.starts_with('-');
    let unsigned = canonical.trim_start_matches(['-', '+']);
    let mut parts = unsigned.split('.');
    let whole = parts.next().unwrap_or("").trim_start_matches('0');
    let whole = if whole.is_empty() { "0" } else { whole };
    let fraction = parts.next().unwrap_or("");
    let (decimal, group) = separators(format);

    let mut grouped = String::new();
    for (index, c) in whole.chars().enumerate() {
        if index > 0 && (whole.len() - index) % 3 == 0 {
            grouped.push(group);
        }
        grouped.push(c);
    }
    if !fraction.is_empty() {
        grouped.push(decimal);
        grouped.push_str(fraction);
    }
    if negative {
        grouped.insert(0, '-');
    }
    if currency.is_empty() {
        return grouped;
    }
    let symbol = currency_symbol(currency);
    if locale.currency_after() {
        format!("{grouped}\u{a0}{symbol}")
    } else if let Some(value) = grouped.strip_prefix('-') {
        // The sign belongs to the amount, before the symbol: -$1.50.
        format!("-{symbol}{value}")
    } else {
        format!("{symbol}{grouped}")
    }
}

/// Render cents as a local currency amount. The input is an exact decimal
/// string (for example `1234.5`), not a floating-point value.
pub fn format_currency(value: &str, currency: &str, locale: Locale) -> String {
    format_currency_in(value, currency, locale.number_format(), locale)
}

/// Currency amount using the field's stored number pattern and the locale's
/// symbol placement.
pub fn format_currency_in(value: &str, currency: &str, format: &str, locale: Locale) -> String {
    format_currency_in_with_decimals(
        value,
        currency,
        format,
        locale,
        if currency == "JPY" { 0 } else { 2 },
    )
}

pub fn format_currency_in_with_decimals(
    value: &str,
    currency: &str,
    format: &str,
    locale: Locale,
    decimals: u8,
) -> String {
    let Ok(canonical) = normalize_canonical_number(value, 12) else {
        return String::new();
    };
    let mut parts = canonical.split('.');
    let whole = parts.next().unwrap_or("0");
    let fraction = parts.next().unwrap_or("");
    let fraction = if fraction.len() < decimals as usize {
        format!("{fraction:0<width$}", width = decimals as usize)
    } else {
        fraction.to_string()
    };
    let value = if fraction.is_empty() {
        whole.to_string()
    } else {
        format!("{whole}.{fraction}")
    };
    format_number(&value, format, currency, locale)
}

/// Parse a canonical value stored in a PDF or emitted by the values file.
/// Unlike typed local input, this only accepts plain decimal syntax.
fn valid_grouping(text: &str, separator: char) -> bool {
    let mut groups = text.split(separator);
    let first = groups.next().unwrap_or("");
    (1..=3).contains(&first.len())
        && !first.starts_with('0')
        && first.bytes().all(|b| b.is_ascii_digit())
        && groups.all(|group| group.len() == 3 && group.bytes().all(|b| b.is_ascii_digit()))
}
pub fn normalize_canonical_number(input: &str, decimals: u8) -> Result<String, String> {
    let error = || format!("Enter a canonical number with at most {decimals} decimal places.");
    let text = input.trim();
    if text.is_empty() {
        return Ok(String::new());
    }
    let (negative, unsigned) = if let Some(rest) = text.strip_prefix('-') {
        (true, rest)
    } else if let Some(rest) = text.strip_prefix('+') {
        (false, rest)
    } else {
        (false, text)
    };
    let mut parts = unsigned.split('.');
    let whole = parts.next().unwrap_or("");
    let fraction = parts.next();
    if whole.is_empty()
        || !whole.bytes().all(|b| b.is_ascii_digit())
        || parts.next().is_some()
        || fraction.is_some_and(|fraction| {
            fraction.is_empty()
                || fraction.len() > decimals as usize
                || !fraction.bytes().all(|b| b.is_ascii_digit())
        })
    {
        return Err(error());
    }
    let mut whole = whole.trim_start_matches('0');
    if whole.is_empty() {
        whole = "0";
    }
    let mut out = String::new();
    if negative && (whole != "0" || fraction.is_some_and(|fraction| !fraction.is_empty())) {
        out.push('-');
    }
    out.push_str(whole);
    if let Some(fraction) = fraction {
        out.push('.');
        out.push_str(fraction);
    }
    Ok(out)
}

/// Normalize a field value, treating plain decimal syntax as canonical before
/// trying the local format. A canonical value that exceeds the field's
/// precision must fail rather than being reinterpreted as grouped digits.
pub fn normalize_number_value(input: &str, format: &str, decimals: u8) -> Result<String, String> {
    match normalize_canonical_number(input, u8::MAX) {
        Ok(canonical) => normalize_canonical_number(&canonical, decimals),
        Err(_) => normalize_number(input, format, decimals),
    }
}
/// Parse a local date and render it in `format`.
pub fn normalize_date(input: &str, format: &str) -> Option<String> {
    let text = input.trim();
    if text.is_empty() {
        return None;
    }
    let tokens: Vec<&str> = text
        .split(|c: char| matches!(c, '-' | '/' | '.' | ',') || c.is_whitespace())
        .filter(|t| !t.is_empty())
        .collect();
    let full_year = |token: &str, value: u32| -> u32 {
        if token.len() == 2 {
            if value <= 69 {
                2000 + value
            } else {
                1900 + value
            }
        } else {
            value
        }
    };
    let numeric = |token: &str| -> Option<u32> {
        token
            .bytes()
            .all(|b| b.is_ascii_digit())
            .then(|| token.parse().ok())
            .flatten()
    };
    let (year, month, day) = if tokens.len() == 1 {
        let t = tokens[0];
        if t.len() != 8 || !t.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let (a, b, c) = (
            t[..2].parse::<u32>().ok()?,
            t[2..4].parse::<u32>().ok()?,
            t[4..].parse::<u32>().ok()?,
        );
        if (1900..=2099).contains(&(a * 100 + b)) {
            (a * 100 + b, c / 100, c % 100)
        } else if (1900..=2099).contains(&c) {
            if format.starts_with("DD") {
                (c, b, a)
            } else {
                (c, a, b)
            }
        } else {
            return None;
        }
    } else if tokens.len() == 3 {
        let alpha: Vec<usize> = tokens
            .iter()
            .enumerate()
            .filter(|(_, t)| t.bytes().all(|b| b.is_ascii_alphabetic()))
            .map(|(i, _)| i)
            .collect();
        if alpha.len() == 1 {
            let name = tokens[alpha[0]].to_ascii_lowercase();
            const MONTHS: [&str; 12] = [
                "january",
                "february",
                "march",
                "april",
                "may",
                "june",
                "july",
                "august",
                "september",
                "october",
                "november",
                "december",
            ];
            let month = MONTHS
                .iter()
                .position(|month| *month == name || (name.len() == 3 && month.starts_with(&name)))?
                as u32
                + 1;
            let rest: Vec<&str> = tokens
                .iter()
                .enumerate()
                .filter(|(i, _)| *i != alpha[0])
                .map(|(_, t)| *t)
                .collect();
            let (a, b) = (numeric(rest[0])?, numeric(rest[1])?);
            let (day, year) = if rest[1].len() == 4 || b > 31 {
                (a, full_year(rest[1], b))
            } else if rest[0].len() == 4 || a > 31 {
                (b, full_year(rest[0], a))
            } else {
                (a, full_year(rest[1], b))
            };
            (year, month, day)
        } else if alpha.is_empty() {
            let p: Vec<u32> = tokens.iter().map(|t| numeric(t)).collect::<Option<_>>()?;
            let year_at = if tokens[0].len() == 4 {
                0
            } else if tokens[2].len() == 4 || tokens[2].len() == 2 {
                2
            } else {
                return None;
            };
            if year_at == 0 {
                (full_year(tokens[0], p[0]), p[1], p[2])
            } else {
                let (month, day) = if p[0] > 12 {
                    (p[1], p[0])
                } else if p[1] > 12 {
                    (p[0], p[1])
                } else if matches!(format, "DD/MM/YYYY" | "DD.MM.YYYY") {
                    (p[1], p[0])
                } else {
                    (p[0], p[1])
                };
                (full_year(tokens[2], p[2]), month, day)
            }
        } else {
            return None;
        }
    } else {
        return None;
    };
    if !valid_calendar_date(year, month, day) {
        return None;
    }
    let mut out = String::new();
    match format {
        "MM/DD/YYYY" => write!(out, "{month:02}/{day:02}/{year:04}").ok()?,
        "DD/MM/YYYY" => write!(out, "{day:02}/{month:02}/{year:04}").ok()?,
        "DD.MM.YYYY" => write!(out, "{day:02}.{month:02}.{year:04}").ok()?,
        "YYYY-MM-DD" => write!(out, "{year:04}-{month:02}-{day:02}").ok()?,
        _ => return None,
    }
    Some(out)
}

fn valid_calendar_date(year: u32, month: u32, day: u32) -> bool {
    let leap = year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400));
    let days = match month {
        4 | 6 | 9 | 11 => 30,
        2 => {
            if leap {
                29
            } else {
                28
            }
        }
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        _ => 0,
    };
    year >= 1 && day >= 1 && day <= days
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_numbers_become_canonical() {
        assert_eq!(
            normalize_number("1,234.56", "1,234.56", 2).unwrap(),
            "1234.56"
        );
        assert_eq!(
            normalize_number("1.234,56", "1.234,56", 2).unwrap(),
            "1234.56"
        );
        assert_eq!(
            normalize_number("1 234,56 €", "1 234,56", 2).unwrap(),
            "1234.56"
        );
        assert_eq!(
            normalize_number("-$1,234.50", "1,234.56", 2).unwrap(),
            "-1234.50"
        );
        assert_eq!(normalize_number("1234,5", "1,234.56", 2).unwrap(), "1234.5");
        assert_eq!(normalize_number("1,234", "1,234.56", 2).unwrap(), "1234");
        assert!(normalize_number("0,123", "1,234.56", 2).is_err());
        assert_eq!(normalize_number("-12", "1.234,56", 2).unwrap(), "-12");
        assert!(normalize_number("1.2345", "1,234.56", 2).is_err());
        let long_zero = format!("{}{},5", "0".repeat(1_000_000), "0");
        assert_eq!(normalize_number(&long_zero, "1.234,56", 2).unwrap(), "0.5");
        assert!(normalize_number("twelve", "1,234.56", 2).is_err());
        assert!(normalize_number("--12", "1,234.56", 2).is_err());
        assert!(normalize_number("12-", "1,234.56", 2).is_err());
        assert!(normalize_number("+", "1,234.56", 2).is_err());
    }

    #[test]
    fn canonical_values_do_not_become_local_grouping() {
        assert_eq!(
            normalize_number_value("1.239", "1.234,56", 3).unwrap(),
            "1.239"
        );
        assert!(normalize_number_value("1.239", "1.234,56", 2).is_err());
        assert_eq!(
            normalize_number_value("1.234,50 €", "1.234,56", 2).unwrap(),
            "1234.50"
        );
    }

    #[test]
    fn local_numbers_render_with_grouping_and_currency() {
        assert_eq!(
            format_number("1234.5", "1,234.56", "", Locale::EnUs),
            "1,234.5"
        );
        assert_eq!(
            format_number("1234.5", "1.234,56", "EUR", Locale::DeDe),
            "1.234,5\u{a0}€"
        );
        assert_eq!(
            format_number("1234.5", "1 234,56", "EUR", Locale::FrFr),
            "1 234,5\u{a0}€"
        );
        assert_eq!(
            format_number("1234.5", "1,234.56", "USD", Locale::EnUs),
            "$1,234.5"
        );
        assert_eq!(
            format_number("12.345.678", "1.234,56", "", Locale::DeDe),
            "12.345.678"
        );
        assert_eq!(
            format_currency_in_with_decimals("1.239", "EUR", "1.234,56", Locale::DeDe, 2),
            "1,239\u{a0}€"
        );
        assert_eq!(format_currency("1234.5", "USD", Locale::EnUs), "$1,234.50");
        assert_eq!(
            format_currency("-1234.5", "USD", Locale::EnUs),
            "-$1,234.50"
        );
        assert_eq!(
            format_currency("-1234.5", "EUR", Locale::DeDe),
            "-1.234,50\u{a0}€"
        );
        assert_eq!(
            format_currency("1234.5", "EUR", Locale::DeDe),
            "1.234,50\u{a0}€"
        );
    }

    #[test]
    fn local_dates_normalize_to_the_field_pattern() {
        assert_eq!(
            normalize_date("24.11.1997", "DD.MM.YYYY").as_deref(),
            Some("24.11.1997")
        );
        assert_eq!(
            normalize_date("24/11/1997", "DD.MM.YYYY").as_deref(),
            Some("24.11.1997")
        );
        assert_eq!(
            normalize_date("24.11.1997", "MM/DD/YYYY").as_deref(),
            Some("11/24/1997")
        );
        assert_eq!(
            normalize_date("1997-11-24", "DD.MM.YYYY").as_deref(),
            Some("24.11.1997")
        );
        assert_eq!(normalize_date("31.02.2026", "DD.MM.YYYY"), None);
    }
}
