//! Every action the window can run, and which of them an agent may run.
//!
//! The list is written by hand on purpose. A test compares it with the actions
//! in `app.slint`, so a new action fails the build's tests until someone has
//! decided how risky it is.

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ActionRisk {
    /// Changes only what is shown, or cancels something.
    Safe,
    /// Can change the document, files or settings, print, or open a dialog.
    FullOnly,
}

impl ActionRisk {
    pub fn name(self) -> &'static str {
        match self {
            Self::Safe => "safe",
            Self::FullOnly => "full_only",
        }
    }
}

#[derive(Debug)]
pub struct ActionSpec {
    pub name: &'static str,
    pub risk: ActionRisk,
    pub summary: &'static str,
}

const fn safe(name: &'static str, summary: &'static str) -> ActionSpec {
    ActionSpec {
        name,
        risk: ActionRisk::Safe,
        summary,
    }
}

const fn full(name: &'static str, summary: &'static str) -> ActionSpec {
    ActionSpec {
        name,
        risk: ActionRisk::FullOnly,
        summary,
    }
}

/// Sorted by name, so lookups can use a binary search.
///
/// `form-first`, `form-next`, `form-previous` and `form-close` sound like
/// navigation but apply an edited field value first, so they change the
/// document. `password-cancel` is safe only while the password prompt is open;
/// the UI bridge refuses it at any other time.
static ACTIONS: &[ActionSpec] = &[
    safe("about", "Show the About panel"),
    full(
        "annotate-highlight",
        "Add a highlight over the selected text",
    ),
    full("annotate-note", "Start placing a sticky note"),
    safe("annotation-list", "Show the annotations on this page"),
    full("blank-page", "Insert a blank page"),
    full("bookmarks", "Show or hide the bookmarks panel"),
    safe(
        "cancel-delete-pages",
        "Dismiss the delete-pages confirmation",
    ),
    safe("cancel-highlight", "Close the highlight editor"),
    safe(
        "cancel-note",
        "Close the note editor without saving its text",
    ),
    full(
        "certificate-select",
        "Choose a signing certificate in a native dialog",
    ),
    full("clear-recents", "Clear the recent files list"),
    safe("close-annotations", "Close the annotations list"),
    full(
        "close-document",
        "Close the document, asking about unsaved changes",
    ),
    safe("close-page-text", "Close the page text panel"),
    safe("close-page-tools", "Close the Manage pages panel"),
    safe("command-deck", "Open the Command Deck"),
    full("confirm-delete-pages", "Delete the previewed pages"),
    full("delete-annotation", "Delete the selected annotation"),
    full("delete-pages", "Preview deleting the chosen pages"),
    safe("down", "Scroll down"),
    full(
        "extract-pages",
        "Extract pages to a new file through a native dialog",
    ),
    safe("find", "Open the find bar"),
    safe("first", "Go to the first page"),
    full("fit-page", "Fit the whole page"),
    safe("fit-width", "Fit the page width"),
    full("form-browser-clear-selection", "Clear the checked fields"),
    full("form-browser-refresh", "Rebuild the field list"),
    full("form-browser-search", "Apply the field list search text"),
    full("form-browser-select-all", "Check every listed field"),
    safe("form-cancel-detection", "Stop form field detection"),
    full("form-check", "Check the form for missing or invalid fields"),
    full(
        "form-check-cancel",
        "Cancel the held save, print or sign request",
    ),
    full(
        "form-check-continue",
        "Continue the held action despite form problems",
    ),
    full("form-choice", "Apply the chosen option to the field"),
    full("form-clear-cache", "Clear the detection cache"),
    full(
        "form-close",
        "Close the form panel, applying an edited value",
    ),
    full("form-commit", "Apply the edited field value"),
    full(
        "form-confirm-high",
        "Accept high-confidence detected fields",
    ),
    full("form-delete", "Delete the selected field"),
    full("form-delete-selected", "Delete the checked fields"),
    full("form-detect", "Detect form fields"),
    full(
        "form-digital-apply",
        "Sign the document with the chosen certificate",
    ),
    safe(
        "form-digital-cancel",
        "Close the signing panel and clear its entries",
    ),
    full("form-digital-pick-cert", "Choose a signing certificate"),
    full(
        "form-digital-pick-target",
        "Choose where to save the signed PDF",
    ),
    safe("form-digital-stop", "Stop a running signature"),
    full("form-duplicate", "Duplicate the selected field"),
    full(
        "form-export-values",
        "Export form values through a native dialog",
    ),
    full("form-fill", "Open the form panel"),
    full(
        "form-first",
        "Go to the first field, applying an edited value",
    ),
    full(
        "form-import-values",
        "Import form values through a native dialog",
    ),
    full("form-language", "Apply the chosen panel language"),
    full(
        "form-load-field-map",
        "Apply a saved field list through a native dialog",
    ),
    full("form-new", "Start drawing a new field"),
    full(
        "form-next",
        "Go to the next field, applying an edited value",
    ),
    full(
        "form-previous",
        "Go to the previous field, applying an edited value",
    ),
    full("form-properties", "Apply the field properties"),
    full(
        "form-properties-confirm",
        "Apply the field properties and mark the field reviewed",
    ),
    full("form-repeat", "Repeat the field on other pages"),
    full("form-review", "Review detected fields"),
    full("form-review-next", "Go to the next page to review"),
    full("form-review-previous", "Go to the previous page to review"),
    full(
        "form-save-field-map",
        "Save the field list through a native dialog",
    ),
    full("form-sign-apply", "Apply the visual signature"),
    full("form-sign-cancel", "Close the visual signature panel"),
    full("form-sign-clear", "Remove the visual signature"),
    full(
        "form-sign-mode-draw",
        "Switch visual signature to draw mode",
    ),
    full(
        "form-sign-mode-type",
        "Switch visual signature to type mode",
    ),
    full("form-sign-redo", "Redo a signature stroke"),
    full("form-sign-reset", "Clear the signature drawing"),
    full("form-sign-type", "Type a visual signature"),
    full("form-sign-undo", "Undo a signature stroke"),
    full(
        "form-signature-cert-export",
        "Export the signer certificate through a native dialog",
    ),
    full("form-signature-details", "Show signature details"),
    full("form-signature-details-close", "Close signature details"),
    full("form-toggle", "Check or clear the selected box"),
    full("form-use-suggested", "Use the suggested field name"),
    full("highlight-blue", "Recolor the selected highlight blue"),
    full("highlight-green", "Recolor the selected highlight green"),
    full("highlight-pink", "Recolor the selected highlight pink"),
    full("highlight-yellow", "Recolor the selected highlight yellow"),
    full("insert-pdf", "Insert a PDF through a native dialog"),
    safe("keyboard-help", "Show keyboard shortcuts"),
    safe("last", "Go to the last page"),
    full(
        "make-searchable",
        "Write a new PDF with an invisible OCR text layer",
    ),
    full("merge-pdf", "Append PDFs through a native dialog"),
    full("move-page", "Move the current page"),
    safe("next", "Go to the next page"),
    full("open", "Choose a PDF in a native dialog"),
    safe("page-text-next", "Read the next page"),
    safe("page-text-previous", "Read the previous page"),
    safe("page-tools", "Open the Manage pages panel"),
    safe("password-cancel", "Dismiss the document password prompt"),
    safe(
        "pending-cancel",
        "Keep the document open and dismiss the unsaved-changes prompt",
    ),
    full("pending-discard", "Discard unsaved changes and continue"),
    full("pending-save", "Save unsaved changes and continue"),
    safe("previous", "Go to the previous page"),
    full("print", "Print the document"),
    safe("read-page-text", "Show the text of this page"),
    full("redo", "Redo the last undone edit"),
    full("remove-missing-recent", "Remove an unavailable recent file"),
    safe("rename-cancel", "Stop renaming"),
    full("rename-start", "Start renaming the file"),
    full("rotate-left", "Rotate the chosen pages left"),
    full("rotate-right", "Rotate the chosen pages right"),
    full("save", "Save the document"),
    full("save-as", "Save a copy through a native dialog"),
    safe("search-close", "Close the find bar and clear the search"),
    safe("search-next", "Go to the next match"),
    safe("search-previous", "Go to the previous match"),
    safe("select-all", "Select the text on this page"),
    full(
        "signature-import",
        "Import a signature image through a native dialog",
    ),
    full("split-pdf", "Split the PDF through a native dialog"),
    full("thumbnails", "Show or hide page thumbnails"),
    full(
        "toggle-highlight",
        "Toggle continuous drag-to-highlight mode",
    ),
    full("toggle-recents", "Turn the recent files list on or off"),
    full("undo", "Undo the last edit"),
    safe("up", "Scroll up"),
    safe("view-continuous", "Use continuous view"),
    safe("view-facing", "Use facing pages"),
    safe("view-single", "Use single page view"),
    safe("zoom-in", "Zoom in"),
    safe("zoom-out", "Zoom out"),
];

pub fn action_catalog() -> &'static [ActionSpec] {
    ACTIONS
}

pub fn action_spec(name: &str) -> Option<&'static ActionSpec> {
    ACTIONS
        .binary_search_by(|action| action.name.cmp(name))
        .ok()
        .map(|index| &ACTIONS[index])
}

/// Whether a catalogued action may run. Unknown actions never may.
pub fn action_allowed(name: &str, full: bool) -> bool {
    action_spec(name).is_some_and(|action| full || action.risk == ActionRisk::Safe)
}
