//! Runs accepted requests in the window. Everything here is on the UI thread.
//!
//! No borrow of `State` is held across `invoke_action`, because the window's
//! own handler borrows it.

use super::{
    protocol::{GuiControl, GuiError, IpcMode, execute_request},
    server::GuiIpcJob,
    state::{GuiStateSnapshot, bounded},
};
use crate::{AppWindow, app::State};
use slint::ComponentHandle;
use std::{cell::RefCell, path::PathBuf, rc::Rc, sync::mpsc::Receiver, time::Duration};

/// Most requests run between two frames.
const JOBS_PER_TICK: usize = 32;
const INTERVAL: Duration = Duration::from_millis(30);

const BUSY: &str = "The window is busy with another task.";
const UNSAVED_FIELD: &str = "A form field has an edit that was not applied. This request would \
     write it to the document.";

struct UiGuiControl<'a> {
    ui: &'a AppWindow,
    state: &'a Rc<RefCell<State>>,
    mode: IpcMode,
}

impl UiGuiControl<'_> {
    fn blocked(&self) -> bool {
        self.state.borrow().workbench_blocked(self.ui)
    }

    /// Many requests apply a typed field value first. Only full mode may
    /// change the document.
    fn keep_field_draft(&self) -> Result<(), GuiError> {
        if self.mode != IpcMode::Full && self.state.borrow().form_draft_pending(self.ui) {
            return Err(GuiError::Unavailable(UNSAVED_FIELD));
        }
        Ok(())
    }
}

impl GuiControl for UiGuiControl<'_> {
    fn snapshot(&mut self) -> GuiStateSnapshot {
        snapshot(self.ui)
    }

    fn open(&mut self, path: PathBuf) -> Result<(), GuiError> {
        if self.blocked() {
            return Err(GuiError::Unavailable(BUSY));
        }
        self.keep_field_draft()?;
        // Unsaved changes still get the window's own question.
        if self.state.borrow_mut().request_open(self.ui, path) {
            return Ok(());
        }
        // The window's own message can quote the typed value, so it is not
        // passed on.
        Err(GuiError::Unavailable(
            if self.state.borrow().form_draft_pending(self.ui) {
                "The value typed in the selected form field is not valid. Correct it in the \
                 window, then try again."
            } else {
                "The window did not open the file. Check gui.state."
            },
        ))
    }

    fn navigate(&mut self, page: usize) -> Result<(), GuiError> {
        if !self.ui.get_ready() || self.blocked() {
            return Err(GuiError::Unavailable(BUSY));
        }
        let count = usize::try_from(self.ui.get_page_count()).unwrap_or(0);
        if page > count {
            return Err(GuiError::Invalid(format!(
                "Enter a page from 1 to {count}."
            )));
        }
        // Leaving a field editor applies what was typed in it.
        self.keep_field_draft()?;
        if self
            .state
            .borrow_mut()
            .go_to_page(self.ui, &page.to_string())
        {
            Ok(())
        } else {
            Err(GuiError::Unavailable(BUSY))
        }
    }

    fn search(&mut self, query: String) -> Result<(), GuiError> {
        if !self.ui.get_ready() || self.blocked() {
            return Err(GuiError::Unavailable(BUSY));
        }
        self.keep_field_draft()?;
        self.ui.set_search_visible(true);
        self.ui.set_search_query(query.as_str().into());
        self.state.borrow_mut().search(self.ui, query);
        Ok(())
    }

    fn invoke_action(&mut self, action: &str) -> Result<(), GuiError> {
        // Zooming through the action handler would apply a field edit.
        if matches!(action, "zoom-in" | "zoom-out") {
            if !self.ui.get_ready() || self.blocked() {
                return Err(GuiError::Unavailable(BUSY));
            }
            let (x, y) = (
                self.ui.get_view_width() / 2.,
                self.ui.get_view_height() / 2.,
            );
            self.state
                .borrow_mut()
                .zoom_at(self.ui, action == "zoom-in", x, y);
            return Ok(());
        }
        // At any other time this would close the document and drop unsaved
        // changes without asking.
        if action == "password-cancel" && !self.ui.get_password_required() {
            return Err(GuiError::Unavailable("No password is being asked for."));
        }
        // The action that shows this panel also closes it for an agent.
        if action == "motion-settings" && self.ui.get_motion_settings_visible() {
            self.ui.invoke_dismiss_help();
            return Ok(());
        }
        // The window ignores these silently, so say so instead.
        if self.ui.get_motion_settings_visible()
            || (self.ui.get_pending_open() && !action.starts_with("pending-"))
        {
            return Err(GuiError::Unavailable(BUSY));
        }
        self.keep_field_draft()?;
        self.ui.invoke_action(action.into());
        Ok(())
    }
}

