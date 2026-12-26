#![cfg_attr(all(not(debug_assertions), windows), windows_subsystem = "windows")]

#[cfg(test)]
mod agent_compat_tests;
mod agent_ipc;
mod app;
#[cfg(test)]
mod capture;
mod features;
mod i18n;
#[cfg(target_os = "macos")]
mod macos_open;
mod settings;
mod shortcuts;
mod trace;

use slint::ComponentHandle;
use slint::winit_030::{EventResult, WinitWindowAccessor, winit::event::WindowEvent};
use std::{cell::RefCell, path::PathBuf, rc::Rc, time::Duration};
slint::include_modules!();

#[cfg(target_os = "linux")]
static REDUCED_MOTION: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

enum DialogResult {
    Certificate {
        document: u64,
        certificate: Option<PathBuf>,
        target: Option<PathBuf>,
    },
    CertificateFile {
        document: u64,
        path: Option<PathBuf>,
    },
    SignedTarget {
        document: u64,
        path: Option<PathBuf>,
    },
    SignatureImage {
        document: u64,
        path: Option<PathBuf>,
    },
    Open(Option<PathBuf>),
    Save {
        document: u64,
        path: Option<PathBuf>,
    },
    Tool {
        document: u64,
        kind: app::ToolDialog,
        paths: Vec<PathBuf>,
    },
    Values {
        document: u64,
        kind: app::ValuesDialog,
        path: Option<PathBuf>,
    },
    FieldMap {
        document: u64,
        kind: app::FieldMapDialog,
        path: Option<PathBuf>,
    },
    CertificateExport {
        document: u64,
        path: Option<PathBuf>,
    },
}

#[cfg(windows)]
fn reduced_motion() -> bool {
    #[link(name = "user32")]
    unsafe extern "system" {
        fn SystemParametersInfoW(action: u32, param: u32, value: *mut i32, flags: u32) -> i32;
    }
    const SPI_GETCLIENTAREAANIMATION: u32 = 0x1042;
    let mut enabled = 0;
    // This SPI reads one Windows BOOL into the local output parameter.
    let ok = unsafe { SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, &mut enabled, 0) };
    ok == 0 || enabled == 0
}

#[cfg(target_os = "linux")]
fn reduced_motion() -> bool {
    REDUCED_MOTION.load(std::sync::atomic::Ordering::Relaxed)
}

#[cfg(target_os = "linux")]
fn read_portal_reduced_motion() -> Option<bool> {
    let output = std::process::Command::new("gdbus")
        .args([
            "call",
            "--session",
            "--dest",
            "org.freedesktop.portal.Desktop",
            "--object-path",
            "/org/freedesktop/portal/desktop",
            "--method",
            "org.freedesktop.portal.Settings.Read",
            "org.freedesktop.appearance",
            "reduced-motion",
        ])
        .output()
        .ok()
        .filter(|output| output.status.success())?;
    let output = String::from_utf8_lossy(&output.stdout);
    let value = output
        .rsplit("uint32 ")
        .next()?
        .split(|character: char| !character.is_ascii_digit())
        .next()?;
    match value {
        "0" => Some(false),
        "1" => Some(true),
        // 2 = prefer no reduced motion (animations allowed).
        "2" => Some(false),
        _ => None,
    }
}

#[cfg(target_os = "linux")]
fn read_gnome_reduced_motion() -> Option<bool> {
    // GNOME 46 and older do not expose the standardized portal key. Fall back
    // to the GNOME interface setting and invert its "animations enabled" flag.
    let output = std::process::Command::new("gsettings")
        .args(["get", "org.gnome.desktop.interface", "enable-animations"])
        .output()
        .ok()
        .filter(|output| output.status.success())?;
    match String::from_utf8_lossy(&output.stdout).trim() {
        "true" => Some(false),
        "false" => Some(true),
        _ => None,
    }
}

#[cfg(target_os = "linux")]
fn start_motion_preference_monitor() {
    use std::sync::atomic::Ordering;
    let _ = std::thread::Builder::new()
        .name("pdfree-motion-preference".into())
        .spawn(|| {
            loop {
                let reduced = read_portal_reduced_motion()
                    .or_else(read_gnome_reduced_motion)
                    .unwrap_or(true);
                REDUCED_MOTION.store(reduced, Ordering::Relaxed);
                std::thread::sleep(Duration::from_secs(1));
            }
        });
}

#[cfg(target_os = "macos")]
fn reduced_motion() -> bool {
    macos_open::reduced_motion()
}

#[cfg(target_os = "macos")]
fn poll_macos_quit(state: &mut app::State, ui: &AppWindow) {
    match macos_open::quit_phase() {
        macos_open::QuitPhase::Idle => {}
        macos_open::QuitPhase::Requested => {
            if state.request_close(ui) {
                macos_open::reply_quit(true);
            } else if ui.get_pending_open() {
                macos_open::mark_quit_prompt();
            } else {
                macos_open::reply_quit(false);
            }
        }
        macos_open::QuitPhase::Prompting => {
            if !ui.get_pending_open() {
                // Consume the close request here: AppKit owns termination
                // now, so the Slint event loop must not also quit.
                let allow = state.take_close_request() || !ui.get_dirty_document();
                macos_open::reply_quit(allow);
            }
        }
    }
}

