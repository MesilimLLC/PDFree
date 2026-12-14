//! Decide whether a detected caption names a field, and improve it with the
//! nearest section heading. These functions are pure so detection and the UI
//! agree on what a weak label is.

const FUNCTION_WORDS: &[&str] = &[
    "a", "an", "and", "as", "at", "by", "for", "from", "in", "of", "on", "or", "the", "to", "with",
    "that", "which", "who", "whom", "whose", "this", "these", "those", "it", "its", "is", "are",
    "was", "were", "be", "been", "being", "has", "have", "had", "do", "does", "did", "shall",
    "should", "will", "would", "can", "could", "may", "might", "must", "if", "when", "while",
    "because", "than", "then", "so", "such",
];

const GENERIC_LABELS: &[&str] = &[
    "field", "value", "text", "entry", "blank", "input", "answer", "fill in", "n/a", "na",
];

const LEGAL_WORDS: &[&str] = &[
    "pursuant",
    "according",
    "whereas",
    "hereby",
    "herein",
    "hereunder",
    "subject",
    "accordance",
    "purpose",
];

// Words that leave a sentence unfinished when they end a label. "by" is not
// here: "Taken by" and "Signed by" are complete field names.
const CUT_WORDS: &[&str] = &[
    "a", "an", "and", "as", "at", "for", "from", "in", "of", "on", "or", "the", "to", "with",
    "that", "which", "who", "whom", "whose", "is", "are", "was", "were", "be", "been", "being",
    "has", "have", "had", "shall", "should", "will", "would", "can", "could", "may", "might",
    "must", "if", "when", "while", "because", "than", "then", "so", "such",
];

const SECTION_WORDS: &[&str] = &[
    "article", "section", "part", "schedule", "exhibit", "appendix", "annex",
];

fn words(text: &str) -> Vec<&str> {
    text.split_whitespace()
        .map(|word| word.trim_matches(|c: char| !c.is_alphanumeric() && c != '\'' && c != '-'))
        .filter(|word| !word.is_empty())
        .collect()
}

fn listed(word: &str, list: &[&str]) -> bool {
    list.iter().any(|item| word.eq_ignore_ascii_case(item))
}

/// A weak label does not name its field. It is prose, a fragment, a symbol,
/// or a generic word such as "Field".
pub fn is_weak(label: &str) -> bool {
    let trimmed = label.trim();
    if trimmed.is_empty() {
        return true;
    }
    if !trimmed.chars().any(char::is_alphabetic) {
        return true;
    }
    let lower = trimmed.to_ascii_lowercase();
    if listed(&lower, GENERIC_LABELS) {
        return true;
    }
    if lower.contains("as follows") || lower.contains("the following") {
        return true;
    }
    let words = words(trimmed);
    if words.iter().all(|word| listed(word, FUNCTION_WORDS)) {
        return true;
    }
    // "Field 1", "Text field", and "Value 2" are generic even with a number
    // or another generic word. "Field name" can still be a real label.
    if words
        .first()
        .is_some_and(|word| listed(word, GENERIC_LABELS))
        && words
            .iter()
            .skip(1)
            .all(|word| word.chars().all(|c| c.is_ascii_digit()) || listed(word, GENERIC_LABELS))
    {
        return true;
    }
    // A label that ends in a function word is a cut-off sentence: "cash is",
    // "Pursuant to ARTICLE 2, the".
    // A trailing single-letter designator ("Plan A", "EXHIBIT A") is part
    // of the name, not the article "a".
    if let Some(last) = words.last()
        && listed(last, CUT_WORDS)
        && !(last.eq_ignore_ascii_case("a") && words.len() <= 4)
    {
        return true;
    }
    if words.len() > 8 {
        return true;
    }
    if words.iter().take(2).any(|word| listed(word, LEGAL_WORDS)) {
        return true;
    }
    // A comma in a longer label is usually prose, not a field name.
    words.len() >= 5 && trimmed.contains(',')
}

fn capitalize(word: &str) -> String {
    let letters = word.chars().filter(|c| c.is_alphabetic()).count();
    let upper = word
        .chars()
        .filter(|c| c.is_alphabetic())
        .all(|c| c.is_uppercase());
    let lower = if letters > 1 && upper {
        word.to_ascii_lowercase()
    } else {
        word.to_string()
    };
    let mut chars = lower.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().collect::<String>() + chars.as_str()
    })
}

