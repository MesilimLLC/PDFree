//! Stable, human-readable names for form fields.
//!
//! A name comes from the page and the field label, for example
//! `p5_capital_contributions`. It is fixed when the field is created, so a
//! later label edit does not break a values file. Names stay unique with a
//! numeric suffix.

/// Keep names short enough to read in a spreadsheet and below the 512-byte
/// PDF limit, even for scripts where one character needs several bytes.
pub const MAX_STEM_CHARS: usize = 48;

/// Turn a label into a name part: lowercase words joined by underscores.
/// Punctuation becomes one separator. An empty or symbol-only label becomes
/// `field`.
pub fn stem(label: &str) -> String {
    let mut out = String::new();
    let mut separator = false;
    for c in label.chars() {
        if c.is_alphanumeric() {
            out.extend(c.to_lowercase());
            separator = false;
        } else if !out.is_empty() && !separator {
            out.push('_');
            separator = true;
        }
        if out.chars().count() >= MAX_STEM_CHARS {
            break;
        }
    }
    let out = out.trim_matches('_');
    if out.is_empty() {
        "field".into()
    } else {
        out.into()
    }
}

/// A clear name for a field on `page` with `label`, unique in `used`.
pub fn for_field(page: usize, label: &str, used: &[String]) -> String {
    unique(&format!("p{}_{}", page + 1, stem(label)), used)
}

/// Return `base`, or the first free `base_2`, `base_3`, ...
pub fn unique(base: &str, used: &[String]) -> String {
    if !used.iter().any(|name| name == base) {
        return base.into();
    }
    for number in 2_u32.. {
        let candidate = format!("{base}_{number}");
        if !used.iter().any(|name| name == &candidate) {
            return candidate;
        }
    }
    unreachable!("the number suffix space is large enough for a document")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_become_clear_lowercase_names() {
        assert_eq!(stem("Customer Name"), "customer_name");
        assert_eq!(
            stem("CAPITAL CONTRIBUTIONS — Amount"),
            "capital_contributions_amount"
        );
        assert_eq!(stem("Date (day)"), "date_day");
        assert_eq!(stem("Phone #"), "phone");
        assert_eq!(stem("  "), "field");
        assert_eq!(stem("***"), "field");
        assert_eq!(stem("名字"), "名字");
    }

    #[test]
    fn long_stems_stop_at_the_limit() {
        let stem = stem(&"very long name ".repeat(20));
        assert!(stem.chars().count() <= MAX_STEM_CHARS);
        assert!(!stem.ends_with('_'));
    }

    #[test]
    fn duplicate_names_get_a_number_suffix() {
        assert_eq!(unique("p1_name", &[]), "p1_name");
        assert_eq!(for_field(0, "Customer Name", &[]), "p1_customer_name");
        assert_eq!(for_field(4, "Name", &["p5_name".into()]), "p5_name_2");
        assert_eq!(unique("p1_name", &["p1_name".into()]), "p1_name_2");
        assert_eq!(
            unique("p1_name", &["p1_name".into(), "p1_name_2".into()]),
            "p1_name_3"
        );
    }
}