#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
fn reduced_motion() -> bool {
    false
}

fn sync_motion(ui: &AppWindow, trace: &trace::Trace, initial: bool) {
    let reduced = reduced_motion();
    if initial || ui.get_reduced_motion() != reduced {
        ui.set_reduced_motion(reduced);
        trace.event("motion_preference", serde_json::json!({"reduced": reduced}));
    }
}

/// Open the control socket and serve its requests from the UI thread.
fn start_agent_ipc(
    mode: agent_ipc::IpcMode,
    ui: &AppWindow,
    state: Rc<RefCell<app::State>>,
) -> Result<(agent_ipc::AgentIpcServer, slint::Timer), String> {
    let variable =
        |name: &str| std::env::var_os(name).map(|value| value.to_string_lossy().into_owned());
    let config = agent_ipc::prepare(
        mode,
        variable("PDFREE_AGENT_SOCKET").as_deref(),
        variable("USERNAME").or_else(|| variable("USER")).as_deref(),
        variable("PDFREE_AGENT_TOKEN").as_deref(),
        settings::config_dir().as_deref(),
    )?;
    let listening = format!(
        "Agent control is listening on {} in {} mode.",
        config.socket_name,
        config.mode.name()
    );
    let (jobs, queue) = std::sync::mpsc::channel();
    let server = agent_ipc::start(config, jobs)?;
    eprintln!("{listening}");
    Ok((server, agent_ipc::start_ipc_timer(ui, state, queue)))
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    #[cfg(target_os = "linux")]
    start_motion_preference_monitor();
    let started = std::time::Instant::now();
    let mut args = std::env::args_os().skip(1);
    let mut path = None;
    let mut trace_path = None;
    let mut benchmark = false;
    let mut ipc_argument = None;
    while let Some(arg) = args.next() {
        if arg == "--trace" {
            trace_path = args.next().map(PathBuf::from);
        } else if arg == "--benchmark-ui" {
            benchmark = true;
        } else if arg == "--agent-ipc" {
            ipc_argument = Some("control".to_owned());
        } else if let Some(mode) = arg
            .to_str()
            .and_then(|arg| arg.strip_prefix("--agent-ipc="))
        {
            ipc_argument = Some(mode.to_owned());
        } else if arg == "--help" {
            println!("PDFree [document.pdf] [--trace events.jsonl] [--benchmark-ui] [--agent-ipc]");
            println!("{}", agent_ipc::USAGE);
            return Ok(());
        } else {
            path = Some(PathBuf::from(arg));
        }
    }
    // It has a file of its own, so a window saving another setting cannot turn
    // agent control back on.
    let agent_control_file = settings::config_dir().map(|folder| folder.join("agent-control"));
    // A wrong mode stops the program before any window appears.
    let ipc_mode = agent_ipc::requested_mode(
        ipc_argument.as_deref(),
        std::env::var_os("PDFREE_AGENT_IPC")
            .map(|mode| mode.to_string_lossy().into_owned())
            .as_deref(),
        agent_ipc::saved_mode(agent_control_file.as_deref()),
    )?;
    let trace = trace::Trace::new(started, trace_path)?;
    trace.event(
        "process_start",
        serde_json::json!({"version":env!("CARGO_PKG_VERSION")}),
    );
    // Spawn the PDF engine before window creation so a CLI document can start
    // parsing while Slint/OpenGL initializes the window.
    let _ = pdfree_automation::remove_legacy_detection_cache();
    let state = Rc::new(RefCell::new(app::State::new_with_detection_cache(
        trace.clone(),
        benchmark,
        pdfree_automation::detection_cache_dir(),
    )));
    let prefetched_open = path.is_some();
    if let Some(path) = path {
        state.borrow_mut().prefetch_open(path);
    }
    state.borrow_mut().agent_control_file = agent_control_file;
    // Default to winit + software rendering for fast startup and lower memory;
    // honor an explicit SLINT_BACKEND override (for example, winit-femtovg).
    let mut selector = slint::BackendSelector::new();
    if std::env::var_os("SLINT_BACKEND").is_none() {
        selector = selector
            .backend_name("winit".into())
            .renderer_name("software".into());
    }
    selector.select()?;
    #[cfg(target_os = "macos")]
    macos_open::install();
    let ui = app::new_window()?;
    #[cfg(target_os = "macos")]
    {
        // macOS uses the native title bar and an Apple HIG-inspired theme.
        ui.set_native_frame(true);
        ui.global::<Theme>().set_apple(true);
        macos_open::install();
    }
    trace.event("window_created", serde_json::json!({}));
    // Restore remembered sidebar layout and colour scheme before first show.
    let saved_settings = std::rc::Rc::new(std::cell::RefCell::new(settings::load()));
    settings::apply(&ui, &saved_settings.borrow());
    state
        .borrow()
        .engine
        .set_ocr_language(crate::i18n::ocr_language(crate::i18n::locale_for_index(
            ui.get_form_locale(),
        )));
    let settings_saved_at = std::rc::Rc::new(std::cell::RefCell::new(std::time::Instant::now()));
    let notifier_trace = trace.clone();
    let notifier = ui.window().set_rendering_notifier(move |state, _| {
        if matches!(state, slint::RenderingState::AfterRendering) {
            notifier_trace.event(
                "frame_rendered",
                serde_json::json!({"presentation_verified":false}),
            );
        }
    });
    trace.event(
        "render_notifier",
        serde_json::json!({"available":notifier.is_ok()}),
    );
    let agent_ui = ui.as_weak();
    let agent_state = state.clone();
    ui.on_agent_control_selected(move |choice| {
        if let Some(ui) = agent_ui.upgrade() {
            agent_state.borrow().choose_agent_control(&ui, choice);
        }
    });
    sync_motion(&ui, &trace, true);
    // Winit emits one event per path. Collect the drop batch before opening
    // anything so dropping multiple files cannot replace the active document.
    let drops = Rc::new(RefCell::new(Vec::<PathBuf>::new()));
    let drop_paths = drops.clone();
    let input_ui = ui.as_weak();
    ui.window().on_winit_window_event(move |window, event| {
        use slint::winit_030::winit::event::ElementState;
        if matches!(event, WindowEvent::Resized(_))
            && let Some(ui) = input_ui.upgrade()
            && let Some(maximized) = window.with_winit_window(|window| window.is_maximized())
        {
            ui.set_window_maximized(maximized);
        }
        if matches!(
            event,
            WindowEvent::MouseInput {
                state: ElementState::Pressed,
                ..
            } | WindowEvent::MouseWheel { .. }
                | WindowEvent::Touch(_)
                | WindowEvent::Resized(_)
                | WindowEvent::ScaleFactorChanged { .. }
                | WindowEvent::DroppedFile(_)
        ) && let Some(ui) = input_ui.upgrade()
            && ui.get_zoom_preview_active()
        {
            ui.set_zoom_preview_active(false);
        }
        if let WindowEvent::DroppedFile(path) = event {
            let mut batch = drop_paths.borrow_mut();
            if batch.len() < 2 {
                batch.push(path.clone());
            }
            return EventResult::PreventDefault;
        }
        EventResult::Propagate
    });
    let caption_ui = ui.as_weak();
    let caption_state = state.clone();
    let caption_trace = trace.clone();
    ui.on_caption_action(move |action| {
        caption_trace.event(
            "caption_action",
            serde_json::json!({"action": action.as_str()}),
        );
        let Some(ui) = caption_ui.upgrade() else {
            return;
        };
        if action == "close" {
            if caption_state.borrow_mut().request_close(&ui) {
                let _ = ui.hide();
                let _ = slint::quit_event_loop();
            }
            return;
        }
        ui.window()
            .with_winit_window(|window| match action.as_str() {
                "minimize" => window.set_minimized(true),
                "maximize" => {
                    let maximized = !window.is_maximized();
                    window.set_maximized(maximized);
                    ui.set_window_maximized(maximized);
                }
                "drag" => {
                    let _ = window.drag_window();
                }
                _ => {}
            });
    });
    let (dialog_send, dialog_receive) = std::sync::mpsc::sync_channel(1);
    let timer_dialog_send = dialog_send.clone();
    let action_state = state.clone();
    let action_ui = ui.as_weak();
    ui.on_action(move |action| {
        let Some(ui) = action_ui.upgrade() else {
            return;
        };
        if action == "signature-import" {
            if action_state.borrow().dialog_open
                || ui.get_file_busy()
                || ui.get_settings_visible()
                || !action_state.borrow().signature_can_import()
            {
                return;
            }
            let document = action_state.borrow().document.document;
            action_state.borrow_mut().dialog_open = true;
            let send = dialog_send.clone();
            std::thread::spawn(move || {
                let path = rfd::FileDialog::new()
                    .set_title("Import visual signature")
                    .add_filter("Signature image", &["png", "jpg", "jpeg"])
                    .pick_file();
                let _ = send.send(DialogResult::SignatureImage { document, path });
            });
        } else if action == "open" {
            if action_state.borrow().dialog_open
                || ui.get_file_busy()
                || ui.get_rename_active()
                || ui.get_note_visible()
                || ui.get_pending_open()
                || (ui.get_page_tools_visible() && !ui.get_delete_pages_preview().is_empty())
                || ui.get_highlight_visible()
                || ui.get_annotation_list_visible()
                || ui.get_settings_visible()
            {
                return;
            }
            action_state.borrow_mut().dialog_open = true;
            let send = dialog_send.clone();
            std::thread::spawn(move || {
                let path = rfd::FileDialog::new()
                    .set_title("Open PDF")
                    .add_filter("PDF documents", &["pdf"])
                    .pick_file();
                let _ = send.send(DialogResult::Open(path));
            });
        } else {
            action_state.borrow_mut().action(&ui, action.as_str());
        }
    });
    let w = ui.as_weak();
    let st = state.clone();
    ui.on_settings_requested(move |row| {
        if let Some(ui) = w.upgrade() {
            st.borrow_mut().open_settings(&ui, row);
        }
    });
    let w = ui.as_weak();
    let st = state.clone();
    ui.on_deck_side(move |direction| {
        if let Some(ui) = w.upgrade() {
            st.borrow().side_deck(&ui, direction);
        }
    });
    let w = ui.as_weak();
    let st = state.clone();
    ui.on_go_to_page(move |value| {
        w.upgrade()
            .is_some_and(|ui| st.borrow_mut().go_to_page(&ui, value.as_str()))
    });
    let w = ui.as_weak();
    let st = state.clone();
    ui.on_deck_update(move |value| {
        if let Some(ui) = w.upgrade() {
            st.borrow_mut().update_deck(&ui, value.as_str());
        }
    });
    let w = ui.as_weak();
    let st = state.clone();
    ui.on_deck_step(move |direction| {
        if let Some(ui) = w.upgrade() {
            st.borrow().step_deck(&ui, direction);
        }
    });
    let w = ui.as_weak();
    let st = state.clone();
    ui.on_deck_accept(move |index| {
        if let Some(ui) = w.upgrade()
            && let Ok(index) = usize::try_from(index)
        {
            let action = st.borrow_mut().accept_deck(&ui, index);
            if let Some(action) = action {
                ui.invoke_action(action.into());
            }
        }
    });
    let w = ui.as_weak();
    let st = state.clone();
    ui.on_recent_accept(move |index| {
        if let Some(ui) = w.upgrade()
            && let Ok(index) = usize::try_from(index)
        {
            st.borrow_mut().open_recent(&ui, index);
        }
    });
    let w = ui.as_weak();
    let st = state.clone();
    ui.on_zoom_at(move |zoom_in, x, y| {
        if let Some(ui) = w.upgrade() {
            st.borrow_mut().zoom_at(&ui, zoom_in, x, y);
        }
    });
    let navigate_state = state.clone();
    let navigate_ui = ui.as_weak();
    ui.on_navigate(move |page| {
        if let Some(ui) = navigate_ui.upgrade()
            && let Ok(page) = page.trim().parse::<usize>()
        {
            navigate_state
                .borrow_mut()
                .navigate(&ui, page.saturating_sub(1));
        }
    });
    let password_state = state.clone();
    let password_ui = ui.as_weak();
    ui.on_password_submit(move |password| {
        if let Some(ui) = password_ui.upgrade() {
            password_state
                .borrow_mut()
                .password(&ui, password.to_string());
        }
    });
    let search_state = state.clone();
    let search_ui = ui.as_weak();
    ui.on_search(move |query| {
        if let Some(ui) = search_ui.upgrade() {
            search_state.borrow_mut().search(&ui, query.to_string());
        }
    });
    let pointer_state = state.clone();
    let signature_state = state.clone();
    let signature_ui = ui.as_weak();
    ui.on_signature_pointer(move |x, y, phase| {
        if let Some(ui) = signature_ui.upgrade() {
            signature_state
                .borrow_mut()
                .signature_pointer(&ui, x, y, phase);
        }
    });
    let form_state = state.clone();
    let form_ui = ui.as_weak();
    ui.on_form_select(move |index| {
        if let Some(ui) = form_ui.upgrade() {
            form_state.borrow_mut().form_select(&ui, index);
        }
    });
    let hit_state = state.clone();
    let hit_ui = ui.as_weak();
    ui.on_form_hit(move |x, y| {
        if let Some(ui) = hit_ui.upgrade() {
            hit_state.borrow_mut().form_hit(&ui, x, y);
        }
    });
    let field_at_state = state.clone();
    let field_at_ui = ui.as_weak();
    ui.on_form_field_at(move |x, y| {
        field_at_ui
            .upgrade()
            .map(|ui| field_at_state.borrow().form_field_at(&ui, x, y))
            .unwrap_or(-1)
    });
    let browser_state = state.clone();
    let browser_ui = ui.as_weak();
    ui.on_form_browser_select(move |page, field, widget| {
        if let Some(ui) = browser_ui.upgrade() {
            browser_state
                .borrow_mut()
                .form_browser_select(&ui, page, field, widget);
        }
    });
    let toggle_state = state.clone();
    let toggle_ui = ui.as_weak();
    ui.on_form_browser_toggle(move |page, field, widget| {
        if let Some(ui) = toggle_ui.upgrade() {
            toggle_state
                .borrow_mut()
                .form_browser_toggle(&ui, page, field, widget);
        }
    });
    let step_state = state.clone();
    let step_ui = ui.as_weak();
    ui.on_form_browser_step(move |row, delta| {
        if let Some(ui) = step_ui.upgrade() {
            step_state.borrow_mut().form_browser_step(&ui, row, delta);
        }
    });
    let reveal_ui = ui.as_weak();
    ui.on_form_browser_reveal(move |row| {
        if let Some(ui) = reveal_ui.upgrade() {
            app::reveal_browser_row(&ui, row);
        }
    });
    let scroll_ui = ui.as_weak();
    ui.on_form_browser_scrolled(move || {
        if let Some(ui) = scroll_ui.upgrade() {
            app::update_browser_window(&ui);
        }
    });
    let focus_left_state = state.clone();
    ui.on_form_browser_focus_left(move || {
        focus_left_state.borrow_mut().form_browser_focus_left();
    });
    let form_focus_left_state = state.clone();
    ui.on_form_focus_left(move || {
        form_focus_left_state.borrow_mut().form_focus_left();
    });
    let form_draft_state = state.clone();
    let form_draft_ui = ui.as_weak();
    ui.on_form_draft_preview(move || {
        if let Some(ui) = form_draft_ui.upgrade() {
            form_draft_state.borrow().form_draft_preview(&ui);
        }
    });
    let form_state = state.clone();
    let form_ui = ui.as_weak();
    ui.on_form_option(move |index, selected| {
        if let Some(ui) = form_ui.upgrade() {
            form_state.borrow_mut().form_option(&ui, index, selected);
        }
    });
    let issue_state = state.clone();
    let issue_ui = ui.as_weak();
    ui.on_form_issue_select(move |index| {
        if let Some(ui) = issue_ui.upgrade() {
            issue_state.borrow_mut().form_issue_select(&ui, index);
        }
    });
    let form_state = state.clone();
    let form_ui = ui.as_weak();
    ui.on_form_drag(move |index, x, y, phase, resize| {
        if let Some(ui) = form_ui.upgrade() {
            form_state
                .borrow_mut()
                .form_drag(&ui, index, x, y, phase, resize);
        }
    });
    let key_form_ui = ui.as_weak();
    let key_form_state = state.clone();
    ui.on_form_key_move(move |index, dx, dy, resize| {
        if let Some(ui) = key_form_ui.upgrade() {
            key_form_state
                .borrow_mut()
                .form_key_move(&ui, index, dx, dy, resize);
        }
    });
    let pointer_ui = ui.as_weak();
    ui.on_reader_pointer(move |x, y, phase| {
        if let Some(ui) = pointer_ui.upgrade() {
            pointer_state.borrow_mut().reader_pointer(&ui, x, y, phase);
        }
    });
    let click_state = state.clone();
    let click_ui = ui.as_weak();
    ui.on_reader_click(move |x, y| {
        if let Some(ui) = click_ui.upgrade() {
            click_state.borrow_mut().reader_click(&ui, x, y);
        }
    });
    let hover_state = state.clone();
    let hover_ui = ui.as_weak();
    ui.on_reader_hover(move |x, y| {
        if let Some(ui) = hover_ui.upgrade() {
            hover_state.borrow().reader_hover(&ui, x, y);
        }
    });
    let select_state = state.clone();
    let select_ui = ui.as_weak();
    ui.on_select_text(move |page, x, y, phase| {
        if let Some(ui) = select_ui.upgrade()
            && page >= 0
        {
            select_state
                .borrow_mut()
                .select_text(&ui, page as usize, x, y, phase);
        }
    });
    let thumbnail_state = state.clone();
    let thumbnail_ui = ui.as_weak();
    ui.on_thumbnail_click(move |page| {
        if let Some(ui) = thumbnail_ui.upgrade()
            && page >= 0
        {
            thumbnail_state.borrow_mut().navigate(&ui, page as usize);
        }
    });
    let hover_state = state.clone();
    let hover_ui = ui.as_weak();
    ui.on_hover_link(move |page, x, y| {
        if let Some(ui) = hover_ui.upgrade() {
            hover_state.borrow().hover_link(&ui, page as usize, x, y);
        }
    });
    let link_state = state.clone();
    let link_ui = ui.as_weak();
    ui.on_page_link(move |page, x, y| {
        if let Some(ui) = link_ui.upgrade() {
            link_state
                .borrow_mut()
                .activate_link(&ui, page as usize, x, y);
        }
    });
    let outline_state = state.clone();
    let outline_ui = ui.as_weak();
    ui.on_bookmark_click(move |index| {
        if let Some(ui) = outline_ui.upgrade() {
            outline_state
                .borrow_mut()
                .activate_bookmark(&ui, index as usize);
        }
    });
    let rename_state = state.clone();
    let rename_ui = ui.as_weak();
    ui.on_rename_submit(move |name| {
        if let Some(ui) = rename_ui.upgrade() {
            rename_state.borrow_mut().rename(&ui, name.to_string());
        }
    });
    let note_state = state.clone();
    let note_ui = ui.as_weak();
    ui.on_note_submit(move |text| {
        if let Some(ui) = note_ui.upgrade() {
            note_state.borrow_mut().note_submit(&ui, text.to_string());
        }
    });
    let point_state = state.clone();
    let point_ui = ui.as_weak();
    ui.on_page_point(move |page, x, y| {
        if let Some(ui) = point_ui.upgrade()
            && page >= 0
        {
            point_state
                .borrow_mut()
                .page_point(&ui, page as usize, x, y);
        }
    });
    let annotation_state = state.clone();
    let annotation_ui = ui.as_weak();
    ui.on_annotation_click(move |index| {
        if let Some(ui) = annotation_ui.upgrade() {
            annotation_state.borrow_mut().annotation_click(&ui, index);
        }
    });
    let close_state = state.clone();
    let close_ui = ui.as_weak();
    ui.window().on_close_requested(move || {
        if let Some(ui) = close_ui.upgrade()
            && !close_state.borrow_mut().request_close(&ui)
        {
            slint::CloseRequestResponse::KeepWindowShown
        } else {
            slint::CloseRequestResponse::HideWindow
        }
    });
    let timer = slint::Timer::default();
    let timer_ui = ui.as_weak();
    let timer_state = state.clone();
    let timer_settings = saved_settings.clone();
    let timer_settings_at = settings_saved_at.clone();
    let motion_trace = trace.clone();
    let motion_checked = std::cell::Cell::new(std::time::Instant::now());
    timer.start(
        slint::TimerMode::Repeated,
        Duration::from_millis(16),
        move || {
            let Some(ui) = timer_ui.upgrade() else {
                return;
            };
            #[cfg(target_os = "macos")]
            macos_open::retry_install();
            // Persist sidebar/theme changes, throttled while a handle drags.
            let current_settings = settings::snapshot(&ui);
            if current_settings != *timer_settings.borrow()
                && (current_settings.recents_enabled != timer_settings.borrow().recents_enabled
                    || current_settings.recent_paths.len()
                        < timer_settings.borrow().recent_paths.len()
                    || timer_settings_at.borrow().elapsed() >= Duration::from_millis(400))
            {
                settings::save(&current_settings);
                *timer_settings.borrow_mut() = current_settings;
                *timer_settings_at.borrow_mut() = std::time::Instant::now();
            }
            if motion_checked.get().elapsed() >= Duration::from_secs(1) {
                motion_checked.set(std::time::Instant::now());
                sync_motion(&ui, &motion_trace, false);
                timer_state.borrow().show_agent_control(&ui);
            }
            let mut state = timer_state.borrow_mut();
            #[cfg(target_os = "macos")]
            poll_macos_quit(&mut state, &ui);
            let batch = {
                #[cfg(target_os = "macos")]
                {
                    let mut batch = std::mem::take(&mut *drops.borrow_mut());
                    // Finder requests wait until Settings and other blocked UI close.
                    let can_open = !state.workbench_blocked(&ui)
                        && !ui.get_deck_visible()
                        && ui.get_help_title().is_empty();
                    if can_open {
                        // Launch Services can deliver the same path that argv already opened.
                        let pending = macos_open::take_pending();
                        if let Some(current) = state.document.path.as_deref() {
                            batch.extend(
                                pending
                                    .into_iter()
                                    .filter(|path| !macos_open::same_path(current, path)),
                            );
                        } else {
                            batch.extend(pending);
                        }
                    }
                    batch
                }
                #[cfg(not(target_os = "macos"))]
                {
                    std::mem::take(&mut *drops.borrow_mut())
                }
            };
            if let [path] = batch.as_slice() {
                state.request_drop(&ui, path.clone());
            } else if batch.len() > 1 {
                ui.set_file_message("Drop one PDF at a time.".into());
            }
            if let Ok(result) = dialog_receive.try_recv() {
                state.dialog_open = false;
                match result {
                    DialogResult::Certificate {
                        document,
                        certificate,
                        target,
                    } => state.certificate_dialog_result(&ui, document, certificate, target),
                    DialogResult::CertificateFile { document, path } => {
                        state.certificate_file_result(&ui, document, path)
                    }
                    DialogResult::SignedTarget { document, path } => {
                        state.signed_target_result(&ui, document, path)
                    }
                    DialogResult::SignatureImage { document, path } => {
                        state.signature_image_result(&ui, document, path)
                    }
                    DialogResult::Open(Some(path)) => {
                        state.request_open(&ui, path);
                    }
                    DialogResult::Open(None) => {}
                    DialogResult::Save { document, path } => {
                        state.save_dialog_result(&ui, document, path);
                    }
                    DialogResult::Tool {
                        document,
                        kind,
                        paths,
                    } => {
                        state.tool_dialog_result(&ui, document, kind, paths);
                    }
                    DialogResult::Values {
                        document,
                        kind,
                        path,
                    } => state.values_dialog_result(&ui, document, kind, path),
                    DialogResult::FieldMap {
                        document,
                        kind,
                        path,
                    } => state.field_map_dialog_result(&ui, document, kind, path),
                    DialogResult::CertificateExport { document, path } => {
                        state.certificate_export_result(&ui, document, path)
                    }
                }
            }
            state.tick(&ui);
            if !state.dialog_open
                && let Some(document) = state.take_certificate_pick_request()
            {
                state.dialog_open = true;
                let send = timer_dialog_send.clone();
                std::thread::spawn(move || {
                    let path = rfd::FileDialog::new()
                        .set_title("Choose signing certificate")
                        .add_filter("Signing certificate", &["pfx", "p12"])
                        .pick_file();
                    let _ = send.send(DialogResult::CertificateFile { document, path });
                });
            }
            if !state.dialog_open
                && let Some(document) = state.take_target_pick_request()
            {
                state.dialog_open = true;
                let send = timer_dialog_send.clone();
                std::thread::spawn(move || {
                    let path = rfd::FileDialog::new()
                        .set_title("Save signed PDF as a new file")
                        .add_filter("PDF document", &["pdf"])
                        .set_file_name("signed.pdf")
                        .save_file();
                    let _ = send.send(DialogResult::SignedTarget { document, path });
                });
            }
            // The form completion check runs before the certificate dialog.
            if !state.dialog_open
                && let Some(document) = state.take_certificate_request()
            {
                state.dialog_open = true;
                let send = timer_dialog_send.clone();
                std::thread::spawn(move || {
                    let certificate = rfd::FileDialog::new()
                        .set_title("Choose signing certificate")
                        .add_filter("Signing certificate", &["pfx", "p12"])
                        .pick_file();
                    let target = if certificate.is_some() {
                        rfd::FileDialog::new()
                            .set_title("Save signed PDF as a new file")
                            .add_filter("PDF document", &["pdf"])
                            .set_file_name("signed.pdf")
                            .save_file()
                    } else {
                        None
                    };
                    let _ = send.send(DialogResult::Certificate {
                        document,
                        certificate,
                        target,
                    });
                });
            }
            if !state.dialog_open
                && let Some((document, suggested)) = state.take_certificate_export_request()
            {
                state.dialog_open = true;
                let send = timer_dialog_send.clone();
                std::thread::spawn(move || {
                    let mut dialog = rfd::FileDialog::new()
                        .set_title("Export signer certificate")
                        .add_filter("Certificate", &["cer"]);
                    if let Some(folder) = suggested.parent().filter(|p| !p.as_os_str().is_empty()) {
                        dialog = dialog.set_directory(folder);
                    }
                    if let Some(name) = suggested.file_name() {
                        dialog = dialog.set_file_name(name.to_string_lossy());
                    }
                    let _ = send.send(DialogResult::CertificateExport {
                        document,
                        path: dialog.save_file(),
                    });
                });
            }
            if !state.dialog_open
                && let Some((document, suggested_path)) = state.take_save_dialog()
            {
                state.dialog_open = true;
                let send = timer_dialog_send.clone();
                std::thread::spawn(move || {
                    let mut dialog = rfd::FileDialog::new()
                        .set_title("Save and open PDF copy")
                        .add_filter("PDF documents", &["pdf"]);
                    if let Some(name) = suggested_path.file_name() {
                        dialog = dialog.set_file_name(name.to_string_lossy());
                    }
                    if let Some(directory) = suggested_path.parent() {
                        dialog = dialog.set_directory(directory);
                    }
                    let path = dialog.save_file();
                    let _ = send.send(DialogResult::Save { document, path });
                });
            }
            if !state.dialog_open
                && let Some((document, kind, source_path)) = state.take_tool_dialog()
            {
                state.dialog_open = true;
                let send = timer_dialog_send.clone();
                std::thread::spawn(move || {
                    let mut dialog = rfd::FileDialog::new().add_filter("PDF documents", &["pdf"]);
                    if let Some(directory) = source_path.parent() {
                        dialog = dialog.set_directory(directory);
                    }
                    let paths = match &kind {
                        app::ToolDialog::Insert => dialog
                            .set_title("Insert PDF after the current page")
                            .pick_file()
                            .into_iter()
                            .collect(),
                        app::ToolDialog::Merge => dialog
                            .set_title("Append PDFs to this document")
                            .pick_files()
                            .unwrap_or_default(),
                        app::ToolDialog::Extract => {
                            let stem = source_path
                                .file_stem()
                                .unwrap_or_default()
                                .to_string_lossy();
                            dialog
                                .set_title("Copy selected pages to a new PDF")
                                .set_file_name(format!("{stem}-extracted.pdf"))
                                .save_file()
                                .into_iter()
                                .collect()
                        }
                        app::ToolDialog::Split => dialog
                            .set_title("Choose a folder for the two split PDFs")
                            .pick_folder()
                            .into_iter()
                            .collect(),
                    };
                    let _ = send.send(DialogResult::Tool {
                        document,
                        kind,
                        paths,
                    });
                });
            }
            if !state.dialog_open
                && let Some((document, kind, suggested)) = state.take_values_dialog()
            {
                state.dialog_open = true;
                let send = timer_dialog_send.clone();
                std::thread::spawn(move || {
                    let mut dialog =
                        rfd::FileDialog::new().add_filter("Form answers (CSV)", &["csv"]);
                    if let Some(directory) = suggested.parent() {
                        dialog = dialog.set_directory(directory);
                    }
                    let path = match kind {
                        app::ValuesDialog::Export => dialog
                            .set_title("Save form answers")
                            .set_file_name(
                                suggested.file_name().unwrap_or_default().to_string_lossy(),
                            )
                            .save_file(),
                        app::ValuesDialog::Import => {
                            dialog.set_title("Load form answers").pick_file()
                        }
                    };
                    let _ = send.send(DialogResult::Values {
                        document,
                        kind,
                        path,
                    });
                });
            }
            if !state.dialog_open
                && let Some((document, kind, suggested)) = state.take_field_map_dialog()
            {
                state.dialog_open = true;
                let send = timer_dialog_send.clone();
                std::thread::spawn(move || {
                    let mut dialog = rfd::FileDialog::new().add_filter("Field list", &["json"]);
                    if let Some(directory) = suggested.parent() {
                        dialog = dialog.set_directory(directory);
                    }
                    let path = match kind {
                        app::FieldMapDialog::Save => dialog
                            .set_title("Save form field list")
                            .set_file_name(
                                suggested.file_name().unwrap_or_default().to_string_lossy(),
                            )
                            .save_file(),
                        app::FieldMapDialog::Load => {
                            dialog.set_title("Apply a saved field list").pick_file()
                        }
                    };
                    let _ = send.send(DialogResult::FieldMap {
                        document,
                        kind,
                        path,
                    });
                });
            }
            #[cfg(target_os = "macos")]
            poll_macos_quit(&mut state, &ui);
            if state.take_close_request() {
                let _ = ui.hide();
                let _ = slint::quit_event_loop();
            }
        },
    );
    // Held until the event loop ends: dropping them stops the socket.
    let agent = ipc_mode.and_then(|mode| {
        start_agent_ipc(mode, &ui, state.clone())
            // PDFree stays usable without the socket, and never opens one
            // that does not ask for the token.
            .inspect_err(|error| eprintln!("Agent control is off. {error}"))
            .ok()
    });
    thread_local! {
        static ENGINE_WAKE_STATE: RefCell<Option<std::rc::Weak<RefCell<app::State>>>> =
            const { RefCell::new(None) };
    }
    ENGINE_WAKE_STATE.with(|slot| *slot.borrow_mut() = Some(Rc::downgrade(&state)));
    let wake_pending = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let wake_ui = ui.as_weak();
    let wake_flag = wake_pending.clone();
    state.borrow().set_event_notifier(move || {
        if !wake_flag.swap(true, std::sync::atomic::Ordering::AcqRel) {
            let wake_flag = wake_flag.clone();
            let wake_ui = wake_ui.clone();
            let _ = slint::invoke_from_event_loop(move || {
                wake_flag.store(false, std::sync::atomic::Ordering::Release);
                if let Some(ui) = wake_ui.upgrade() {
                    let weak_state = ENGINE_WAKE_STATE.with(|slot| slot.borrow().clone());
                    if let Some(state) = weak_state.and_then(|w| w.upgrade())
                        && let Ok(mut state) = state.try_borrow_mut()
                    {
                        state.tick(&ui);
                        #[cfg(target_os = "macos")]
                        poll_macos_quit(&mut state, &ui);
                        if state.take_close_request() {
                            let _ = ui.hide();
                            let _ = slint::quit_event_loop();
                        }
                    }
                }
            });
        }
    });
    ui.show()?;
    trace.event("window_show_requested", serde_json::json!({}));
    if prefetched_open {
        state.borrow_mut().finish_prefetch_open(&ui);
        let opened = state.borrow().open_started_at();
        trace.event(
            "benchmark_open_marker",
            serde_json::json!({"open_ms": opened.elapsed().as_secs_f64() * 1000.0}),
        );
    }
    slint::run_event_loop()?;
    drop(agent);
    timer.stop();
    let current_settings = settings::snapshot(&ui);
    if current_settings != *saved_settings.borrow() {
        settings::save(&current_settings);
    }
    trace.event("event_loop_finished", serde_json::json!({}));
    Ok(())
}
