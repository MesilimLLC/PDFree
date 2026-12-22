//! The agent guide: the packaged skill, embedded so it always matches the
//! binary.

pub fn guide_text() -> &'static str {
    include_str!("../../../assets/agent/pdfree/SKILL.md")
}