/// Name the topic after the section marker ("Article 2") or the useful noun
/// words. Returns None for "Field" and "as follows".
fn topic(label: &str) -> Option<String> {
    let lower = label.to_ascii_lowercase();
    if label.contains('$') || label.contains('€') || label.contains('£') {
        return Some("Amount".into());
    }
    if lower.contains("as follows") || lower.contains("the following") {
        return None;
    }
    let tokens = words(label);
    // Prefer an explicit section marker and its number: "Pursuant to
    // ARTICLE 2, the" names Article 2, not the prose.
    for (i, word) in tokens.iter().enumerate() {
        if listed(word, SECTION_WORDS) {
            let mut marker = capitalize(word);
            if let Some(number) = tokens.get(i + 1).filter(|next| {
                next.chars()
                    .all(|c| c.is_ascii_digit() || matches!(c, '.' | '-' | '(' | ')'))
            }) {
                marker.push(' ');
                marker.push_str(number);
            }
            return Some(marker);
        }
    }
    let mut picked = Vec::new();
    for word in tokens {
        if listed(word, FUNCTION_WORDS) || listed(word, GENERIC_LABELS) || listed(word, LEGAL_WORDS)
        {
            continue;
        }
        // A bare number is not a useful field name.
        if word.chars().all(|c| c.is_ascii_digit()) {
            continue;
        }
        picked.push(capitalize(word));
        if picked.len() == 3 {
            break;
        }
    }
    (!picked.is_empty()).then(|| picked.join(" "))
}

fn clean_heading(heading: &str) -> Option<String> {
    let text = heading
        .trim()
        .trim_end_matches(|c: char| c == ':' || c == '.' || c.is_whitespace())
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    (!text.is_empty() && text.chars().count() <= 90).then_some(text)
}

fn is_number_word(word: &str) -> bool {
    if word.chars().all(|c| c.is_ascii_digit()) {
        return true;
    }
    // Roman numerals use subtractive notation. Accept valid forms such as
    // XIII and XIV, but not ordinary words like CIVIC or CIVIL that happen to
    // use the same letters.
    fn take(bytes: &[u8], at: &mut usize, one: u8, five: u8, ten: u8) -> bool {
        let mut count = 0;
        while bytes.get(*at) == Some(&one) {
            *at += 1;
            count += 1;
        }
        if count > 3 {
            return false;
        }
        if bytes.get(*at) == Some(&five) {
            *at += 1;
            if count != 0 {
                return false;
            }
            while bytes.get(*at) == Some(&one) {
                *at += 1;
                count += 1;
            }
            if count > 3 {
                return false;
            }
        } else if bytes.get(*at) == Some(&ten) {
            *at += 1;
            if count != 1 {
                return false;
            }
        }
        true
    }
    let bytes = word.as_bytes();
    let mut at = 0;
    while bytes.get(at) == Some(&b'M') {
        at += 1;
    }
    take(bytes, &mut at, b'C', b'D', b'M')
        && take(bytes, &mut at, b'X', b'L', b'C')
        && take(bytes, &mut at, b'I', b'V', b'X')
        && at == bytes.len()
}

fn section_marker(heading: &str) -> Option<usize> {
    words(heading)
        .iter()
        .position(|word| listed(word, SECTION_WORDS))
}

/// True for a heading with a section word, such as "Section 3 — Payment".
pub fn has_section_marker(heading: &str) -> bool {
    section_marker(heading).is_some()
}

/// A heading such as "EXHIBIT 1" names a section but not a field. Its topic
/// must come from the weak label, or there is no useful name.
pub fn heading_is_bare_marker(heading: &str) -> bool {
    let Some(index) = section_marker(heading) else {
        return false;
    };
    let tokens = words(heading);
    // A prefix such as "Payment Section 2" describes the section; only
    // section/number markers ("Section 2", "Payment Section") count as bare.
    tokens.iter().enumerate().all(|(i, word)| {
        i == index
            || is_number_word(word)
            || listed(word, SECTION_WORDS)
            || (i < index && word.chars().all(|c| c.is_ascii_digit() || c == '.'))
    })
}