pub fn snapshot(ui: &AppWindow) -> GuiStateSnapshot {
    GuiStateSnapshot {
        document_name: bounded(&ui.get_document_name()),
        status: bounded(&ui.get_status()),
        ready: ui.get_ready(),
        loading: ui.get_loading(),
        password_required: ui.get_password_required(),
        current_page_number: ui.get_current_page_number(),
        page_count: ui.get_page_count(),
        zoom_percent: ui.get_zoom_percent(),
        reading_mode: match ui.get_reading_mode() {
            1 => "single",
            2 => "facing",
            _ => "continuous",
        },
        dirty_document: ui.get_dirty_document(),
        file_busy: ui.get_file_busy(),
        can_undo: ui.get_can_undo(),
        can_redo: ui.get_can_redo(),
        can_copy: ui.get_can_copy(),
        can_annotate: ui.get_can_annotate(),
        can_assemble: ui.get_can_assemble(),
        can_form: ui.get_can_form(),
        can_edit_forms: ui.get_can_edit_forms(),
        form_mode: ui.get_form_mode(),
        form_detecting: ui.get_form_detecting(),
        document_signed: ui.get_document_signed(),
        search_visible: ui.get_search_visible(),
        search_status: bounded(&ui.get_search_status()),
        sidebar_visible: ui.get_sidebar_visible(),
        bookmarks_visible: ui.get_bookmarks_visible(),
        page_tools_visible: ui.get_page_tools_visible(),
        annotation_list_visible: ui.get_annotation_list_visible(),
        note_visible: ui.get_note_visible(),
        note_placement: ui.get_note_placement(),
        pending_open: ui.get_pending_open(),
        pending_close: ui.get_pending_close(),
        deck_visible: ui.get_deck_visible(),
        more_menu_visible: ui.get_more_menu_visible(),
        view_menu_visible: ui.get_view_menu_visible(),
        context_visible: ui.get_context_visible(),
        page_text_visible: ui.get_page_text_visible(),
        signature_visible: ui.get_signature_visible(),
        digital_visible: ui.get_digital_visible(),
        recents_enabled: ui.get_recents_enabled(),
        dark_mode: ui.get_dark_mode(),
        reduced_motion: ui.get_reduced_motion(),
    }
}

/// Run the requests that are waiting, up to a limit per frame.
pub fn drain_ipc_jobs(ui: &AppWindow, state: &Rc<RefCell<State>>, receiver: &Receiver<GuiIpcJob>) {
    for _ in 0..JOBS_PER_TICK {
        let Ok(job) = receiver.try_recv() else {
            break;
        };
        // The client was already told this one did not run.
        if !job.claim.take() {
            continue;
        }
        let mut control = UiGuiControl {
            ui,
            state,
            mode: job.request.mode,
        };
        if let Some(response) = execute_request(job.request, &mut control) {
            // The client may have left. That is not the window's problem.
            let _ = job.respond.send(response);
        }
    }
}

/// Keep the returned timer for as long as requests should be served.
pub fn start_ipc_timer(
    ui: &AppWindow,
    state: Rc<RefCell<State>>,
    receiver: Receiver<GuiIpcJob>,
) -> slint::Timer {
    let timer = slint::Timer::default();
    let ui = ui.as_weak();
    timer.start(slint::TimerMode::Repeated, INTERVAL, move || {
        if let Some(ui) = ui.upgrade() {
            drain_ipc_jobs(&ui, &state, &receiver);
        }
    });
    timer
}