/// Build a clearer label from the section heading and the weak text.
/// Returns None when there is no useful context to add.
pub fn suggestion(label: &str, heading: Option<&str>) -> Option<String> {
    let heading = heading
        .and_then(clean_heading)
        .filter(|text| !is_weak(text));
    let topic = topic(label);
    let Some(heading) = heading else {
        return topic;
    };
    let lower_heading = heading.to_ascii_lowercase();
    if topic.as_deref().is_some_and(|topic| {
        let topic = topic.to_ascii_lowercase();
        lower_heading
            .split(|c: char| !c.is_alphanumeric())
            .any(|word| word == topic)
    }) {
        return Some(heading);
    }
    // "EXHIBIT 1" plus an amount is useful. The same marker plus another
    // topic or nothing is still not a field name.
    let amount = topic
        .as_deref()
        .is_some_and(|topic| topic.eq_ignore_ascii_case("Amount"));
    if heading_is_bare_marker(&heading) && !amount {
        return None;
    }
    if amount {
        return Some(format!("{heading} — Amount"));
    }
    // A descriptive heading names the section better than the field's prose.
    Some(heading)
}

/// Words that name a table column in the sentence that introduces its rows.
const COLUMN_WORDS: &[&str] = &[
    "description",
    "details",
    "detail",
    "name",
    "amount",
    "quantity",
    "price",
    "total",
    "date",
];

/// The column name in a table's lead-in sentence, such as "Description" in
/// "The description ... is as follows". Returns None when the sentence does
/// not name a column, so the caller keeps its fallback name and review mark.
pub fn lead_in_column(text: &str) -> Option<String> {
    words(text)
        .into_iter()
        .find(|word| listed(word, COLUMN_WORDS))
        .map(capitalize)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prose_symbols_and_generic_labels_are_weak() {
        for label in [
            "Pursuant to ARTICLE 2, the",
            "as follows",
            "$",
            "Field",
            "Field 1",
            "Text field",
            "Value 2",
            "",
            "cash is",
            "FOR",
            "This is to certify that",
        ] {
            assert!(is_weak(label), "{label:?} must be weak");
        }
        for label in [
            "Name",
            "Date (day)",
            "Signature of Member",
            "Taken by",
            "Signed by",
            "X",
            "Total amount due",
            "Name of the applicant",
        ] {
            assert!(!is_weak(label), "{label:?} must be strong");
        }
    }

    #[test]
    fn weak_labels_take_the_nearest_section_context() {
        assert_eq!(
            suggestion("Pursuant to ARTICLE 2, the", Some("ARTICLE 2 — PARTIES")),
            Some("ARTICLE 2 — PARTIES".into())
        );
        assert_eq!(
            suggestion("Pursuant to ARTICLE 2, the", Some("CAPITAL CONTRIBUTIONS")),
            Some("CAPITAL CONTRIBUTIONS".into())
        );
        assert_eq!(
            suggestion("$", Some("CAPITAL CONTRIBUTIONS")),
            Some("CAPITAL CONTRIBUTIONS — Amount".into())
        );
        assert_eq!(suggestion("Field", Some("EXHIBIT 1")), None);
        assert_eq!(suggestion("as follows", Some("EXHIBIT 1")), None);
        assert_eq!(
            suggestion("$", Some("EXHIBIT 1")),
            Some("EXHIBIT 1 — Amount".into())
        );
        assert_eq!(
            suggestion("as follows", Some("Section 3 — Payment")),
            Some("Section 3 — Payment".into())
        );
        assert_eq!(
            suggestion("$", Some("Total amount due")),
            Some("Total amount due".into())
        );
        assert_eq!(
            suggestion("Field", Some("Applicant details")),
            Some("Applicant details".into())
        );
        assert_eq!(
            suggestion("Pursuant to ARTICLE 2, the", None),
            Some("Article 2".into())
        );
        assert_eq!(suggestion("as follows", None), None);
        assert_eq!(suggestion("Field", None), None);
    }

    #[test]
    fn section_markers_include_long_roman_numerals() {
        assert!(heading_is_bare_marker("EXHIBIT XI"));
        assert!(heading_is_bare_marker("EXHIBIT XIII"));
        assert!(heading_is_bare_marker("Section 3"));
        assert!(!heading_is_bare_marker("Section 3 — Payment"));
        assert!(!heading_is_bare_marker("Payment details"));
    }

    #[test]
    fn a_table_lead_in_names_its_column() {
        assert_eq!(
            lead_in_column(
                "The description and each individual portion of this initial contribution is as follows:"
            ),
            Some("Description".into())
        );
        assert_eq!(
            lead_in_column("The quantity and price are as follows:"),
            Some("Quantity".into())
        );
        assert_eq!(
            lead_in_column("The initial contribution is as follows:"),
            None
        );
    }
}
