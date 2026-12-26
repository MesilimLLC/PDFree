use super::*;
#[cfg(target_os = "macos")]
use crate::Theme;
use crate::app::new_window;
use i_slint_backend_testing::ElementHandle;
use serial_test::serial;
use slint::Model;
use slint::platform::{
    Clipboard, Key, Platform, PlatformError, PointerEventButton, WindowAdapter, WindowEvent,
    software_renderer::{MinimalSoftwareWindow, RepaintBufferType},
};
use std::{cell::RefCell, rc::Rc, time::Instant};

// Every test needs `#[serial]`: setup and teardown create Slint windows and
// native engines that interfere when tests overlap.
fn commands_accessible_label() -> String {
    format!("Commands, {}+K", crate::shortcuts::modifier_name())
}
#[test]
#[serial]
fn deck_shortcut_returns_to_find_input() {
    slint::platform::set_platform(Box::new(TestPlatform {
        window: MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer),
        clipboard: Rc::new(RefCell::new(String::new())),
    }))
    .unwrap();
    let ui = AppWindow::new().unwrap();
    ui.window().set_size(slint::LogicalSize::new(680., 480.));
    ui.show().unwrap();
    let state = Rc::new(RefCell::new(State::new(
        Trace::new(Instant::now(), None).unwrap(),
        false,
    )));
    let callback = state.clone();
    let weak = ui.as_weak();
    ui.on_action(move |action| {
        callback
            .borrow_mut()
            .action(&weak.upgrade().unwrap(), action.as_str());
    });
    state
        .borrow_mut()
        .open(&ui, fixture("interactive-merge.pdf"));
    wait(&mut state.borrow_mut(), &ui, |_, ui| ui.get_ready());
    ui.invoke_action("find".into());
    press_key(&ui, "a".into());
    assert_eq!(ui.get_search_query(), "a");
    let pending_browser_focus = viewer_core::FieldRef {
        field: 77,
        widget: 77,
        page: 1,
    };
    state
        .borrow_mut()
        .forms
        .test_set_browser_focus_pending(pending_browser_focus);
    ui.window().dispatch_event(WindowEvent::KeyPressed {
        text: Key::Control.into(),
    });
    press_key(&ui, "k".into());
    ui.window().dispatch_event(WindowEvent::KeyReleased {
        text: Key::Control.into(),
    });
    assert!(ui.get_deck_visible());
    assert_eq!(
        state.borrow().forms.test_browser_focus_pending(),
        None,
        "opening the deck must cancel a delayed browser-row focus request"
    );
    press_key(&ui, Key::Escape.into());
    assert!(!ui.get_deck_visible());
    assert!(ui.get_search_visible());
    press_key(&ui, "b".into());
    assert_eq!(ui.get_search_query(), "ab");
}

#[test]
#[serial]
fn command_launcher_is_accessible_responsive_and_closes() {
    slint::platform::set_platform(Box::new(TestPlatform {
        window: MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer),
        clipboard: Rc::new(RefCell::new(String::new())),
    }))
    .unwrap();
    let ui = new_window().unwrap();
    ui.window().set_size(slint::LogicalSize::new(1280., 850.));
    ui.show().unwrap();
    let state = Rc::new(RefCell::new(State::new(
        Trace::new(Instant::now(), None).unwrap(),
        false,
    )));
    let callback = state.clone();
    let weak = ui.as_weak();
    ui.on_action(move |action| {
        callback
            .borrow_mut()
            .action(&weak.upgrade().unwrap(), action.as_str());
    });
    ui.set_ready(true);
    let launcher_width = || {
        ElementHandle::find_by_accessible_label(&ui, &commands_accessible_label())
            .next()
            .expect("the command launcher must be accessible")
            .size()
            .width
    };
    let wide = launcher_width();
    assert_eq!(
        ElementHandle::find_by_accessible_label(&ui, &commands_accessible_label())
            .next()
            .unwrap()
            .accessible_checked(),
        Some(false)
    );
    crate::capture::snapshot(&ui, "command-launcher-wide").unwrap();
    ElementHandle::find_by_accessible_label(&ui, &commands_accessible_label())
        .next()
        .unwrap()
        .invoke_accessible_default_action();
    wait(&mut state.borrow_mut(), &ui, |_, ui| ui.get_deck_visible());
    assert_eq!(
        ElementHandle::find_by_accessible_label(&ui, &commands_accessible_label())
            .next()
            .unwrap()
            .accessible_checked(),
        Some(true)
    );
    press_key(&ui, Key::Escape.into());
    assert!(!ui.get_deck_visible());
    assert_eq!(
        ElementHandle::find_by_accessible_label(&ui, &commands_accessible_label())
            .next()
            .unwrap()
            .accessible_checked(),
        Some(false)
    );

    ui.window().dispatch_event(WindowEvent::Resized {
        size: slint::LogicalSize::new(900., 850.),
    });
    slint::platform::update_timers_and_animations();
    let medium = launcher_width();
    crate::capture::snapshot(&ui, "command-launcher-medium").unwrap();
    ui.window().dispatch_event(WindowEvent::Resized {
        size: slint::LogicalSize::new(700., 850.),
    });
    slint::platform::update_timers_and_animations();
    let compact = launcher_width();
    crate::capture::snapshot(&ui, "command-launcher-compact").unwrap();
    ui.set_dark_mode(true);
    crate::capture::snapshot(&ui, "command-launcher-compact-dark").unwrap();
    ui.set_high_contrast(true);
    crate::capture::snapshot(&ui, "command-launcher-compact-contrast").unwrap();
    assert!(
        wide > medium && medium > compact,
        "launcher widths must step down with the keycap and label: wide {wide}, medium {medium}, compact {compact}"
    );
}

#[test]
#[serial]
fn highlight_options_are_available_and_keyboard_usable_at_narrow_width() {
    slint::platform::set_platform(Box::new(TestPlatform {
        window: MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer),
        clipboard: Rc::new(RefCell::new(String::new())),
    }))
    .unwrap();
    let ui = new_window().unwrap();
    ui.window().set_size(slint::LogicalSize::new(680., 480.));
    ui.show().unwrap();
    let state = Rc::new(RefCell::new(State::new(
        Trace::new(Instant::now(), None).unwrap(),
        false,
    )));
    let callback = state.clone();
    let weak = ui.as_weak();
    ui.on_action(move |action| {
        callback
            .borrow_mut()
            .action(&weak.upgrade().unwrap(), action.as_str());
    });
    state.borrow_mut().open(&ui, fixture("blank.pdf"));
    wait(&mut state.borrow_mut(), &ui, |_, ui| ui.get_ready());
    assert!(!ui.get_toolbar_wide());

    let trigger = ElementHandle::find_by_accessible_label(&ui, "Highlight options")
        .next()
        .expect("the compact toolbar must keep highlight options accessible");
    assert_eq!(trigger.accessible_enabled(), Some(true));
    ui.invoke_toggle_highlight_options();
    assert!(ui.get_highlight_options_visible());
    press_key(&ui, Key::Escape.into());
    assert!(!ui.get_highlight_options_visible());
    // Right-click leaves focus on Options. Escape must close the page menu.
    ui.set_context_visible(true);
    press_key(&ui, Key::Escape.into());
    assert!(
        !ui.get_context_visible(),
        "Escape must close the page context menu while Options still has focus"
    );
    ui.invoke_toggle_highlight_options();
    crate::capture::snapshot(&ui, "highlight-options-compact").unwrap();
    press_key(&ui, Key::RightArrow.into());
    press_key(&ui, Key::Return.into());
    assert_eq!(ui.get_highlight_color(), 1);
    assert!(!ui.get_highlight_options_visible());

    ui.invoke_toggle_highlight_options();
    press_key(&ui, Key::RightArrow.into());
    press_key(&ui, Key::Return.into());
    assert_eq!(
        ui.get_highlight_color(),
        2,
        "reopening options must start focus on the selected green swatch"
    );
    assert!(!ui.get_highlight_options_visible());

    ui.set_highlight_color(0);
    ui.set_highlight_opacity(1);
    ui.invoke_toggle_highlight_options();
    press_key(&ui, Key::DownArrow.into());
    press_key(&ui, Key::LeftArrow.into());
    assert_eq!(
        ui.get_highlight_opacity(),
        0,
        "Left on the strength slider must step opacity down while keeping options open"
    );
    assert!(ui.get_highlight_options_visible());
    press_key(&ui, Key::Return.into());
    assert_eq!(ui.get_highlight_color(), 0);
    assert!(!ui.get_highlight_options_visible());

    ui.invoke_toggle_highlight_options();
    press_key(&ui, Key::UpArrow.into());
    press_key(&ui, Key::Return.into());
    assert_eq!(
        ui.get_highlight_color(),
        0,
        "Up from the strength slider must return to the selected color swatch"
    );
    assert_eq!(ui.get_highlight_opacity(), 0);
    assert!(!ui.get_highlight_options_visible());

    ui.set_highlight_color(2);
    ui.set_highlight_opacity(0);
    ui.invoke_toggle_highlight_options();
    press_key(&ui, Key::DownArrow.into());
    press_key(&ui, Key::RightArrow.into());
    press_key(&ui, Key::RightArrow.into());
    assert_eq!(ui.get_highlight_opacity(), 2);
    let slider = ElementHandle::find_by_accessible_label(&ui, "Highlight strength")
        .next()
        .expect("the strength slider must be accessible");
    assert_eq!(slider.accessible_value().as_deref(), Some("2"));
    let thumb = ElementHandle::find_by_element_id(&ui, "StrengthSlider::thumb")
        .next()
        .expect("strength slider thumb");
    let mut centers = Vec::new();
    for (step, label) in [
        (0, "Highlight color: yellow"),
        (1, "Highlight color: green"),
        (2, "Highlight color: blue"),
        (3, "Highlight color: pink"),
    ] {
        ui.set_highlight_opacity(step);
        let thumb_center = thumb.absolute_position().x + thumb.size().width / 2.0;
        let swatch = ElementHandle::find_by_accessible_label(&ui, label)
            .next()
            .expect("highlight swatch");
        let swatch_center = swatch.absolute_position().x + swatch.size().width / 2.0;
        assert!(
            (thumb_center - swatch_center).abs() <= 1.0,
            "strength stop {step} ({thumb_center}) must align with {label} ({swatch_center})"
        );
        centers.push(thumb_center);
    }
    assert!(
        centers.windows(2).all(|w| w[0] + 5.0 < w[1]),
        "strength thumb must occupy four distinct increasing positions: {centers:?}"
    );
    let slider_y = slider.absolute_position().y + slider.size().height / 2.0;
    ui.set_highlight_opacity(2);
    slider.invoke_accessible_increment_action();
    assert_eq!(ui.get_highlight_opacity(), 3);
    assert_eq!(slider.accessible_value().as_deref(), Some("3"));
    press_key(&ui, Key::RightArrow.into());
    assert_eq!(
        ui.get_highlight_opacity(),
        3,
        "Right at maximum strength must clamp at 100%"
    );
    press_key(&ui, Key::Return.into());
    assert_eq!(ui.get_highlight_color(), 2);
    assert!(!ui.get_highlight_options_visible());

    for step in [0, 2, 1, 3] {
        ui.invoke_toggle_highlight_options();
        assert!(ui.get_highlight_options_visible());
        let pos = slint::LogicalPosition::new(centers[step as usize], slider_y);
        ui.window().dispatch_event(WindowEvent::PointerPressed {
            position: pos,
            button: PointerEventButton::Left,
        });
        ui.window().dispatch_event(WindowEvent::PointerReleased {
            position: pos,
            button: PointerEventButton::Left,
        });
        assert_eq!(
            ui.get_highlight_opacity(),
            step,
            "clicking strength stop {step} must select it via step-for-x"
        );
        assert!(
            !ui.get_highlight_options_visible(),
            "a non-drag click on the strength slider must commit and close options"
        );
    }

    ui.set_highlight_color(3);
    ui.invoke_toggle_highlight_options();
    press_key(&ui, Key::LeftArrow.into());
    press_key(&ui, Key::Return.into());
    assert_eq!(
        ui.get_highlight_opacity(),
        2,
        "reopening after a strength change must restore focus to the strength slider"
    );
    assert_eq!(
        ui.get_highlight_color(),
        3,
        "keyboard input after reopening must not activate the selected color instead"
    );
    assert!(!ui.get_highlight_options_visible());

    ui.invoke_toggle_highlight_options();
    press_key(&ui, Key::Tab.into());
    assert!(
        !ui.get_highlight_options_visible(),
        "Tab must leave the popover instead of trapping keyboard focus"
    );

    ui.invoke_toggle_highlight_options();
    press_key(&ui, Key::Backtab.into());
    assert!(
        !ui.get_highlight_options_visible(),
        "Shift+Tab must leave the popover instead of trapping keyboard focus"
    );

    ui.set_highlight_color(2);
    ui.invoke_toggle_highlight_options();
    state.borrow_mut().open(&ui, fixture("blank.pdf"));
    assert!(!ui.get_highlight_options_visible());
    wait(&mut state.borrow_mut(), &ui, |_, ui| ui.get_ready());
    assert_eq!(
        ui.get_highlight_color(),
        2,
        "opening another PDF must keep the chosen highlight color"
    );

    ui.invoke_toggle_highlight_options();
    ui.window().dispatch_event(WindowEvent::KeyPressed {
        text: Key::Control.into(),
    });
    press_key(&ui, "f".into());
    ui.window().dispatch_event(WindowEvent::KeyReleased {
        text: Key::Control.into(),
    });
    assert!(!ui.get_highlight_options_visible());
    assert!(ui.get_search_visible());
}

#[test]
#[serial]
fn highlight_options_keep_keyboard_focus_after_a_form_blur_commit() {
    let (_window, ui, state) = browser_three_field_form(false);
    wait_browser_rows(&state, &ui, "3 fields", 3, |_, _| true);
    select_browser_row(&state, &ui, "full_name");
    ui.set_form_value("Ada".into());
    ui.invoke_toggle_highlight_options();
    assert!(ui.get_highlight_options_visible());

    ui.set_form_blur(ui.get_form_blur() + 1);
    wait(&mut state.borrow_mut(), &ui, |_, ui| !ui.get_file_busy());
    assert!(ui.get_highlight_options_visible());

    press_key(&ui, Key::RightArrow.into());
    press_key(&ui, Key::Return.into());
    assert_eq!(ui.get_highlight_color(), 1);
    assert!(!ui.get_highlight_options_visible());

    let selected = ui.get_form_name();
    ui.invoke_toggle_highlight_options();
    press_key(&ui, Key::Escape.into());
    assert!(!ui.get_highlight_options_visible());
    ui.set_context_visible(true);
    press_key(&ui, Key::Escape.into());
    assert!(
        !ui.get_context_visible(),
        "Escape must close the page context menu after Highlight Options returns focus"
    );
    press_key(&ui, Key::Tab.into());
    assert_eq!(
        ui.get_form_name(),
        selected,
        "Tab after closing Highlight Options must stay in the toolbar"
    );
}

#[test]
#[serial]
fn form_pointer_resolves_the_field_under_the_cursor() {
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(TestPlatform {
        window: window.clone(),
        clipboard: Rc::new(RefCell::new(String::new())),
    }))
    .unwrap();
    let ui = new_window().unwrap();
    ui.window().set_size(slint::LogicalSize::new(1180., 850.));
    ui.show().unwrap();
    let state = Rc::new(RefCell::new(State::new(
        Trace::new(Instant::now(), None).unwrap(),
        false,
    )));
    let callback = state.clone();
    let weak = ui.as_weak();
    ui.on_action(move |action| {
        callback
            .borrow_mut()
            .action(&weak.upgrade().unwrap(), action.as_str());
    });
    let callback = state.clone();
    let weak = ui.as_weak();
    ui.on_form_select(move |index| {
        callback
            .borrow_mut()
            .form_select(&weak.upgrade().unwrap(), index);
    });
    let callback = state.clone();
    let weak = ui.as_weak();
    ui.on_form_hit(move |x, y| {
        callback
            .borrow_mut()
            .form_hit(&weak.upgrade().unwrap(), x, y);
    });
    let callback = state.clone();
    let weak = ui.as_weak();
    ui.on_form_field_at(move |x, y| {
        callback
            .borrow()
            .form_field_at(&weak.upgrade().unwrap(), x, y)
    });
    let callback = state.clone();
    let weak = ui.as_weak();
    ui.on_form_drag(move |index, x, y, phase, resize| {
        callback
            .borrow_mut()
            .form_drag(&weak.upgrade().unwrap(), index, x, y, phase, resize);
    });
    state.borrow_mut().open(&ui, fixture("blank.pdf"));
    wait(&mut state.borrow_mut(), &ui, |_, ui| ui.get_ready());
    state.borrow_mut().action(&ui, "form-fill");
    let field =
        |name: &str, kind, left: f32, top: f32, right: f32, bottom: f32| viewer_core::FieldSpec {
            page: 0,
            name: name.into(),
            label: name.into(),
            kind,
            rect: viewer_core::TextRect {
                left,
                top,
                right,
                bottom,
            },
            required: false,
            read_only: false,
            options: vec![],
            group: String::new(),
            review: false,
            date_format: "YYYY-MM-DD".into(),
            number_format: "1,234.56".into(),
            currency: String::new(),
            decimals: 2,
        };
    state.borrow_mut().submit_edit(
        &ui,
        pdf_engine::EditCommand::Form(viewer_core::FormEdit::Create(vec![
            field("text_a", viewer_core::FieldKind::Text, 40., 40., 120., 60.),
            field(
                "check_b",
                viewer_core::FieldKind::Checkbox,
                122.,
                42.,
                138.,
                58.,
            ),
            field("under", viewer_core::FieldKind::Text, 40., 80., 140., 100.),
            field("over", viewer_core::FieldKind::Text, 110., 80., 210., 100.),
            field(
                "sig_a",
                viewer_core::FieldKind::VisualSignature,
                40.,
                120.,
                140.,
                160.,
            ),
            field(
                "sig_b",
                viewer_core::FieldKind::VisualSignature,
                142.,
                120.,
                242.,
                160.,
            ),
        ])),
    );
    wait(&mut state.borrow_mut(), &ui, |s, u| {
        !u.get_file_busy()
            && s.forms.records.values().flatten().count() == 6
            && u.get_form_surfaces().row_count() == 6
    });
    let draw = |window: &MinimalSoftwareWindow| {
        state.borrow_mut().tick(&ui);
        let mut buffer = vec![slint::Rgb8Pixel::default(); 1180 * 850];
        window.draw_if_needed(|renderer| {
            renderer.render(&mut buffer, 1180);
        });
    };
    // Creating fields can reveal a selection and leave the page scrolled.
    // Reset the viewport so the new widgets sit inside the document view.
    ui.set_scroll_x(0.0);
    ui.set_scroll_y(0.0);
    draw(&window);
    draw(&window);
    let point = |x: f32, y: f32| {
        slint::LogicalPosition::new(
            ui.get_view_x() + x + ui.get_scroll_x(),
            ui.get_view_y() + y + ui.get_scroll_y(),
        )
    };
    let surface_named = |name: &str| {
        let index = state
            .borrow()
            .forms
            .records
            .values()
            .flatten()
            .position(|field| field.spec.name == name)
            .unwrap();
        ui.get_form_surfaces().row_data(index).unwrap()
    };
    let click = |position: slint::LogicalPosition| {
        ui.window().dispatch_event(WindowEvent::PointerPressed {
            position,
            button: PointerEventButton::Left,
        });
        ui.window().dispatch_event(WindowEvent::PointerReleased {
            position,
            button: PointerEventButton::Left,
        });
        draw(&window);
    };

    let text = surface_named("text_a");
    let check_before = state
        .borrow()
        .forms
        .records
        .values()
        .flatten()
        .find(|field| field.spec.name == "check_b")
        .map(|field| field.value.text().to_string())
        .unwrap();
    // One pixel inside the text field, and inside the checkbox padding.
    click(point(text.x + text.w - 1.0, text.y + text.h / 2.0));
    assert_eq!(ui.get_form_name(), "text_a");
    let check_after = state
        .borrow()
        .forms
        .records
        .values()
        .flatten()
        .find(|field| field.spec.name == "check_b")
        .map(|field| field.value.text().to_string())
        .unwrap();
    assert_eq!(
        check_after, check_before,
        "a click inside the text field must not toggle the neighbouring checkbox"
    );

    ui.set_scroll_x(0.0);
    ui.set_scroll_y(0.0);
    draw(&window);
    let under = surface_named("under");
    let over = surface_named("over");
    click(point(
        (under.x + under.w).min(over.x + over.w) - 4.0,
        under.y + under.h / 2.0,
    ));
    assert_eq!(
        ui.get_form_name(),
        "over",
        "a click in an overlap must select the field painted on top"
    );

    ui.set_scroll_x(0.0);
    ui.set_scroll_y(0.0);
    draw(&window);
    let sig = surface_named("sig_a");
    click(point(sig.x + sig.w / 2.0, sig.y + sig.h / 2.0));
    assert_eq!(ui.get_form_name(), "sig_a");
    let before = state
        .borrow()
        .forms
        .records
        .values()
        .flatten()
        .find(|field| field.spec.name == "sig_a")
        .map(|field| field.spec.rect)
        .unwrap();
    let sig = surface_named("sig_a");
    let start = point(sig.x + sig.w - 1.0, sig.y + sig.h / 2.0);
    let end = point(sig.x + sig.w + 3.0, sig.y + sig.h / 2.0);
    ui.window().dispatch_event(WindowEvent::PointerPressed {
        position: start,
        button: PointerEventButton::Left,
    });
    ui.window()
        .dispatch_event(WindowEvent::PointerMoved { position: end });
    ui.window().dispatch_event(WindowEvent::PointerReleased {
        position: end,
        button: PointerEventButton::Left,
    });
    wait(&mut state.borrow_mut(), &ui, |s, u| {
        !u.get_file_busy()
            && s.forms
                .records
                .values()
                .flatten()
                .any(|field| field.spec.name == "sig_a" && field.spec.rect.left > before.left)
    });
}

#[test]
#[serial]
fn page_tools_keep_errors_local_and_clear_armed_note() {
    slint::platform::set_platform(Box::new(TestPlatform {
        window: MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer),
        clipboard: Rc::new(RefCell::new(String::new())),
    }))
    .unwrap();
    let ui = AppWindow::new().unwrap();
    ui.window().set_size(slint::LogicalSize::new(680., 480.));
    ui.show().unwrap();
    let mut state = State::new(Trace::new(Instant::now(), None).unwrap(), false);
    state.open(&ui, fixture("interactive-merge.pdf"));
    wait(&mut state, &ui, |_, ui| ui.get_ready());
    ui.set_file_message("Existing reader status".into());
    state.action(&ui, "annotate-note");
    assert!(ui.get_note_placement());
    assert_eq!(ui.get_file_message(), "Existing reader status");
    state.action(&ui, "page-tools");
    assert!(ui.get_page_tools_visible());
    assert!(!ui.get_note_placement());
    assert!(ui.get_page_tools_message().is_empty());
    assert!(!ui.get_page_tools_error());
    ui.set_page_range("5000".into());
    state.action(&ui, "rotate-left");
    assert!(!ui.get_page_tools_message().is_empty());
    assert!(ui.get_page_tools_error());
    assert_eq!(ui.get_file_message(), "Existing reader status");
    state.action(&ui, "close-page-tools");
    assert!(!ui.get_page_tools_visible());
    assert!(ui.get_page_tools_message().is_empty());
    assert!(!ui.get_page_tools_error());
    ui.set_page_tools_error(true);
    state.action(&ui, "page-tools");
    assert!(!ui.get_page_tools_error());

    for reduced in [false, true] {
        ui.set_reduced_motion(reduced);
        let generation = state.viewport.generation;
        state.action(&ui, "annotate-note");
        let rect = state.viewport.layout.pages[0];
        state.page_point(&ui, 0, 30., 40.);
        assert!(ui.get_note_visible());
        assert!(ui.get_note_anchor_visible());
        assert!((ui.get_note_anchor_x() - rect.x - 30.).abs() < 0.01);
        assert!((ui.get_note_anchor_y() - rect.y - 40.).abs() < 0.01);
        assert_eq!(state.viewport.generation, generation);
        state.action(&ui, "cancel-note");
        assert!(!ui.get_note_visible());
        assert!(!ui.get_note_anchor_visible());
        assert!(!ui.get_dirty_document());
    }
}

#[test]
#[serial]
fn first_field_starts_at_page_one_and_scan_result_keeps_its_scope() {
    slint::platform::set_platform(Box::new(TestPlatform {
        window: MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer),
        clipboard: Rc::new(RefCell::new(String::new())),
    }))
    .unwrap();
    let ui = AppWindow::new().unwrap();
    ui.window().set_size(slint::LogicalSize::new(1180., 850.));
    ui.show().unwrap();
    let mut state = State::new(Trace::new(Instant::now(), None).unwrap(), false);
    state.open(&ui, fixture("interactive-merge.pdf"));
    wait(&mut state, &ui, |_, ui| ui.get_ready());
    state.navigate(&ui, 1);
    ui.set_form_mode(1);
    state.action(&ui, "form-first");
    wait(&mut state, &ui, |_, ui| ui.get_form_selected());
    assert_eq!(ui.get_current_page_number(), 1);

    let text_field = state
        .forms
        .records
        .values()
        .flatten()
        .position(|field| field.editable && field.spec.kind.is_text())
        .expect("fixture has an editable text field") as i32;
    state.form_select(&ui, text_field);
    let changed_text = "Saved before first-field navigation";
    ui.set_form_value(changed_text.into());
    state.navigate(&ui, 1);
    state.action(&ui, "form-first");
    // The dirty field must commit before the traversal starts: the window is
    // busy and the viewport has not jumped to page one yet.
    assert!(
        ui.get_file_busy(),
        "dirty field commit should start before first-field navigation"
    );
    assert_eq!(
        state.viewport.reading_page, 1,
        "viewport must not move until the commit completes"
    );
    wait(&mut state, &ui, |state, ui| {
        !ui.get_file_busy()
            && ui.get_current_page_number() == 1
            && state
                .forms
                .records
                .values()
                .flatten()
                .any(|field| field.value.text() == changed_text)
    });

    state.forms.detection_scope = Some("page 1".into());
    ui.set_form_scan_scope(2);
    state.form_event(
        &ui,
        &Event::DetectionDone {
            document: state.document.document,
            operation: state.editor.operation,
            count: 0,
            review_pages: Vec::new(),
            cached_pages: 0,
        },
    );
    assert_eq!(
        ui.get_detection_status(),
        "No new fields found on page 1. Draw one manually, or try scanning more pages."
    );
    assert_eq!(
        ui.get_form_status(),
        "No new fields found on page 1. Draw one manually, or try scanning more pages.",
        "the visible form status must replace the completed scan message"
    );
}

#[test]
#[serial]
fn form_first_selects_a_field_from_an_uncached_page() {
    slint::platform::set_platform(Box::new(TestPlatform {
        window: MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer),
        clipboard: Rc::new(RefCell::new(String::new())),
    }))
    .unwrap();
    let ui = AppWindow::new().unwrap();
    ui.window().set_size(slint::LogicalSize::new(1180., 850.));
    ui.show().unwrap();
    let mut state = State::new(Trace::new(Instant::now(), None).unwrap(), false);
    state.open(&ui, fixture("interactive-merge.pdf"));
    wait(&mut state, &ui, |_, ui| ui.get_ready());
    assert!(!ui.get_file_busy());
    assert!(ui.get_page_count() > 1);

    ui.set_form_mode(1);
    state.form_refresh(&ui, &[0]);
    wait(&mut state, &ui, |state, _| {
        state
            .forms
            .records
            .get(&0)
            .is_some_and(|fields| !fields.is_empty())
    });
    let mut later_field = state.forms.records[&0][0].clone();
    // Use a 20-page document with only its first three pages cached, then put
    // the first field on page six to exercise multiple async continuations.
    ui.set_form_mode(0);
    state.open(&ui, fixture("office.pdf"));
    wait(&mut state, &ui, |_, ui| {
        ui.get_ready() && ui.get_page_count() == 20
    });
    ui.set_form_mode(1);
    later_field.id.page = 5;
    later_field.spec.page = 5;
    state.forms.records.clear();
    for page in 0..3 {
        state.forms.records.insert(page, Vec::new());
    }
    state.action(&ui, "form-first");
    for page in 3..5 {
        state.form_refresh(&ui, &[page]);
        wait(&mut state, &ui, |state, _| {
            state.forms.records.contains_key(&page)
        });
    }
    // The uncached traversal must move the viewport to the page holding the
    // next field before that page's records arrive.
    assert_eq!(
        state.viewport.reading_page, 5,
        "first-field traversal should navigate to page six"
    );
    state.form_refresh(&ui, &[5]);
    let last_page_forms = Event::Forms {
        document: state.document.document,
        revision: state.editor.revision,
        page: 5,
        fields: vec![later_field.clone()],
    };
    assert!(state.form_event(&ui, &last_page_forms));

    assert!(ui.get_form_selected());
    assert_eq!(
        state.viewport.reading_page, 5,
        "first field should be selected on page six"
    );
    assert_eq!(ui.get_form_name().as_str(), later_field.spec.name.as_str());
}

/// A window wired like the running app for actions, the deck and Settings.
fn settings_harness(width: f32, height: f32) -> (AppWindow, Rc<RefCell<State>>) {
    slint::platform::set_platform(Box::new(TestPlatform {
        window: MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer),
        clipboard: Rc::new(RefCell::new(String::new())),
    }))
    .unwrap();
    let ui = new_window().unwrap();
    ui.window().set_size(slint::LogicalSize::new(width, height));
    ui.show().unwrap();
    let state = Rc::new(RefCell::new(State::new(
        Trace::new(Instant::now(), None).unwrap(),
        false,
    )));
    let (shared, weak) = (state.clone(), ui.as_weak());
    ui.on_action(move |action| {
        shared
            .borrow_mut()
            .action(&weak.upgrade().unwrap(), action.as_str());
    });
    let (shared, weak) = (state.clone(), ui.as_weak());
    ui.on_settings_requested(move |row| {
        shared
            .borrow_mut()
            .open_settings(&weak.upgrade().unwrap(), row);
    });
    let (shared, weak) = (state.clone(), ui.as_weak());
    ui.on_deck_update(move |text| {
        shared
            .borrow_mut()
            .update_deck(&weak.upgrade().unwrap(), text.as_str());
    });
    let (shared, weak) = (state.clone(), ui.as_weak());
    ui.on_deck_step(move |direction| {
        shared
            .borrow()
            .step_deck(&weak.upgrade().unwrap(), direction);
    });
    let (shared, weak) = (state.clone(), ui.as_weak());
    ui.on_deck_side(move |direction| {
        shared
            .borrow()
            .side_deck(&weak.upgrade().unwrap(), direction);
    });
    (ui, state)
}

/// The control with this accessible label, not the text beside it.
fn control(ui: &AppWindow, label: &str) -> ElementHandle {
    ElementHandle::find_by_accessible_label(ui, label)
        // Buttons report whether they are enabled, and choices report a value.
        .find(|element| {
            element.accessible_enabled().is_some() || element.accessible_value().is_some()
        })
        .unwrap_or_else(|| panic!("no control labelled {label}"))
}

#[test]
#[serial]
fn deck_groups_commands_in_two_columns_and_arrows_follow_them() {
    let (ui, state) = settings_harness(1280., 850.);
    state.borrow_mut().open(&ui, fixture("blank.pdf"));
    wait(&mut state.borrow_mut(), &ui, |_, u| u.get_ready());
    ui.invoke_action("command-deck".into());
    let rows = || ui.get_deck_rows().iter().collect::<Vec<_>>();
    let label = || {
        ui.get_deck_rows()
            .row_data(ui.get_deck_index() as usize)
            .unwrap()
            .label
            .to_string()
    };
    let headings: Vec<_> = rows()
        .iter()
        .filter(|row| !row.group.is_empty())
        .map(|row| (row.group.to_string(), row.column))
        .collect();
    assert_eq!(
        headings,
        [("File", 0), ("Edit", 0), ("Go to", 1), ("View", 1)]
            .map(|(group, column)| (group.to_string(), column))
    );
    assert_eq!(rows().len(), 24, "settings stay out until typed for");
    crate::capture::snapshot(&ui, "deck-two-columns").unwrap();
    // With room for all of it, nothing is left below the fold.
    let row = control(&ui, "Facing pages");
    let footer = "Arrow keys to choose \u{b7} Enter to run \u{b7} Esc to close";
    let footer = ElementHandle::find_by_accessible_label(&ui, footer)
        .next()
        .unwrap();
    let bottom = row.absolute_position().y + row.size().height;
    assert!(
        bottom <= footer.absolute_position().y,
        "the last row is cut off"
    );

    assert_eq!(label(), "Open PDF");
    for expected in ["Save", "Save as copy", "Print", "Close document"] {
        press_key(&ui, Key::DownArrow.into());
        assert_eq!(label(), expected);
    }
    // Undo, Redo and Highlight selection cannot run on an untouched page.
    press_key(&ui, Key::DownArrow.into());
    assert_eq!(label(), "Add note");

    let top = rows()[ui.get_deck_index() as usize].top;
    press_key(&ui, Key::RightArrow.into());
    let right = rows()[ui.get_deck_index() as usize].clone();
    assert_eq!(right.column, 1);
    assert!((right.top - top).abs() <= 32., "{} beside {top}", right.top);
    press_key(&ui, Key::LeftArrow.into());
    assert_eq!(label(), "Add note");

    // Typing gives one list, and the arrows go back to editing the text.
    press_key(&ui, "z".into());
    press_key(&ui, "o".into());
    let found = rows();
    assert!(
        found
            .iter()
            .all(|row| row.column < 0 && row.group.is_empty())
    );
    assert_eq!(label(), "Zoom in");
    press_key(&ui, Key::LeftArrow.into());
    press_key(&ui, "o".into());
    assert_eq!(ui.get_deck_query(), "zoo");
    press_key(&ui, Key::Escape.into());

    ui.window().dispatch_event(WindowEvent::Resized {
        size: slint::LogicalSize::new(680., 480.),
    });
    ui.invoke_action("command-deck".into());
    assert!(rows().iter().all(|row| row.column < 0));
    assert_eq!(rows().iter().filter(|row| !row.group.is_empty()).count(), 4);
    crate::capture::snapshot(&ui, "deck-one-column").unwrap();
}

#[test]
#[serial]
fn settings_hold_behaviour_and_the_deck_opens_them_at_a_row() {
    let (ui, state) = settings_harness(680., 480.);
    for (query, label, row) in [
        ("animations", "Animations", 2),
        ("dark", "Dark or light mode", 0),
        ("agent", "Agent control", 6),
    ] {
        ui.invoke_action("command-deck".into());
        state.borrow_mut().update_deck(&ui, query);
        let first = ui.get_deck_rows().row_data(0).unwrap();
        assert_eq!(first.label, label);
        assert_eq!(first.detail, "Settings");
        assert!(state.borrow_mut().accept_deck(&ui, 0).is_none());
        assert!(ui.get_settings_visible() && !ui.get_deck_visible());
        assert_eq!(ui.get_settings_focus(), row);
        press_key(&ui, Key::Escape.into());
        assert!(!ui.get_settings_visible());
        assert!(ui.get_help_title().is_empty());
    }

    ui.invoke_settings_requested(0);
    ui.invoke_action("command-deck".into());
    assert!(!ui.get_deck_visible(), "Settings block background actions");
    ui.set_reduced_motion(false);
    assert!(ui.get_step_motion());
    ui.set_motion_mode(1);
    assert!(!ui.get_step_motion());
    ui.set_motion_mode(2);
    assert!(!ui.get_step_motion());
    ui.set_motion_mode(0);
    assert!(ui.get_step_motion());
    ui.set_reduced_motion(true);
    assert!(!ui.get_step_motion());

    ui.window().dispatch_event(WindowEvent::Resized {
        size: slint::LogicalSize::new(1280., 900.),
    });
    slint::platform::update_timers_and_animations();
    // Recent files can be turned off and on without leaving the screen.
    let recents = ui.get_recents_enabled();
    control(&ui, "Remember recent files").invoke_accessible_default_action();
    assert_eq!(ui.get_recents_enabled(), !recents);
    assert!(ui.get_settings_visible());
    control(&ui, "High contrast").invoke_accessible_default_action();
    assert!(ui.get_high_contrast());
    control(&ui, "Show keyboard shortcuts").invoke_accessible_default_action();
    assert!(!ui.get_settings_visible());
    assert_eq!(ui.get_help_title(), "Keyboard shortcuts");
}

#[test]
#[serial]
fn asking_for_settings_again_keeps_the_way_back_to_the_gear() {
    let (ui, _state) = settings_harness(1280., 850.);
    let gear = || control(&ui, "Settings").invoke_accessible_default_action();
    gear();
    // A screen reader can still reach the gear behind the screen.
    gear();
    assert!(ui.get_settings_visible());
    press_key(&ui, Key::Escape.into());
    assert!(!ui.get_settings_visible());
    press_key(&ui, Key::Return.into());
    assert!(ui.get_settings_visible(), "focus must be back on the gear");
}

#[test]
#[serial]
fn shift_tab_stays_in_settings_however_it_arrives() {
    let (ui, _state) = settings_harness(1280., 850.);
    control(&ui, "Settings").invoke_accessible_default_action();
    ui.window().dispatch_event(WindowEvent::KeyPressed {
        text: Key::Shift.into(),
    });
    press_key(&ui, Key::Tab.into());
    ui.window().dispatch_event(WindowEvent::KeyReleased {
        text: Key::Shift.into(),
    });
    // Back from the first row is Close.
    press_key(&ui, Key::Return.into());
    assert!(!ui.get_settings_visible());
}

#[test]
#[serial]
fn the_gear_closes_an_open_deck() {
    let (ui, _state) = settings_harness(1280., 850.);
    ui.invoke_action("command-deck".into());
    assert!(ui.get_deck_visible());
    control(&ui, "Settings").invoke_accessible_default_action();
    assert!(ui.get_settings_visible() && !ui.get_deck_visible());
}

#[test]
#[serial]
fn the_gear_behind_settings_keeps_the_way_back_to_find() {
    let (ui, state) = settings_harness(1280., 850.);
    state
        .borrow_mut()
        .open(&ui, fixture("interactive-merge.pdf"));
    wait(&mut state.borrow_mut(), &ui, |_, u| u.get_ready());
    ui.invoke_action("find".into());
    press_key(&ui, "a".into());
    ui.invoke_action("command-deck".into());
    state.borrow_mut().update_deck(&ui, "dark");
    assert!(state.borrow_mut().accept_deck(&ui, 0).is_none());
    assert!(ui.get_settings_visible());
    control(&ui, "Settings").invoke_accessible_default_action();
    press_key(&ui, Key::Escape.into());
    press_key(&ui, "b".into());
    assert_eq!(ui.get_search_query(), "ab");
}

#[test]
#[serial]
fn a_settings_result_stays_put_while_a_message_is_showing() {
    let (ui, state) = settings_harness(1280., 850.);
    ui.invoke_action("command-deck".into());
    state.borrow_mut().update_deck(&ui, "dark");
    ui.set_help_title("Keyboard shortcuts".into());
    assert!(state.borrow_mut().accept_deck(&ui, 0).is_none());
    assert!(ui.get_deck_visible() && !ui.get_settings_visible());
}

#[test]
#[serial]
fn settings_results_are_off_while_a_message_is_showing() {
    let (ui, state) = settings_harness(1280., 850.);
    ui.invoke_action("command-deck".into());
    ui.set_help_title("Keyboard shortcuts".into());
    state.borrow_mut().update_deck(&ui, "dark");
    let row = ui.get_deck_rows().row_data(0).unwrap();
    assert_eq!(row.label, "Dark or light mode");
    assert!(!row.available);
    assert_eq!(row.detail, "Close the message first");
}

#[test]
#[serial]
fn opening_settings_closes_the_highlight_options() {
    let (ui, state) = settings_harness(1280., 850.);
    state.borrow_mut().open(&ui, fixture("blank.pdf"));
    wait(&mut state.borrow_mut(), &ui, |_, u| u.get_ready());
    ui.invoke_toggle_highlight_options();
    assert!(ui.get_highlight_options_visible());
    // A screen reader can reach the gear past the popover.
    control(&ui, "Settings").invoke_accessible_default_action();
    assert!(ui.get_settings_visible());
    assert!(!ui.get_highlight_options_visible());
}

#[test]
#[serial]
fn arrows_follow_the_columns_when_only_spaces_are_typed() {
    let (ui, _state) = settings_harness(1280., 850.);
    ui.invoke_action("command-deck".into());
    press_key(&ui, " ".into());
    let column = || {
        ui.get_deck_rows()
            .row_data(ui.get_deck_index() as usize)
            .unwrap()
            .column
    };
    assert_eq!(column(), 0);
    press_key(&ui, Key::RightArrow.into());
    // With no document nothing on the right can run, so the text must not
    // take the key either.
    press_key(&ui, Key::LeftArrow.into());
    press_key(&ui, "x".into());
    assert_eq!(ui.get_deck_query(), " x");
}

#[test]
#[serial]
fn settings_rows_stay_in_view_and_tab_wraps_at_minimum_size() {
    let (ui, _state) = settings_harness(680., 480.);
    ui.set_reduced_motion(false);
    let in_view = |label: &str| {
        slint::platform::update_timers_and_animations();
        let element = control(&ui, label);
        let (top, size) = (element.absolute_position().y, element.size().height);
        assert!(
            top >= 40. && top + size <= 440.,
            "{label} must be inside the panel: {top} + {size}"
        );
    };
    let labels = [
        "Dark mode",
        "High contrast",
        "Animations",
        "Remember recent files",
        "Clear form detection cache",
        "Local agent access",
        "Show keyboard shortcuts",
        "Show About PDFree",
    ];
    for high_contrast in [false, true] {
        ui.set_high_contrast(high_contrast);
        control(&ui, "Settings").invoke_accessible_default_action();
        assert!(ui.get_settings_visible());
        let cache = ui.get_form_text().clear_cache.to_string();
        for (step, label) in labels.iter().enumerate() {
            if step > 0 {
                press_key(&ui, Key::Tab.into());
            }
            in_view(if label.starts_with("Clear") {
                &cache
            } else {
                label
            });
        }
        crate::capture::snapshot(&ui, &format!("settings-{high_contrast}")).unwrap();
        // Past the last row: Close, then back to the first.
        press_key(&ui, Key::Tab.into());
        press_key(&ui, Key::Tab.into());
        let dark = ui.get_dark_mode();
        press_key(&ui, Key::Return.into());
        assert_eq!(ui.get_dark_mode(), !dark);
        // And backwards from the first row to Close.
        press_key(&ui, Key::Backtab.into());
        press_key(&ui, Key::Return.into());
        assert!(!ui.get_settings_visible());
    }
}

#[test]
#[serial]
fn agent_control_setting_is_chosen_from_the_deck() {
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(TestPlatform {
        window,
        clipboard: Rc::new(RefCell::new(String::new())),
    }))
    .unwrap();
    let ui = AppWindow::new().unwrap();
    ui.window().set_size(slint::LogicalSize::new(680., 480.));
    ui.show().unwrap();
    let folder = std::env::temp_dir().join(format!("pdfree-agent-choice-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    let file = folder.join("agent-control");
    let saved = || crate::agent_ipc::saved_mode(Some(&file));
    let full = Some(crate::agent_ipc::IpcMode::Full);
    let mut state = State::new(Trace::new(Instant::now(), None).unwrap(), false);
    state.agent_control_file = Some(file.clone());

    state.action(&ui, "command-deck");
    state.update_deck(&ui, "agent control");
    assert!(state.accept_deck(&ui, 0).is_none());
    assert!(ui.get_settings_visible());
    assert_eq!(ui.get_settings_focus(), 6);
    assert_eq!(ui.get_agent_control_mode(), 0);
    state.choose_agent_control(&ui, 3);
    assert_eq!((saved(), ui.get_agent_control_mode()), (full, 3));

    // Another window turns it off, then on, while this panel is open.
    crate::agent_ipc::save_mode(Some(&file), None).unwrap();
    state.show_agent_control(&ui);
    assert_eq!(ui.get_agent_control_mode(), 0);
    crate::agent_ipc::save_mode(Some(&file), full).unwrap();
    state.show_agent_control(&ui);
    assert_eq!(ui.get_agent_control_mode(), 3);
    assert!(!ui.get_agent_control_unsaved());

    // A choice that cannot be saved leaves the saved one shown. A folder where
    // the draft goes stops the write while the file stays readable.
    let draft = file.with_extension(format!("{}.tmp", std::process::id()));
    std::fs::create_dir(&draft).unwrap();
    state.choose_agent_control(&ui, 2);
    assert!(ui.get_agent_control_unsaved());
    assert_eq!((saved(), ui.get_agent_control_mode()), (full, 3));
    std::fs::remove_dir(&draft).unwrap();
    state.choose_agent_control(&ui, 0);
    assert!(!ui.get_agent_control_unsaved());
    assert_eq!(saved(), None);

    press_key(&ui, Key::Escape.into());
    assert!(!ui.get_settings_visible());
    std::fs::remove_dir_all(&folder).unwrap();
}

#[test]
#[serial]
fn stepped_zoom_commits_before_preview_and_cancels_without_queueing() {
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(TestPlatform {
        window,
        clipboard: Rc::new(RefCell::new(String::new())),
    }))
    .unwrap();
    let ui = AppWindow::new().unwrap();
    ui.window().set_size(slint::LogicalSize::new(1180., 850.));
    ui.show().unwrap();
    ui.set_reduced_motion(false);
    let mut state = State::new(Trace::new(Instant::now(), None).unwrap(), false);
    state.open(&ui, fixture("thousand.pdf"));
    wait(&mut state, &ui, |state, ui| {
        ui.get_ready()
            && motion::ZoomSnapshot::capture(ui, &state.viewport.layout, 0, ui.get_document_width())
                .is_some()
    });
    let before = state.viewport.zoom;
    let generation = state.viewport.generation;
    state.action(&ui, "zoom-in");
    assert_eq!(state.viewport.zoom, before * 1.25);
    assert_eq!(ui.get_zoom_percent(), (before * 125.).round() as i32);
    assert!(state.viewport.generation > generation);
    assert!(ui.get_zoom_preview_active());
    assert!((1..=24).contains(&ui.get_zoom_preview_tiles().row_count()));
    wait(&mut state, &ui, |state, ui| {
        motion::ZoomSnapshot::capture(ui, &state.viewport.layout, 0, ui.get_document_width())
            .is_some()
    });
    state.action(&ui, "zoom-out");
    assert!((state.viewport.zoom - before).abs() < 0.001);
    assert!(
        !ui.get_zoom_preview_active(),
        "zoom-out must not paint a clipped snapshot over newly revealed areas"
    );

    wait(&mut state, &ui, |state, ui| {
        motion::ZoomSnapshot::capture(ui, &state.viewport.layout, 0, ui.get_document_width())
            .is_some()
    });
    let real_tiles = ui.get_tiles();
    let tile = real_tiles.row_data(0).unwrap();
    ui.set_tiles(ModelRc::new(VecModel::from(vec![tile; 25])));
    assert!(
        motion::ZoomSnapshot::capture(&ui, &state.viewport.layout, 0, ui.get_document_width())
            .is_none()
    );
    ui.set_tiles(real_tiles);
    state.action(&ui, "zoom-in");
    assert!(ui.get_zoom_preview_active());
    state.reader_pointer(&ui, 30., 30., 0);
    assert!(!ui.get_zoom_preview_active());
    assert_eq!(ui.get_zoom_preview_tiles().row_count(), 0);

    state.reader_pointer(&ui, 0., 0., 3);
    ui.set_motion_mode(1);
    state.action(&ui, "zoom-out");
    assert!(!ui.get_zoom_preview_active());
    ui.set_motion_mode(0);
    wait(&mut state, &ui, |state, ui| {
        motion::ZoomSnapshot::capture(ui, &state.viewport.layout, 0, ui.get_document_width())
            .is_some()
    });
    state.action(&ui, "zoom-in");
    assert!(ui.get_zoom_preview_active());
    state.unload(&ui);
    assert!(!ui.get_zoom_preview_active());
    assert_eq!(ui.get_zoom_preview_tiles().row_count(), 0);
}

#[test]
#[serial]
fn scroll_refresh_reuses_layout_and_keeps_visible_tiles_current() {
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(TestPlatform {
        window,
        clipboard: Rc::new(RefCell::new(String::new())),
    }))
    .unwrap();
    let ui = AppWindow::new().unwrap();
    let mut viewport = crate::app::ViewportManager::new();
    viewport.sizes = vec![viewer_core::PageSize::new(612., 792.); 1_000];
    let mut view = viewer_core::Viewport {
        width: 1180.,
        height: 850.,
        scroll_x: 0.,
        scroll_y: 0.,
        zoom: 1.,
        dpi: 1.,
    };
    assert!(viewport.refresh_layout(&ui, &view));
    let allocation = viewport.layout.pages.as_ptr();
    let generation = viewport.generation;

    view.scroll_y = viewport.layout.pages[742].y;
    assert!(viewport.refresh_layout(&ui, &view));
    assert_eq!(viewport.layout.pages.as_ptr(), allocation);
    assert_eq!(viewport.generation, generation);
    assert_eq!(*viewport.layout.visible_pages(view).start(), 742);
    assert!(
        viewport
            .layout
            .requests(1, viewport.generation, view, 0)
            .iter()
            .any(|request| request.key.page == 742 && request.generation == generation)
    );
    assert!(!viewport.refresh_layout(&ui, &view));

    viewport.sizes[742] = viewer_core::PageSize::new(612., 900.);
    viewport.dirty = true;
    assert!(viewport.refresh_layout(&ui, &view));
    assert_eq!(viewport.generation, generation);
    assert_eq!(viewport.layout.pages[742].height, 1200.);

    view.width += 20.;
    assert!(viewport.refresh_layout(&ui, &view));
    assert_eq!(viewport.generation, generation);

    view.dpi = 1.25;
    assert!(viewport.refresh_layout(&ui, &view));
    assert_eq!(viewport.generation, generation);

    viewport.zoom = 1.25;
    view.zoom = 1.25;
    assert!(viewport.refresh_layout(&ui, &view));
    assert!(viewport.generation > generation);
}

#[test]
#[serial]
fn forms_drawing_filling_and_type_conversion_use_native_history() {
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(TestPlatform {
        window: window.clone(),
        clipboard: Rc::new(RefCell::new(String::new())),
    }))
    .unwrap();
    let ui = new_window().unwrap();
    ui.window().set_size(slint::LogicalSize::new(1180., 850.));
    ui.show().unwrap();
    let state = Rc::new(RefCell::new(State::new(
        Trace::new(Instant::now(), None).unwrap(),
        false,
    )));
    let callback = state.clone();
    let weak = ui.as_weak();
    ui.on_action(move |a| {
        callback
            .borrow_mut()
            .action(&weak.upgrade().unwrap(), a.as_str())
    });
    let callback = state.clone();
    let weak = ui.as_weak();
    ui.on_reader_pointer(move |x, y, phase| {
        callback
            .borrow_mut()
            .reader_pointer(&weak.upgrade().unwrap(), x, y, phase)
    });
    let callback = state.clone();
    let weak = ui.as_weak();
    ui.on_form_select(move |i| {
        callback
            .borrow_mut()
            .form_select(&weak.upgrade().unwrap(), i)
    });
    let callback = state.clone();
    let weak = ui.as_weak();
    ui.on_form_hit(move |x, y| {
        callback
            .borrow_mut()
            .form_hit(&weak.upgrade().unwrap(), x, y)
    });
    let callback = state.clone();
    let weak = ui.as_weak();
    ui.on_form_field_at(move |x, y| {
        callback
            .borrow()
            .form_field_at(&weak.upgrade().unwrap(), x, y)
    });
    let callback = state.clone();
    let weak = ui.as_weak();
    ui.on_form_drag(move |i, x, y, phase, resize| {
        callback
            .borrow_mut()
            .form_drag(&weak.upgrade().unwrap(), i, x, y, phase, resize)
    });
    let callback = state.clone();
    let weak = ui.as_weak();
    ui.on_signature_pointer(move |x, y, phase| {
        callback
            .borrow_mut()
            .signature_pointer(&weak.upgrade().unwrap(), x, y, phase)
    });
    state.borrow_mut().open(&ui, fixture("blank.pdf"));
    wait(&mut state.borrow_mut(), &ui, |_, u| u.get_ready());
    ui.invoke_action("form-prepare".into());
    state.borrow_mut().tick(&ui);
    ui.set_form_label("Drawn".into());
    // Draw through the real viewport's pointer callbacks, at 150% device scale.
    ui.window()
        .dispatch_event(WindowEvent::ScaleFactorChanged { scale_factor: 1.5 });
    ui.window().set_size(slint::LogicalSize::new(1180., 850.));
    state.borrow_mut().tick(&ui);
    // Resolve the form sidebar and DPI layout before converting window points.
    let mut buffer = vec![slint::Rgb8Pixel::default(); 1770 * 1275];
    window.draw_if_needed(|r| {
        r.render(&mut buffer, 1770);
    });
    state.borrow_mut().tick(&ui);
    window.draw_if_needed(|r| {
        r.render(&mut buffer, 1770);
    });
    let p = state.borrow().viewport.layout.pages[0];
    let scale = state.borrow().viewport.zoom * 96. / 72.;
    let offset_x = ui.get_view_x();
    let offset_y = ui.get_view_y();
    let point = |x: f32, y: f32| {
        slint::LogicalPosition::new(
            offset_x + p.x + x * scale + ui.get_scroll_x(),
            offset_y + p.y + y * scale + ui.get_scroll_y(),
        )
    };
    let mut buffer = vec![slint::Rgb8Pixel::default(); 1770 * 1275];
    window.draw_if_needed(|r| {
        r.render(&mut buffer, 1770);
    });
    ui.window().dispatch_event(WindowEvent::PointerPressed {
        position: point(40., 40.),
        button: PointerEventButton::Left,
    });
    ui.window().dispatch_event(WindowEvent::PointerMoved {
        position: point(240., 66.),
    });
    ui.window().dispatch_event(WindowEvent::PointerReleased {
        position: point(240., 66.),
        button: PointerEventButton::Left,
    });
    wait(&mut state.borrow_mut(), &ui, |s, u| {
        !u.get_file_busy() && s.forms.records.values().flatten().count() == 1
    });
    assert_eq!(
        state
            .borrow()
            .forms
            .records
            .values()
            .flatten()
            .next()
            .unwrap()
            .spec
            .name,
        "p1_drawn"
    );
    assert!(ui.get_dirty_document());
    // A newly drawn field must take the keyboard without another click.
    assert!(ui.get_form_selected());
    state.borrow_mut().tick(&ui);
    window.draw_if_needed(|r| {
        r.render(&mut buffer, 1770);
    });
    for c in "Drawn".chars() {
        press_key(&ui, c.to_string().into());
    }
    assert_eq!(ui.get_form_value(), "Drawn");
    ui.invoke_form_select(0);
    ui.set_form_value("2028-02-29".into());
    ui.invoke_action("form-commit".into());
    wait(&mut state.borrow_mut(), &ui, |s, u| {
        !u.get_file_busy()
            && s.forms
                .records
                .values()
                .flatten()
                .any(|f| f.value.text() == "2028-02-29")
    });
    ui.invoke_form_select(0);
    ui.set_form_kind(2);
    ui.invoke_action("form-properties".into());
    wait(&mut state.borrow_mut(), &ui, |s, u| {
        !u.get_file_busy()
            && s.forms
                .records
                .values()
                .flatten()
                .any(|f| f.spec.kind == viewer_core::FieldKind::Date)
    });
    ui.invoke_action("undo".into());
    wait(&mut state.borrow_mut(), &ui, |s, u| {
        !u.get_file_busy()
            && s.forms
                .records
                .values()
                .flatten()
                .any(|f| f.spec.kind == viewer_core::FieldKind::Text)
    });
    ui.invoke_form_select(0);
    ui.set_form_value("2030-01-01".into());
    ui.set_form_kind(2);
    ui.invoke_action("form-properties".into());
    wait(&mut state.borrow_mut(), &ui, |s, u| {
        !u.get_file_busy()
            && s.forms.records.values().flatten().any(|f| {
                f.spec.kind == viewer_core::FieldKind::Date && f.value.text() == "2030-01-01"
            })
    });
    ui.invoke_action("undo".into());
    wait(&mut state.borrow_mut(), &ui, |s, u| {
        !u.get_file_busy()
            && s.forms
                .records
                .values()
                .flatten()
                .any(|f| f.spec.kind == viewer_core::FieldKind::Text)
    });
    ui.invoke_form_select(0);
    let before = state
        .borrow()
        .forms
        .records
        .values()
        .flatten()
        .next()
        .unwrap()
        .spec
        .rect;
    ui.invoke_form_drag(0, 100., 100., 0, true);
    ui.invoke_form_drag(0, 140., 120., 1, true);
    assert!(ui.get_form_draft_visible());
    ui.invoke_form_drag(0, 140., 120., 2, true);
    wait(&mut state.borrow_mut(), &ui, |s, u| {
        !u.get_file_busy()
            && s.forms
                .records
                .values()
                .flatten()
                .next()
                .is_some_and(|f| f.spec.rect.right > before.right)
    });
    // Tab leaves a text draft as one history operation, then selects the next field.
    ui.invoke_action("form-duplicate".into());
    wait(&mut state.borrow_mut(), &ui, |s, u| {
        !u.get_file_busy() && s.forms.records.values().flatten().count() == 2
    });
    assert!(
        state
            .borrow()
            .forms
            .records
            .values()
            .flatten()
            .any(|f| f.spec.name == "p1_drawn_2"),
        "a duplicate gets a clear unique name"
    );
    ui.invoke_action("form-fill".into());
    ui.invoke_form_select(0);
    state.borrow_mut().tick(&ui);
    window.draw_if_needed(|r| {
        r.render(&mut buffer, 1770);
    });
    for _ in 0..8 {
        press_key(&ui, Key::Backspace.into());
    }
    assert_eq!(ui.get_form_value(), "", "backspace must clear the draft");
    for c in "Typed through fill mode".chars() {
        press_key(&ui, c.to_string().into());
    }
    assert_eq!(
        ui.get_form_value(),
        "Typed through fill mode",
        "keystrokes must reach the inline editor"
    );
    ui.invoke_focus_document();
    press_key(&ui, Key::Tab.into());
    wait(&mut state.borrow_mut(), &ui, |s, u| {
        !u.get_file_busy()
            && s.forms
                .records
                .values()
                .flatten()
                .any(|f| f.value.text() == "Typed through fill mode")
    });
    ui.invoke_action("form-review".into());
    ui.invoke_action("form-fill".into());
    ui.invoke_form_select(0);
    let first = ui.get_form_name();
    ui.invoke_action("form-next".into());
    wait(&mut state.borrow_mut(), &ui, |_, u| {
        u.get_form_name() != first
    });
    // Scrolling may evict all visible pages while a text draft is selected.
    ui.invoke_form_select(0);
    ui.set_form_value("Draft survives scrolling".into());
    state.borrow_mut().form_refresh(&ui, &[]);
    ui.invoke_action("form-commit".into());
    wait(&mut state.borrow_mut(), &ui, |s, u| {
        !u.get_file_busy()
            && s.forms
                .records
                .values()
                .flatten()
                .any(|f| f.value.text() == "Draft survives scrolling")
    });
    wait(&mut state.borrow_mut(), &ui, |_, u| {
        u.get_tiles().row_count() > 0
    });
    crate::capture::snapshot(&ui, "forms-fill").unwrap();
    // Visual capture uses the same callbacks as the signature canvas.
    ui.invoke_action("form-prepare".into());
    ui.set_form_kind(8);
    ui.set_form_label("Signature".into());
    ui.invoke_action("form-new".into());
    let p = state.borrow().viewport.layout.pages[0];
    let scale = state.borrow().viewport.zoom * 96. / 72.;
    ui.invoke_reader_pointer(p.x + 40. * scale, p.y + 160. * scale, 0);
    ui.invoke_reader_pointer(p.x + 260. * scale, p.y + 205. * scale, 2);
    wait(&mut state.borrow_mut(), &ui, |s, u| {
        !u.get_file_busy() && s.forms.records.values().flatten().count() == 3
    });
    let index = state
        .borrow()
        .forms
        .records
        .values()
        .flatten()
        .position(|f| f.spec.kind == viewer_core::FieldKind::VisualSignature)
        .unwrap();
    ui.invoke_form_select(index as i32);
    ui.invoke_action("form-sign-type".into());
    ui.set_signature_text("東京".into());
    ui.invoke_action("form-sign-apply".into());
    wait(&mut state.borrow_mut(), &ui, |_, u| {
        !u.get_file_busy() && u.get_signature_status().contains("font")
    });
    assert!(ui.get_signature_visible());
    assert_eq!(ui.get_signature_text(), "東京");
    ui.invoke_action("form-sign-cancel".into());
    ui.invoke_action("form-sign-draw".into());
    assert!(ui.get_signature_visible());
    ui.invoke_signature_pointer(0.05, 0.75, 0);
    ui.invoke_signature_pointer(0.25, 0.2, 1);
    ui.invoke_signature_pointer(0.6, 0.6, 1);
    ui.invoke_signature_pointer(0.85, 0.3, 2);
    wait(&mut state.borrow_mut(), &ui, |_, u| {
        u.get_tiles().row_count() > 0
    });
    crate::capture::snapshot(&ui, "forms-signature-capture").unwrap();
    ui.invoke_action("form-sign-apply".into());
    wait(&mut state.borrow_mut(), &ui, |s, u| {
        !u.get_file_busy()
            && s.forms.records.values().flatten().any(|f| {
                f.spec.kind == viewer_core::FieldKind::VisualSignature && !f.value.is_empty()
            })
    });
    // New radio members reselect by their generated export/widget identity.
    for (index, top) in [(0, 260.), (1, 300.)] {
        ui.set_form_kind(5);
        ui.set_form_group("choices".into());
        ui.set_form_label(format!("Choice {}", index + 1).into());
        ui.invoke_action("form-new".into());
        let p = state.borrow().viewport.layout.pages[0];
        let scale = state.borrow().viewport.zoom * 96. / 72.;
        ui.invoke_reader_pointer(p.x + 40. * scale, p.y + top * scale, 0);
        ui.invoke_reader_pointer(p.x + 54. * scale, p.y + (top + 14.) * scale, 2);
        wait(&mut state.borrow_mut(), &ui, |s, u| {
            !u.get_file_busy() && s.forms.records.values().flatten().count() == 4 + index
        });
        assert!(ui.get_form_selected());
        assert_eq!(ui.get_form_value_kind(), 5);
    }
    let radios = state
        .borrow()
        .forms
        .records
        .values()
        .flatten()
        .enumerate()
        .filter(|(_, f)| f.spec.kind == viewer_core::FieldKind::Radio)
        .map(|(i, f)| (i, f.id))
        .collect::<Vec<_>>();
    ui.invoke_form_select(radios[1].0 as i32);
    ui.set_form_checked(true);
    ui.invoke_action("form-toggle".into());
    wait(&mut state.borrow_mut(), &ui, |_, u| {
        !u.get_file_busy()
            && u.get_form_selected()
            && u.get_form_surfaces()
                .iter()
                .any(|f| f.selected && f.index == radios[1].0 as i32)
    });
    let surfaces = ui.get_form_surfaces();
    assert!(
        surfaces
            .iter()
            .any(|f| f.selected && f.index == radios[1].0 as i32)
    );
    crate::capture::snapshot(&ui, "forms-prepare").unwrap();
    ui.window().set_size(slint::LogicalSize::new(680., 480.));
    state.borrow_mut().tick(&ui);
    crate::capture::snapshot(&ui, "forms-small").unwrap();
    // A reviewed name and type can be applied and confirmed in one action.
    for field in state.borrow_mut().forms.records.values_mut().flatten() {
        field.spec.review = true;
    }
    ui.invoke_form_select(0);
    ui.set_form_value("2030-01-01".into());
    // A normal apply changes the name but preserves the review mark.
    ui.set_form_label("Unconfirmed label".into());
    ui.invoke_action("form-properties".into());
    wait(&mut state.borrow_mut(), &ui, |s, u| {
        !u.get_file_busy()
            && s.forms
                .records
                .values()
                .flatten()
                .any(|f| f.spec.label == "Unconfirmed label" && f.spec.review)
    });
    // Confirming the corrected name and type clears it in the same action.
    ui.invoke_form_select(0);
    ui.set_form_label("Reviewed label".into());
    ui.set_form_kind(2);
    ui.invoke_action("form-properties-confirm".into());
    wait(&mut state.borrow_mut(), &ui, |s, u| {
        !u.get_file_busy()
            && s.forms.records.values().flatten().any(|f| {
                f.spec.label == "Reviewed label"
                    && f.spec.kind == viewer_core::FieldKind::Date
                    && !f.spec.review
            })
    });
}

#[test]
#[serial]
fn invalid_form_drafts_do_not_resume_failed_close_or_open_requests() {
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(TestPlatform {
        window,
        clipboard: Rc::new(RefCell::new(String::new())),
    }))
    .unwrap();
    let ui = new_window().unwrap();
    ui.show().unwrap();
    let mut state = State::new(Trace::new(Instant::now(), None).unwrap(), false);
    state.open(&ui, fixture("office.pdf"));
    wait(&mut state, &ui, |_, u| u.get_ready());
    state.action(&ui, "form-prepare");
    state.submit_edit(
        &ui,
        pdf_engine::EditCommand::Form(viewer_core::FormEdit::Create(vec![
            viewer_core::FieldSpec {
                page: 0,
                name: "date".into(),
                label: "Date".into(),
                kind: viewer_core::FieldKind::Date,
                rect: viewer_core::TextRect {
                    left: 40.,
                    top: 40.,
                    right: 240.,
                    bottom: 66.,
                },
                required: false,
                read_only: false,
                options: vec![],
                group: String::new(),
                review: false,
                date_format: "YYYY-MM-DD".into(),
                number_format: "1,234.56".into(),
                currency: String::new(),
                decimals: 2,
            },
        ])),
    );
    wait(&mut state, &ui, |s, u| {
        !u.get_file_busy() && s.forms.records.values().flatten().count() == 1
    });
    state.form_select(&ui, 0);
    let document = state.document.document;
    ui.set_form_value("invalid date".into());
    assert!(state.form_before_close_kind(&ui, false));
    assert!(state.form_before_open(&ui, &fixture("office.pdf")));
    assert!(!ui.get_file_busy());
    ui.set_form_value("2030-01-01".into());
    state.action(&ui, "form-commit");
    wait(&mut state, &ui, |s, u| {
        !u.get_file_busy()
            && u.get_form_selected()
            && s.forms
                .records
                .values()
                .flatten()
                .any(|f| f.value.text() == "2030-01-01")
    });
    assert_eq!(state.document.document, document);
    assert!(!ui.get_pending_open());

    // Scroll away after the commit acknowledgement but before its form-page reply.
    ui.set_form_value("2031-01-01".into());
    assert!(!state.request_close_kind(&ui, true));
    assert!(ui.get_file_busy());
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let event = state.engine.events.recv_deadline(deadline).unwrap();
        if matches!(event, Event::Changed { .. }) {
            assert!(state.edit_event(&ui, &event));
            assert!(state.form_event(&ui, &event));
            break;
        }
    }
    state.navigate(&ui, 19);
    state.form_refresh(&ui, &[19]);
    wait(&mut state, &ui, |_, ui| ui.get_pending_open());
    assert!(ui.get_pending_unload());
}

#[test]
#[serial]
fn reopening_form_panel_keeps_current_page_and_selection_clear() {
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(TestPlatform {
        window,
        clipboard: Rc::new(RefCell::new(String::new())),
    }))
    .unwrap();
    let ui = AppWindow::new().unwrap();
    ui.show().unwrap();
    let mut state = State::new(Trace::new(Instant::now(), None).unwrap(), false);
    state.open(&ui, fixture("blank.pdf"));
    wait(&mut state, &ui, |_, u| u.get_ready());
    state.action(&ui, "form-prepare");
    state.submit_edit(
        &ui,
        pdf_engine::EditCommand::Form(viewer_core::FormEdit::Create(vec![
            viewer_core::FieldSpec {
                page: 0,
                name: "date".into(),
                label: "Date".into(),
                kind: viewer_core::FieldKind::Date,
                rect: viewer_core::TextRect {
                    left: 40.,
                    top: 40.,
                    right: 240.,
                    bottom: 66.,
                },
                required: false,
                read_only: false,
                options: vec![],
                group: String::new(),
                review: false,
                date_format: "YYYY-MM-DD".into(),
                number_format: "1,234.56".into(),
                currency: String::new(),
                decimals: 2,
            },
        ])),
    );
    wait(&mut state, &ui, |s, u| {
        !u.get_file_busy() && s.forms.records.values().flatten().count() == 1
    });
    state.form_select(&ui, 0);
    let document = state.document.document;
    ui.set_form_value("invalid date".into());
    assert!(state.form_before_close_kind(&ui, false));
    assert!(state.form_before_open(&ui, &fixture("office.pdf")));
    assert!(!ui.get_file_busy());
    ui.set_form_value("2030-01-01".into());
    state.action(&ui, "form-commit");
    wait(&mut state, &ui, |s, u| {
        !u.get_file_busy()
            && u.get_form_selected()
            && s.forms
                .records
                .values()
                .flatten()
                .any(|f| f.value.text() == "2030-01-01")
    });
    assert_eq!(state.document.document, document);
    assert!(!ui.get_pending_open());

    // Closing and reopening the panel must keep the page the reader moved
    // to. It must not select the old field again or pull the view back.
    state.open(&ui, fixture("office.pdf"));
    wait(&mut state, &ui, |_, u| u.get_ready());
    state.action(&ui, "form-prepare");
    state.submit_edit(
        &ui,
        pdf_engine::EditCommand::Form(viewer_core::FormEdit::Create(vec![
            viewer_core::FieldSpec {
                page: 0,
                name: "page_one".into(),
                label: "Page one".into(),
                kind: viewer_core::FieldKind::Text,
                rect: viewer_core::TextRect {
                    left: 40.,
                    top: 40.,
                    right: 240.,
                    bottom: 66.,
                },
                required: false,
                read_only: false,
                options: vec![],
                group: String::new(),
                review: false,
                date_format: "YYYY-MM-DD".into(),
                number_format: "1,234.56".into(),
                currency: String::new(),
                decimals: 2,
            },
        ])),
    );
    wait(&mut state, &ui, |s, u| {
        !u.get_file_busy() && s.forms.records.values().flatten().count() == 1
    });
    state.form_select(&ui, 0);
    assert!(ui.get_form_selected());
    state.action(&ui, "form-close");
    state.navigate(&ui, 4);
    state.tick(&ui);
    assert_eq!(state.viewport.current_page, 4);
    state.action(&ui, "form-fill");
    state.tick(&ui);
    assert!(
        !ui.get_form_selected(),
        "reopening Form selected the old field"
    );
    assert_eq!(
        state.viewport.current_page, 4,
        "reopening Form moved the reader away from the current page"
    );
}

#[test]
#[serial]
fn focused_form_field_does_not_pull_the_view_back_after_scrolling() {
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(TestPlatform {
        window: window.clone(),
        clipboard: Rc::new(RefCell::new(String::new())),
    }))
    .unwrap();
    let ui = new_window().unwrap();
    ui.window().set_size(slint::LogicalSize::new(1180., 850.));
    ui.show().unwrap();
    let state = Rc::new(RefCell::new(State::new(
        Trace::new(Instant::now(), None).unwrap(),
        false,
    )));
    state.borrow_mut().open(&ui, fixture("office.pdf"));
    wait(&mut state.borrow_mut(), &ui, |_, u| u.get_ready());
    state.borrow_mut().action(&ui, "form-prepare");
    state.borrow_mut().submit_edit(
        &ui,
        pdf_engine::EditCommand::Form(viewer_core::FormEdit::Create(vec![
            viewer_core::FieldSpec {
                page: 0,
                name: "scroll_draft".into(),
                label: "Scroll draft".into(),
                kind: viewer_core::FieldKind::Text,
                rect: viewer_core::TextRect {
                    left: 40.,
                    top: 40.,
                    right: 240.,
                    bottom: 66.,
                },
                required: false,
                read_only: false,
                options: vec![],
                group: String::new(),
                review: false,
                date_format: "YYYY-MM-DD".into(),
                number_format: "1,234.56".into(),
                currency: String::new(),
                decimals: 2,
            },
        ])),
    );
    wait(&mut state.borrow_mut(), &ui, |s, u| {
        !u.get_file_busy() && s.forms.records.values().flatten().count() == 1
    });
    state.borrow_mut().action(&ui, "form-fill");
    state.borrow_mut().form_select(&ui, 0);
    state.borrow_mut().tick(&ui);
    let mut buffer = vec![slint::Rgb8Pixel::default(); 1180 * 850];
    window.draw_if_needed(|r| {
        r.render(&mut buffer, 1180);
    });
    for c in "Scroll draft".chars() {
        press_key(&ui, c.to_string().into());
    }
    assert_eq!(
        ui.get_form_value(),
        "Scroll draft",
        "the field editor must have keyboard focus"
    );

    let start = ui.get_scroll_y();
    let position = slint::LogicalPosition::new(
        1180. - ui.get_view_width() / 2.,
        850. - 32. - ui.get_view_height() / 2.,
    );
    ui.window().dispatch_event(WindowEvent::PointerScrolled {
        position,
        delta_x: 0.,
        delta_y: -2600.,
    });
    state.borrow_mut().tick(&ui);
    window.draw_if_needed(|r| {
        r.render(&mut buffer, 1180);
    });
    let scrolled = ui.get_scroll_y();
    assert!(
        scrolled < start - 1000.,
        "the wheel must scroll the document: {start} -> {scrolled}"
    );
    // The wheel can commit and blur the field when its page leaves the view.
    // Focus is proven above by the exact draft value; this test checks the scroll.
    // Losing the editor focus commits the draft. The old inline editor then
    // took focus again after a model rebuild and scrolled back to its page.
    ui.invoke_focus_document();
    wait(&mut state.borrow_mut(), &ui, |s, u| {
        !u.get_file_busy()
            && s.forms
                .records
                .values()
                .flatten()
                .any(|f| f.value.text() == "Scroll draft")
    });
    settle_view(&state, &ui, &window, &mut buffer);
    let settled = ui.get_scroll_y();
    assert!(
        (settled - scrolled).abs() < 1.,
        "the view jumped after the form editor lost focus: {scrolled} -> {settled}"
    );
    eprintln!(
        "scroll position: start {start}px, after wheel {scrolled}px, after commit {settled}px"
    );
}

#[test]
#[serial]
fn a_selected_field_outside_the_single_page_layout_has_no_editor() {
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(TestPlatform {
        window: window.clone(),
        clipboard: Rc::new(RefCell::new(String::new())),
    }))
    .unwrap();
    let ui = new_window().unwrap();
    ui.window().set_size(slint::LogicalSize::new(1180., 850.));
    ui.show().unwrap();
    let mut state = State::new(Trace::new(Instant::now(), None).unwrap(), false);
    state.open(&ui, fixture("office.pdf"));
    wait(&mut state, &ui, |_, u| u.get_ready());
    state.action(&ui, "form-prepare");
    state.submit_edit(
        &ui,
        pdf_engine::EditCommand::Form(viewer_core::FormEdit::Create(vec![
            viewer_core::FieldSpec {
                page: 0,
                name: "single_view".into(),
                label: "Single view".into(),
                kind: viewer_core::FieldKind::Text,
                rect: viewer_core::TextRect {
                    left: 40.,
                    top: 40.,
                    right: 240.,
                    bottom: 66.,
                },
                required: false,
                read_only: false,
                options: vec![],
                group: String::new(),
                review: false,
                date_format: "YYYY-MM-DD".into(),
                number_format: "1,234.56".into(),
                currency: String::new(),
                decimals: 2,
            },
        ])),
    );
    wait(&mut state, &ui, |s, u| {
        !u.get_file_busy() && s.forms.records.values().flatten().count() == 1
    });
    state.action(&ui, "form-fill");
    state.form_select(&ui, 0);
    state.form_refresh(&ui, &[0]);
    assert!(
        ui.get_form_edit_index() >= 0 && ui.get_form_edit_w() > 0.,
        "the field editor must show on its own page"
    );

    // Single view holds one page. This field is on page 1, so it has no
    // editor geometry on page 2 and must not draw at the origin.
    state.action(&ui, "view-single");
    state.navigate(&ui, 1);
    state.form_refresh(&ui, &[1]);
    assert_eq!(
        ui.get_form_edit_index(),
        -1,
        "a field outside the layout must not keep an editor"
    );
    assert_eq!(ui.get_form_edit_w(), 0.);

    // Returning to its page shows the editor again.
    state.navigate(&ui, 0);
    state.form_refresh(&ui, &[0]);
    assert!(ui.get_form_edit_index() >= 0);
    assert!(ui.get_form_edit_w() > 0.);
}

#[test]
#[serial]
fn switching_text_fields_commits_the_old_draft_to_the_old_field() {
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(TestPlatform {
        window: window.clone(),
        clipboard: Rc::new(RefCell::new(String::new())),
    }))
    .unwrap();
    let ui = new_window().unwrap();
    ui.window().set_size(slint::LogicalSize::new(1180., 850.));
    ui.show().unwrap();
    let state = Rc::new(RefCell::new(State::new(
        Trace::new(Instant::now(), None).unwrap(),
        false,
    )));
    state.borrow_mut().open(&ui, fixture("office.pdf"));
    wait(&mut state.borrow_mut(), &ui, |_, u| u.get_ready());
    state.borrow_mut().action(&ui, "form-prepare");
    state.borrow_mut().submit_edit(
        &ui,
        pdf_engine::EditCommand::Form(viewer_core::FormEdit::Create(vec![
            viewer_core::FieldSpec {
                page: 0,
                name: "first".into(),
                label: "First".into(),
                kind: viewer_core::FieldKind::Text,
                rect: viewer_core::TextRect {
                    left: 40.,
                    top: 40.,
                    right: 240.,
                    bottom: 66.,
                },
                required: false,
                read_only: false,
                options: vec![],
                group: String::new(),
                review: false,
                date_format: "YYYY-MM-DD".into(),
                number_format: "1,234.56".into(),
                currency: String::new(),
                decimals: 2,
            },
            viewer_core::FieldSpec {
                page: 0,
                name: "second".into(),
                label: "Second".into(),
                kind: viewer_core::FieldKind::Text,
                rect: viewer_core::TextRect {
                    left: 40.,
                    top: 80.,
                    right: 240.,
                    bottom: 106.,
                },
                required: false,
                read_only: false,
                options: vec![],
                group: String::new(),
                review: false,
                date_format: "YYYY-MM-DD".into(),
                number_format: "1,234.56".into(),
                currency: String::new(),
                decimals: 2,
            },
        ])),
    );
    wait(&mut state.borrow_mut(), &ui, |s, u| {
        !u.get_file_busy() && s.forms.records.values().flatten().count() == 2
    });
    state.borrow_mut().action(&ui, "form-fill");
    state.borrow_mut().form_select(&ui, 0);
    state.borrow_mut().tick(&ui);
    let mut buffer = vec![slint::Rgb8Pixel::default(); 1180 * 850];
    window.draw_if_needed(|r| {
        r.render(&mut buffer, 1180);
    });
    for c in "First".chars() {
        press_key(&ui, c.to_string().into());
    }
    assert_eq!(ui.get_form_value(), "First");
    // Switching while the draft is still open must commit it to the old
    // field, not to the field that receives focus next.
    state.borrow_mut().form_select(&ui, 1);
    wait(&mut state.borrow_mut(), &ui, |_, u| {
        !u.get_file_busy() && u.get_form_name().as_str() == "second"
    });
    let state = state.borrow_mut();
    let fields = state.forms.records.values().flatten().collect::<Vec<_>>();
    let first = fields.iter().find(|f| f.spec.name == "first").unwrap();
    let second = fields.iter().find(|f| f.spec.name == "second").unwrap();
    assert_eq!(first.value.text(), "First");
    assert_eq!(second.value.text(), "");
}

#[test]
#[serial]
fn detect_fields_on_flat_printed_form_are_shown_and_fillable() {
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(TestPlatform {
        window: window.clone(),
        clipboard: Rc::new(RefCell::new(String::new())),
    }))
    .unwrap();
    let ui = new_window().unwrap();
    ui.window().set_size(slint::LogicalSize::new(1180., 850.));
    ui.show().unwrap();
    let state = Rc::new(RefCell::new(State::new(
        Trace::new(Instant::now(), None).unwrap(),
        false,
    )));
    let callback = state.clone();
    let weak = ui.as_weak();
    ui.on_action(move |a| {
        callback
            .borrow_mut()
            .action(&weak.upgrade().unwrap(), a.as_str())
    });
    let callback = state.clone();
    let weak = ui.as_weak();
    ui.on_form_select(move |i| {
        callback
            .borrow_mut()
            .form_select(&weak.upgrade().unwrap(), i)
    });
    let callback = state.clone();
    let weak = ui.as_weak();
    ui.on_form_hit(move |x, y| {
        callback
            .borrow_mut()
            .form_hit(&weak.upgrade().unwrap(), x, y)
    });
    let callback = state.clone();
    let weak = ui.as_weak();
    ui.on_form_field_at(move |x, y| {
        callback
            .borrow()
            .form_field_at(&weak.upgrade().unwrap(), x, y)
    });
    let callback = state.clone();
    let weak = ui.as_weak();
    ui.on_form_drag(move |i, x, y, phase, resize| {
        callback
            .borrow_mut()
            .form_drag(&weak.upgrade().unwrap(), i, x, y, phase, resize)
    });
    state.borrow_mut().open(&ui, fixture("flat-form.pdf"));
    wait(&mut state.borrow_mut(), &ui, |_, u| u.get_ready());
    assert_eq!(ui.get_current_page_number(), 1);
    // Opening Form on a page with no fields auto-detects that page.
    ui.invoke_action("form-fill".into());
    state.borrow_mut().tick(&ui);
    wait(&mut state.borrow_mut(), &ui, |s, u| {
        !u.get_file_busy()
            && !u.get_form_detecting()
            && s.forms.records.values().flatten().count() > 0
            && u.get_form_surfaces().row_count() > 0
    });
    let (count, labels, checks, editable) = {
        let state = state.borrow();
        let fields = state.forms.records.values().flatten().collect::<Vec<_>>();
        (
            fields.len(),
            fields
                .iter()
                .map(|f| f.spec.label.clone())
                .collect::<Vec<_>>(),
            fields
                .iter()
                .filter(|f| f.spec.kind == viewer_core::FieldKind::Checkbox)
                .count(),
            fields.iter().filter(|f| f.editable).count(),
        )
    };
    eprintln!("detected {count} fields ({checks} checkboxes, {editable} editable): {labels:?}");
    eprintln!("surfaces: {}", ui.get_form_surfaces().row_count());
    // The fixture prints eleven underscore blanks and two checkbox squares.
    assert!(count >= 9, "only {count} fields detected: {labels:?}");
    assert!(checks >= 2, "checkbox squares not detected: {labels:?}");
    assert_eq!(editable, count, "detected fields must be editable");
    // Every detected field is drawn on the page.
    assert_eq!(ui.get_form_surfaces().row_count(), count);
    for expected in ["Taken", "Zip"] {
        assert!(
            labels.iter().any(|l| l.contains(expected)),
            "missing a field labelled like {expected:?}: {labels:?}"
        );
    }
    // Labels stop at the previous blank on multi-field lines.
    for expected in ["Taken by", "DOB"] {
        assert!(
            labels.iter().any(|l| l == expected),
            "expected an exact {expected:?} label: {labels:?}"
        );
    }
    // Clicking a field on the page puts the keyboard in its inline editor:
    // real pointer events, real keystrokes, Tab commits without any Apply.
    let click_field = |ui: &AppWindow, window: &Rc<MinimalSoftwareWindow>, index: usize| {
        state.borrow_mut().tick(ui);
        let mut buffer = vec![slint::Rgb8Pixel::default(); 1180 * 850];
        window.draw_if_needed(|r| {
            r.render(&mut buffer, 1180);
        });
        let surface = ui.get_form_surfaces().row_data(index).unwrap();
        let position = slint::LogicalPosition::new(
            ui.get_view_x() + surface.x + surface.w / 2. + ui.get_scroll_x(),
            ui.get_view_y() + surface.y + surface.h / 2. + ui.get_scroll_y(),
        );
        ui.window().dispatch_event(WindowEvent::PointerPressed {
            position,
            button: PointerEventButton::Left,
        });
        ui.window().dispatch_event(WindowEvent::PointerReleased {
            position,
            button: PointerEventButton::Left,
        });
        state.borrow_mut().tick(ui);
        let mut buffer = vec![slint::Rgb8Pixel::default(); 1180 * 850];
        window.draw_if_needed(|r| {
            r.render(&mut buffer, 1180);
        });
    };
    let index = state
        .borrow()
        .forms
        .records
        .values()
        .flatten()
        .position(|f| f.spec.kind == viewer_core::FieldKind::Text && f.editable)
        .expect("a detected editable text field");
    let target_before = state
        .borrow()
        .forms
        .records
        .values()
        .flatten()
        .nth(index)
        .map(|f| (f.id, f.spec.rect))
        .unwrap();
    click_field(&ui, &window, index);
    assert!(ui.get_form_selected(), "clicking the field selects it");
    assert!(ui.get_form_editable());
    for c in "Jane Example".chars() {
        press_key(&ui, c.to_string().into());
    }
    assert_eq!(
        ui.get_form_value(),
        "Jane Example",
        "keystrokes must reach the inline editor"
    );
    press_key(&ui, Key::Tab.into());
    wait(&mut state.borrow_mut(), &ui, |s, u| {
        !u.get_file_busy()
            && s.forms
                .records
                .values()
                .flatten()
                .any(|f| f.value.text() == "Jane Example")
    });
    // Typing and tabbing away must never move the box.
    let after_tab = state
        .borrow()
        .forms
        .records
        .values()
        .flatten()
        .find(|f| f.id == target_before.0)
        .map(|f| f.spec.rect)
        .unwrap();
    assert_eq!(after_tab, target_before.1, "field moved after Tab commit");
    // A click that selects another field, with ordinary hand drift while
    // pressed, must not move either box.
    let (other_index, other_before) = state
        .borrow()
        .forms
        .records
        .values()
        .flatten()
        .enumerate()
        .find(|(_, f)| f.spec.label == "Taken by")
        .map(|(i, f)| (i, (f.id, f.spec.rect)))
        .unwrap();
    {
        state.borrow_mut().tick(&ui);
        let mut buffer = vec![slint::Rgb8Pixel::default(); 1180 * 850];
        window.draw_if_needed(|r| {
            r.render(&mut buffer, 1180);
        });
        let surface = ui.get_form_surfaces().row_data(other_index).unwrap();
        let position = slint::LogicalPosition::new(
            ui.get_view_x() + surface.x + surface.w / 2. + ui.get_scroll_x(),
            ui.get_view_y() + surface.y + surface.h / 2. + ui.get_scroll_y(),
        );
        ui.window().dispatch_event(WindowEvent::PointerPressed {
            position,
            button: PointerEventButton::Left,
        });
        ui.window().dispatch_event(WindowEvent::PointerMoved {
            position: slint::LogicalPosition::new(position.x + 7., position.y + 5.),
        });
        ui.window().dispatch_event(WindowEvent::PointerReleased {
            position: slint::LogicalPosition::new(position.x + 7., position.y + 5.),
            button: PointerEventButton::Left,
        });
        state.borrow_mut().tick(&ui);
    }
    wait(&mut state.borrow_mut(), &ui, |_, u| !u.get_file_busy());
    assert_eq!(
        ui.get_form_label(),
        "Taken by",
        "one click on another field must open that field after the draft commits"
    );
    let after_drift = state
        .borrow()
        .forms
        .records
        .values()
        .flatten()
        .find(|f| f.id == other_before.0)
        .map(|f| f.spec.rect)
        .unwrap();
    assert_eq!(
        after_drift, other_before.1,
        "selecting click with drift moved the field"
    );
    let first_after_drift = state
        .borrow()
        .forms
        .records
        .values()
        .flatten()
        .find(|f| f.id == target_before.0)
        .map(|f| f.spec.rect)
        .unwrap();
    assert_eq!(
        first_after_drift, target_before.1,
        "clicking another field moved the previous field"
    );
    // Tab walks every field in reading order (rows left-to-right),
    // whatever its review state.
    let date_index = state
        .borrow()
        .forms
        .records
        .values()
        .flatten()
        .position(|f| f.spec.label == "Date")
        .unwrap();
    ui.invoke_form_select(date_index as i32);
    let mut visited = vec![ui.get_form_label().to_string()];
    for _ in 0..5 {
        ui.invoke_action("form-next".into());
        visited.push(ui.get_form_label().to_string());
    }
    assert_eq!(
        visited,
        [
            "Date",
            "Taken by",
            "Customer Name",
            "DOB",
            "Address",
            "City"
        ],
        "Tab must follow reading order"
    );
    // Detection leaves the field Text, so the typed date is stored exactly.
    let dob_index = state
        .borrow()
        .forms
        .records
        .values()
        .flatten()
        .position(|f| f.spec.label == "DOB")
        .unwrap();
    ui.invoke_form_select(dob_index as i32);
    ui.set_form_value("11/24/1997".into());
    ui.invoke_action("form-commit".into());
    wait(&mut state.borrow_mut(), &ui, |s, u| {
        !u.get_file_busy()
            && s.forms
                .records
                .values()
                .flatten()
                .any(|f| f.spec.label == "DOB" && f.value.text() == "11/24/1997")
    });
    // The same text is not a change: it must not add an undo step.
    let revision = state.borrow().editor.revision;
    ui.set_form_value("11/24/1997".into());
    ui.invoke_action("form-commit".into());
    assert!(!ui.get_file_busy());
    assert_eq!(ui.get_form_value(), "11/24/1997");
    assert_eq!(
        state.borrow().editor.revision,
        revision,
        "a date variant of the stored value added an edit"
    );
    // Clicking a checkbox on the page toggles it directly.
    let check_index = state
        .borrow()
        .forms
        .records
        .values()
        .flatten()
        .position(|f| f.spec.kind == viewer_core::FieldKind::Checkbox && f.editable)
        .expect("a detected editable checkbox");
    click_field(&ui, &window, check_index);
    wait(&mut state.borrow_mut(), &ui, |s, u| {
        !u.get_file_busy()
            && s.forms.records.values().flatten().any(|f| {
                f.spec.kind == viewer_core::FieldKind::Checkbox
                    && !f.value.text().is_empty()
                    && f.value.text() != "Off"
            })
    });
    // Selecting a checkbox from the keyboard moves focus into its panel
    // control, so Space toggles it without another pointer event.
    click_field(&ui, &window, index);
    state.borrow_mut().form_select(&ui, check_index as i32);
    state.borrow_mut().tick(&ui);
    press_key(&ui, " ".into());
    wait(&mut state.borrow_mut(), &ui, |s, u| {
        !u.get_file_busy()
            && s.forms
                .records
                .values()
                .flatten()
                .any(|f| f.spec.kind == viewer_core::FieldKind::Checkbox && f.value.text() == "Off")
    });
    // Select All (context menu / Ctrl+A) selects this page's text.
    ui.invoke_action("select-all".into());
    wait(&mut state.borrow_mut(), &ui, |_, u| {
        u.get_selection_text().contains("Customer Name")
    });
    // Print writes a copy of the edited document and hands it to the OS
    // (recorded instead of printed under tests).
    ui.invoke_action("print".into());
    wait(&mut state.borrow_mut(), &ui, |s, u| {
        !u.get_file_busy() && !s.editor.printed.is_empty()
    });
    let first = state.borrow().editor.printed[0].clone();
    assert!(first.exists(), "print copy missing: {first:?}");
    assert!(
        ui.get_file_message()
            .contains("Sent to the default printer")
    );
    // Reopening resets the operation counter, so the leftover copy must not
    // collide with the next print's target name.
    state.borrow_mut().open(&ui, fixture("flat-form.pdf"));
    wait(&mut state.borrow_mut(), &ui, |_, u| u.get_ready());
    ui.invoke_action("print".into());
    wait(&mut state.borrow_mut(), &ui, |s, u| {
        !u.get_file_busy() && !s.editor.printed.is_empty()
    });
    let second = state.borrow().editor.printed[0].clone();
    assert!(second.exists(), "second print copy missing: {second:?}");
    assert_ne!(second, first, "print copies must not reuse leftover names");
    let _ = std::fs::remove_file(&first);
    let _ = std::fs::remove_file(&second);
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    {
        // The targets' Drop removes the private print directories; clearing
        // the state field here just releases them a little earlier.
        state.borrow_mut().editor.print_target = None;
    }
}

#[test]
#[serial]
fn detect_fields_on_operating_agreement_selected_pages_are_shown() {
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(TestPlatform {
        window: window.clone(),
        clipboard: Rc::new(RefCell::new(String::new())),
    }))
    .unwrap();
    let ui = new_window().unwrap();
    ui.window().set_size(slint::LogicalSize::new(1180., 850.));
    ui.show().unwrap();
    let state = Rc::new(RefCell::new(State::new(
        Trace::new(Instant::now(), None).unwrap(),
        false,
    )));
    let callback = state.clone();
    let weak = ui.as_weak();
    ui.on_action(move |a| {
        callback
            .borrow_mut()
            .action(&weak.upgrade().unwrap(), a.as_str())
    });
    state
        .borrow_mut()
        .open(&ui, fixture("operating-agreement.pdf"));
    wait(&mut state.borrow_mut(), &ui, |_, u| {
        u.get_ready() && u.get_page_count() == 7
    });
    // Open the field panel the way a user does, then select pages 1-7 in the
    // Detect fields scope. The document already has 51 widgets.
    ui.invoke_action("form-fill".into());
    wait(&mut state.borrow_mut(), &ui, |_, u| u.get_form_mode() == 1);
    ui.set_form_scan_scope(1);
    // Page 3 has no printed blanks, so this run proves the selected-page
    // scope reaches the engine instead of scanning the whole document.
    ui.set_form_scan_pages("3".into());
    ui.invoke_action("form-detect".into());
    wait(&mut state.borrow_mut(), &ui, |_, u| {
        !u.get_file_busy()
            && !u.get_form_detecting()
            && u.get_detection_status().starts_with("No new fields found")
    });
    // Now select all seven pages and detect the printed blanks.
    ui.set_form_scan_pages("1-7".into());
    ui.invoke_action("form-detect".into());
    wait(&mut state.borrow_mut(), &ui, |_, u| {
        !u.get_file_busy()
            && !u.get_form_detecting()
            && u.get_detection_status().starts_with("Created ")
    });
    assert!(
        ui.get_detection_status().starts_with("Created 14 fields"),
        "the selected page range must add the printed blanks: {}",
        ui.get_detection_status()
    );
    assert_eq!(ui.get_form_scan_scope(), 1);
    assert_eq!(ui.get_form_scan_pages().as_str(), "1-7");

    // Visit every selected page and collect the fields the app shows. This
    // also proves the new fields reached all seven pages.
    let mut per_page = vec![0usize; 7];
    let mut labels = vec![];
    let mut signatures = 0;
    let mut signature_slots = 0;
    let mut signature_text = 0;
    for (page, count) in per_page.iter_mut().enumerate() {
        state.borrow_mut().navigate(&ui, page);
        wait(&mut state.borrow_mut(), &ui, |s, _| {
            s.forms.records.contains_key(&page)
        });
        let state = state.borrow();
        let fields = state.forms.records.get(&page).unwrap();
        *count = fields.len();
        for field in fields {
            labels.push(field.spec.label.clone());
            if field.spec.label == "X" {
                assert_eq!(
                    field.spec.kind,
                    viewer_core::FieldKind::Text,
                    "an X is not a signature line"
                );
                signatures += 1;
            } else if field.spec.label.contains("Signature") {
                match field.spec.kind {
                    viewer_core::FieldKind::VisualSignature => signature_slots += 1,
                    viewer_core::FieldKind::Text => signature_text += 1,
                    other => panic!("unexpected kind {other:?} for {}", field.spec.label),
                }
                signatures += 1;
            }
        }
    }
    assert_eq!(per_page.iter().sum::<usize>(), 65, "{per_page:?}");
    assert!(
        per_page[4..].iter().all(|&count| count > 0),
        "pages 5-7 hold the printed blanks: {per_page:?}"
    );
    // The document's 51 widgets are plain text fields. The 14 new fields
    // are the printed X and signature blanks detected on the selected pages.
    assert!(
        labels.iter().any(|l| l == "X"),
        "missing an X signature blank: {labels:?}"
    );
    assert!(
        labels.iter().any(|l| l == "Signature of Member"),
        "missing a signature caption: {labels:?}"
    );
    assert_eq!(signatures, 13, "signature blanks: {labels:?}");
    assert_eq!(
        signature_slots, 8,
        "open signature lines must become visual slots: {labels:?}"
    );
    assert_eq!(
        signature_text, 1,
        "only the printed-name line stays text: {labels:?}"
    );
}

#[test]
#[serial]
fn reopening_the_same_file_reuses_detection_cache() {
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(TestPlatform {
        window: window.clone(),
        clipboard: Rc::new(RefCell::new(String::new())),
    }))
    .unwrap();
    let ui = new_window().unwrap();
    ui.window().set_size(slint::LogicalSize::new(1180., 850.));
    ui.show().unwrap();
    let state = Rc::new(RefCell::new(State::new(
        Trace::new(Instant::now(), None).unwrap(),
        false,
    )));
    let callback = state.clone();
    let weak = ui.as_weak();
    ui.on_action(move |a| {
        callback
            .borrow_mut()
            .action(&weak.upgrade().unwrap(), a.as_str())
    });
    let path = fixture("text.pdf");
    state.borrow_mut().open(&ui, path.clone());
    wait(&mut state.borrow_mut(), &ui, |_, u| u.get_ready());
    ui.invoke_action("form-prepare".into());
    ui.invoke_action("form-detect".into());
    wait(&mut state.borrow_mut(), &ui, |_, u| {
        !u.get_file_busy()
            && !u.get_form_detecting()
            && u.get_detection_status().starts_with("No new fields found")
    });
    assert!(
        !ui.get_detection_status().contains("Used saved"),
        "{}: the first run must not use the cache",
        ui.get_detection_status()
    );
    state.borrow_mut().open(&ui, path);
    wait(&mut state.borrow_mut(), &ui, |_, u| u.get_ready());
    ui.invoke_action("form-prepare".into());
    ui.invoke_action("form-detect".into());
    wait(&mut state.borrow_mut(), &ui, |_, u| {
        !u.get_file_busy()
            && !u.get_form_detecting()
            && u.get_detection_status().contains("Used saved results")
    });
    assert!(
        ui.get_detection_status()
            .contains("Used saved results for all pages."),
        "{}",
        ui.get_detection_status()
    );
}

#[test]
#[serial]
fn new_app_session_reuses_saved_detection_page_results() {
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(TestPlatform {
        window: window.clone(),
        clipboard: Rc::new(RefCell::new(String::new())),
    }))
    .unwrap();
    let ui = new_window().unwrap();
    ui.window().set_size(slint::LogicalSize::new(1180., 850.));
    ui.show().unwrap();
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let root = std::env::temp_dir().join(format!(
        "pdfree-app-detection-cache-{}-{stamp}",
        std::process::id()
    ));
    let cache_dir = root.join("detection-cache");
    let path = fixture("text.pdf");

    let mut first = State::new_with_detection_cache(
        Trace::new(Instant::now(), None).unwrap(),
        false,
        Some(cache_dir.clone()),
    );
    first.open(&ui, path.clone());
    wait(&mut first, &ui, |_, u| u.get_ready());
    first.action(&ui, "form-prepare");
    first.action(&ui, "form-detect");
    wait(&mut first, &ui, |_, u| {
        !u.get_file_busy()
            && !u.get_form_detecting()
            && u.get_detection_status().starts_with("No new fields found")
    });
    assert!(
        !ui.get_detection_status().contains("Used saved"),
        "{}: the first session must scan the page",
        ui.get_detection_status()
    );
    assert!(
        std::fs::read_dir(&cache_dir)
            .expect("the first session must create the cache directory")
            .next()
            .is_some(),
        "the first session must save its page results"
    );
    drop(first);

    let mut second = State::new_with_detection_cache(
        Trace::new(Instant::now(), None).unwrap(),
        false,
        Some(cache_dir.clone()),
    );
    second.open(&ui, path);
    wait(&mut second, &ui, |_, u| u.get_ready());
    second.action(&ui, "form-prepare");
    second.action(&ui, "form-detect");
    wait(&mut second, &ui, |_, u| {
        !u.get_file_busy()
            && !u.get_form_detecting()
            && u.get_detection_status().contains("Used saved results")
    });
    assert!(
        ui.get_detection_status()
            .contains("Used saved results for all pages."),
        "{}",
        ui.get_detection_status()
    );
    drop(second);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
#[serial]
fn clear_cache_action_works_without_a_document_or_form_panel() {
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(TestPlatform {
        window: window.clone(),
        clipboard: Rc::new(RefCell::new(String::new())),
    }))
    .unwrap();
    let ui = new_window().unwrap();
    ui.window().set_size(slint::LogicalSize::new(1180., 850.));
    ui.show().unwrap();
    let state = Rc::new(RefCell::new(State::new(
        Trace::new(Instant::now(), None).unwrap(),
        false,
    )));
    let callback = state.clone();
    let weak = ui.as_weak();
    ui.on_action(move |a| {
        callback
            .borrow_mut()
            .action(&weak.upgrade().unwrap(), a.as_str())
    });
    assert!(!ui.get_ready());
    assert_eq!(ui.get_form_mode(), 0);
    let (settings, weak) = (state.clone(), ui.as_weak());
    ui.on_settings_requested(move |row| {
        settings
            .borrow_mut()
            .open_settings(&weak.upgrade().unwrap(), row);
    });
    control(&ui, "Settings").invoke_accessible_default_action();
    control(&ui, &ui.get_form_text().clear_cache).invoke_accessible_default_action();
    wait(&mut state.borrow_mut(), &ui, |_, u| {
        u.get_file_message()
            .starts_with("There are no saved field scan results")
    });
    assert!(ui.get_settings_visible());
    assert_eq!(
        ui.get_form_status(),
        "There are no saved field scan results."
    );
    assert_eq!(ui.get_file_message(), ui.get_form_status());
    press_key(&ui, Key::Escape.into());

    // The same action still reports through the Form panel when it is open.
    state.borrow_mut().open(&ui, fixture("blank.pdf"));
    wait(&mut state.borrow_mut(), &ui, |_, u| u.get_ready());
    ui.invoke_action("form-prepare".into());
    wait(&mut state.borrow_mut(), &ui, |_, u| u.get_form_mode() == 1);
    ui.invoke_action("form-clear-cache".into());
    wait(&mut state.borrow_mut(), &ui, |_, u| {
        u.get_form_status()
            .starts_with("There are no saved field scan results")
    });
    assert_eq!(ui.get_file_message(), ui.get_form_status());
}

#[test]
#[serial]
fn spanish_panel_starts_detection_with_the_spanish_ocr_model() {
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(TestPlatform {
        window: window.clone(),
        clipboard: Rc::new(RefCell::new(String::new())),
    }))
    .unwrap();
    let ui = new_window().unwrap();
    ui.window().set_size(slint::LogicalSize::new(1180., 850.));
    ui.show().unwrap();
    let state = Rc::new(RefCell::new(State::new(
        Trace::new(Instant::now(), None).unwrap(),
        false,
    )));
    let callback = state.clone();
    let weak = ui.as_weak();
    ui.on_action(move |a| {
        callback
            .borrow_mut()
            .action(&weak.upgrade().unwrap(), a.as_str())
    });
    state.borrow_mut().open(&ui, fixture("text.pdf"));
    wait(&mut state.borrow_mut(), &ui, |_, u| u.get_ready());
    ui.set_form_locale(1);
    ui.invoke_action("form-prepare".into());
    wait(&mut state.borrow_mut(), &ui, |_, u| u.get_form_mode() == 1);
    ui.set_form_scan_scope(1);
    ui.set_form_scan_pages("1".into());
    ui.invoke_action("form-detect".into());
    assert_eq!(
        state.borrow().forms.detection_language,
        "spa",
        "the Spanish panel must use the Spanish OCR model"
    );
    assert!(
        ui.get_form_detecting(),
        "the Spanish panel must start detection"
    );
    assert!(
        ui.get_form_status()
            .starts_with("Reconociendo campos localmente… (página 1)"),
        "{}",
        ui.get_form_status()
    );
    assert_eq!(
        ui.get_detection_status(),
        "Reconociendo campos localmente… (página 1)",
        "a one-page selected range should use the singular localized scope"
    );
    ui.invoke_action("form-cancel-detection".into());
    wait(&mut state.borrow_mut(), &ui, |_, u| {
        !u.get_file_busy() && !u.get_form_detecting()
    });
}

#[test]
#[serial]
fn whole_document_detection_starts_when_the_document_has_more_than_100_pages() {
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(TestPlatform {
        window: window.clone(),
        clipboard: Rc::new(RefCell::new(String::new())),
    }))
    .unwrap();
    let ui = new_window().unwrap();
    ui.window().set_size(slint::LogicalSize::new(1180., 850.));
    ui.show().unwrap();
    let state = Rc::new(RefCell::new(State::new(
        Trace::new(Instant::now(), None).unwrap(),
        false,
    )));
    let callback = state.clone();
    let weak = ui.as_weak();
    ui.on_action(move |a| {
        callback
            .borrow_mut()
            .action(&weak.upgrade().unwrap(), a.as_str())
    });
    state.borrow_mut().open(&ui, fixture("thousand.pdf"));
    wait(&mut state.borrow_mut(), &ui, |_, u| {
        u.get_ready() && u.get_page_count() == 1000
    });
    ui.invoke_action("form-prepare".into());
    wait(&mut state.borrow_mut(), &ui, |_, u| u.get_form_mode() == 1);
    ui.set_form_scan_scope(2);
    ui.invoke_action("form-detect".into());
    assert!(
        ui.get_form_detecting(),
        "the whole document must start detection"
    );
    assert_eq!(
        state.borrow().forms.detection_pages.len(),
        1_000,
        "the whole document must be scanned, not a 100-page prefix"
    );
    ui.invoke_action("form-cancel-detection".into());
    wait(&mut state.borrow_mut(), &ui, |_, u| {
        !u.get_file_busy()
            && !u.get_form_detecting()
            && u.get_form_status()
                .contains("cancelled; no fields were created")
    });
}

#[test]
#[serial]
fn multiline_field_has_a_clear_type_and_can_resize() {
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(TestPlatform {
        window: window.clone(),
        clipboard: Rc::new(RefCell::new(String::new())),
    }))
    .unwrap();
    let ui = new_window().unwrap();
    ui.window().set_size(slint::LogicalSize::new(1180., 850.));
    ui.show().unwrap();
    let state = Rc::new(RefCell::new(State::new(
        Trace::new(Instant::now(), None).unwrap(),
        false,
    )));
    state.borrow_mut().open(&ui, fixture("blank.pdf"));
    wait(&mut state.borrow_mut(), &ui, |_, u| u.get_ready());
    state.borrow_mut().action(&ui, "form-prepare");
    state.borrow_mut().submit_edit(
        &ui,
        pdf_engine::EditCommand::Form(viewer_core::FormEdit::Create(vec![
            viewer_core::FieldSpec {
                page: 0,
                name: "notes".into(),
                label: "Notes".into(),
                kind: viewer_core::FieldKind::Multiline,
                rect: viewer_core::TextRect {
                    left: 40.,
                    top: 40.,
                    right: 240.,
                    bottom: 140.,
                },
                required: false,
                read_only: false,
                options: vec![],
                group: String::new(),
                review: false,
                date_format: "YYYY-MM-DD".into(),
                number_format: "1,234.56".into(),
                currency: String::new(),
                decimals: 2,
            },
        ])),
    );
    wait(&mut state.borrow_mut(), &ui, |s, u| {
        !u.get_file_busy() && s.forms.records.values().flatten().count() == 1
    });
    state.borrow_mut().form_select(&ui, 0);
    assert_eq!(ui.get_form_kind(), 1);
    assert_eq!(ui.get_form_value_kind(), 1);
    let before = state
        .borrow()
        .forms
        .records
        .values()
        .flatten()
        .next()
        .unwrap()
        .spec
        .rect;
    let p = state.borrow().viewport.layout.pages[0];
    let scale = state.borrow().viewport.zoom * 96. / 72.;
    let x = p.x + before.right * scale;
    let y = p.y + before.bottom * scale;
    state.borrow_mut().form_drag(&ui, 0, x, y, 0, true);
    state
        .borrow_mut()
        .form_drag(&ui, 0, x + 20., y + 30., 1, true);
    state
        .borrow_mut()
        .form_drag(&ui, 0, x + 20., y + 30., 2, true);
    wait(&mut state.borrow_mut(), &ui, |s, u| {
        !u.get_file_busy()
            && s.forms.records.values().flatten().next().is_some_and(|f| {
                f.spec.kind == viewer_core::FieldKind::Multiline
                    && f.spec.rect.bottom > before.bottom
            })
    });
    assert_eq!(ui.get_form_kind(), 1);
}

#[test]
#[serial]
fn keyboard_moves_through_a_list_field_and_f6_returns_to_the_page() {
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(TestPlatform {
        window: window.clone(),
        clipboard: Rc::new(RefCell::new(String::new())),
    }))
    .unwrap();
    let ui = new_window().unwrap();
    ui.window().set_size(slint::LogicalSize::new(1180., 850.));
    ui.show().unwrap();
    let state = Rc::new(RefCell::new(State::new(
        Trace::new(Instant::now(), None).unwrap(),
        false,
    )));
    let callback = state.clone();
    let weak = ui.as_weak();
    ui.on_action(move |action| {
        callback
            .borrow_mut()
            .action(&weak.upgrade().unwrap(), action.as_str())
    });
    let callback = state.clone();
    let weak = ui.as_weak();
    ui.on_form_option(move |index, selected| {
        callback
            .borrow_mut()
            .form_option(&weak.upgrade().unwrap(), index, selected)
    });
    state.borrow_mut().open(&ui, fixture("blank.pdf"));
    wait(&mut state.borrow_mut(), &ui, |_, u| u.get_ready());
    state.borrow_mut().action(&ui, "form-prepare");
    let field =
        |name: &str, label: &str, kind: viewer_core::FieldKind, top: f32, options: Vec<&str>| {
            viewer_core::FieldSpec {
                page: 0,
                name: name.into(),
                label: label.into(),
                kind,
                rect: viewer_core::TextRect {
                    left: 40.,
                    top,
                    right: 260.,
                    bottom: top + 26.,
                },
                required: false,
                read_only: false,
                options: options.into_iter().map(str::to_string).collect(),
                group: String::new(),
                review: false,
                date_format: "YYYY-MM-DD".into(),
                number_format: "1,234.56".into(),
                currency: String::new(),
                decimals: 2,
            }
        };
    state.borrow_mut().submit_edit(
        &ui,
        pdf_engine::EditCommand::Form(viewer_core::FormEdit::Create(vec![
            field(
                "before",
                "Before",
                viewer_core::FieldKind::Text,
                40.,
                vec![],
            ),
            field(
                "choices",
                "Choices",
                viewer_core::FieldKind::List,
                90.,
                vec!["Yes", "No", "Maybe"],
            ),
            field("after", "After", viewer_core::FieldKind::Text, 140., vec![]),
        ])),
    );
    wait(&mut state.borrow_mut(), &ui, |s, u| {
        !u.get_file_busy() && s.forms.records.values().flatten().count() == 3
    });
    let choices = state
        .borrow()
        .forms
        .records
        .values()
        .flatten()
        .position(|f| f.spec.name == "choices")
        .unwrap();
    // A keyboard step selects the list. Focus must move from the document
    // into the first option checkbox, ready for Space.
    state.borrow_mut().form_select(&ui, choices as i32);
    wait(&mut state.borrow_mut(), &ui, |_, u| {
        u.get_form_selected() && u.get_form_name() == "choices" && u.get_form_value_kind() == 7
    });
    assert_eq!(ui.get_form_value_focus_index(), 0);
    crate::capture::snapshot(&ui, "form-list-option-focus").unwrap();
    press_key(&ui, " ".into());
    wait(&mut state.borrow_mut(), &ui, |s, u| {
        !u.get_file_busy()
            && s.forms
                .records
                .values()
                .flatten()
                .any(|f| f.spec.name == "choices" && f.value.text() == "Yes")
    });
    assert_eq!(ui.get_form_value_focus_index(), 0);
    crate::capture::snapshot(&ui, "form-list-option-checked").unwrap();

    // Up and Down wrap at the ends, so every option is reachable.
    press_key(&ui, Key::UpArrow.into());
    assert_eq!(ui.get_form_value_focus_index(), 2);
    press_key(&ui, Key::DownArrow.into());
    assert_eq!(ui.get_form_value_focus_index(), 0);

    // Tab moves to the next option and stays in the list. Arrows move both
    // ways and wrap, so every option is reachable from the first one.
    press_key(&ui, Key::Tab.into());
    assert_eq!(ui.get_form_value_focus_index(), 1);
    press_key(&ui, Key::DownArrow.into());
    assert_eq!(ui.get_form_value_focus_index(), 2);
    press_key(&ui, Key::UpArrow.into());
    assert_eq!(ui.get_form_value_focus_index(), 1);

    // Space toggles the focused option. The row rebuild after the value change
    // must keep that option focused, not jump back to the first one.
    press_key(&ui, " ".into());
    wait(&mut state.borrow_mut(), &ui, |s, u| {
        !u.get_file_busy()
            && s.forms
                .records
                .values()
                .flatten()
                .any(|f| f.spec.name == "choices" && f.value.text() == "Yes\nNo")
    });
    assert_eq!(ui.get_form_value_focus_index(), 1);
    press_key(&ui, Key::Tab.into());
    assert_eq!(ui.get_form_value_focus_index(), 2);
    press_key(&ui, " ".into());
    wait(&mut state.borrow_mut(), &ui, |s, u| {
        !u.get_file_busy()
            && s.forms
                .records
                .values()
                .flatten()
                .any(|f| f.spec.name == "choices" && f.value.text() == "Yes\nNo\nMaybe")
    });
    assert_eq!(ui.get_form_value_focus_index(), 2);

    // Tab at the last option releases the list, so it cannot trap the keyboard.
    press_key(&ui, Key::Tab.into());
    assert!(!ui.get_form_list_focus());
    press_key(&ui, Key::DownArrow.into());
    assert_eq!(
        ui.get_form_value_focus_index(),
        2,
        "the list must not take keys after Tab leaves it"
    );
    // Shift+Tab from the next control returns to the list for the F6 check.
    ui.window().dispatch_event(WindowEvent::KeyPressed {
        text: Key::Shift.into(),
    });
    press_key(&ui, Key::Tab.into());
    ui.window().dispatch_event(WindowEvent::KeyReleased {
        text: Key::Shift.into(),
    });
    assert_eq!(ui.get_form_value_focus_index(), 2);

    // The value updates rebuilt the rows. F6 must still return focus to the
    // page, where Tab then selects the next form field.
    press_key(&ui, Key::F6.into());
    assert!(!ui.get_form_list_focus(), "F6 leaves the list");
    state.borrow_mut().tick(&ui);
    press_key(&ui, Key::Tab.into());
    wait(&mut state.borrow_mut(), &ui, |_, u| {
        u.get_form_selected() && u.get_form_name() == "after"
    });
}

#[test]
#[serial]
fn undo_and_redo_of_a_form_value_keep_the_scrolled_view() {
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(TestPlatform {
        window: window.clone(),
        clipboard: Rc::new(RefCell::new(String::new())),
    }))
    .unwrap();
    let ui = new_window().unwrap();
    ui.window().set_size(slint::LogicalSize::new(1180.0, 850.0));
    ui.show().unwrap();
    let state = Rc::new(RefCell::new(State::new(
        Trace::new(Instant::now(), None).unwrap(),
        false,
    )));
    state.borrow_mut().open(&ui, fixture("office.pdf"));
    wait(&mut state.borrow_mut(), &ui, |_, u| u.get_ready());
    state.borrow_mut().action(&ui, "form-prepare");
    state.borrow_mut().submit_edit(
        &ui,
        pdf_engine::EditCommand::Form(viewer_core::FormEdit::Create(vec![
            viewer_core::FieldSpec {
                page: 0,
                name: "scroll_keep".into(),
                label: "Scroll keep".into(),
                kind: viewer_core::FieldKind::Text,
                rect: viewer_core::TextRect {
                    left: 40.,
                    top: 40.,
                    right: 240.,
                    bottom: 66.,
                },
                required: false,
                read_only: false,
                options: vec![],
                group: String::new(),
                review: false,
                date_format: "YYYY-MM-DD".into(),
                number_format: "1,234.56".into(),
                currency: String::new(),
                decimals: 2,
            },
        ])),
    );
    wait(&mut state.borrow_mut(), &ui, |s, u| {
        !u.get_file_busy() && s.forms.records.values().flatten().count() == 1
    });
    state.borrow_mut().form_select(&ui, 0);
    ui.set_form_value("undo keeps the view".into());
    state.borrow_mut().action(&ui, "form-commit");
    wait(&mut state.borrow_mut(), &ui, |s, u| {
        !u.get_file_busy()
            && s.forms
                .records
                .values()
                .flatten()
                .any(|f| f.value.text() == "undo keeps the view")
    });

    // Scroll away from the field's page. Undo and redo of its value must not
    // pull the reader back to the field.
    state.borrow_mut().navigate(&ui, 10);
    state.borrow_mut().tick(&ui);
    assert_eq!(state.borrow().viewport.current_page, 10);
    let before = ui.get_scroll_y();
    state.borrow_mut().action(&ui, "undo");
    wait(&mut state.borrow_mut(), &ui, |s, u| {
        !u.get_file_busy()
            && s.forms
                .records
                .values()
                .flatten()
                .any(|f| f.value.text().is_empty())
    });
    assert_eq!(
        state.borrow().viewport.current_page,
        10,
        "undo of a form value must keep the scrolled view"
    );
    assert!(
        (ui.get_scroll_y() - before).abs() < 1.0,
        "undo moved the scroll position"
    );
    state.borrow_mut().action(&ui, "redo");
    wait(&mut state.borrow_mut(), &ui, |s, u| {
        !u.get_file_busy()
            && s.forms
                .records
                .values()
                .flatten()
                .any(|f| f.value.text() == "undo keeps the view")
    });
    assert_eq!(
        state.borrow().viewport.current_page,
        10,
        "redo of a form value must keep the scrolled view"
    );
    assert!(
        (ui.get_scroll_y() - before).abs() < 1.0,
        "redo moved the scroll position"
    );
}

#[test]
#[serial]
fn page_insert_and_delete_navigate_to_their_focus_page() {
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(TestPlatform {
        window: window.clone(),
        clipboard: Rc::new(RefCell::new(String::new())),
    }))
    .unwrap();
    let ui = new_window().unwrap();
    ui.window().set_size(slint::LogicalSize::new(1180.0, 850.0));
    ui.show().unwrap();
    let state = Rc::new(RefCell::new(State::new(
        Trace::new(Instant::now(), None).unwrap(),
        false,
    )));
    state.borrow_mut().open(&ui, fixture("office.pdf"));
    wait(&mut state.borrow_mut(), &ui, |_, u| {
        u.get_ready() && u.get_page_count() == 20
    });

    // Inserting another PDF after the current page focuses the insertion.
    // The form preserve-view rule must not suppress page navigation.
    state.borrow_mut().navigate(&ui, 4);
    state.borrow_mut().tick(&ui);
    state.borrow_mut().action(&ui, "insert-pdf");
    let (document, kind, _) = state.borrow_mut().take_tool_dialog().unwrap();
    state
        .borrow_mut()
        .tool_dialog_result(&ui, document, kind, vec![fixture("blank.pdf")]);
    wait(&mut state.borrow_mut(), &ui, |_, u| {
        !u.get_file_busy() && u.get_page_count() == 21
    });
    assert_eq!(
        state.borrow().viewport.current_page,
        5,
        "PDF insert must navigate to its focus page"
    );
    assert_eq!(ui.get_page_entry(), "6");

    // A blank page inserted after the current page is focused too.
    state.borrow_mut().navigate(&ui, 6);
    state.borrow_mut().tick(&ui);
    edit_action(&state, &ui, "blank-page");
    assert_eq!(ui.get_page_count(), 22);
    assert_eq!(
        state.borrow().viewport.current_page,
        7,
        "blank page insert must navigate to its focus page"
    );
    assert_eq!(ui.get_page_entry(), "8");

    // Delete a page while the reader is far away. The view must move to the
    // first page after the removed range, not stay on the visible page.
    state.borrow_mut().navigate(&ui, 15);
    state.borrow_mut().tick(&ui);
    assert_eq!(state.borrow().viewport.current_page, 15);
    ui.set_page_range("3".into());
    state.borrow_mut().action(&ui, "delete-pages");
    edit_action(&state, &ui, "confirm-delete-pages");
    assert_eq!(ui.get_page_count(), 21);
    assert_eq!(
        state.borrow().viewport.current_page,
        2,
        "page delete must navigate to its focus page"
    );
    assert_eq!(ui.get_page_entry(), "3");
}

#[test]
#[serial]
fn undoing_a_page_inserted_at_the_end_keeps_the_view_valid() {
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(TestPlatform {
        window: window.clone(),
        clipboard: Rc::new(RefCell::new(String::new())),
    }))
    .unwrap();
    let ui = new_window().unwrap();
    ui.window().set_size(slint::LogicalSize::new(1180.0, 850.0));
    ui.show().unwrap();
    let state = Rc::new(RefCell::new(State::new(
        Trace::new(Instant::now(), None).unwrap(),
        false,
    )));
    state.borrow_mut().open(&ui, fixture("office.pdf"));
    wait(&mut state.borrow_mut(), &ui, |_, u| {
        u.get_ready() && u.get_page_count() == 20
    });
    state.borrow_mut().navigate(&ui, 19);
    state.borrow_mut().tick(&ui);
    assert_eq!(state.borrow().viewport.current_page, 19);

    edit_action(&state, &ui, "blank-page");
    assert_eq!(ui.get_page_count(), 21);
    assert_eq!(state.borrow().viewport.current_page, 20);

    // The undo removes the page the reader stands on. Keep the view at the
    // last remaining page instead of jumping to page 1.
    edit_action(&state, &ui, "undo");
    assert_eq!(ui.get_page_count(), 20);
    assert_eq!(
        state.borrow().viewport.current_page,
        19,
        "undo of an appended page must keep a valid view"
    );
    assert_eq!(ui.get_page_entry(), "20");

    // Redo restores the page without pulling the view to it.
    edit_action(&state, &ui, "redo");
    assert_eq!(ui.get_page_count(), 21);
    assert_eq!(state.borrow().viewport.current_page, 19);
    assert_eq!(ui.get_page_entry(), "20");
}

#[test]
#[serial]
fn undo_and_redo_of_page_changes_keep_the_scrolled_view() {
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(TestPlatform {
        window: window.clone(),
        clipboard: Rc::new(RefCell::new(String::new())),
    }))
    .unwrap();
    let ui = new_window().unwrap();
    ui.window().set_size(slint::LogicalSize::new(1180.0, 850.0));
    ui.show().unwrap();
    let state = Rc::new(RefCell::new(State::new(
        Trace::new(Instant::now(), None).unwrap(),
        false,
    )));
    let mut buffer = vec![slint::Rgb8Pixel::default(); 1180 * 850];
    state.borrow_mut().open(&ui, fixture("office.pdf"));
    wait(&mut state.borrow_mut(), &ui, |_, u| {
        u.get_ready() && u.get_page_count() == 20
    });
    let position = slint::LogicalPosition::new(
        1180. - ui.get_view_width() / 2.,
        850. - 32. - ui.get_view_height() / 2.,
    );

    // Insert a page after the last page, then move away from it. The change
    // is below the view, so undo and redo must keep the exact scroll.
    state.borrow_mut().navigate(&ui, 19);
    state.borrow_mut().tick(&ui);
    edit_action(&state, &ui, "blank-page");
    assert_eq!(ui.get_page_count(), 21);
    state.borrow_mut().navigate(&ui, 10);
    state.borrow_mut().tick(&ui);
    let insert_top = ui.get_scroll_y();
    ui.window().dispatch_event(WindowEvent::PointerScrolled {
        position,
        delta_x: 0.,
        delta_y: -180.,
    });
    settle_view(&state, &ui, &window, &mut buffer);
    let insert_scroll = ui.get_scroll_y();
    assert!(
        insert_scroll < insert_top - 100.0,
        "the wheel must scroll the view before undo: {insert_top} -> {insert_scroll}"
    );
    assert_eq!(state.borrow().viewport.current_page, 10);
    assert_eq!(ui.get_page_entry(), "11");

    // Undo and redo of the insert must not move this view.
    edit_action(&state, &ui, "undo");
    assert_eq!(ui.get_page_count(), 20);
    settle_view(&state, &ui, &window, &mut buffer);
    assert_eq!(
        state.borrow().viewport.current_page,
        10,
        "undo of a page insert must not move the view"
    );
    assert!(
        (ui.get_scroll_y() - insert_scroll).abs() < 1.0,
        "undo of a page insert moved the scroll position"
    );
    assert_eq!(ui.get_page_entry(), "11");
    edit_action(&state, &ui, "redo");
    assert_eq!(ui.get_page_count(), 21);
    settle_view(&state, &ui, &window, &mut buffer);
    assert_eq!(
        state.borrow().viewport.current_page,
        10,
        "redo of a page insert must not move the view"
    );
    assert!(
        (ui.get_scroll_y() - insert_scroll).abs() < 1.0,
        "redo of a page insert moved the scroll position"
    );
    assert_eq!(ui.get_page_entry(), "11");

    // Delete the added page, then return to the same view.
    ui.set_page_range("21".into());
    state.borrow_mut().action(&ui, "delete-pages");
    edit_action(&state, &ui, "confirm-delete-pages");
    assert_eq!(ui.get_page_count(), 20);
    state.borrow_mut().navigate(&ui, 10);
    state.borrow_mut().tick(&ui);
    settle_view(&state, &ui, &window, &mut buffer);
    let delete_top = ui.get_scroll_y();
    ui.set_scroll_y(delete_top - 180.0);
    settle_view(&state, &ui, &window, &mut buffer);
    let delete_scroll = ui.get_scroll_y();
    assert!(
        (delete_scroll - (delete_top - 180.0)).abs() < 1.0,
        "the view must be scrolled before undo: {delete_top} -> {delete_scroll}"
    );
    assert_eq!(state.borrow().viewport.current_page, 10);
    assert_eq!(ui.get_page_entry(), "11");

    // Undo and redo of the delete must not move this view either.
    edit_action(&state, &ui, "undo");
    assert_eq!(ui.get_page_count(), 21);
    settle_view(&state, &ui, &window, &mut buffer);
    assert_eq!(
        state.borrow().viewport.current_page,
        10,
        "undo of a page delete must not move the view"
    );
    assert!(
        (ui.get_scroll_y() - delete_scroll).abs() < 1.0,
        "undo of a page delete moved the scroll position"
    );
    assert_eq!(ui.get_page_entry(), "11");
    edit_action(&state, &ui, "redo");
    assert_eq!(ui.get_page_count(), 20);
    settle_view(&state, &ui, &window, &mut buffer);
    assert_eq!(
        state.borrow().viewport.current_page,
        10,
        "redo of a page delete must not move the view"
    );
    assert!(
        (ui.get_scroll_y() - delete_scroll).abs() < 1.0,
        "redo of a page delete moved the scroll position"
    );
    assert_eq!(ui.get_page_entry(), "11");
}

struct TestPlatform {
    window: Rc<MinimalSoftwareWindow>,
    clipboard: Rc<RefCell<String>>,
}
impl Platform for TestPlatform {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, PlatformError> {
        Ok(self.window.clone())
    }
    fn set_clipboard_text(&self, text: &str, clipboard: Clipboard) {
        if clipboard == Clipboard::DefaultClipboard {
            *self.clipboard.borrow_mut() = text.into();
        }
    }
    fn clipboard_text(&self, _: Clipboard) -> Option<String> {
        Some(self.clipboard.borrow().clone())
    }
}

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/corpus")
        .join(name)
}
#[track_caller]
fn wait(state: &mut State, ui: &AppWindow, condition: impl Fn(&State, &AppWindow) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        slint::platform::update_timers_and_animations();
        state.tick(ui);
        if condition(state, ui) {
            break;
        }
        if Instant::now() >= deadline {
            let _ = crate::capture::snapshot(ui, "forms-failure");
        }
        assert!(
            Instant::now() < deadline,
            "Reader flow timed out: {} / {} / {} / page {} / form {} / forms: {} / browser: {} / checked {} / selected {} / records {} / mode {} / review {} / ready {} / loading {} / busy {} / annotate {} / annotations {} / revision {}",
            ui.get_status(),
            ui.get_search_status(),
            ui.get_file_message(),
            state.viewport.current_page,
            ui.get_form_name(),
            ui.get_form_status(),
            ui.get_form_browser_summary(),
            ui.get_form_browser_checked(),
            ui.get_form_selected(),
            state.forms.records.values().flatten().count(),
            ui.get_form_mode(),
            ui.get_form_review_count(),
            ui.get_ready(),
            ui.get_loading(),
            ui.get_file_busy(),
            ui.get_can_annotate(),
            annotation_count(state),
            state.editor.revision
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
#[serial]
fn reader_flows_use_real_native_text_pointer_events_and_a_mock_clipboard() {
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    let clipboard = Rc::new(RefCell::new("untouched".into()));
    slint::platform::set_platform(Box::new(TestPlatform {
        window: window.clone(),
        clipboard: clipboard.clone(),
    }))
    .unwrap();
    let ui = new_window().unwrap();
    ui.window().set_size(slint::LogicalSize::new(1180.0, 850.0));
    ui.show().unwrap();
    let state = Rc::new(RefCell::new(State::new(
        Trace::new(Instant::now(), None).unwrap(),
        false,
    )));
    let pointer_state = state.clone();
    let pointer_ui = ui.as_weak();
    ui.on_reader_pointer(move |x, y, phase| {
        pointer_state
            .borrow_mut()
            .reader_pointer(&pointer_ui.upgrade().unwrap(), x, y, phase)
    });
    let click_state = state.clone();
    let click_ui = ui.as_weak();
    ui.on_reader_click(move |x, y| {
        click_state
            .borrow_mut()
            .reader_click(&click_ui.upgrade().unwrap(), x, y)
    });
    let callback_state = state.clone();
    let weak = ui.as_weak();
    ui.on_select_text(move |page, x, y, phase| {
        callback_state.borrow_mut().select_text(
            &weak.upgrade().unwrap(),
            page as usize,
            x,
            y,
            phase,
        );
    });
    let thumbnail_state = state.clone();
    let thumbnail_ui = ui.as_weak();
    ui.on_thumbnail_click(move |page| {
        thumbnail_state
            .borrow_mut()
            .navigate(&thumbnail_ui.upgrade().unwrap(), page as usize);
    });
    let search_state = state.clone();
    let search_ui = ui.as_weak();
    ui.on_search(move |query| {
        search_state
            .borrow_mut()
            .search(&search_ui.upgrade().unwrap(), query.to_string());
    });
    state.borrow_mut().open(&ui, fixture("encrypted.pdf"));
    wait(&mut state.borrow_mut(), &ui, |_, ui| {
        ui.get_password_required()
    });
    state.borrow_mut().action(&ui, "password-cancel");
    assert!(!ui.get_password_required() && !ui.get_loading() && !ui.get_ready());
    state.borrow_mut().open(&ui, fixture("encrypted.pdf"));
    wait(&mut state.borrow_mut(), &ui, |_, ui| {
        ui.get_password_required()
    });
    ui.set_password("wrong".into());
    crate::capture::snapshot(&ui, "reader-password").unwrap();
    state.borrow_mut().password(&ui, "wrong".into());
    assert!(ui.get_password().is_empty());
    wait(&mut state.borrow_mut(), &ui, |_, ui| {
        ui.get_password_required()
    });
    assert!(!ui.get_ready());
    state.borrow_mut().password(&ui, "pdfree-test".into());
    wait(&mut state.borrow_mut(), &ui, |state, ui| {
        ui.get_ready() && state.tools.test_text(0).is_some()
    });
    assert!(ui.get_can_copy());

    state.borrow_mut().open(&ui, fixture("office.pdf"));
    wait(&mut state.borrow_mut(), &ui, |state, ui| {
        ui.get_ready() && state.tools.test_text(0).is_some()
    });
    assert_eq!(ui.get_page_numbers().row_count(), 20);
    ui.set_search_visible(true);
    ui.invoke_focus_search();
    ui.window().dispatch_event(WindowEvent::KeyPressed {
        text: "PDFREE FIXTURE".into(),
    });
    ui.window().dispatch_event(WindowEvent::KeyReleased {
        text: "PDFREE FIXTURE".into(),
    });
    assert_eq!(ui.get_search_query(), "PDFREE FIXTURE");
    wait(&mut state.borrow_mut(), &ui, |_, ui| {
        ui.get_search_status().contains("20/20")
    });
    assert!(ui.get_search_status().starts_with("20 matches"));
    crate::capture::snapshot(&ui, "reader-search").unwrap();
    state.borrow_mut().action(&ui, "search-next");
    assert!(ui.get_search_status().starts_with("1 / 20 matches"));
    state.borrow_mut().action(&ui, "search-previous");
    assert!(ui.get_search_status().starts_with("20 / 20 matches"));
    ui.set_search_visible(false);
    ui.set_scroll_y(0.0);
    state.borrow_mut().action(&ui, "zoom-in");
    wait(&mut state.borrow_mut(), &ui, |state, _| {
        state.tools.test_text(0).is_some()
    });
    ui.window()
        .dispatch_event(WindowEvent::ScaleFactorChanged { scale_factor: 1.5 });
    ui.window().set_size(slint::LogicalSize::new(1180.0, 850.0));
    state.borrow_mut().tick(&ui);
    let text = state.borrow().tools.test_text(0).unwrap();
    let page = state.borrow().viewport.layout.pages[0];
    let scale = state.borrow().viewport.zoom * 96.0 / 72.0;
    let glyph0 = text.glyphs[0].bounds;
    let glyph5 = text.glyphs[5].bounds;
    let offset_y = ui.get_view_y();
    let position = |rect: viewer_core::TextRect| {
        slint::LogicalPosition::new(
            page.x + (rect.left + rect.right) / 2.0 * scale + ui.get_scroll_x(),
            offset_y + page.y + (rect.top + rect.bottom) / 2.0 * scale + ui.get_scroll_y(),
        )
    };
    let mut buffer = vec![slint::Rgb8Pixel::default(); 1770 * 1275];
    window.draw_if_needed(|renderer| {
        renderer.render(&mut buffer, 1770);
    });
    ui.window().dispatch_event(WindowEvent::PointerPressed {
        position: position(glyph0),
        button: PointerEventButton::Left,
    });
    ui.window().dispatch_event(WindowEvent::PointerMoved {
        position: position(glyph5),
    });
    ui.window().dispatch_event(WindowEvent::PointerReleased {
        position: position(glyph5),
        button: PointerEventButton::Left,
    });
    assert_eq!(ui.get_selection_text(), "PDFree");
    assert_eq!(*clipboard.borrow(), "untouched");
    ui.window().dispatch_event(WindowEvent::KeyPressed {
        text: Key::Control.into(),
    });
    ui.window()
        .dispatch_event(WindowEvent::KeyPressed { text: "c".into() });
    ui.window()
        .dispatch_event(WindowEvent::KeyReleased { text: "c".into() });
    ui.window().dispatch_event(WindowEvent::KeyReleased {
        text: Key::Control.into(),
    });
    assert_eq!(*clipboard.borrow(), "PDFree");
    crate::capture::snapshot(&ui, "reader-selection").unwrap();

    ui.set_sidebar_visible(true);
    wait(&mut state.borrow_mut(), &ui, |_, ui| {
        let thumbnails = ui.get_thumbnails();
        thumbnails.row_count() > 0 && thumbnails.row_data(0).unwrap().pixels.size().width > 0
    });
    assert!(ui.get_thumbnails().row_count() <= 32);
    crate::capture::snapshot(&ui, "reader-thumbnails").unwrap();
    window.draw_if_needed(|renderer| {
        renderer.render(&mut buffer, 1770);
    });
    let thumbnail_position = slint::LogicalPosition::new(70.0, offset_y + 196.0 + 60.0);
    ui.window().dispatch_event(WindowEvent::PointerPressed {
        position: thumbnail_position,
        button: PointerEventButton::Left,
    });
    ui.window().dispatch_event(WindowEvent::PointerReleased {
        position: thumbnail_position,
        button: PointerEventButton::Left,
    });
    assert_eq!(ui.get_page_entry(), "2");
    // Native outlines, internal navigation, mode changes and both selection directions.
    state.borrow_mut().open(&ui, fixture("navigation.pdf"));
    wait(&mut state.borrow_mut(), &ui, |state, ui| {
        ui.get_ready()
            && ui.get_bookmarks().row_count() > 0
            && state.tools.test_text(0).is_some()
            && state.navigation.test_links(0).is_some()
    });
    assert_eq!(ui.get_page_numbers().row_count(), 3);
    state.borrow_mut().activate_bookmark(&ui, 1);
    assert_eq!(ui.get_page_entry(), "2");
    state.borrow_mut().navigate(&ui, 0);
    let internal = state
        .borrow()
        .navigation
        .test_links(0)
        .unwrap()
        .into_iter()
        .find(|l| {
            matches!(
                l.destination,
                viewer_core::LinkDestination::Internal { page: 1, .. }
            )
        })
        .unwrap();
    let scale = state.borrow().viewport.zoom * 96. / 72.;
    state.borrow_mut().activate_link(
        &ui,
        0,
        (internal.bounds.left + internal.bounds.right) / 2. * scale,
        (internal.bounds.top + internal.bounds.bottom) / 2. * scale,
    );
    assert_eq!(ui.get_page_entry(), "2");
    state.borrow_mut().navigate(&ui, 0);
    state.borrow_mut().action(&ui, "bookmarks");
    crate::capture::snapshot(&ui, "navigation-bookmarks").unwrap();
    state.borrow_mut().activate_bookmark(&ui, 0);
    state.borrow_mut().action(&ui, "view-single");
    state.borrow_mut().navigate(&ui, 2);
    state.borrow_mut().tick(&ui);
    assert_eq!(ui.get_pages().row_count(), 1);
    assert_eq!(ui.get_pages().row_data(0).unwrap().number, 3);
    state.borrow_mut().action(&ui, "view-facing");
    state.borrow_mut().navigate(&ui, 0);
    state.borrow_mut().tick(&ui);
    assert_eq!(ui.get_pages().row_count(), 2);
    crate::capture::snapshot(&ui, "navigation-facing").unwrap();
    state.borrow_mut().action(&ui, "view-continuous");
    state.borrow_mut().navigate(&ui, 0);
    wait(&mut state.borrow_mut(), &ui, |state, _| {
        state.tools.test_text(0).is_some() && state.tools.test_text(1).is_some()
    });
    let first = state.borrow().tools.test_text(0).unwrap();
    let second = state.borrow().tools.test_text(1).unwrap();
    assert!(!first.glyphs.is_empty() && !second.glyphs.is_empty());
    let from = first.glyphs[0].bounds;
    let to = second.glyphs.last().unwrap().bounds;
    let scale = state.borrow().viewport.zoom * 96. / 72.;
    state
        .borrow_mut()
        .select_text(&ui, 0, from.left * scale, from.top * scale, 0);
    state
        .borrow_mut()
        .select_text(&ui, 1, to.right * scale, to.bottom * scale, 2);
    let forward = ui.get_selection_text();
    assert!(forward.contains("\n\n"));
    ui.invoke_copy_selection();
    assert_eq!(*clipboard.borrow(), forward.as_str());
    state
        .borrow_mut()
        .select_text(&ui, 1, to.right * scale, to.bottom * scale, 0);
    state
        .borrow_mut()
        .select_text(&ui, 0, from.left * scale, from.top * scale, 2);
    assert_eq!(ui.get_selection_text(), forward);
    assert!(
        state
            .borrow()
            .tools
            .selected_highlight(
                viewer_core::HIGHLIGHT_DEFAULT_RGB,
                viewer_core::HIGHLIGHT_DEFAULT_OPACITY,
            )
            .is_none()
    );
    crate::capture::snapshot(&ui, "navigation-cross-page-selection").unwrap();
    // Dispatch a captured drag across the two facing pages, rather than bypassing TouchArea.
    state.borrow_mut().action(&ui, "view-facing");
    state.borrow_mut().navigate(&ui, 0);
    state.borrow_mut().action(&ui, "fit-page");
    assert!(ui.get_fit_page(), "fit-page action selects page fit");
    state.borrow_mut().action(&ui, "fit-width");
    assert!(!ui.get_fit_page(), "fit-width action selects width fit");
    state.borrow_mut().action(&ui, "fit-page");
    assert!(ui.get_fit_page());
    wait(&mut state.borrow_mut(), &ui, |state, _| {
        state.tools.test_text(0).is_some() && state.tools.test_text(1).is_some()
    });
    window.draw_if_needed(|renderer| {
        renderer.render(&mut buffer, 1770);
    });
    let scale = state.borrow().viewport.zoom * 96. / 72.;
    let pointer_position = |page: usize, r: viewer_core::TextRect| {
        let rect = state.borrow().viewport.layout.pages[page];
        slint::LogicalPosition::new(
            rect.x
                + (r.left + r.right) / 2. * scale
                + ui.get_scroll_x()
                + if ui.get_bookmarks_visible() {
                    230.
                } else if ui.get_sidebar_visible() {
                    180.
                } else {
                    0.
                },
            offset_y + rect.y + (r.top + r.bottom) / 2. * scale + ui.get_scroll_y(),
        )
    };
    let begin = pointer_position(0, from);
    let end = pointer_position(1, to);
    ui.window().dispatch_event(WindowEvent::PointerPressed {
        position: begin,
        button: PointerEventButton::Left,
    });
    ui.window()
        .dispatch_event(WindowEvent::PointerMoved { position: end });
    state.borrow_mut().tick(&ui);
    ui.window().dispatch_event(WindowEvent::PointerReleased {
        position: end,
        button: PointerEventButton::Left,
    });
    assert!(ui.get_selection_text().contains("\n\n"));
    assert!(state.borrow().viewport.pointer.is_none());
    let stopped = ui.get_scroll_y();
    state.borrow_mut().tick(&ui);
    assert_eq!(ui.get_scroll_y(), stopped);
    crate::capture::snapshot(&ui, "navigation-facing-selection").unwrap();
    // Hold the captured pointer near the lower edge and verify actual cross-page autoscroll.
    state.borrow_mut().action(&ui, "view-continuous");
    state.borrow_mut().viewport.zoom = 1.;
    state.borrow_mut().viewport.dirty = true;
    state.borrow_mut().navigate(&ui, 0);
    state.borrow_mut().tick(&ui);
    window.draw_if_needed(|renderer| {
        renderer.render(&mut buffer, 1770);
    });
    let page = state.borrow().viewport.layout.pages[0];
    let scale = state.borrow().viewport.zoom * 96. / 72.;
    let begin = slint::LogicalPosition::new(
        230. + page.x + (from.left + from.right) / 2. * scale + ui.get_scroll_x(),
        offset_y + page.y + (from.top + from.bottom) / 2. * scale + ui.get_scroll_y(),
    );
    let edge = slint::LogicalPosition::new(begin.x, 850. - 32. - 5.);
    ui.window().dispatch_event(WindowEvent::PointerPressed {
        position: begin,
        button: PointerEventButton::Left,
    });
    ui.window()
        .dispatch_event(WindowEvent::PointerMoved { position: edge });
    for _ in 0..45 {
        state.borrow_mut().tick(&ui);
    }
    assert!(
        ui.get_scroll_y() < -500.,
        "autoscroll did not advance: {}",
        ui.get_scroll_y()
    );
    ui.window().dispatch_event(WindowEvent::PointerReleased {
        position: edge,
        button: PointerEventButton::Left,
    });
    wait(&mut state.borrow_mut(), &ui, |_, ui| {
        ui.get_selection_text().contains("\n\n")
    });
    assert!(state.borrow().viewport.pointer.is_none());
    let stopped = ui.get_scroll_y();
    for _ in 0..3 {
        state.borrow_mut().tick(&ui);
    }
    assert_eq!(stopped, ui.get_scroll_y());
    state.borrow_mut().reader_pointer(&ui, 0., 0., 0);
    state
        .borrow_mut()
        .reader_pointer(&ui, page.x + 100., page.y + 200., 1);
    assert!(state.borrow().viewport.pointer.is_none());
    assert!(ui.get_selection_text().is_empty());
    state
        .borrow_mut()
        .reader_pointer(&ui, page.x + 100., page.y + 200., 0);
    state.borrow_mut().reader_pointer(&ui, 0., 0., 3);
    assert!(state.borrow().viewport.pointer.is_none());
    crate::capture::snapshot(&ui, "navigation-autoscroll").unwrap();
    ui.window().set_size(slint::LogicalSize::new(680., 480.));
    state.borrow_mut().tick(&ui);
    crate::capture::snapshot(&ui, "navigation-small").unwrap();
    ui.window().set_size(slint::LogicalSize::new(1180., 850.));
    let before_restricted = clipboard.borrow().clone();
    state.borrow_mut().open(&ui, fixture("restricted-copy.pdf"));
    wait(&mut state.borrow_mut(), &ui, |_, ui| {
        ui.get_password_required()
    });
    state.borrow_mut().password(&ui, "pdfree-test".into());
    wait(&mut state.borrow_mut(), &ui, |_, ui| ui.get_ready());
    assert!(!ui.get_can_copy());
    assert!(ui.get_selection_text().is_empty());
    ui.set_selection_text("must not copy".into());
    ui.invoke_copy_selection();
    assert_eq!(*clipboard.borrow(), before_restricted);
    state.borrow_mut().open(&ui, fixture("malformed.pdf"));
    wait(&mut state.borrow_mut(), &ui, |_, ui| !ui.get_loading());
    assert!(!ui.get_ready());
    state.borrow_mut().open(&ui, fixture("text.pdf"));
    wait(&mut state.borrow_mut(), &ui, |_, ui| ui.get_ready());
    editing_flows(&state, &ui, &window);
    ui.hide().unwrap();
}

fn annotation_count(state: &State) -> usize {
    state.editor.notes.values().map(Vec::len).sum()
}

#[track_caller]
fn wait_annotations(state: &Rc<RefCell<State>>, ui: &AppWindow, count: usize) {
    wait(&mut state.borrow_mut(), ui, |state, ui| {
        !ui.get_file_busy() && annotation_count(state) == count
    });
}

fn edit_action(state: &Rc<RefCell<State>>, ui: &AppWindow, action: &str) {
    let revision = state.borrow().editor.revision;
    state.borrow_mut().action(ui, action);
    wait(&mut state.borrow_mut(), ui, |state, ui| {
        !ui.get_file_busy() && state.editor.revision != revision
    });
}

fn settle_view(
    state: &Rc<RefCell<State>>,
    ui: &AppWindow,
    window: &MinimalSoftwareWindow,
    buffer: &mut [slint::Rgb8Pixel],
) {
    for _ in 0..4 {
        state.borrow_mut().tick(ui);
        window.draw_if_needed(|renderer| {
            renderer.render(buffer, 1180);
        });
    }
}

fn press_key(ui: &AppWindow, text: slint::SharedString) {
    ui.window()
        .dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
    ui.window()
        .dispatch_event(WindowEvent::KeyReleased { text });
}

fn editing_flows(state: &Rc<RefCell<State>>, ui: &AppWindow, window: &Rc<MinimalSoftwareWindow>) {
    let root =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../benchmarks/runs/annotations-tests");
    let directory = root.join(format!(
        "{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&directory).unwrap();
    let directory = std::fs::canonicalize(directory).unwrap();
    let source = directory.join("source.pdf");
    std::fs::copy(fixture("text.pdf"), &source).unwrap();
    let original = std::fs::read(&source).unwrap();
    state.borrow_mut().open(ui, source.clone());
    wait(&mut state.borrow_mut(), ui, |state, ui| {
        ui.get_ready() && state.tools.test_text(0).is_some()
    });
    let callback_state = state.clone();
    let weak = ui.as_weak();
    ui.on_action(move |action| {
        callback_state
            .borrow_mut()
            .action(&weak.upgrade().unwrap(), action.as_str())
    });
    let callback_state = state.clone();
    let weak = ui.as_weak();
    ui.on_rename_submit(move |name| {
        callback_state
            .borrow_mut()
            .rename(&weak.upgrade().unwrap(), name.to_string())
    });
    let callback_state = state.clone();
    let weak = ui.as_weak();
    ui.on_note_submit(move |text| {
        callback_state
            .borrow_mut()
            .note_submit(&weak.upgrade().unwrap(), text.to_string())
    });
    let callback_state = state.clone();
    let weak = ui.as_weak();
    ui.on_page_point(move |page, x, y| {
        callback_state
            .borrow_mut()
            .page_point(&weak.upgrade().unwrap(), page as usize, x, y)
    });
    let callback_state = state.clone();
    let weak = ui.as_weak();
    ui.on_annotation_click(move |index| {
        callback_state
            .borrow_mut()
            .annotation_click(&weak.upgrade().unwrap(), index)
    });

    let text = state.borrow().tools.test_text(0).unwrap();
    let a = text.glyphs[0].bounds;
    let b = text.glyphs[5].bounds;
    state.borrow_mut().select_text(
        ui,
        0,
        a.left * 96.0 / 72.0,
        (a.top + a.bottom) / 2.0 * 96.0 / 72.0,
        0,
    );
    state.borrow_mut().select_text(
        ui,
        0,
        b.right * 96.0 / 72.0,
        (b.top + b.bottom) / 2.0 * 96.0 / 72.0,
        2,
    );
    let original_width = state.borrow().viewport.sizes[0].width;
    let clipped_width = (a.left + b.right) / 2.0;
    state.borrow_mut().viewport.sizes[0].width = clipped_width;
    ui.window().dispatch_event(WindowEvent::Resized {
        size: slint::LogicalSize::new(680., 480.),
    });
    slint::platform::update_timers_and_animations();
    state.borrow_mut().tick(ui);
    assert!(!ui.get_toolbar_wide());
    ui.set_highlight_color(2);
    ui.set_highlight_opacity(2);
    edit_action(state, ui, "annotate-highlight");
    ui.window().dispatch_event(WindowEvent::Resized {
        size: slint::LogicalSize::new(1180., 850.),
    });
    slint::platform::update_timers_and_animations();
    state.borrow_mut().tick(ui);
    wait_annotations(state, ui, 1);
    assert!(state.borrow().editor.notes.values().flatten().any(|a| matches!(&a.annotation,viewer_core::Annotation::Highlight{rects,..} if rects.iter().all(|r|r.right<=clipped_width&&r.left>=0.0))));
    assert!(
        state.borrow().editor.notes.values().flatten().any(|a| matches!(&a.annotation, viewer_core::Annotation::Highlight { rgb, opacity, .. } if (rgb[0] - 0.3).abs() < 0.01 && (rgb[1] - 0.6).abs() < 0.01 && (rgb[2] - 1.0).abs() < 0.01 && (*opacity - 0.6).abs() < 0.001)),
        "compact-width highlight creation must use the selected color and opacity"
    );
    // Only owned fixture copies are edited; the source remains unchanged until save.
    assert_eq!(std::fs::read(&source).unwrap(), original);
    assert!(ui.get_dirty_document());
    edit_action(state, ui, "undo");
    wait_annotations(state, ui, 0);
    assert!(!ui.get_dirty_document());
    edit_action(state, ui, "redo");
    wait_annotations(state, ui, 1);
    assert!(ui.get_dirty_document());
    assert_eq!(state.borrow().viewport.sizes[0].width, original_width);

    let mut buffer = vec![slint::Rgb8Pixel::default(); 1770 * 1275];
    window.draw_if_needed(|renderer| {
        renderer.render(&mut buffer, 1770);
    });
    let click = |position| {
        ui.window().dispatch_event(WindowEvent::PointerPressed {
            position,
            button: PointerEventButton::Left,
        });
        ui.window().dispatch_event(WindowEvent::PointerReleased {
            position,
            button: PointerEventButton::Left,
        });
    };
    click(slint::LogicalPosition::new(200.0, 32.0));
    click(slint::LogicalPosition::new(200.0, 32.0));
    assert!(
        ui.get_rename_active(),
        "document-name double click should enter inline rename"
    );
    crate::capture::snapshot(ui, "annotation-inline-rename").unwrap();
    ui.set_rename_text("cancelled".into());
    press_key(ui, Key::Escape.into());
    assert!(!ui.get_rename_active());
    assert!(source.exists());
    assert_eq!(std::fs::read(&source).unwrap(), original);
    state.borrow_mut().action(ui, "rename-start");
    ui.set_rename_text("Renamed document".into());
    press_key(ui, Key::Return.into());
    wait(&mut state.borrow_mut(), ui, |_, ui| !ui.get_file_busy());
    let renamed = directory.join("Renamed document.pdf");
    assert!(renamed.exists() && !source.exists());
    assert_eq!(ui.get_document_name(), "Renamed document.pdf");
    assert!(!ui.get_dirty_document(), "renaming saves native edits");
    wait_annotations(state, ui, 1);
    crate::capture::snapshot(ui, "annotation-renamed").unwrap();

    state.borrow_mut().action(ui, "annotate-note");
    state.borrow_mut().page_point(ui, 0, 150.0, 220.0);
    assert!(ui.get_note_visible());
    ui.invoke_note_submit("   ".into());
    assert!(ui.get_note_visible());
    assert!(ui.get_file_message().contains("16,384"));
    let revision = state.borrow().editor.revision;
    ui.invoke_note_submit("A note — café 日本語\nSecond line".into());
    wait(&mut state.borrow_mut(), ui, |state, ui| {
        !ui.get_file_busy() && state.editor.revision != revision
    });
    wait_annotations(state, ui, 2);
    assert!(!ui.get_note_visible());
    let note_index = state
        .borrow()
        .editor
        .notes
        .values()
        .flatten()
        .position(|a| matches!(a.annotation, viewer_core::Annotation::Note { .. }))
        .unwrap() as i32;
    state.borrow_mut().annotation_click(ui, note_index);
    assert!(ui.get_note_visible() && !ui.get_note_read_only());
    let revision = state.borrow().editor.revision;
    ui.invoke_note_submit("Edited note — café 日本語\nSecond line".into());
    wait(&mut state.borrow_mut(), ui, |state, ui| {
        !ui.get_file_busy() && state.editor.revision != revision
    });
    wait_annotations(state, ui, 2);
    edit_action(state, ui, "undo");
    wait_annotations(state, ui, 2);
    assert!(state.borrow().editor.notes.values().flatten().any(|a|matches!(&a.annotation,viewer_core::Annotation::Note{text,..} if text.starts_with("A note"))));
    edit_action(state, ui, "redo");
    wait_annotations(state, ui, 2);
    assert!(state.borrow().editor.notes.values().flatten().any(|a|matches!(&a.annotation,viewer_core::Annotation::Note{text,..} if text.starts_with("Edited note"))));
    state.borrow_mut().action(ui, "rename-start");
    state.borrow_mut().rename(ui, "Renamed document.pdf".into());
    wait(&mut state.borrow_mut(), ui, |_, ui| !ui.get_file_busy());
    assert!(!ui.get_dirty_document());
    let checkpoint = std::fs::read(&renamed).unwrap();
    std::fs::write(directory.join("rename-checkpoint.pdf"), &checkpoint).unwrap();
    let target = directory.join("annotated.pdf");
    state.borrow_mut().save_as(ui, target.clone());
    wait(&mut state.borrow_mut(), ui, |_, ui| !ui.get_file_busy());
    assert!(target.exists());
    assert_eq!(
        state.borrow().document.path.as_ref(),
        Some(&target),
        "Save As switches the active file"
    );
    assert!(!ui.get_dirty_document());
    assert_eq!(std::fs::read(&renamed).unwrap(), checkpoint);

    // Reopened saved annotations remain editable, with native ordinals independent of UI indices.
    state.borrow_mut().request_open(ui, target.clone());
    wait(&mut state.borrow_mut(), ui, |state, ui| {
        ui.get_ready() && annotation_count(state) == 2 && ui.get_tiles().row_count() > 0
    });
    let note_index = state
        .borrow()
        .editor
        .notes
        .values()
        .flatten()
        .position(|a| matches!(a.annotation, viewer_core::Annotation::Note { .. }))
        .unwrap() as i32;
    ui.invoke_annotation_click(note_index);
    assert!(ui.get_note_visible() && !ui.get_note_read_only() && ui.get_annotation_editable());
    assert!(ui.get_note_text().contains("日本語"));
    crate::capture::snapshot(ui, "annotation-saved-note").unwrap();
    edit_action(state, ui, "delete-annotation");
    wait_annotations(state, ui, 1);
    edit_action(state, ui, "undo");
    wait_annotations(state, ui, 2);
    let highlight_index = state
        .borrow()
        .editor
        .notes
        .values()
        .flatten()
        .position(|a| matches!(a.annotation, viewer_core::Annotation::Highlight { .. }))
        .unwrap() as i32;
    let original_highlight_rgb = state
        .borrow()
        .editor
        .notes
        .values()
        .flatten()
        .nth(highlight_index as usize)
        .unwrap()
        .rgb;
    state.borrow_mut().annotation_click(ui, highlight_index);
    assert!(ui.get_highlight_visible() && ui.get_annotation_editable());
    edit_action(state, ui, "highlight-green");
    wait_annotations(state, ui, 2);
    assert!(
        state
            .borrow()
            .editor
            .notes
            .values()
            .flatten()
            .any(
                |a| matches!(a.annotation, viewer_core::Annotation::Highlight { .. })
                    && (a.rgb[0] - 0.3).abs() < 0.02
                    && (a.rgb[1] - 1.0).abs() < 0.02
            )
    );
    edit_action(state, ui, "undo");
    wait_annotations(state, ui, 2);
    assert!(state.borrow().editor.notes.values().flatten().any(|a| {
        matches!(a.annotation, viewer_core::Annotation::Highlight { .. })
            && a.rgb
                .iter()
                .zip(original_highlight_rgb)
                .all(|(actual, original)| (actual - original).abs() < 0.02)
    }));

    // Real Ctrl+S updates this owned PDF directly rather than requesting Save As.
    let note_index = state
        .borrow()
        .editor
        .notes
        .values()
        .flatten()
        .position(|a| matches!(a.annotation, viewer_core::Annotation::Note { .. }))
        .unwrap() as i32;
    state.borrow_mut().annotation_click(ui, note_index);
    let revision = state.borrow().editor.revision;
    ui.invoke_note_submit("Edited note — café 日本語\nSecond line\nSaved with Ctrl+S".into());
    wait(&mut state.borrow_mut(), ui, |state, ui| {
        !ui.get_file_busy() && state.editor.revision != revision
    });
    wait_annotations(state, ui, 2);
    ui.invoke_focus_document();
    ui.window().dispatch_event(WindowEvent::KeyPressed {
        text: Key::Control.into(),
    });
    press_key(ui, "s".into());
    ui.window().dispatch_event(WindowEvent::KeyReleased {
        text: Key::Control.into(),
    });
    wait(&mut state.borrow_mut(), ui, |_, ui| !ui.get_file_busy());
    assert!(!ui.get_dirty_document());
    assert!(state.borrow_mut().take_save_dialog().is_none());
    assert_eq!(state.borrow().document.path.as_ref(), Some(&target));
    assert_eq!(std::fs::read(&renamed).unwrap(), checkpoint);

    // Pending open/close blocks undo and saves before an explicitly authorized close.
    edit_action(state, ui, "undo");
    assert!(ui.get_dirty_document());
    state.borrow_mut().request_open(ui, fixture("office.pdf"));
    assert!(ui.get_pending_open());
    let revision = state.borrow().editor.revision;
    state.borrow_mut().action(ui, "undo");
    assert_eq!(state.borrow().editor.revision, revision);
    state.borrow_mut().action(ui, "pending-cancel");
    assert!(!ui.get_pending_open());
    state.borrow_mut().action(ui, "page-tools");
    assert!(ui.get_page_tools_visible());
    ui.set_settings_visible(true);
    ui.set_help_title("Settings".into());
    assert!(!state.borrow_mut().request_close(ui));
    assert!(ui.get_pending_open() && ui.get_pending_close());
    assert!(!ui.get_page_tools_visible());
    assert!(!ui.get_settings_visible());
    assert!(ui.get_help_title().is_empty());
    state.borrow_mut().action(ui, "pending-cancel");
    assert!(!ui.get_pending_open() && ui.get_dirty_document());
    assert!(!state.borrow_mut().request_close(ui));
    assert!(ui.get_pending_open() && ui.get_pending_close());
    state.borrow_mut().action(ui, "pending-save");
    wait(&mut state.borrow_mut(), ui, |_, ui| {
        !ui.get_file_busy() && !ui.get_pending_open()
    });
    assert!(state.borrow_mut().take_close_request());
    assert!(!ui.get_dirty_document());

    // Page operations and exports use a separate owned multi-page fixture copy.
    let pages_source = directory.join("pages.pdf");
    std::fs::copy(fixture("office.pdf"), &pages_source).unwrap();
    let pages_original = std::fs::read(&pages_source).unwrap();
    state.borrow_mut().open(ui, pages_source.clone());
    wait(&mut state.borrow_mut(), ui, |_, ui| {
        ui.get_ready() && ui.get_page_count() == 20
    });
    assert!(ui.get_can_assemble() && ui.get_can_copy());
    state.borrow_mut().action(ui, "page-tools");
    assert!(ui.get_page_tools_visible());
    crate::capture::snapshot(ui, "page-tools").unwrap();
    ui.window().set_size(slint::LogicalSize::new(680.0, 480.0));
    state.borrow_mut().tick(ui);
    crate::capture::snapshot(ui, "page-tools-small").unwrap();
    ui.window().set_size(slint::LogicalSize::new(1180.0, 850.0));
    state.borrow_mut().tick(ui);
    edit_action(state, ui, "blank-page");
    assert_eq!(ui.get_page_count(), 21);
    assert_eq!(ui.get_page_entry(), "2");
    assert!(
        ui.get_page_tools_message().contains("Inserted blank page")
            && ui
                .get_page_tools_message()
                .contains(&crate::shortcuts::save_hint())
            && !ui.get_page_tools_error()
    );
    state.borrow_mut().action(ui, "page-tools");
    ui.set_page_range("2".into());
    edit_action(state, ui, "rotate-right");
    wait(&mut state.borrow_mut(), ui, |state, _| {
        state.viewport.sizes[1].width > state.viewport.sizes[1].height
    });
    state.borrow_mut().action(ui, "page-tools");
    ui.set_move_to("3".into());
    edit_action(state, ui, "move-page");
    assert_eq!(ui.get_page_entry(), "3");
    state.borrow_mut().action(ui, "page-tools");
    ui.set_page_range("0".into());
    state.borrow_mut().action(ui, "delete-pages");
    assert!(ui.get_delete_pages_preview().is_empty());
    ui.set_page_range("1-21".into());
    state.borrow_mut().action(ui, "delete-pages");
    assert!(
        ui.get_page_tools_message()
            .contains("Keep at least one page")
    );
    ui.set_page_range("3,3".into());
    state.borrow_mut().action(ui, "delete-pages");
    assert_eq!(ui.get_delete_pages_preview(), "3");
    assert_eq!(ui.get_delete_pages_count(), 1);
    assert_eq!(ui.get_page_count(), 21);
    press_key(ui, Key::Escape.into());
    assert_eq!(ui.get_page_count(), 21);
    assert!(ui.get_delete_pages_preview().is_empty());
    state.borrow_mut().action(ui, "delete-pages");
    // A changed field must not alter the stored scope.
    ui.set_page_range("1-21".into());
    edit_action(state, ui, "confirm-delete-pages");
    assert_eq!(ui.get_page_count(), 20);
    edit_action(state, ui, "undo");
    assert_eq!(ui.get_page_count(), 21);
    edit_action(state, ui, "undo");
    edit_action(state, ui, "undo");
    edit_action(state, ui, "undo");
    assert_eq!(ui.get_page_count(), 20);
    assert!(!ui.get_dirty_document());
    assert_eq!(std::fs::read(&pages_source).unwrap(), pages_original);

    state.borrow_mut().navigate(ui, 0);
    state.borrow_mut().action(ui, "page-tools");
    ui.set_page_range("1-2,4".into());
    state.borrow_mut().action(ui, "extract-pages");
    let (document, kind, _) = state.borrow_mut().take_tool_dialog().unwrap();
    assert!(matches!(kind, super::ToolDialog::Extract));
    let extracted = directory.join("extracted.pdf");
    state
        .borrow_mut()
        .tool_dialog_result(ui, document, kind, vec![extracted.clone()]);
    wait(&mut state.borrow_mut(), ui, |_, ui| !ui.get_file_busy());
    assert!(extracted.exists());
    assert_eq!(state.borrow().document.path.as_ref(), Some(&pages_source));
    assert!(!ui.get_dirty_document());
    let split_directory = directory.join("split");
    std::fs::create_dir(&split_directory).unwrap();
    state.borrow_mut().action(ui, "page-tools");
    state.borrow_mut().action(ui, "split-pdf");
    let (document, kind, _) = state.borrow_mut().take_tool_dialog().unwrap();
    assert!(matches!(kind, super::ToolDialog::Split));
    state
        .borrow_mut()
        .tool_dialog_result(ui, document, kind, vec![split_directory.clone()]);
    wait(&mut state.borrow_mut(), ui, |_, ui| !ui.get_file_busy());
    assert!(split_directory.join("pages-part-1.pdf").exists());
    assert!(split_directory.join("pages-part-2.pdf").exists());
    assert_eq!(std::fs::read(&pages_source).unwrap(), pages_original);
    state.borrow_mut().open(ui, extracted);
    wait(&mut state.borrow_mut(), ui, |_, ui| ui.get_ready());
    assert_eq!(ui.get_page_count(), 3);
    state
        .borrow_mut()
        .open(ui, split_directory.join("pages-part-1.pdf"));
    wait(&mut state.borrow_mut(), ui, |_, ui| ui.get_ready());
    assert_eq!(ui.get_page_count(), 1);
    state
        .borrow_mut()
        .open(ui, split_directory.join("pages-part-2.pdf"));
    wait(&mut state.borrow_mut(), ui, |_, ui| ui.get_ready());
    assert_eq!(ui.get_page_count(), 19);
}

#[test]
#[serial]
fn workbench_accessible_text_and_runnable_deck_selection() {
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(TestPlatform {
        window,
        clipboard: Rc::new(RefCell::new(String::new())),
    }))
    .unwrap();
    let ui = AppWindow::new().unwrap();
    ui.show().unwrap();
    let mut state = State::new(Trace::new(Instant::now(), None).unwrap(), false);
    state.action(&ui, "command-deck");
    state.update_deck(&ui, "Read page text");
    assert_eq!(ui.get_deck_index(), -1);
    assert!(!ui.get_deck_rows().row_data(0).unwrap().available);
    state.step_deck(&ui, 1);
    assert_eq!(ui.get_deck_index(), -1);
    state.update_deck(&ui, "");
    state.step_deck(&ui, 1);
    assert_eq!(ui.get_deck_index(), 0);
    state.side_deck(&ui, 1);
    assert_eq!(ui.get_deck_index(), 0);
    ui.invoke_dismiss_deck();

    state.open(&ui, fixture("navigation.pdf"));
    wait(&mut state, &ui, |_, u| u.get_ready());
    state.action(&ui, "read-page-text");
    wait(&mut state, &ui, |_, u| !u.get_page_text_body().is_empty());
    assert!(ui.get_page_text_body().contains("PDFree navigation page 1"));
    let actions = Rc::new(RefCell::new(Vec::new()));
    let observed = actions.clone();
    ui.on_action(move |action| observed.borrow_mut().push(action));
    press_key(&ui, Key::Tab.into());
    assert!(!ui.get_focused_page_text());
    press_key(&ui, Key::PageDown.into());
    assert!(actions.borrow().is_empty());
    state.action(&ui, "page-text-next");
    assert_eq!(ui.get_page_text_number(), 2);
    let stale = Event::Text {
        document: state.document.document,
        page: 0,
        text: std::sync::Arc::new(viewer_core::PageText::default()),
    };
    let before = ui.get_page_text_status();
    state.tools.event(&ui, state.document.document, &stale);
    assert_eq!(ui.get_page_text_status(), before);
    wait(&mut state, &ui, |_, u| {
        u.get_page_text_body().contains("PDFree navigation page 2")
    });
    let failed = Event::ReaderError {
        document: state.document.document,
        operation: "text",
        page: Some(1),
        message: "fixture error".into(),
    };
    state.tools.event(&ui, state.document.document, &failed);
    assert!(ui.get_page_text_status().starts_with("Could not read text"));
    assert!(ui.get_page_text_body().is_empty());
    state.action(&ui, "close-page-text");
    assert!(!ui.get_page_text_visible() && ui.get_page_text_body().is_empty());

    // The raster benchmark's scan.pdf also has a selectable text heading.
    // Build a genuinely image-only page with a one-pixel raster XObject.
    let content = "q 72 0 0 72 0 0 cm /Im0 Do Q\n";
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
        "<< /Type /Pages /Count 1 /Kids [3 0 R] >>".to_owned(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 72 72] /Resources << /XObject << /Im0 4 0 R >> >> /Contents 5 0 R >>".to_owned(),
        "<< /Type /XObject /Subtype /Image /Width 1 /Height 1 /ColorSpace /DeviceGray /BitsPerComponent 8 /Length 1 >>\nstream\nX\nendstream".to_owned(),
        format!("<< /Length {} >>\nstream\n{content}endstream", content.len()),
    ];
    let mut pdf = "%PDF-1.7\n".to_owned();
    let mut xref = "xref\n0 6\n0000000000 65535 f \n".to_owned();
    for (i, object) in objects.iter().enumerate() {
        use std::fmt::Write as _;
        writeln!(xref, "{:010} 00000 n ", pdf.len()).unwrap();
        writeln!(pdf, "{} 0 obj\n{object}\nendobj", i + 1).unwrap();
    }
    let offset = pdf.len();
    pdf.push_str(&format!(
        "{xref}trailer\n<< /Size 6 /Root 1 0 R >>\nstartxref\n{offset}\n%%EOF\n"
    ));
    let image_only =
        std::env::temp_dir().join(format!("pdfree-page-text-{}.pdf", std::process::id()));
    std::fs::write(&image_only, pdf).unwrap();
    state.open(&ui, image_only.clone());
    wait(&mut state, &ui, |_, u| u.get_ready());
    state.action(&ui, "read-page-text");
    wait(&mut state, &ui, |_, u| {
        u.get_page_text_status().starts_with("No readable text")
    });
    state.open(&ui, fixture("restricted-copy.pdf"));
    wait(&mut state, &ui, |_, u| u.get_password_required());
    state.password(&ui, "pdfree-test".into());
    wait(&mut state, &ui, |_, u| u.get_ready());
    state.action(&ui, "read-page-text");
    assert!(ui.get_page_text_status().contains("does not permit"));
    assert!(ui.get_page_text_body().is_empty());
    // The restricted fixture cannot assemble pages, so use the navigation fixture
    // for the compact and deletion-preview checks.
    state.open(&ui, fixture("navigation.pdf"));
    wait(&mut state, &ui, |_, u| u.get_ready());
    ui.window().dispatch_event(WindowEvent::Resized {
        size: slint::LogicalSize::new(680., 480.),
    });
    slint::platform::update_timers_and_animations();
    assert!(ui.get_compact_layout());
    ui.window().dispatch_event(WindowEvent::Resized {
        size: slint::LogicalSize::new(820., 720.),
    });
    slint::platform::update_timers_and_animations();
    assert!(ui.get_compact_layout());
    ui.invoke_show_page_picker();
    assert!(ui.get_page_menu_visible());
    ui.set_page_menu_visible(false);
    assert!(!ui.get_page_menu_visible());
    assert!(!ui.get_page_text_visible());
    state.action(&ui, "page-tools");
    state.action(&ui, "delete-pages");
    assert_eq!(ui.get_delete_pages_preview(), "1");
    assert_eq!(ui.get_delete_pages_count(), 1);
    state.action(&ui, "cancel-delete-pages");
    assert!(ui.get_delete_pages_preview().is_empty());
    assert!(ui.get_page_tools_visible());
    state.action(&ui, "close-page-tools");
    ui.window().dispatch_event(WindowEvent::Resized {
        size: slint::LogicalSize::new(1180., 850.),
    });
    slint::platform::update_timers_and_animations();
    assert!(!ui.get_compact_layout());
    drop(state);
    std::fs::remove_file(image_only).unwrap();
}

#[test]
#[serial]
fn zoom_keeps_the_scroll_in_a_page_gap_after_layout_refresh() {
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(TestPlatform {
        window,
        clipboard: Rc::new(RefCell::new(String::new())),
    }))
    .unwrap();
    let ui = AppWindow::new().unwrap();
    ui.window().set_size(slint::LogicalSize::new(1180., 850.));
    ui.show().unwrap();
    let mut viewport = ViewportManager::new();
    viewport.sizes = vec![viewer_core::PageSize::new(612., 792.); 2];
    viewport.zoom = 1.25;
    let width = (ui.get_view_width() - 14.).max(1.);
    viewport.layout = viewer_core::Layout::new(&viewport.sizes, viewport.zoom, width);
    ui.set_document_height(viewport.layout.height);
    ui.set_document_width(viewport.layout.width);
    ui.set_scroll_y(-1450.);
    viewport.apply_zoom(&ui, 1., ui.get_view_width() / 2., 400.);
    let scroll_y = -ui.get_scroll_y();
    assert!((scroll_y - 1088.).abs() < 0.01);
    let view = Viewport {
        width,
        height: ui.get_view_height(),
        scroll_x: -ui.get_scroll_x(),
        scroll_y,
        zoom: viewport.zoom,
        dpi: 1.,
    };
    assert!(viewport.refresh_layout(&ui, &view));
    assert_eq!(-ui.get_scroll_y(), scroll_y);
}

#[test]
#[serial]
fn workbench_routes_large_document_navigation_guarded_close_and_local_recents() {
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(TestPlatform {
        window,
        clipboard: Rc::new(RefCell::new(String::new())),
    }))
    .unwrap();
    let ui = AppWindow::new().unwrap();
    ui.window().set_size(slint::LogicalSize::new(1180., 850.));
    ui.show().unwrap();
    let mut state = State::new(Trace::new(Instant::now(), None).unwrap(), false);
    assert!(!ui.get_recents_enabled());
    state.request_drop(&ui, fixture("manifest.json"));
    assert!(!ui.get_loading());
    state.request_drop(&ui, fixture("thousand.pdf"));
    wait(&mut state, &ui, |_, u| u.get_page_count() == 1000);
    assert_eq!(ui.get_recent_paths().row_count(), 0);
    ui.invoke_show_page_picker();
    assert!(ui.get_page_menu_visible());
    press_key(&ui, Key::Escape.into());
    assert!(!ui.get_page_menu_visible());
    assert!(!state.go_to_page(&ui, "1001"));
    assert!(ui.get_page_error().contains("1000"));
    assert_eq!(ui.get_current_page_number(), 1);
    state.action(&ui, "command-deck");
    ui.set_deck_query("743".into());
    state.update_deck(&ui, "743");
    assert_eq!(
        ui.get_deck_rows().row_data(0).unwrap().label,
        "Go to page 743"
    );
    crate::capture::snapshot(&ui, "workbench-command-deck").unwrap();
    assert!(state.accept_deck(&ui, 0).is_none());
    wait(&mut state, &ui, |_, u| u.get_current_page_number() == 743);
    assert!(!ui.get_deck_visible());

    state.action(&ui, "toggle-recents");
    state.action(&ui, "fit-page");
    assert!(ui.get_fit_page());
    state.request_drop(&ui, fixture("office.pdf"));
    assert!(!ui.get_fit_page());
    wait(&mut state, &ui, |_, u| u.get_page_count() == 20);
    assert_eq!(ui.get_recent_paths().row_count(), 1);
    assert_eq!(crate::settings::snapshot(&ui).recent_paths.len(), 1);

    // A deck row and subsequent removal prompt both keep their original path.
    let present = ui.get_recent_paths().row_data(0).unwrap();
    let missing: slint::SharedString = fixture("missing-recent.pdf")
        .to_string_lossy()
        .as_ref()
        .into();
    crate::settings::set_recents(&ui, vec![missing.clone(), present.clone()]);
    state.action(&ui, "command-deck");
    state.update_deck(&ui, "missing-recent.pdf");
    crate::settings::set_recents(&ui, vec![present.clone(), missing.clone()]);
    state.accept_deck(&ui, 0);
    assert_eq!(ui.get_missing_recent(), missing);
    crate::settings::set_recents(&ui, vec![missing, present.clone()]);
    state.action(&ui, "remove-missing-recent");
    assert_eq!(
        ui.get_recent_paths().iter().collect::<Vec<_>>(),
        vec![present]
    );

    // The reader requests a seventeenth page without evicting any of the selection.
    let scale = state.viewport.zoom * 96. / 72.;
    state.select_text(&ui, 0, 0., 0., 0);
    state.select_text(&ui, 15, 610. * scale, 790. * scale, 2);
    wait(&mut state, &ui, |s, u| {
        (0..16).all(|page| s.tools.test_text(page).is_some()) && !u.get_selection_text().is_empty()
    });
    let selection = ui.get_selection_text();
    state.navigate(&ui, 16);
    wait(&mut state, &ui, |_, u| u.get_current_page_number() == 17);
    state.action(&ui, "read-page-text");
    wait(&mut state, &ui, |_, u| !u.get_page_text_body().is_empty());
    assert_eq!(ui.get_selection_text(), selection);
    state.action(&ui, "close-page-text");
    assert_eq!(ui.get_selection_text(), selection);
    assert!(state.tools.test_text(15).is_some());

    state.action(&ui, "fit-width");
    let zoom = state.viewport.zoom;
    ui.window().dispatch_event(WindowEvent::Resized {
        size: slint::LogicalSize::new(900., 850.),
    });
    wait(&mut state, &ui, |s, _| s.viewport.zoom < zoom);
    state.action(&ui, "zoom-in");
    assert!(!state.viewport.fit_width);
    ui.set_search_query("PDFREE FIXTURE".into());
    state.search(&ui, "PDFREE FIXTURE".into());
    wait(&mut state, &ui, |_, u| {
        u.get_map_ticks().iter().any(|tick| tick.search)
            && !u.get_search_status().contains("searching")
    });
    state.action(&ui, "command-deck");
    state.update_deck(&ui, "find");
    assert!(
        ui.get_deck_rows()
            .iter()
            .any(|row| row.label.starts_with("Find match"))
    );
    // Filtering out earlier hits renumbers only the display, and a new
    // search cannot make an old row activate its replacement hit.
    state.update_deck(&ui, "2");
    let hits: Vec<_> = ui
        .get_deck_rows()
        .iter()
        .enumerate()
        .filter(|(_, row)| row.label.starts_with("Find match"))
        .collect();
    assert!(hits.len() >= 2);
    for (n, (_, row)) in hits.iter().enumerate() {
        assert!(row.label.starts_with(&format!("Find match {} ·", n + 1)));
    }
    let index = hits[0].0;
    state.search(&ui, "FIXTURE".into());
    wait(&mut state, &ui, |s, _| !s.tools.hits().is_empty());
    let scroll_y = ui.get_scroll_y();
    state.accept_deck(&ui, index);
    assert_eq!(ui.get_scroll_y(), scroll_y);
    assert!(ui.get_deck_visible());
    ui.invoke_dismiss_deck();
    state.action(&ui, "toggle-recents");
    assert!(crate::settings::snapshot(&ui).recent_paths.is_empty());
    state.action(&ui, "blank-page");
    wait(&mut state, &ui, |_, u| {
        u.get_dirty_document() && !u.get_file_busy()
    });
    state.action(&ui, "close-document");
    assert!(ui.get_pending_open() && ui.get_pending_unload());
    state.action(&ui, "pending-cancel");
    assert!(ui.get_ready() && ui.get_dirty_document() && !ui.get_pending_unload());
    state.request_drop(&ui, fixture("thousand.pdf"));
    assert!(ui.get_pending_open() && !ui.get_pending_unload());
    state.action(&ui, "pending-cancel");
    state.action(&ui, "close-document");
    state.action(&ui, "pending-discard");
    assert!(state.document.path.is_none());
    for _ in 0..16 {
        state.tick(&ui);
    }
    assert!(!ui.get_ready() && !ui.get_loading() && !ui.get_dirty_document());
    assert_eq!(ui.get_map_ticks().row_count(), 0);
    assert_eq!(ui.get_pages().row_count(), 0);
    assert!(!state.take_close_request());
}

#[test]
#[serial]
fn print_waits_for_the_completion_check_and_each_issue_row_jumps_to_its_field() {
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(TestPlatform {
        window,
        clipboard: Rc::new(RefCell::new(String::new())),
    }))
    .unwrap();
    let ui = new_window().unwrap();
    ui.window().set_size(slint::LogicalSize::new(1180., 850.));
    ui.show().unwrap();
    let state = Rc::new(RefCell::new(State::new(
        Trace::new(Instant::now(), None).unwrap(),
        false,
    )));
    let callback = state.clone();
    let weak = ui.as_weak();
    ui.on_form_issue_select(move |index| {
        callback
            .borrow_mut()
            .form_issue_select(&weak.upgrade().unwrap(), index)
    });
    state.borrow_mut().open(&ui, fixture("office.pdf"));
    wait(&mut state.borrow_mut(), &ui, |_, u| u.get_ready());
    state.borrow_mut().action(&ui, "form-prepare");
    state.borrow_mut().submit_edit(
        &ui,
        pdf_engine::EditCommand::Form(viewer_core::FormEdit::Create(vec![
            viewer_core::FieldSpec {
                page: 4,
                name: "witness".into(),
                label: "Witness".into(),
                kind: viewer_core::FieldKind::Text,
                rect: viewer_core::TextRect {
                    left: 40.,
                    top: 40.,
                    right: 240.,
                    bottom: 66.,
                },
                required: true,
                read_only: false,
                options: vec![],
                group: String::new(),
                review: false,
                date_format: "YYYY-MM-DD".into(),
                number_format: "1,234.56".into(),
                currency: String::new(),
                decimals: 2,
            },
        ])),
    );
    // Form edits keep the view, so load the field's page explicitly.
    wait(&mut state.borrow_mut(), &ui, |_, u| !u.get_file_busy());
    state.borrow_mut().navigate(&ui, 4);
    state.borrow_mut().form_refresh(&ui, &[4]);
    wait(&mut state.borrow_mut(), &ui, |s, u| {
        !u.get_file_busy() && s.forms.records.values().flatten().count() == 1
    });
    // Close the panel and go back to page 1, so the required field is on a
    // page that is not loaded when the check runs.
    state.borrow_mut().action(&ui, "form-close");
    state.borrow_mut().navigate(&ui, 0);
    state.borrow_mut().tick(&ui);
    // Prepare opens the panel without the automatic page detection that Fill
    // starts on a page with no fields.
    state.borrow_mut().action(&ui, "form-prepare");
    // Ask only for page 1, so the page 5 records are evicted at once instead
    // of waiting for a scroll that may keep them resident.
    state.borrow_mut().form_refresh(&ui, &[0]);
    assert!(
        !state.borrow().forms.records.contains_key(&4),
        "the required field page must not be loaded before the check"
    );

    // Print must not start while the form is incomplete.
    state.borrow_mut().action(&ui, "print");
    assert!(
        state.borrow().editor.printed.is_empty(),
        "print started before the completion check"
    );
    wait(&mut state.borrow_mut(), &ui, |_, u| {
        !u.get_form_checking() && u.get_form_issues().row_count() > 0
    });
    assert!(state.borrow().editor.printed.is_empty());
    assert_eq!(ui.get_form_check_action(), "Print");
    let row = ui.get_form_issues().row_data(0).unwrap();
    assert_eq!(row.title, "Page 5 · Witness");
    assert!(
        row.detail.contains("Required field is empty"),
        "{}",
        row.detail
    );
    assert!(
        ui.get_form_check_summary()
            .contains("1 required field is empty"),
        "{}",
        ui.get_form_check_summary()
    );
    assert_eq!(
        ui.get_form_mode(),
        1,
        "a gated check must show its problems"
    );
    crate::capture::snapshot(&ui, "form-check").unwrap();

    // The row jumps to the page and selects the field.
    assert_eq!(state.borrow().viewport.current_page, 0);
    ui.invoke_form_issue_select(0);
    wait(&mut state.borrow_mut(), &ui, |_, u| {
        u.get_form_selected() && u.get_form_name().as_str() == "witness"
    });
    assert_eq!(state.borrow().viewport.current_page, 4);

    // Filling the field makes the held print request continue on its own.
    ui.set_form_value("Ada Lovelace".into());
    state.borrow_mut().action(&ui, "form-commit");
    wait(&mut state.borrow_mut(), &ui, |s, u| {
        s.editor.printed.len() == 1 && u.get_form_issues().row_count() == 0
    });
    assert!(
        ui.get_form_check_summary().contains("complete"),
        "{}",
        ui.get_form_check_summary()
    );
}

#[test]
#[serial]
fn form_issue_rows_deduplicate_radio_groups_and_select_a_representative() {
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(TestPlatform {
        window,
        clipboard: Rc::new(RefCell::new(String::new())),
    }))
    .unwrap();
    let ui = new_window().unwrap();
    ui.window().set_size(slint::LogicalSize::new(1180., 850.));
    ui.show().unwrap();
    let state = Rc::new(RefCell::new(State::new(
        Trace::new(Instant::now(), None).unwrap(),
        false,
    )));
    let callback = state.clone();
    let weak = ui.as_weak();
    ui.on_action(move |action| {
        callback
            .borrow_mut()
            .action(&weak.upgrade().unwrap(), action.as_str())
    });
    let callback = state.clone();
    let weak = ui.as_weak();
    ui.on_form_issue_select(move |index| {
        callback
            .borrow_mut()
            .form_issue_select(&weak.upgrade().unwrap(), index)
    });
    state.borrow_mut().open(&ui, fixture("office.pdf"));
    wait(&mut state.borrow_mut(), &ui, |_, u| u.get_ready());
    state.borrow_mut().action(&ui, "form-prepare");
    let radio = |name: &str, label: &str, top: f32| viewer_core::FieldSpec {
        page: 1,
        name: name.into(),
        label: label.into(),
        kind: viewer_core::FieldKind::Radio,
        rect: viewer_core::TextRect {
            left: 40.,
            top,
            right: 56.,
            bottom: top + 16.,
        },
        required: true,
        read_only: false,
        options: vec![],
        group: "choice".into(),
        review: false,
        date_format: "YYYY-MM-DD".into(),
        number_format: "1,234.56".into(),
        currency: String::new(),
        decimals: 2,
    };
    state.borrow_mut().submit_edit(
        &ui,
        pdf_engine::EditCommand::Form(viewer_core::FormEdit::Create(vec![
            radio("option_standard", "Standard", 120.),
            radio("option_express", "Express", 160.),
        ])),
    );
    wait(&mut state.borrow_mut(), &ui, |s, u| {
        !u.get_file_busy() && s.forms.records.contains_key(&1)
    });
    // Clear the new selection before the check runs.
    state.borrow_mut().action(&ui, "form-close");
    state.borrow_mut().action(&ui, "form-prepare");
    // An unanswered radio group reports one issue, represented by its first
    // member. Individual choices remain available through the browser.
    state.borrow_mut().action(&ui, "form-check");
    wait(&mut state.borrow_mut(), &ui, |_, u| !u.get_form_checking());
    let issues = ui.get_form_issues();
    assert_eq!(issues.row_count(), 1);
    assert_eq!(issues.row_data(0).unwrap().title, "Page 2 · Standard");
    // Evict the radio page, so its issues must keep the member identity.
    state.borrow_mut().form_refresh(&ui, &[0]);
    wait(&mut state.borrow_mut(), &ui, |s, _| {
        !s.forms.records.contains_key(&1)
    });

    // The issue selects its representative member after the page reloads.
    ui.invoke_form_issue_select(0);
    wait(&mut state.borrow_mut(), &ui, |s, u| {
        s.forms.records.contains_key(&1)
            && u.get_form_selected()
            && u.get_form_label() == "Standard"
    });
    assert_eq!(state.borrow().viewport.current_page, 1);
}

#[test]
#[serial]
fn a_late_check_result_does_not_reopen_a_closed_form_panel() {
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(TestPlatform {
        window,
        clipboard: Rc::new(RefCell::new(String::new())),
    }))
    .unwrap();
    let ui = new_window().unwrap();
    ui.window().set_size(slint::LogicalSize::new(1180., 850.));
    ui.show().unwrap();
    let state = Rc::new(RefCell::new(State::new(
        Trace::new(Instant::now(), None).unwrap(),
        false,
    )));
    let target = std::env::temp_dir().join(format!("pdfree-late-check-{}.pdf", std::process::id()));
    let _ = std::fs::remove_file(&target);
    std::fs::copy(fixture("blank.pdf"), &target).unwrap();
    state.borrow_mut().open(&ui, target.clone());
    wait(&mut state.borrow_mut(), &ui, |_, u| u.get_ready());
    state.borrow_mut().action(&ui, "form-prepare");
    state.borrow_mut().submit_edit(
        &ui,
        pdf_engine::EditCommand::Form(viewer_core::FormEdit::Create(vec![
            viewer_core::FieldSpec {
                page: 0,
                name: "late_required".into(),
                label: "Late required".into(),
                kind: viewer_core::FieldKind::Text,
                rect: viewer_core::TextRect {
                    left: 40.,
                    top: 40.,
                    right: 240.,
                    bottom: 66.,
                },
                required: true,
                read_only: false,
                options: vec![],
                group: String::new(),
                review: false,
                date_format: "YYYY-MM-DD".into(),
                number_format: "1,234.56".into(),
                currency: String::new(),
                decimals: 2,
            },
        ])),
    );
    wait(&mut state.borrow_mut(), &ui, |_, u| !u.get_file_busy());

    // Start a manual check, then close the panel before its result arrives.
    state.borrow_mut().action(&ui, "form-check");
    assert!(ui.get_form_checking());
    assert_eq!(ui.get_form_mode(), 1);
    state.borrow_mut().action(&ui, "form-close");
    assert_eq!(ui.get_form_mode(), 0);

    wait(&mut state.borrow_mut(), &ui, |_, u| {
        !u.get_form_checking() && u.get_form_issues().row_count() > 0
    });
    assert_eq!(
        ui.get_form_mode(),
        0,
        "the late check result reopened the closed form panel"
    );
    assert!(
        ui.get_form_check_summary()
            .contains("1 required field is empty"),
        "{}",
        ui.get_form_check_summary()
    );

    // A stale result asks for a new check. It must not reopen the panel, and
    // the retry must finish at the current revision.
    ui.set_form_checking(true);
    let stale = pdf_engine::Event::FormIssues {
        document: state.borrow().document.document,
        revision: state.borrow().editor.revision + 1,
        issues: vec![],
        scanned: 1,
        complete: false,
        truncated: false,
    };
    state.borrow_mut().form_event(&ui, &stale);
    assert_eq!(ui.get_form_mode(), 0);
    wait(&mut state.borrow_mut(), &ui, |_, u| {
        !u.get_form_checking() && u.get_form_issues().row_count() > 0
    });
    assert_eq!(
        ui.get_form_mode(),
        0,
        "the stale retry reopened the closed form panel"
    );

    drop(state);
    drop(ui);
    let _ = std::fs::remove_file(target);
}

#[test]
#[serial]
fn save_waits_for_the_completion_check_and_shows_the_count() {
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(TestPlatform {
        window,
        clipboard: Rc::new(RefCell::new(String::new())),
    }))
    .unwrap();
    let ui = new_window().unwrap();
    ui.window().set_size(slint::LogicalSize::new(1180., 850.));
    ui.show().unwrap();
    let state = Rc::new(RefCell::new(State::new(
        Trace::new(Instant::now(), None).unwrap(),
        false,
    )));
    let target = std::env::temp_dir().join(format!("pdfree-save-gate-{}.pdf", std::process::id()));
    let _ = std::fs::remove_file(&target);
    std::fs::copy(fixture("blank.pdf"), &target).unwrap();
    let original = std::fs::read(&target).unwrap();
    state.borrow_mut().open(&ui, target.clone());
    wait(&mut state.borrow_mut(), &ui, |_, u| u.get_ready());
    state.borrow_mut().action(&ui, "form-prepare");
    state.borrow_mut().submit_edit(
        &ui,
        pdf_engine::EditCommand::Form(viewer_core::FormEdit::Create(vec![
            viewer_core::FieldSpec {
                page: 0,
                name: "required_name".into(),
                label: "Full name".into(),
                kind: viewer_core::FieldKind::Text,
                rect: viewer_core::TextRect {
                    left: 40.,
                    top: 40.,
                    right: 240.,
                    bottom: 66.,
                },
                required: true,
                read_only: false,
                options: vec![],
                group: String::new(),
                review: false,
                date_format: "YYYY-MM-DD".into(),
                number_format: "1,234.56".into(),
                currency: String::new(),
                decimals: 2,
            },
        ])),
    );
    wait(&mut state.borrow_mut(), &ui, |_, u| !u.get_file_busy());
    assert!(ui.get_dirty_document(), "the new field is an unsaved edit");

    // Save must wait for the check and must not write the document.
    state.borrow_mut().action(&ui, "save");
    assert!(ui.get_file_busy(), "the save gate must hold the save");
    assert_eq!(ui.get_form_check_action(), "Save");
    wait(&mut state.borrow_mut(), &ui, |_, u| {
        !u.get_form_checking() && u.get_form_issues().row_count() > 0
    });
    assert_eq!(ui.get_form_check_action(), "Save");
    assert!(
        ui.get_form_check_summary()
            .contains("1 required field is empty"),
        "{}",
        ui.get_form_check_summary()
    );
    assert!(
        ui.get_dirty_document(),
        "the save must not run while the form is incomplete"
    );

    // An incomplete check must also keep the save on hold.
    let event = pdf_engine::Event::FormIssues {
        document: state.borrow().document.document,
        revision: state.borrow().editor.revision,
        issues: vec![],
        scanned: 1,
        complete: false,
        truncated: false,
    };
    state.borrow_mut().form_event(&ui, &event);
    assert_eq!(ui.get_form_check_action(), "Save");
    assert!(
        ui.get_form_check_summary()
            .contains("could not read every page"),
        "{}",
        ui.get_form_check_summary()
    );
    assert_eq!(
        ui.get_form_mode(),
        1,
        "the fail-closed gate must show the form panel"
    );
    assert!(ui.get_dirty_document());

    state.borrow_mut().action(&ui, "form-check-cancel");
    assert!(!ui.get_file_busy());
    assert_eq!(ui.get_form_check_action(), "");

    // The manual check shows the same count and holds no action.
    state.borrow_mut().action(&ui, "form-check");
    assert!(ui.get_form_checking());
    assert_eq!(ui.get_form_check_action(), "");
    wait(&mut state.borrow_mut(), &ui, |_, u| {
        !u.get_form_checking() && u.get_form_issues().row_count() > 0
    });
    assert!(
        ui.get_form_check_summary()
            .contains("1 required field is empty"),
        "{}",
        ui.get_form_check_summary()
    );

    // The close prompt'"'"'s Save acts on the reader'"'"'s explicit choice rather
    // than opening a second completion dialog behind it.
    assert!(!state.borrow_mut().request_close(&ui));
    assert!(ui.get_pending_open());
    state.borrow_mut().action(&ui, "pending-save");
    wait(&mut state.borrow_mut(), &ui, |_, u| !u.get_file_busy());
    assert!(!ui.get_pending_open());
    assert!(state.borrow_mut().take_close_request());
    let saved_target = std::fs::read(&target).unwrap();
    assert_ne!(saved_target, original);

    // Rename saves the document too, so it must wait for the same check.
    state.borrow_mut().action(&ui, "rename-start");
    let renamed = target.with_file_name("blocked rename.pdf");
    ui.set_rename_text("blocked rename".into());
    state.borrow_mut().rename(&ui, "blocked rename".into());
    assert!(ui.get_file_busy(), "the rename gate must hold the rename");
    assert_eq!(ui.get_form_check_action(), "Rename");
    wait(&mut state.borrow_mut(), &ui, |_, u| {
        !u.get_form_checking() && u.get_form_issues().row_count() > 0
    });
    assert_eq!(ui.get_form_check_action(), "Rename");
    assert!(
        ui.get_form_check_summary()
            .contains("1 required field is empty"),
        "{}",
        ui.get_form_check_summary()
    );
    assert!(
        !renamed.exists(),
        "the held rename must not write a new file"
    );
    assert_eq!(
        std::fs::read(&target).unwrap(),
        saved_target,
        "the held rename must not rewrite the original"
    );
    state.borrow_mut().action(&ui, "form-check-cancel");
    assert!(state.borrow().editor.pending_rename.is_none());
    state.borrow_mut().action(&ui, "rename-cancel");

    drop(state);
    drop(ui);
    let _ = std::fs::remove_file(&target);
}

#[test]
#[serial]
fn unreadable_page_holds_save_print_and_sign() {
    let dir = std::env::temp_dir().join(format!(
        "pdfree-unreadable-page-gate-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = unreadable_page_sign_form(&dir);
    let original = std::fs::read(&path).unwrap();

    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(TestPlatform {
        window,
        clipboard: Rc::new(RefCell::new(String::new())),
    }))
    .unwrap();
    let ui = new_window().unwrap();
    ui.window().set_size(slint::LogicalSize::new(1180., 850.));
    ui.show().unwrap();
    let mut state = State::new(Trace::new(Instant::now(), None).unwrap(), false);

    // Signing is held by the unreadable page, not by a missing field.
    let signature = open_saved_sign_form(&mut state, &ui, path.clone(), 1);
    state.form_select(&ui, signature as i32);
    assert!(ui.get_form_signable());
    state.action(&ui, "certificate-select");
    assert!(
        ui.get_file_busy(),
        "the sign gate must start its completion check"
    );
    assert_eq!(ui.get_form_check_action(), "Sign");
    wait(&mut state, &ui, |_, u| {
        !u.get_form_checking() && !u.get_file_busy()
    });
    assert_eq!(ui.get_form_check_action(), "Sign");
    assert!(
        ui.get_form_check_summary()
            .contains("could not read every page"),
        "{}",
        ui.get_form_check_summary()
    );
    assert!(
        state.take_certificate_request().is_none(),
        "the unreadable page must hold the certificate dialog"
    );
    assert!(!ui.get_digital_visible());
    state.action(&ui, "form-check-cancel");

    // Saving is held after a real edit. The file must stay untouched.
    state.action(&ui, "form-prepare");
    state.submit_edit(
        &ui,
        pdf_engine::EditCommand::Form(viewer_core::FormEdit::Create(vec![
            viewer_core::FieldSpec {
                page: 0,
                name: "draft_field".into(),
                label: "Draft field".into(),
                kind: viewer_core::FieldKind::Text,
                rect: viewer_core::TextRect {
                    left: 40.,
                    top: 100.,
                    right: 260.,
                    bottom: 126.,
                },
                required: false,
                read_only: false,
                options: vec![],
                group: String::new(),
                review: false,
                date_format: "YYYY-MM-DD".into(),
                number_format: "1,234.56".into(),
                currency: String::new(),
                decimals: 2,
            },
        ])),
    );
    wait(&mut state, &ui, |_, u| {
        u.get_dirty_document() && !u.get_form_checking() && !u.get_file_busy()
    });
    // Close the panel so the incomplete result must open it again.
    state.action(&ui, "form-close");
    assert_eq!(ui.get_form_mode(), 0);
    state.action(&ui, "save");
    assert!(ui.get_file_busy(), "the save gate must hold the save");
    assert_eq!(ui.get_form_check_action(), "Save");
    wait(&mut state, &ui, |_, u| {
        !u.get_form_checking() && !u.get_file_busy()
    });
    assert_eq!(ui.get_form_check_action(), "Save");
    assert!(
        ui.get_form_check_summary()
            .contains("could not read every page"),
        "{}",
        ui.get_form_check_summary()
    );
    assert_eq!(
        ui.get_form_mode(),
        1,
        "the incomplete gate must open the closed panel"
    );
    assert!(
        ui.get_dirty_document(),
        "the save must not run while a page is unreadable"
    );
    assert_eq!(
        std::fs::read(&path).unwrap(),
        original,
        "the held save must not write the file"
    );
    state.action(&ui, "form-check-cancel");

    // Printing is held by the same unreadable page.
    state.action(&ui, "print");
    assert!(ui.get_file_busy(), "the print gate must hold the print");
    assert_eq!(ui.get_form_check_action(), "Print");
    wait(&mut state, &ui, |_, u| {
        !u.get_form_checking() && !u.get_file_busy()
    });
    assert_eq!(ui.get_form_check_action(), "Print");
    assert!(
        ui.get_form_check_summary()
            .contains("could not read every page"),
        "{}",
        ui.get_form_check_summary()
    );
    assert!(
        state.editor.printed.is_empty(),
        "the held print must not make a copy"
    );
    state.action(&ui, "form-check-cancel");

    drop(state);
    drop(ui);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
#[serial]
fn malformed_form_tree_holds_print_and_save() {
    let dir =
        std::env::temp_dir().join(format!("pdfree-malformed-tree-gate-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = malformed_form_tree(&dir);
    let original = std::fs::read(&path).unwrap();

    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(TestPlatform {
        window,
        clipboard: Rc::new(RefCell::new(String::new())),
    }))
    .unwrap();
    let ui = new_window().unwrap();
    ui.window().set_size(slint::LogicalSize::new(1180., 850.));
    ui.show().unwrap();
    let mut state = State::new(Trace::new(Instant::now(), None).unwrap(), false);
    state.open(&ui, path.clone());
    wait(&mut state, &ui, |_, u| u.get_ready());
    assert!(!ui.get_can_form(), "the form tree cannot be filled");
    assert!(ui.get_has_form(), "the damaged form tree is still present");

    // A damaged form tree cannot hold fields, but print must not bypass the
    // check just because the form capability is unavailable.
    state.action(&ui, "print");
    assert!(ui.get_file_busy(), "the print gate must hold the print");
    assert_eq!(ui.get_form_check_action(), "Print");
    wait(&mut state, &ui, |_, u| {
        !u.get_form_checking() && !u.get_file_busy()
    });
    assert_eq!(ui.get_form_check_action(), "Print");
    assert!(
        ui.get_form_check_summary()
            .contains("could not read every page"),
        "{}",
        ui.get_form_check_summary()
    );
    assert!(
        state.editor.printed.is_empty(),
        "the held print must not make a copy"
    );
    state.action(&ui, "form-check-cancel");

    state.action(&ui, "save");
    assert!(ui.get_file_busy(), "the save gate must hold the save");
    assert_eq!(ui.get_form_check_action(), "Save");
    wait(&mut state, &ui, |_, u| {
        !u.get_form_checking() && !u.get_file_busy()
    });
    assert_eq!(ui.get_form_check_action(), "Save");
    assert!(
        ui.get_form_check_summary()
            .contains("could not read every page"),
        "{}",
        ui.get_form_check_summary()
    );
    assert_eq!(
        std::fs::read(&path).unwrap(),
        original,
        "the held save must not write the file"
    );
    state.action(&ui, "form-check-cancel");

    drop(state);
    drop(ui);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
#[serial]
fn a_running_completion_check_can_be_cancelled_before_its_action() {
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(TestPlatform {
        window,
        clipboard: Rc::new(RefCell::new(String::new())),
    }))
    .unwrap();
    let ui = new_window().unwrap();
    ui.window().set_size(slint::LogicalSize::new(1180., 850.));
    ui.show().unwrap();
    let mut state = State::new(Trace::new(Instant::now(), None).unwrap(), false);
    state.open(&ui, fixture("blank.pdf"));
    wait(&mut state, &ui, |_, u| u.get_ready());
    state.action(&ui, "form-prepare");
    state.submit_edit(
        &ui,
        pdf_engine::EditCommand::Form(viewer_core::FormEdit::Create(vec![
            viewer_core::FieldSpec {
                page: 0,
                name: "required_name".into(),
                label: "Required name".into(),
                kind: viewer_core::FieldKind::Text,
                rect: viewer_core::TextRect {
                    left: 40.,
                    top: 40.,
                    right: 240.,
                    bottom: 66.,
                },
                required: true,
                read_only: false,
                options: vec![],
                group: String::new(),
                review: false,
                date_format: "YYYY-MM-DD".into(),
                number_format: "1,234.56".into(),
                currency: String::new(),
                decimals: 2,
            },
        ])),
    );
    wait(&mut state, &ui, |s, u| {
        !u.get_file_busy() && s.forms.records.values().flatten().count() == 1
    });

    state.action(&ui, "print");
    assert!(
        ui.get_file_busy(),
        "a held print must show the file as busy"
    );
    assert_eq!(ui.get_form_check_action(), "Print");
    state.action(&ui, "form-check-cancel");
    assert!(
        !ui.get_file_busy(),
        "cancel must release the busy state at once"
    );
    assert_eq!(ui.get_form_check_action(), "");
    // A stale result after cancel must not start a hidden retry.
    let stale = pdf_engine::Event::FormIssues {
        document: state.document.document,
        revision: state.editor.revision + 1,
        issues: vec![],
        scanned: 1,
        complete: false,
        truncated: false,
    };
    state.form_event(&ui, &stale);
    assert!(
        !ui.get_form_checking(),
        "a cancelled check must not retry a stale result"
    );
    // The check still finishes and lists the problem, but the print is gone.
    wait(&mut state, &ui, |_, u| {
        !u.get_form_checking() && u.get_form_issues().row_count() > 0
    });
    assert!(state.editor.printed.is_empty());
}

/// Make a self-signed PKCS#12 file for the sign gate. Signing itself is
/// platform-specific, so the test stops at the password dialog.
fn signing_certificate(dir: &std::path::Path) -> std::path::PathBuf {
    let key = dir.join("key.pem");
    let cert = dir.join("cert.pem");
    let pfx = dir.join("signer.pfx");
    let openssl = |args: &[&str]| {
        let program = std::env::var_os("PDFREE_OPENSSL").unwrap_or_else(|| {
            if cfg!(windows) {
                "C:/Program Files/Git/usr/bin/openssl.exe".into()
            } else {
                "openssl".into()
            }
        });
        let output = std::process::Command::new(program)
            .args(args)
            .output()
            .expect("openssl");
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
    };
    openssl(&[
        "req",
        "-x509",
        "-newkey",
        "rsa:2048",
        "-keyout",
        key.to_str().unwrap(),
        "-out",
        cert.to_str().unwrap(),
        "-days",
        "2",
        "-nodes",
        "-subj",
        "/CN=PDFree Gate Signer",
    ]);
    openssl(&[
        "pkcs12",
        "-export",
        "-inkey",
        key.to_str().unwrap(),
        "-in",
        cert.to_str().unwrap(),
        "-out",
        pfx.to_str().unwrap(),
        "-passout",
        "pass:pdfree-test",
        "-keypbe",
        "AES-256-CBC",
        "-certpbe",
        "AES-256-CBC",
        "-macalg",
        "sha256",
    ]);
    assert!(pfx.is_file(), "the PKCS#12 file was not written");
    pfx
}

fn engine_wait(engine: &pdf_engine::Engine, done: impl Fn(&pdf_engine::Event) -> bool) {
    loop {
        let event = engine
            .events
            .recv_timeout(std::time::Duration::from_secs(30))
            .expect("engine event");
        if let pdf_engine::Event::FileError { message, .. } = &event {
            panic!("{message}");
        }
        if done(&event) {
            return;
        }
    }
}

/// Build a saved PDF with a required signature field. With `with_witness`,
/// add an empty required text field that must hold signing.
fn saved_sign_form(dir: &std::path::Path, with_witness: bool) -> std::path::PathBuf {
    let engine = pdf_engine::Engine::spawn(1);
    engine.open(1, 1, fixture("blank.pdf"));
    engine_wait(&engine, |e| matches!(e, pdf_engine::Event::Opened { .. }));
    let mut specs = vec![viewer_core::FieldSpec {
        page: 0,
        name: "signature".into(),
        label: "Signature".into(),
        kind: viewer_core::FieldKind::DigitalSignature,
        rect: viewer_core::TextRect {
            left: 40.,
            top: 40.,
            right: 260.,
            bottom: 80.,
        },
        required: true,
        read_only: false,
        options: vec![],
        group: String::new(),
        review: false,
        date_format: "YYYY-MM-DD".into(),
        number_format: "1,234.56".into(),
        currency: String::new(),
        decimals: 2,
    }];
    if with_witness {
        specs.push(viewer_core::FieldSpec {
            page: 0,
            name: "witness".into(),
            label: "Witness".into(),
            kind: viewer_core::FieldKind::Text,
            rect: viewer_core::TextRect {
                left: 40.,
                top: 100.,
                right: 260.,
                bottom: 126.,
            },
            required: true,
            read_only: false,
            options: vec![],
            group: String::new(),
            review: false,
            date_format: "YYYY-MM-DD".into(),
            number_format: "1,234.56".into(),
            currency: String::new(),
            decimals: 2,
        });
    }
    assert!(engine.edit(
        1,
        0,
        1,
        2,
        pdf_engine::EditCommand::Form(viewer_core::FormEdit::Create(specs))
    ));
    engine_wait(&engine, |e| matches!(e, pdf_engine::Event::Changed { .. }));
    let path = dir.join(if with_witness {
        "with-witness.pdf"
    } else {
        "signature-only.pdf"
    });
    assert!(engine.save_as(1, 2, path.clone(), vec![]));
    engine_wait(&engine, |e| matches!(e, pdf_engine::Event::FileDone { .. }));
    path
}

fn write_raw_pdf(dir: &std::path::Path, name: &str, objects: &[Vec<u8>]) -> std::path::PathBuf {
    let mut pdf = b"%PDF-1.4\n%\xE2\xE3\xCF\xD3\n".to_vec();
    let mut offsets = Vec::with_capacity(objects.len());
    for (index, object) in objects.iter().enumerate() {
        offsets.push(pdf.len());
        pdf.extend_from_slice(format!("{} 0 obj\n", index + 1).as_bytes());
        pdf.extend_from_slice(object);
        pdf.extend_from_slice(b"\nendobj\n");
    }
    let xref = pdf.len();
    pdf.extend_from_slice(format!("xref\n0 {}\n", objects.len() + 1).as_bytes());
    pdf.extend_from_slice(b"0000000000 65535 f \n");
    for offset in offsets {
        pdf.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
    }
    pdf.extend_from_slice(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
            objects.len() + 1
        )
        .as_bytes(),
    );
    let path = dir.join(name);
    std::fs::write(&path, pdf).unwrap();
    path
}

/// Build a two-page PDF with a signature field on the first page and 513
/// text fields on the second page. The second page exceeds the reader's
/// 512-widget limit, so the completion check can read the signature page but
/// treats the second page as unreadable.
fn unreadable_page_sign_form(dir: &std::path::Path) -> std::path::PathBuf {
    let mut fields = vec!["5 0 R".to_string()];
    let mut annots = Vec::new();
    for i in 0..513 {
        fields.push(format!("{} 0 R", 6 + i));
        annots.push(format!("{} 0 R", 6 + i));
    }
    let font = 6 + 513;
    let mut objects: Vec<Vec<u8>> = vec![
        format!(
            "<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [{}] /DA (/Helv 11 Tf 0 g) /DR << /Font << /Helv {font} 0 R >> >> >> >>",
            fields.join(" ")
        )
        .into_bytes(),
        b"<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 500 500] /Resources << >> /Annots [5 0 R] >>".to_vec(),
        format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 500 500] /Resources << >> /Annots [{}] >>",
            annots.join(" ")
        )
        .into_bytes(),
        b"<< /Type /Annot /Subtype /Widget /FT /Sig /T (signature) /Rect [40 40 260 80] /P 3 0 R /F 4 >>".to_vec(),
    ];
    for i in 0..513 {
        let left = 10. + (i % 20) as f32 * 24.;
        let top = 10. + (i / 20) as f32 * 18.;
        objects.push(
            format!(
                "<< /Type /Annot /Subtype /Widget /FT /Tx /T (extra_{i}) /Rect [{left} {top} {} {}] /P 4 0 R /F 4 >>",
                left + 20.,
                top + 14.
            )
            .into_bytes(),
        );
    }
    objects.push(
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>"
            .to_vec(),
    );
    write_raw_pdf(dir, "unreadable-page.pdf", &objects)
}

/// Build a one-page PDF whose AcroForm field tree is not made of dictionaries.
/// The document opens, but the form capability is unavailable and every page
/// fails the completion check.
fn malformed_form_tree(dir: &std::path::Path) -> std::path::PathBuf {
    let objects = vec![
        b"<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [4 0 R] >> >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 500 500] /Resources << >> >>".to_vec(),
        b"42".to_vec(),
    ];
    write_raw_pdf(dir, "malformed-tree.pdf", &objects)
}

/// Open a saved form, load its fields, and return the signature field's
/// index in the loaded field list.
fn open_saved_sign_form(
    state: &mut State,
    ui: &AppWindow,
    path: std::path::PathBuf,
    fields: usize,
) -> usize {
    state.open(ui, path);
    wait(state, ui, |_, u| u.get_ready() && u.get_can_form());
    state.action(ui, "form-fill");
    state.form_refresh(ui, &[0]);
    wait(state, ui, |s, u| {
        !u.get_file_busy() && s.forms.records.values().flatten().count() == fields
    });
    state
        .forms
        .records
        .values()
        .flatten()
        .position(|f| f.spec.kind == viewer_core::FieldKind::DigitalSignature)
        .expect("the saved form has a signature field")
}

#[test]
#[serial]
fn an_open_note_blocks_signing_before_the_check() {
    let dir = std::env::temp_dir().join(format!("pdfree-note-sign-gate-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = saved_sign_form(&dir, false);

    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(TestPlatform {
        window,
        clipboard: Rc::new(RefCell::new(String::new())),
    }))
    .unwrap();
    let ui = new_window().unwrap();
    ui.window().set_size(slint::LogicalSize::new(1180., 850.));
    ui.show().unwrap();
    let mut state = State::new(Trace::new(Instant::now(), None).unwrap(), false);
    let signature = open_saved_sign_form(&mut state, &ui, path, 1);
    state.form_select(&ui, signature as i32);
    assert!(ui.get_form_signable());

    ui.set_note_visible(true);
    ui.set_note_read_only(false);
    state.action(&ui, "certificate-select");
    state.tick(&ui);
    assert!(state.take_certificate_request().is_none());
    assert!(!ui.get_file_busy());
    assert!(!ui.get_form_checking());
    assert_eq!(ui.get_form_check_action(), "");
    assert!(!ui.get_digital_visible());
    assert!(
        ui.get_form_status().contains("open note"),
        "{}",
        ui.get_form_status()
    );

    drop(state);
    drop(ui);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
#[serial]
fn sign_gate_holds_for_other_fields_and_cancel_releases_it() {
    let dir = std::env::temp_dir().join(format!("pdfree-sign-gate-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let certificate = signing_certificate(&dir);
    let with_witness = saved_sign_form(&dir, true);
    let signature_only = saved_sign_form(&dir, false);

    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(TestPlatform {
        window,
        clipboard: Rc::new(RefCell::new(String::new())),
    }))
    .unwrap();
    let ui = new_window().unwrap();
    ui.window().set_size(slint::LogicalSize::new(1180., 850.));
    ui.show().unwrap();
    let mut state = State::new(Trace::new(Instant::now(), None).unwrap(), false);
    // The app wires this callback in main; record the row index it receives.
    let issue_action = Rc::new(RefCell::new(-1));
    let issue_action_cb = issue_action.clone();
    ui.on_form_issue_select(move |index| *issue_action_cb.borrow_mut() = index);
    let ui_action = Rc::new(RefCell::new(String::new()));
    let ui_action_cb = ui_action.clone();
    ui.on_action(move |name| *ui_action_cb.borrow_mut() = name.to_string());

    // The checker itself reports both required fields as missing. Only the
    // app exempts the field that is about to be signed.
    let signature = open_saved_sign_form(&mut state, &ui, with_witness.clone(), 2);
    let fields = state
        .forms
        .records
        .values()
        .flatten()
        .cloned()
        .collect::<Vec<_>>();
    let issues = viewer_core::page_issues(&fields);
    assert!(issues.iter().any(|i| i.name == "witness"));
    assert!(
        issues.iter().any(|i| i.name == "signature"),
        "the checker reports the unsigned signature"
    );
    let witness = fields.iter().find(|f| f.spec.name == "witness").unwrap();
    assert!(witness.spec.required && witness.is_empty());
    state.form_select(&ui, signature as i32);
    assert!(
        ui.get_form_signable(),
        "the selected field must be signable"
    );

    // An empty required field holds signing: the check lists it, keeps the
    // Sign action, and does not open the certificate dialog.
    state.action(&ui, "certificate-select");
    assert!(ui.get_file_busy(), "the check must start for the hold");
    wait(&mut state, &ui, |_, u| !u.get_form_checking());
    assert_eq!(ui.get_form_check_action(), "Sign");
    assert!(
        state.take_certificate_request().is_none(),
        "an empty required field must hold signing"
    );
    assert!(!ui.get_digital_visible());
    let rows = ui.get_form_issues();
    assert_eq!(rows.row_count(), 1);
    let row = rows.row_data(0).unwrap();
    assert!(row.title.contains("Witness"), "{}", row.title);
    assert!(!row.title.contains("Signature"), "{}", row.title);

    // Ctrl+Down jumps to the first problem without a mouse.
    assert_eq!(ui.get_form_mode(), 1, "the form panel must be open");
    assert_eq!(ui.get_form_issue_focus(), -1, "nothing is focused yet");
    assert!(!ui.get_file_busy(), "the check finished");
    ui.window().dispatch_event(WindowEvent::KeyPressed {
        text: Key::Control.into(),
    });
    press_key(&ui, Key::DownArrow.into());
    ui.window().dispatch_event(WindowEvent::KeyReleased {
        text: Key::Control.into(),
    });
    assert_eq!(ui.get_form_issue_focus(), 0, "the first problem is focused");
    assert_eq!(
        *issue_action.borrow(),
        0,
        "Ctrl+Down must run the focused problem's action"
    );

    // A manual check must not drop the held signing.
    state.action(&ui, "form-check");
    assert_eq!(ui.get_form_check_action(), "Sign");

    // Escape cancels a held action after the issues are shown, without
    // opening the certificate dialog.
    press_key(&ui, Key::Escape.into());
    assert_eq!(*ui_action.borrow(), "form-check-cancel");
    state.action(&ui, "form-check-cancel");
    assert!(!ui.get_file_busy());
    assert_eq!(ui.get_form_check_action(), "");
    assert!(state.take_certificate_request().is_none());

    // Ctrl+Shift+C starts a manual check without the mouse.
    ui.window().dispatch_event(WindowEvent::KeyPressed {
        text: Key::Control.into(),
    });
    ui.window().dispatch_event(WindowEvent::KeyPressed {
        text: Key::Shift.into(),
    });
    press_key(&ui, "c".into());
    ui.window().dispatch_event(WindowEvent::KeyReleased {
        text: Key::Shift.into(),
    });
    ui.window().dispatch_event(WindowEvent::KeyReleased {
        text: Key::Control.into(),
    });
    assert_eq!(*ui_action.borrow(), "form-check");

    // Cancel while the check runs releases the held signing.
    let signature = open_saved_sign_form(&mut state, &ui, with_witness, 2);
    state.form_select(&ui, signature as i32);
    state.action(&ui, "certificate-select");
    assert!(ui.get_form_checking(), "the check must still be running");
    assert_eq!(ui.get_form_check_action(), "Sign");
    state.action(&ui, "form-check-cancel");
    assert!(
        !ui.get_file_busy(),
        "cancel must release the busy state at once"
    );
    assert_eq!(ui.get_form_check_action(), "");
    assert!(
        ui.get_form_check_summary().contains("cancelled"),
        "{}",
        ui.get_form_check_summary()
    );
    wait(&mut state, &ui, |_, u| !u.get_form_checking());
    assert!(state.take_certificate_request().is_none());
    state.tick(&ui);
    assert!(state.take_certificate_request().is_none());
    assert!(!ui.get_digital_visible());
    // A stale "Continue" must not resume the released signing.
    state.action(&ui, "form-check-continue");
    state.tick(&ui);
    assert!(state.take_certificate_request().is_none());

    // The signature field itself does not hold signing.
    let signature = open_saved_sign_form(&mut state, &ui, signature_only, 1);
    let fields = state
        .forms
        .records
        .values()
        .flatten()
        .cloned()
        .collect::<Vec<_>>();
    assert!(
        viewer_core::page_issues(&fields)
            .iter()
            .any(|i| i.name == "signature"),
        "the checker reports the unsigned signature"
    );
    let field = fields.first().unwrap();
    assert!(
        field.spec.required && field.is_empty(),
        "the saved signature field must be required and unsigned"
    );
    state.form_select(&ui, signature as i32);
    assert!(ui.get_form_signable());
    state.action(&ui, "certificate-select");
    let deadline = Instant::now() + std::time::Duration::from_secs(20);
    while Instant::now() < deadline {
        state.tick(&ui);
        if ui.get_digital_visible() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(
        ui.get_digital_visible(),
        "the signature field must not hold its own signing"
    );
    assert!(
        ui.get_form_check_summary().contains("complete"),
        "{}",
        ui.get_form_check_summary()
    );

    // The generated certificate fills the dialog that follows the gate.
    let output = dir.join("signed.pdf");
    state.certificate_dialog_result(
        &ui,
        state.document.document,
        Some(certificate),
        Some(output),
    );
    assert!(ui.get_digital_visible());
    assert!(
        ui.get_digital_target().contains("signed.pdf"),
        "{}",
        ui.get_digital_target()
    );
    // A note over the limit is refused in the dialog's own status line, and
    // the form panel's status is left alone.
    let panel_status = ui.get_form_status();
    ui.set_digital_reason("x".repeat(201).into());
    state.action(&ui, "form-digital-apply");
    assert!(ui.get_digital_visible());
    assert_eq!(ui.get_digital_status(), "");
    assert_eq!(ui.get_form_status(), panel_status);
    assert!(ui.get_digital_over_limit());
    ui.set_digital_reason("first\u{7}second".into());
    state.action(&ui, "form-digital-apply");
    assert!(ui.get_digital_visible());
    assert_eq!(
        ui.get_digital_status(),
        "Reason cannot contain control characters."
    );
    assert_eq!(ui.get_form_status(), panel_status);
    state.action(&ui, "form-digital-cancel");
    assert_eq!(ui.get_digital_status(), "");
    assert!(!ui.get_digital_visible());
    assert!(!ui.get_digital_signing());

    drop(state);
    drop(ui);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
#[serial]
fn signing_dialog_limit_disables_submit_and_matches_validation() {
    slint::platform::set_platform(Box::new(TestPlatform {
        window: MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer),
        clipboard: Rc::new(RefCell::new(String::new())),
    }))
    .unwrap();
    let ui = new_window().unwrap();
    ui.window().set_size(slint::LogicalSize::new(1440., 900.));
    ui.show().unwrap();
    #[cfg(target_os = "macos")]
    ui.global::<Theme>().set_apple(true);
    let actions = Rc::new(RefCell::new(Vec::new()));
    let captured = actions.clone();
    ui.on_action(move |name| captured.borrow_mut().push(name.to_string()));
    ui.set_digital_target("signed.pdf".into());
    ui.set_digital_visible(true);
    slint::platform::update_timers_and_animations();
    let submit_enabled = || {
        ElementHandle::find_by_accessible_label(&ui, ui.get_form_text().sign_apply.as_str())
            .next()
            .unwrap()
            .accessible_enabled()
    };
    ui.set_digital_reason("x".repeat(200).into());
    assert_eq!(submit_enabled(), Some(true));
    ui.set_digital_reason("x".repeat(201).into());
    assert_eq!(submit_enabled(), Some(false));
    assert_eq!(
        ui.get_digital_limit_note(),
        "Reason exceeds the 200-character limit by 1."
    );
    crate::capture::snapshot(&ui, "signing-dialog-en-limit").unwrap();
    press_key(&ui, "p".into());
    assert_eq!(ui.get_digital_password(), "p");
    press_key(&ui, Key::Return.into());
    assert!(
        actions.borrow().is_empty(),
        "Enter in the password must not submit an over-limit form"
    );
    for _ in 0..4 {
        press_key(&ui, Key::Tab.into());
    }
    press_key(&ui, Key::Tab.into());
    press_key(&ui, Key::Tab.into());
    press_key(&ui, Key::Tab.into());
    press_key(&ui, "q".into());
    assert_eq!(
        ui.get_digital_password(),
        "pq",
        "Tab from Cancel must visit pickers, skip disabled Sign PDF, and return to password"
    );
    press_key(&ui, Key::Backtab.into());
    press_key(&ui, Key::Backtab.into());
    press_key(&ui, Key::Backtab.into());
    press_key(&ui, Key::Return.into());
    assert_eq!(actions.borrow().as_slice(), ["form-digital-cancel"]);

    ui.set_digital_reason(format!(" {} ", "x".repeat(200)).into());
    assert_eq!(
        submit_enabled(),
        Some(true),
        "the validator trims surrounding whitespace"
    );
    ui.set_form_locale(1);
    crate::i18n::apply(&ui, viewer_core::Locale::EsEs);
    ui.set_digital_reason("".into());
    ui.set_digital_location("e\u{301}".repeat(101).into());
    assert_eq!(submit_enabled(), Some(false));
    assert_eq!(
        ui.get_digital_limit_note(),
        "La ubicación supera el límite de 200 caracteres en 2."
    );
    ui.set_digital_location("".into());
    ui.set_digital_contact("x".repeat(203).into());
    assert_eq!(submit_enabled(), Some(false));
    assert_eq!(
        ui.get_digital_limit_note(),
        "El contacto supera el límite de 200 caracteres en 3."
    );
    ui.set_digital_contact("qa@example.com".into());
    assert_eq!(submit_enabled(), Some(true));
    ui.set_digital_reason(
        "Confirmo que he revisado y aprobado el contenido de este documento en la fecha indicada."
            .into(),
    );
    ui.set_digital_location("Madrid, España".into());
    crate::capture::snapshot(&ui, "signing-dialog-es-filled").unwrap();
    ui.window().set_size(slint::LogicalSize::new(680., 480.));
    slint::platform::update_timers_and_animations();
    let _ = ui.window().take_snapshot().unwrap();
    // From Cancel, wrap through the enabled submit button and into the editors.
    actions.borrow_mut().clear();
    press_key(&ui, Key::Tab.into());
    press_key(&ui, " ".into());
    assert_eq!(actions.borrow().as_slice(), ["form-digital-apply"]);
    assert_eq!(ui.get_digital_password(), "pq", "focus was on Sign PDF");
    for _ in 0..6 {
        press_key(&ui, Key::Tab.into());
    }
    let contact = ElementHandle::find_by_accessible_label(&ui, "Contacto (opcional)")
        .next()
        .unwrap();
    let trust = ElementHandle::find_by_accessible_label(&ui, ui.get_form_text().sign_note.as_str())
        .next()
        .unwrap();
    assert!(contact.absolute_position().y + contact.size().height <= trust.absolute_position().y);
    crate::capture::snapshot(&ui, "signing-dialog-es-small").unwrap();
    actions.borrow_mut().clear();
    press_key(&ui, Key::Escape.into());
    assert_eq!(actions.borrow().as_slice(), ["form-digital-cancel"]);
}

#[test]
#[serial]
fn signing_dialog_note_fields_sign_as_one_line_without_rewriting_them() {
    let clipboard = Rc::new(RefCell::new(String::new()));
    slint::platform::set_platform(Box::new(TestPlatform {
        window: MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer),
        clipboard: clipboard.clone(),
    }))
    .unwrap();
    let ui = new_window().unwrap();
    ui.window().set_size(slint::LogicalSize::new(1440., 900.));
    ui.show().unwrap();
    let actions = Rc::new(RefCell::new(Vec::new()));
    let captured = actions.clone();
    ui.on_action(move |name| captured.borrow_mut().push(name.to_string()));
    ui.set_digital_visible(true);
    slint::platform::update_timers_and_animations();
    let paste = |text: &str| {
        *clipboard.borrow_mut() = text.into();
        ui.window().dispatch_event(WindowEvent::KeyPressed {
            text: Key::Control.into(),
        });
        press_key(&ui, "v".into());
        ui.window().dispatch_event(WindowEvent::KeyReleased {
            text: Key::Control.into(),
        });
    };
    let shortcut = |key: &str| {
        ui.window().dispatch_event(WindowEvent::KeyPressed {
            text: Key::Control.into(),
        });
        press_key(&ui, key.into());
        ui.window().dispatch_event(WindowEvent::KeyReleased {
            text: Key::Control.into(),
        });
    };
    // Tab moves from the password through each note field in turn. The caret
    // stays right after a paste made in front of existing text.
    press_key(&ui, Key::Tab.into());
    paste("Approved");
    // Slint leaves Home/End to page scrolling on Apple platforms. Control+Left
    // is the text-field start-of-line shortcut there.
    if cfg!(target_os = "macos") {
        ui.window().dispatch_event(WindowEvent::KeyPressed {
            text: Key::Control.into(),
        });
        press_key(&ui, Key::LeftArrow.into());
        ui.window().dispatch_event(WindowEvent::KeyReleased {
            text: Key::Control.into(),
        });
    } else {
        press_key(&ui, Key::Home.into());
    }
    paste("QA\r\nreview ");
    for key in "team ".chars() {
        press_key(&ui, key.into());
    }
    press_key(&ui, Key::Return.into());
    assert_eq!(ui.get_digital_reason(), "QA\r\nreview team Approved");
    // A paste can still be undone.
    press_key(&ui, Key::Tab.into());
    paste("Madrid\tES");
    shortcut("z");
    assert_eq!(ui.get_digital_location(), "");
    press_key(&ui, Key::Tab.into());
    paste("qa@example.com\n");
    press_key(&ui, Key::Return.into());
    assert_eq!(
        ui.get_digital_contact(),
        "qa@example.com\n",
        "Enter adds nothing"
    );
    assert!(
        actions.borrow().is_empty(),
        "Enter in a note field does not sign"
    );
    // What is counted and signed is the same text on one line.
    ui.set_digital_location("Madrid\tES".into());
    let details = signing_details(&ui);
    assert_eq!(details.reason, "QA review team Approved");
    assert_eq!(details.location, "Madrid ES");
    assert_eq!(details.validate(), Ok(()));
    assert_eq!(ui.invoke_digital_field_count("a\r\nb".into()), 3);
}

#[test]
#[serial]
fn signing_dialog_details_height_grows_with_rows_and_stays_in_view() {
    slint::platform::set_platform(Box::new(TestPlatform {
        window: MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer),
        clipboard: Rc::new(RefCell::new(String::new())),
    }))
    .unwrap();
    let ui = new_window().unwrap();
    ui.window().set_size(slint::LogicalSize::new(1440., 900.));
    ui.show().unwrap();
    ui.set_signature_details_can_export(true);
    ui.set_signature_details_visible(true);
    let set_rows = |count| {
        let rows = (0..count)
            .map(|index| crate::SignatureDetailRow {
                label: if index == 0 {
                    "Signed (as the signer states)".into()
                } else {
                    "Issued to".into()
                },
                value: "2026-12-18 09:14:52 +00:00".into(),
            })
            .collect::<Vec<_>>();
        ui.set_signature_detail_rows(slint::ModelRc::new(slint::VecModel::from(rows)));
    };
    set_rows(1);
    let title = ElementHandle::find_by_accessible_label(&ui, "Signature details")
        .next()
        .unwrap();
    let export = ElementHandle::find_by_accessible_label(&ui, "Export certificate…")
        .next()
        .unwrap();
    let height =
        || export.absolute_position().y + export.size().height - title.absolute_position().y;
    let short = height();
    crate::capture::snapshot(&ui, "signature-details-en-short").unwrap();
    set_rows(8);
    let _ = ui.window().take_snapshot().unwrap();
    assert!(
        height() > short + 50.,
        "more rows should grow the dialog: {} vs {short}",
        height()
    );
    ui.set_form_locale(1);
    crate::i18n::apply(&ui, viewer_core::Locale::EsEs);
    let rows = vec![crate::SignatureDetailRow {
        label: "Firmado (según declara el firmante)".into(),
        value: "2026-12-18 09:14:52 +00:00".into(),
    }];
    ui.set_signature_detail_rows(slint::ModelRc::new(slint::VecModel::from(rows)));
    ui.set_signature_details_message("No se pudo exportar el certificado: acceso denegado".into());
    ui.set_signature_details_error(true);
    crate::capture::snapshot(&ui, "signature-details-es-export-error").unwrap();
    set_rows(35);
    ui.window().set_size(slint::LogicalSize::new(680., 480.));
    slint::platform::update_timers_and_animations();
    let _ = ui.window().take_snapshot().unwrap();
    assert!(title.absolute_position().y >= 0.);
    assert!(export.absolute_position().y + export.size().height < 480.);
}

#[test]
#[serial]
fn field_list_applies_and_repeats_a_table_layout() {
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(TestPlatform {
        window: window.clone(),
        clipboard: Rc::new(RefCell::new(String::new())),
    }))
    .unwrap();
    let ui = new_window().unwrap();
    ui.window().set_size(slint::LogicalSize::new(1180., 850.));
    ui.show().unwrap();
    let state = Rc::new(RefCell::new(State::new(
        Trace::new(Instant::now(), None).unwrap(),
        false,
    )));
    let callback = state.clone();
    let weak = ui.as_weak();
    ui.on_action(move |a| {
        callback
            .borrow_mut()
            .action(&weak.upgrade().unwrap(), a.as_str())
    });
    state.borrow_mut().open(&ui, fixture("blank.pdf"));
    wait(&mut state.borrow_mut(), &ui, |_, u| u.get_ready());

    let map = std::env::temp_dir().join(format!("pdfree-fields-{}.json", std::process::id()));
    let fields = [
        (
            "Member 1 · Name",
            "p1_member_1_name",
            60.,
            80.,
            300.,
            "Text",
        ),
        (
            "Member 1 · Amount",
            "p1_member_1_amount",
            360.,
            80.,
            480.,
            "Number",
        ),
        (
            "Member 2 · Amount",
            "p1_member_2_amount",
            360.,
            160.,
            480.,
            "Number",
        ),
    ];
    let saved = serde_json::json!({
        "version": 1,
        "fields": fields.iter().map(|(label, name, left, top, right, kind)| serde_json::json!({
            "page": 0, "name": name, "label": label, "kind": kind,
            "rect": [left, top, right, top + 22.0], "required": false,
            "read_only": false, "options": [], "group": "", "review": false,
            "date_format": "YYYY-MM-DD", "decimals": 2,
        })).collect::<Vec<_>>()
    });
    std::fs::write(&map, saved.to_string()).unwrap();
    ui.invoke_action("form-load-field-map".into());
    let pending = state
        .borrow_mut()
        .take_field_map_dialog()
        .expect("the field-list button must ask for a file");
    assert_eq!(pending.1, FieldMapDialog::Load);
    state
        .borrow_mut()
        .field_map_dialog_result(&ui, 1, FieldMapDialog::Load, Some(map.clone()));
    wait(&mut state.borrow_mut(), &ui, |_, u| {
        !u.get_file_busy() && u.get_form_status().contains("Adding 3 fields")
    });
    // The panel was closed, so load its field records for the page.
    ui.invoke_action("form-fill".into());
    wait(&mut state.borrow_mut(), &ui, |s, u| {
        !u.get_file_busy()
            && u.get_form_mode() == 1
            && s.forms.records.values().flatten().count() == 3
    });

    // The selected Name field fills the missing Name cell in Member 2.
    state.borrow_mut().form_select(&ui, 0);
    assert_eq!(ui.get_form_section(), "Member 1");
    ui.invoke_action("form-repeat".into());
    wait(&mut state.borrow_mut(), &ui, |s, u| {
        !u.get_file_busy()
            && s.forms.records.values().flatten().count() == 4
            && s.forms
                .records
                .values()
                .flatten()
                .any(|f| f.spec.label == "Member 2 · Name" && f.spec.rect.top == 160.)
    });

    let saved_path =
        std::env::temp_dir().join(format!("pdfree-fields-saved-{}.json", std::process::id()));
    ui.invoke_action("form-save-field-map".into());
    let pending = state
        .borrow_mut()
        .take_field_map_dialog()
        .expect("the field-list button must ask for a file");
    assert_eq!(pending.1, FieldMapDialog::Save);
    state.borrow_mut().field_map_dialog_result(
        &ui,
        1,
        FieldMapDialog::Save,
        Some(saved_path.clone()),
    );
    for _ in 0..500 {
        if saved_path.exists() {
            break;
        }
        state.borrow_mut().tick(&ui);
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let written = std::fs::read_to_string(&saved_path).unwrap();
    let written = serde_json::from_str::<serde_json::Value>(&written).unwrap();
    assert_eq!(written["version"], 1);
    assert!(
        written["fields"]
            .as_array()
            .unwrap()
            .iter()
            .any(|field| field["label"] == "Member 2 · Name"),
        "the saved list must keep the repeated field"
    );
    std::fs::remove_file(map).unwrap();

    // A saved radio group has one name and one group on each member. Applying
    // it must recreate the group, not reject it as a name collision.
    let radio_path =
        std::env::temp_dir().join(format!("pdfree-fields-radio-{}.json", std::process::id()));
    let radio = serde_json::json!({
        "version": 1,
        "fields": [
            {"page": 0, "name": "p1_choice", "label": "First", "kind": "Radio button",
             "rect": [60.0, 360.0, 76.0, 376.0], "required": false, "read_only": false,
             "options": [], "group": "p1_choice", "review": false,
             "date_format": "YYYY-MM-DD", "decimals": 2},
            {"page": 0, "name": "p1_choice", "label": "Second", "kind": "Radio button",
             "rect": [60.0, 400.0, 76.0, 416.0], "required": false, "read_only": false,
             "options": [], "group": "p1_choice", "review": false,
             "date_format": "YYYY-MM-DD", "decimals": 2}
        ]
    });
    std::fs::write(&radio_path, radio.to_string()).unwrap();
    ui.invoke_action("form-load-field-map".into());
    let _ = state.borrow_mut().take_field_map_dialog();
    state.borrow_mut().field_map_dialog_result(
        &ui,
        1,
        FieldMapDialog::Load,
        Some(radio_path.clone()),
    );
    wait(&mut state.borrow_mut(), &ui, |s, u| {
        !u.get_file_busy()
            && s.forms.records.values().flatten().count() == 6
            && s.forms
                .records
                .values()
                .flatten()
                .filter(|f| f.spec.kind == viewer_core::FieldKind::Radio)
                .count()
                == 2
    });
    let radios = state
        .borrow()
        .forms
        .records
        .values()
        .flatten()
        .filter(|f| f.spec.kind == viewer_core::FieldKind::Radio)
        .map(|f| (f.spec.label.clone(), f.spec.group.clone()))
        .collect::<Vec<_>>();
    assert_eq!(radios.len(), 2);
    assert!(radios.iter().all(|(_, group)| group == "p1_choice"));
    std::fs::remove_file(radio_path).unwrap();
    std::fs::remove_file(saved_path).unwrap();
}

#[test]
#[serial]
fn empty_filter_hides_unchosen_members_of_an_answered_radio_group() {
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(TestPlatform {
        window: window.clone(),
        clipboard: Rc::new(RefCell::new(String::new())),
    }))
    .unwrap();
    let ui = new_window().unwrap();
    ui.window().set_size(slint::LogicalSize::new(1180., 850.));
    ui.show().unwrap();
    let state = Rc::new(RefCell::new(State::new(
        Trace::new(Instant::now(), None).unwrap(),
        false,
    )));
    let callback = state.clone();
    let weak = ui.as_weak();
    ui.on_action(move |a| {
        callback
            .borrow_mut()
            .action(&weak.upgrade().unwrap(), a.as_str())
    });
    state.borrow_mut().open(&ui, fixture("blank.pdf"));
    wait(&mut state.borrow_mut(), &ui, |_, u| u.get_ready());
    state.borrow_mut().action(&ui, "form-prepare");

    let radio = |name: &str, label: &str, top: f32| viewer_core::FieldSpec {
        page: 0,
        name: name.into(),
        label: label.into(),
        kind: viewer_core::FieldKind::Radio,
        rect: viewer_core::TextRect {
            left: 40.,
            top,
            right: 56.,
            bottom: top + 16.,
        },
        required: false,
        read_only: false,
        options: vec![],
        group: "choice".into(),
        review: false,
        date_format: "YYYY-MM-DD".into(),
        number_format: "1,234.56".into(),
        currency: String::new(),
        decimals: 2,
    };
    state.borrow_mut().submit_edit(
        &ui,
        pdf_engine::EditCommand::Form(viewer_core::FormEdit::Create(vec![
            radio("choice_yes", "Yes", 120.),
            radio("choice_no", "No", 160.),
        ])),
    );
    wait(&mut state.borrow_mut(), &ui, |s, u| {
        !u.get_file_busy()
            && s.forms
                .records
                .values()
                .flatten()
                .filter(|f| f.spec.kind == viewer_core::FieldKind::Radio)
                .count()
                == 2
    });

    let index = state
        .borrow()
        .forms
        .records
        .values()
        .flatten()
        .position(|f| f.spec.kind == viewer_core::FieldKind::Radio)
        .unwrap();
    state.borrow_mut().form_select(&ui, index as i32);
    ui.set_form_checked(true);
    ui.invoke_action("form-toggle".into());
    wait(&mut state.borrow_mut(), &ui, |s, u| {
        !u.get_file_busy()
            && s.forms
                .records
                .values()
                .flatten()
                .any(|f| f.spec.kind == viewer_core::FieldKind::Radio && f.value.text() != "Off")
    });

    // All shows both members. Empty hides both because the group is answered.
    ui.set_form_browser_filter(0);
    state.borrow_mut().action(&ui, "form-browser-refresh");
    let radio_rows = |ui: &AppWindow| {
        (0..ui.get_form_browser_rows().row_count())
            .filter_map(|i| ui.get_form_browser_rows().row_data(i))
            .filter(|row| row.kind == 1 && row.detail.contains("Radio button"))
            .count()
    };
    // The review scan that adds both members to the catalog may still run.
    wait(&mut state.borrow_mut(), &ui, |_, u| radio_rows(u) == 2);
    assert_eq!(
        radio_rows(&ui),
        2,
        "both radio members start in the browser"
    );
    ui.set_form_browser_filter(1);
    state.borrow_mut().action(&ui, "form-browser-refresh");
    assert_eq!(radio_rows(&ui), 0, "an answered radio group is not empty");
}

#[test]
#[serial]
fn form_browser_radio_rows_use_field_identity() {
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(TestPlatform {
        window: window.clone(),
        clipboard: Rc::new(RefCell::new(String::new())),
    }))
    .unwrap();
    let ui = new_window().unwrap();
    ui.window().set_size(slint::LogicalSize::new(1180., 850.));
    ui.show().unwrap();
    let state = Rc::new(RefCell::new(State::new(
        Trace::new(Instant::now(), None).unwrap(),
        false,
    )));
    let callback = state.clone();
    let weak = ui.as_weak();
    ui.on_action(move |a| {
        callback
            .borrow_mut()
            .action(&weak.upgrade().unwrap(), a.as_str())
    });
    let callback = state.clone();
    let weak = ui.as_weak();
    ui.on_form_browser_select(move |page, field, widget| {
        callback
            .borrow_mut()
            .form_browser_select(&weak.upgrade().unwrap(), page, field, widget)
    });
    let callback = state.clone();
    let weak = ui.as_weak();
    ui.on_form_browser_toggle(move |page, field, widget| {
        callback
            .borrow_mut()
            .form_browser_toggle(&weak.upgrade().unwrap(), page, field, widget)
    });
    let callback = state.clone();
    let weak = ui.as_weak();
    ui.on_form_browser_step(move |row, delta| {
        callback
            .borrow_mut()
            .form_browser_step(&weak.upgrade().unwrap(), row, delta)
    });
    let weak = ui.as_weak();
    ui.on_form_browser_reveal(move |row| super::reveal_browser_row(&weak.upgrade().unwrap(), row));
    let weak = ui.as_weak();
    ui.on_form_browser_scrolled(move || {
        super::update_browser_window(&weak.upgrade().unwrap());
    });
    let callback = state.clone();
    ui.on_form_browser_focus_left(move || {
        callback.borrow_mut().form_browser_focus_left();
    });
    state.borrow_mut().open(&ui, fixture("office.pdf"));
    wait(&mut state.borrow_mut(), &ui, |_, u| {
        u.get_ready() && u.get_page_count() > 1
    });
    state.borrow_mut().action(&ui, "form-prepare");
    // Keep page 1 out of the active layout so the catalog must supply its rows.
    state.borrow_mut().action(&ui, "view-single");

    let radio = |name: &str, label: &str, top: f32| viewer_core::FieldSpec {
        page: 1,
        name: name.into(),
        label: label.into(),
        kind: viewer_core::FieldKind::Radio,
        rect: viewer_core::TextRect {
            left: 40.,
            top,
            right: 56.,
            bottom: top + 16.,
        },
        required: false,
        read_only: false,
        options: vec![],
        group: "choice".into(),
        review: false,
        date_format: "YYYY-MM-DD".into(),
        number_format: "1,234.56".into(),
        currency: String::new(),
        decimals: 2,
    };
    state.borrow_mut().submit_edit(
        &ui,
        pdf_engine::EditCommand::Form(viewer_core::FormEdit::Create(vec![
            radio("option_standard", "Standard", 120.),
            radio("option_express", "Express", 160.),
        ])),
    );
    wait(&mut state.borrow_mut(), &ui, |_, u| !u.get_file_busy());
    // Move the page records away from page 1, then keep only page 0 resident.
    state.borrow_mut().form_refresh(&ui, &[1]);
    state.borrow_mut().form_refresh(&ui, &[0]);

    let radio_rows = |ui: &AppWindow| {
        (0..ui.get_form_browser_rows().row_count())
            .filter_map(|i| ui.get_form_browser_rows().row_data(i))
            .filter(|row| row.kind == 1 && row.detail.contains("Radio button"))
            .collect::<Vec<_>>()
    };
    let selected_rows = |ui: &AppWindow| {
        (0..ui.get_form_browser_rows().row_count())
            .filter_map(|i| ui.get_form_browser_rows().row_data(i))
            .filter(|row| row.kind == 1 && row.selected)
            .collect::<Vec<_>>()
    };
    wait(&mut state.borrow_mut(), &ui, |_, u| {
        u.get_form_browser_summary() == "2 fields" && radio_rows(u).len() == 2
    });
    let rows = radio_rows(&ui);
    assert!(
        !state.borrow().forms.records.contains_key(&1),
        "the radio page starts unloaded"
    );
    assert_eq!(
        rows[0].name, rows[1].name,
        "radio members share their group name"
    );
    assert_ne!(
        (rows[0].field, rows[0].widget),
        (rows[1].field, rows[1].widget),
        "radio members must keep different identities"
    );
    assert_eq!(
        rows.iter()
            .map(|row| row.title.as_str())
            .collect::<Vec<_>>(),
        vec!["Standard", "Express"],
        "the second radio row is Express"
    );

    // A real pointer click on the second row must keep that row's identity.
    // Lay the list out, so the row geometry is current.
    assert_eq!(
        ui.window().scale_factor(),
        1.0,
        "the click position is a window coordinate at 100% scale"
    );
    ui.window().request_redraw();
    let mut buffer = vec![slint::Rgb8Pixel::default(); 1180 * 850];
    window.draw_if_needed(|renderer| {
        renderer.render(&mut buffer, 1180);
    });
    // Read each row's real geometry from the UI element tree, so app.slint
    // needs no test-only position properties.
    let row_center = |title: &str| -> Option<slint::LogicalPosition> {
        let row = radio_rows(&ui).into_iter().find(|row| row.title == title)?;
        let label = format!("{}. {}. {}", row.title, row.value, row.detail);
        let row = ElementHandle::find_by_accessible_label(&ui, &label).next()?;
        let position = row.absolute_position();
        let size = row.size();
        Some(slint::LogicalPosition::new(
            position.x + size.width / 2.0,
            position.y + size.height / 2.0,
        ))
    };
    let click_row = |title: &str| {
        let click =
            row_center(title).unwrap_or_else(|| panic!("the {title} row must be in the UI"));
        ui.window().dispatch_event(WindowEvent::PointerPressed {
            position: click,
            button: PointerEventButton::Left,
        });
        ui.window().dispatch_event(WindowEvent::PointerReleased {
            position: click,
            button: PointerEventButton::Left,
        });
    };
    click_row("Express");
    wait(&mut state.borrow_mut(), &ui, |s, u| {
        s.forms.records.contains_key(&1)
            && u.get_form_selected()
            && u.get_form_label() == "Express"
            && selected_rows(u).len() == 1
    });
    assert_eq!(
        selected_rows(&ui)
            .iter()
            .map(|row| row.title.as_str())
            .collect::<Vec<_>>(),
        vec!["Express"],
        "only the clicked row must be selected"
    );

    // A catalog selection on the loaded page keeps the same identity rule.
    let first = rows
        .iter()
        .find(|row| row.title == "Standard")
        .expect("the first radio option");
    ui.invoke_form_browser_select(first.page, first.field, first.widget);
    wait(&mut state.borrow_mut(), &ui, |_, u| {
        u.get_form_selected() && u.get_form_label() == "Standard" && selected_rows(u).len() == 1
    });
    assert_eq!(
        selected_rows(&ui)
            .iter()
            .map(|row| row.title.as_str())
            .collect::<Vec<_>>(),
        vec!["Standard"],
        "only the selected row must be selected"
    );

    // A real pointer click must also switch away from the selected first row.
    // The browser keeps the list in view, so the row is still on screen.
    click_row("Express");
    wait(&mut state.borrow_mut(), &ui, |_, u| {
        u.get_form_selected() && u.get_form_label() == "Express" && selected_rows(u).len() == 1
    });
    assert_eq!(
        selected_rows(&ui)
            .iter()
            .map(|row| row.title.as_str())
            .collect::<Vec<_>>(),
        vec!["Express"],
        "the pointer must switch the selected row"
    );
}

#[test]
#[serial]
fn values_file_round_trip_reports_unmatched_fields() {
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(TestPlatform {
        window: window.clone(),
        clipboard: Rc::new(RefCell::new(String::new())),
    }))
    .unwrap();
    let ui = new_window().unwrap();
    ui.window().set_size(slint::LogicalSize::new(1180., 850.));
    ui.show().unwrap();
    let state = Rc::new(RefCell::new(State::new(
        Trace::new(Instant::now(), None).unwrap(),
        false,
    )));
    let callback = state.clone();
    let weak = ui.as_weak();
    ui.on_action(move |a| {
        callback
            .borrow_mut()
            .action(&weak.upgrade().unwrap(), a.as_str())
    });
    state.borrow_mut().open(&ui, fixture("flat-form.pdf"));
    wait(&mut state.borrow_mut(), &ui, |_, u| u.get_ready());
    // Opening Form on a page with no fields detects that page first.
    ui.invoke_action("form-fill".into());
    state.borrow_mut().tick(&ui);
    wait(&mut state.borrow_mut(), &ui, |s, u| {
        !u.get_file_busy()
            && !u.get_form_detecting()
            && s.forms.records.values().flatten().count() > 0
    });

    let folder = std::env::temp_dir();
    let import = folder.join(format!("pdfree-import-{}.csv", std::process::id()));
    std::fs::write(
        &import,
        "Page,Field,Type,Value\r\n\
         1,Customer Name,Text,Ada Lovelace\r\n\
         1,Date,Date,2026-01-02\r\n\
         1,Gender: M,Checkbox,Yes\r\n\
         1,Missing field,Text,x\r\n",
    )
    .unwrap();
    state
        .borrow_mut()
        .values_dialog_result(&ui, 1, ValuesDialog::Import, Some(import.clone()));
    wait(&mut state.borrow_mut(), &ui, |s, u| {
        !u.get_file_busy()
            && u.get_form_status().contains("Missing field")
            && s.forms
                .records
                .values()
                .flatten()
                .any(|f| f.spec.label == "Customer Name" && f.value.text() == "Ada Lovelace")
            && s.forms
                .records
                .values()
                .flatten()
                .any(|f| f.spec.label == "Gender: M" && f.value.text() == "Yes")
    });
    let status = ui.get_form_status().to_string();
    assert!(status.contains("1 field name did not match"), "{status}");
    assert!(
        status.contains("line 5: page 1 · Missing field"),
        "{status}"
    );

    // Export the current values and check the file holds the imported rows.
    let export = folder.join(format!("pdfree-export-{}.csv", std::process::id()));
    state
        .borrow_mut()
        .values_dialog_result(&ui, 1, ValuesDialog::Export, Some(export.clone()));
    for _ in 0..500 {
        if export.exists() {
            break;
        }
        state.borrow_mut().tick(&ui);
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let csv = std::fs::read_to_string(&export).unwrap();
    assert!(
        csv.starts_with("\u{feff}Page,Field,Name,Type,Value\r\n"),
        "{csv}"
    );
    assert!(
        csv.contains("1,Customer Name,p1_customer_name,Text,Ada Lovelace"),
        "{csv}"
    );
    assert!(csv.contains("1,Date,p1_date,Text,2026-01-02"), "{csv}");
    assert!(
        csv.contains("1,Gender: M,p1_gender_m,Checkbox,Yes"),
        "{csv}"
    );
    assert!(!csv.contains("PDFree_Detected"), "{csv}");
    assert!(!csv.contains("Missing field"), "{csv}");

    // A label edit must not break the exported stable name.
    let customer = state
        .borrow()
        .forms
        .records
        .values()
        .flatten()
        .position(|f| f.spec.name == "p1_customer_name")
        .unwrap();
    state.borrow_mut().form_select(&ui, customer as i32);
    ui.set_form_label("Customer full name".into());
    ui.invoke_action("form-properties".into());
    wait(&mut state.borrow_mut(), &ui, |s, u| {
        !u.get_file_busy()
            && s.forms
                .records
                .values()
                .flatten()
                .any(|f| f.spec.name == "p1_customer_name" && f.spec.label == "Customer full name")
    });

    // Change the stored value before reimporting. The final assertion must
    // prove that the stable-name match restored the exported value, rather
    // than passing because the value was already correct.
    let customer = state
        .borrow()
        .forms
        .records
        .values()
        .flatten()
        .position(|f| f.spec.name == "p1_customer_name")
        .unwrap();
    state.borrow_mut().form_select(&ui, customer as i32);
    ui.set_form_value("Changed before import".into());
    ui.invoke_action("form-commit".into());
    wait(&mut state.borrow_mut(), &ui, |s, u| {
        !u.get_file_busy()
            && s.forms.records.values().flatten().any(|f| {
                f.spec.name == "p1_customer_name" && f.value.text() == "Changed before import"
            })
    });
    let revision_before_import = state.borrow().editor.revision;

    // An unchanged export must import again by Name, even after the label
    // changed: the exported button state is a value the field accepts.
    state
        .borrow_mut()
        .values_dialog_result(&ui, 1, ValuesDialog::Import, Some(export.clone()));
    wait(&mut state.borrow_mut(), &ui, |s, u| {
        !u.get_file_busy()
            && s.editor.revision != revision_before_import
            && s.forms
                .records
                .values()
                .flatten()
                .any(|f| f.spec.name == "p1_customer_name" && f.value.text() == "Ada Lovelace")
    });
    let status = ui.get_form_status().to_string();
    assert!(!status.contains("cannot be used"), "{status}");
    assert!(!status.contains("did not match"), "{status}");
    assert!(
        state.borrow().forms.records.values().flatten().any(|f| {
            f.spec.name == "p1_customer_name"
                && f.spec.label == "Customer full name"
                && f.value.text() == "Ada Lovelace"
        }),
        "the name must import after a label edit"
    );
    std::fs::remove_file(import).unwrap();
    std::fs::remove_file(export).unwrap();
}

#[test]
#[serial]
fn values_import_reports_a_read_only_field_from_the_engine() {
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(TestPlatform {
        window: window.clone(),
        clipboard: Rc::new(RefCell::new(String::new())),
    }))
    .unwrap();
    let ui = new_window().unwrap();
    ui.window().set_size(slint::LogicalSize::new(1180., 850.));
    ui.show().unwrap();
    let state = Rc::new(RefCell::new(State::new(
        Trace::new(Instant::now(), None).unwrap(),
        false,
    )));
    let callback = state.clone();
    let weak = ui.as_weak();
    ui.on_action(move |a| {
        callback
            .borrow_mut()
            .action(&weak.upgrade().unwrap(), a.as_str())
    });
    state.borrow_mut().open(&ui, fixture("office.pdf"));
    wait(&mut state.borrow_mut(), &ui, |_, u| u.get_ready());
    state.borrow_mut().action(&ui, "form-prepare");
    let field = |name: &str, label: &str, read_only: bool, top: f32| viewer_core::FieldSpec {
        page: 0,
        name: name.into(),
        label: label.into(),
        kind: viewer_core::FieldKind::Text,
        rect: viewer_core::TextRect {
            left: 40.,
            top,
            right: 240.,
            bottom: top + 26.,
        },
        required: false,
        read_only,
        options: vec![],
        group: String::new(),
        review: false,
        date_format: "YYYY-MM-DD".into(),
        number_format: "1,234.56".into(),
        currency: String::new(),
        decimals: 2,
    };
    state.borrow_mut().submit_edit(
        &ui,
        pdf_engine::EditCommand::Form(viewer_core::FormEdit::Create(vec![
            field("locked", "Locked", true, 40.),
            field("open", "Open", false, 90.),
        ])),
    );
    wait(&mut state.borrow_mut(), &ui, |s, u| {
        !u.get_file_busy() && s.forms.records.values().flatten().count() == 0
    });
    state.borrow_mut().navigate(&ui, 0);
    state.borrow_mut().form_refresh(&ui, &[0]);
    wait(&mut state.borrow_mut(), &ui, |s, u| {
        !u.get_file_busy() && s.forms.records.values().flatten().count() == 2
    });

    let import = std::env::temp_dir().join(format!(
        "pdfree-read-only-import-{}.csv",
        std::process::id()
    ));
    std::fs::write(&import, "Page,Name,Value\r\n1,locked,x\r\n1,open,Ada\r\n").unwrap();
    state
        .borrow_mut()
        .values_dialog_result(&ui, 1, ValuesDialog::Import, Some(import.clone()));
    wait(&mut state.borrow_mut(), &ui, |s, u| {
        !u.get_file_busy()
            && u.get_form_status().contains("cannot be filled")
            && s.forms
                .records
                .values()
                .flatten()
                .any(|f| f.spec.name == "open" && f.value.text() == "Ada")
    });
    let status = ui.get_form_status().to_string();
    assert!(status.contains("1 field cannot be filled"), "{status}");
    assert!(
        status.contains("page 1 · locked: the field is read-only"),
        "{status}"
    );
    assert!(!status.contains("did not match"), "{status}");
    std::fs::remove_file(import).unwrap();
}

#[test]
#[serial]
fn window_starts_in_english_before_settings_replace_it() {
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(TestPlatform {
        window,
        clipboard: Rc::new(RefCell::new(String::new())),
    }))
    .unwrap();
    let ui = new_window().unwrap();
    assert_eq!(ui.get_form_text().title, "Form");
    assert_eq!(ui.get_form_text().required, "Required");
    assert_eq!(ui.get_form_date(), "MM/DD/YYYY");
    assert_eq!(ui.get_form_number_format(), "1,234.56");
    assert_eq!(ui.get_form_currency(), "No currency");

    let mut saved = crate::settings::UiSettings::default();
    crate::settings::apply(&ui, &saved);
    assert_eq!(ui.get_form_text().title, "Form");

    saved.locale = "es-ES".into();
    crate::settings::apply(&ui, &saved);
    assert_eq!(ui.get_form_text().title, "Formulario");
    assert_eq!(ui.get_form_text().required, "Obligatorio");
}

#[test]
#[serial]
fn form_language_and_local_number_formats_are_wired() {
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(TestPlatform {
        window,
        clipboard: Rc::new(RefCell::new(String::new())),
    }))
    .unwrap();
    let ui = new_window().unwrap();
    ui.show().unwrap();
    let mut state = State::new(Trace::new(Instant::now(), None).unwrap(), false);

    // English copy is ready before settings replace it with another language.
    assert_eq!(ui.get_form_text().title, "Form");
    assert_eq!(ui.get_form_text().required, "Required");

    // The panel language changes the visible copy, including control names
    // that assistive technology reads.
    ui.set_form_locale(1);
    state.action(&ui, "form-language");
    assert_eq!(ui.get_form_text().title, "Formulario");
    assert_eq!(ui.get_form_text().required, "Obligatorio");
    assert_eq!(ui.get_form_text().field_prefix, "Campo del formulario: ");
    assert_eq!(ui.get_form_text().review_badge, "Revisar");
    assert_eq!(ui.get_form_date(), "DD/MM/YYYY");
    assert_eq!(ui.get_form_number_format(), "1.234,56");
    assert_eq!(ui.get_form_currency(), "Sin moneda");
    let labels = ui.get_form_kind_filter_labels();
    assert_eq!(labels.row_data(0).unwrap().as_str(), "Todos los tipos");
    assert_eq!(labels.row_data(1).unwrap().as_str(), "Texto (0)");
    assert_eq!(
        labels.row_data(labels.row_count() - 1).unwrap().as_str(),
        "Todas las firmas"
    );

    state.open(&ui, fixture("blank.pdf"));
    wait(&mut state, &ui, |_, u| u.get_ready());
    state.action(&ui, "form-prepare");
    state.submit_edit(
        &ui,
        pdf_engine::EditCommand::Form(viewer_core::FormEdit::Create(vec![
            viewer_core::FieldSpec {
                page: 0,
                name: "total".into(),
                label: "Total".into(),
                kind: viewer_core::FieldKind::Number,
                rect: viewer_core::TextRect {
                    left: 40.,
                    top: 40.,
                    right: 240.,
                    bottom: 66.,
                },
                required: false,
                read_only: false,
                options: vec![],
                group: String::new(),
                review: false,
                date_format: "DD.MM.YYYY".into(),
                number_format: "1.234,56".into(),
                currency: "EUR".into(),
                decimals: 2,
            },
        ])),
    );
    wait(&mut state, &ui, |s, u| {
        !u.get_file_busy() && s.forms.records.values().flatten().count() == 1
    });
    state.form_select(&ui, 0);
    ui.set_form_value("1.234,50 €".into());
    state.action(&ui, "form-commit");
    wait(&mut state, &ui, |s, u| {
        !u.get_file_busy()
            && s.forms
                .records
                .values()
                .flatten()
                .any(|f| f.value.text() == "1234.50")
    });
    state.form_select(&ui, 0);
    assert_eq!(ui.get_form_value(), "1234.50");
    assert_eq!(ui.get_form_value_preview(), "1.234,50\u{a0}€");
    let revision = state.editor.revision;
    state.action(&ui, "form-commit");
    assert!(
        !ui.get_file_busy(),
        "an untouched draft must not be submitted"
    );
    assert_eq!(state.editor.revision, revision);
    assert_eq!(ui.get_form_number_format(), "1.234,56");
    assert_eq!(ui.get_form_currency(), "EUR");

    // Both preferences travel through the settings snapshot used by the
    // throttled writer, so reopening the app can restore them.
    ui.set_high_contrast(true);
    let saved = crate::settings::snapshot(&ui);
    assert!(saved.high_contrast);
    assert_eq!(saved.locale, "es-ES");
}

/// Open the office fixture in Prepare Form with the three text fields the
/// browser tests share. `required_review` marks the fields for the filter
/// test: Full name and Member 1 · Phone required, Account · Email for review.
fn browser_three_field_form(
    required_review: bool,
) -> (Rc<MinimalSoftwareWindow>, AppWindow, Rc<RefCell<State>>) {
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(TestPlatform {
        window: window.clone(),
        clipboard: Rc::new(RefCell::new(String::new())),
    }))
    .unwrap();
    let ui = new_window().unwrap();
    ui.window().set_size(slint::LogicalSize::new(1180., 850.));
    ui.show().unwrap();
    let state = Rc::new(RefCell::new(State::new(
        Trace::new(Instant::now(), None).unwrap(),
        false,
    )));
    let callback = state.clone();
    let weak = ui.as_weak();
    ui.on_action(move |action| {
        callback
            .borrow_mut()
            .action(&weak.upgrade().unwrap(), action.as_str())
    });
    let callback = state.clone();
    let weak = ui.as_weak();
    ui.on_form_browser_select(move |page, field, widget| {
        callback
            .borrow_mut()
            .form_browser_select(&weak.upgrade().unwrap(), page, field, widget)
    });
    let callback = state.clone();
    let weak = ui.as_weak();
    ui.on_form_browser_toggle(move |page, field, widget| {
        callback
            .borrow_mut()
            .form_browser_toggle(&weak.upgrade().unwrap(), page, field, widget)
    });
    let callback = state.clone();
    let weak = ui.as_weak();
    ui.on_form_browser_step(move |row, delta| {
        callback
            .borrow_mut()
            .form_browser_step(&weak.upgrade().unwrap(), row, delta)
    });
    let weak = ui.as_weak();
    ui.on_form_browser_reveal(move |row| super::reveal_browser_row(&weak.upgrade().unwrap(), row));
    let weak = ui.as_weak();
    ui.on_form_browser_scrolled(move || {
        super::update_browser_window(&weak.upgrade().unwrap());
    });
    let callback = state.clone();
    ui.on_form_browser_focus_left(move || {
        callback.borrow_mut().form_browser_focus_left();
    });
    state.borrow_mut().open(&ui, fixture("office.pdf"));
    wait(&mut state.borrow_mut(), &ui, |_, u| u.get_ready());
    state.borrow_mut().action(&ui, "form-prepare");
    let field = |page, name: &str, label: &str, top: f32| viewer_core::FieldSpec {
        page,
        name: name.into(),
        label: label.into(),
        kind: viewer_core::FieldKind::Text,
        rect: viewer_core::TextRect {
            left: 40.,
            top,
            right: 240.,
            bottom: top + 26.,
        },
        required: required_review && name != "account_email",
        read_only: false,
        options: vec![],
        group: String::new(),
        review: required_review && name == "account_email",
        date_format: "YYYY-MM-DD".into(),
        number_format: "1,234.56".into(),
        currency: String::new(),
        decimals: 2,
    };
    state.borrow_mut().submit_edit(
        &ui,
        pdf_engine::EditCommand::Form(viewer_core::FormEdit::Create(vec![
            field(0, "full_name", "Full name", 40.),
            field(0, "account_email", "Account · Email", 90.),
            field(1, "member_phone", "Member 1 · Phone", 40.),
        ])),
    );
    (window, ui, state)
}

fn browser_field_rows(ui: &AppWindow) -> Vec<crate::FormBrowserRow> {
    let model = ui.get_form_browser_rows();
    (0..model.row_count())
        .filter_map(|index| model.row_data(index))
        .filter(|row| row.kind == 1)
        .collect()
}

#[track_caller]
fn browser_field_row<'a>(
    rows: &'a [crate::FormBrowserRow],
    name: &str,
) -> &'a crate::FormBrowserRow {
    rows.iter()
        .find(|row| row.name == name)
        .unwrap_or_else(|| panic!("the browser must show the {name} field"))
}

/// The focus ring is only useful when the whole row sits inside the virtual
/// list viewport, not only inside the window.
#[track_caller]
fn assert_browser_row_in_view(ui: &AppWindow, row: &crate::FormBrowserRow) {
    let label = format!("{}. {}. {}", row.title, row.value, row.detail);
    let target = ElementHandle::find_by_accessible_label(ui, &label)
        .next()
        .unwrap_or_else(|| panic!("the focused row must exist: {label}"));
    let list = ElementHandle::find_by_accessible_label(ui, "Fields")
        .find(|element| element.size().height > 100.)
        .expect("the field list must be in the UI");
    let list_top = list.absolute_position().y;
    let list_bottom = list_top + list.size().height;
    let top = target.absolute_position().y;
    let bottom = top + target.size().height;
    assert!(
        top >= list_top && bottom <= list_bottom,
        "the focused row must stay inside the list: {} at {top}..{bottom}, list {list_top}..{list_bottom}, scroll {}, visible {}, content {}",
        row.title,
        ui.get_form_browser_scroll_y(),
        ui.get_form_browser_visible_height(),
        ui.get_form_browser_content_height()
    );
}

/// Wait for a settled browser model with `count` field rows. The callback can
/// check row details and state that must survive the edit.
#[track_caller]
fn wait_browser_rows(
    state: &Rc<RefCell<State>>,
    ui: &AppWindow,
    summary: &str,
    count: usize,
    check: impl Fn(&State, &[crate::FormBrowserRow]) -> bool,
) -> Vec<crate::FormBrowserRow> {
    wait(&mut state.borrow_mut(), ui, |state, ui| {
        if ui.get_file_busy() || ui.get_form_browser_summary() != summary {
            return false;
        }
        let rows = browser_field_rows(ui);
        rows.len() == count && check(state, &rows)
    });
    browser_field_rows(ui)
}

#[track_caller]
fn select_browser_row(state: &Rc<RefCell<State>>, ui: &AppWindow, name: &str) {
    let row = browser_field_row(&browser_field_rows(ui), name).clone();
    ui.invoke_form_browser_select(row.page, row.field, row.widget);
    wait(&mut state.borrow_mut(), ui, |_, ui| {
        ui.get_form_selected() && ui.get_form_name() == name
    });
}

/// Commit a value into the selected row and wait for its rebuilt row.
#[track_caller]
fn commit_browser_value(state: &Rc<RefCell<State>>, ui: &AppWindow, name: &str, value: &str) {
    ui.set_form_value(value.into());
    ui.invoke_action("form-commit".into());
    wait_browser_rows(state, ui, "3 fields", 3, |_, rows| {
        rows.iter().filter(|row| row.name == name).count() == 1
            && rows
                .iter()
                .any(|row| row.name == name && row.value == value && !row.blank && row.selected)
    });
}

#[test]
#[serial]
fn field_browser_rows_follow_a_value_edit_undo_and_redo() {
    let (_, ui, state) = browser_three_field_form(false);
    wait_browser_rows(&state, &ui, "3 fields", 3, |_, _| true);

    // Select the field through the browser, as a reader would.
    select_browser_row(&state, &ui, "full_name");
    let selected = browser_field_rows(&ui)
        .into_iter()
        .filter(|row| row.selected)
        .collect::<Vec<_>>();
    assert_eq!(selected.len(), 1, "one field row must be selected");
    assert_eq!(selected[0].name, "full_name");

    commit_browser_value(&state, &ui, "full_name", "Ada Lovelace");

    // Evict page 1. The member_phone row must then come from the catalog,
    // not from a loaded page record, across the undo and redo below.
    state.borrow_mut().action(&ui, "view-single");
    state.borrow_mut().navigate(&ui, 0);
    state.borrow_mut().form_refresh(&ui, &[0]);
    wait(&mut state.borrow_mut(), &ui, |s, u| {
        !s.forms.records.contains_key(&1)
            && u.get_form_browser_summary() == "3 fields"
            && browser_field_rows(u).iter().any(|row| {
                row.name == "member_phone" && row.title == "Member 1 · Phone" && row.blank
            })
    });

    ui.invoke_action("undo".into());
    let undone = wait_browser_rows(&state, &ui, "3 fields", 3, |s, rows| {
        !s.forms.records.contains_key(&1)
            && rows.iter().filter(|row| row.name == "full_name").count() == 1
            && rows.iter().any(|row| row.name == "full_name" && row.blank)
            && rows
                .iter()
                .any(|row| row.name == "member_phone" && row.title == "Member 1 · Phone")
    });
    let full = browser_field_row(&undone, "full_name");
    assert_eq!(full.value, "Blank");

    ui.invoke_action("redo".into());
    let redone = wait_browser_rows(&state, &ui, "3 fields", 3, |s, rows| {
        !s.forms.records.contains_key(&1)
            && rows
                .iter()
                .any(|row| row.name == "full_name" && row.value == "Ada Lovelace" && !row.blank)
            && rows
                .iter()
                .any(|row| row.name == "member_phone" && row.title == "Member 1 · Phone")
    });
    let phone = browser_field_row(&redone, "member_phone");
    assert!(phone.blank, "the unloaded field must keep its blank value");
}

#[test]
#[serial]
fn field_browser_rows_follow_rename_delete_undo_and_redo() {
    let (_, ui, state) = browser_three_field_form(false);
    wait_browser_rows(&state, &ui, "3 fields", 3, |_, _| true);

    // Keep a value on another field, so rename, delete, undo and redo cannot
    // quietly drop it from the catalog.
    select_browser_row(&state, &ui, "full_name");
    commit_browser_value(&state, &ui, "full_name", "Ada Lovelace");

    // A rename changes the title and keeps the stable field name.
    select_browser_row(&state, &ui, "account_email");
    ui.set_form_label("Work email".into());
    ui.invoke_action("form-properties".into());
    let renamed = wait_browser_rows(&state, &ui, "3 fields", 3, |_, rows| {
        rows.iter()
            .filter(|row| row.name == "account_email")
            .count()
            == 1
            && rows
                .iter()
                .any(|row| row.name == "account_email" && row.title == "Work email" && row.selected)
            && rows
                .iter()
                .any(|row| row.name == "full_name" && row.value == "Ada Lovelace")
    });
    let email = browser_field_row(&renamed, "account_email");
    assert_eq!(
        email.name, "account_email",
        "a rename must keep the stable field name"
    );

    // Undo takes the title back, and redo replaces it again.
    let wait_email_title = |title: &str| {
        wait_browser_rows(&state, &ui, "3 fields", 3, |_, rows| {
            rows.iter()
                .filter(|row| row.name == "account_email")
                .count()
                == 1
                && rows
                    .iter()
                    .any(|row| row.name == "account_email" && row.title == title)
                && rows
                    .iter()
                    .any(|row| row.name == "full_name" && row.value == "Ada Lovelace")
        })
    };
    ui.invoke_action("undo".into());
    wait_email_title("Account · Email");

    ui.invoke_action("redo".into());
    wait_email_title("Work email");

    // Delete the renamed row. The count drops and the other rows keep their
    // value and title.
    let wait_deleted = || {
        wait_browser_rows(&state, &ui, "2 fields", 2, |_, rows| {
            !rows.iter().any(|row| row.name == "account_email")
                && rows
                    .iter()
                    .any(|row| row.name == "full_name" && row.value == "Ada Lovelace")
        })
    };
    select_browser_row(&state, &ui, "account_email");
    ui.invoke_action("form-delete".into());
    let deleted = wait_deleted();
    assert!(!ui.get_form_selected(), "delete must clear the selection");
    assert!(
        deleted.iter().all(|row| !row.selected),
        "delete must clear the row highlight"
    );
    assert_eq!(
        browser_field_row(&deleted, "member_phone").title,
        "Member 1 · Phone"
    );

    // Undo brings the renamed row back without reverting the other value.
    // Redo drops it again.
    ui.invoke_action("undo".into());
    wait_browser_rows(&state, &ui, "3 fields", 3, |_, rows| {
        rows.iter()
            .filter(|row| row.name == "account_email")
            .count()
            == 1
            && rows
                .iter()
                .any(|row| row.name == "account_email" && row.title == "Work email")
            && rows
                .iter()
                .any(|row| row.name == "full_name" && row.value == "Ada Lovelace")
            && rows
                .iter()
                .any(|row| row.name == "member_phone" && row.title == "Member 1 · Phone")
    });

    ui.invoke_action("redo".into());
    let deleted = wait_deleted();
    assert_eq!(
        browser_field_row(&deleted, "member_phone").title,
        "Member 1 · Phone"
    );
}

#[test]
#[serial]
fn rebuilding_browser_rows_drops_a_stale_deferred_reveal() {
    let (_, ui, state) = browser_three_field_form(false);
    wait_browser_rows(&state, &ui, "3 fields", 3, |_, _| true);
    ui.set_form_browser_reveal_target(1);
    state.borrow_mut().action(&ui, "form-browser-refresh");
    assert_eq!(
        ui.get_form_browser_reveal_target(),
        -1,
        "a rebuilt row order must not reveal the wrong field"
    );
}

#[test]
#[serial]
fn field_browser_select_all_respects_the_current_filter() {
    let (_, ui, state) = browser_three_field_form(false);
    wait_browser_rows(&state, &ui, "3 fields", 3, |_, _| true);

    state.borrow_mut().action(&ui, "form-browser-select-all");
    assert_eq!(ui.get_form_browser_checked(), 3);
    assert_eq!(ui.get_form_browser_delete_label(), "Delete selected (3)");
    assert_eq!(
        ui.get_form_browser_select_all_count(),
        0,
        "the select-all row hides once every shown field is checked"
    );

    state
        .borrow_mut()
        .action(&ui, "form-browser-clear-selection");
    ui.set_form_browser_query("account".into());
    state.borrow_mut().action(&ui, "form-browser-refresh");
    wait_browser_rows(&state, &ui, "1 / 3 fields", 1, |_, _| true);
    state.borrow_mut().action(&ui, "form-browser-select-all");
    assert_eq!(ui.get_form_browser_checked(), 1);
    assert!(browser_field_row(&browser_field_rows(&ui), "account_email").checked);
}

#[test]
#[serial]
fn field_browser_deletes_checked_fields_in_one_undo_and_advances_review() {
    let (_, ui, state) = browser_three_field_form(true);
    wait(&mut state.borrow_mut(), &ui, |s, u| {
        !u.get_file_busy()
            && s.forms.records.values().flatten().count() == 3
            && u.get_form_browser_summary() == "3 fields"
            && browser_field_rows(u).len() == 3
    });

    // Keep one field in the review queue after the batch. It must become the
    // next selection when the checked review field is deleted.
    let phone = browser_field_row(&browser_field_rows(&ui), "member_phone").clone();
    let phone_field = state
        .borrow()
        .forms
        .browser
        .get(&viewer_core::FieldRef {
            field: phone.field,
            widget: phone.widget,
            page: phone.page as usize,
        })
        .expect("the phone field")
        .clone();
    let mut phone_spec = phone_field.spec;
    phone_spec.review = true;
    state.borrow_mut().submit_edit(
        &ui,
        pdf_engine::EditCommand::Form(viewer_core::FormEdit::Update {
            id: phone_field.id,
            spec: phone_spec,
        }),
    );
    wait(&mut state.borrow_mut(), &ui, |s, u| {
        !u.get_file_busy()
            && s.forms.records.values().flatten().count() == 3
            && u.get_form_review_count() == 2
            && browser_field_rows(u).len() == 3
    });

    let rows = browser_field_rows(&ui);
    let email = browser_field_row(&rows, "account_email").clone();
    let full = browser_field_row(&rows, "full_name").clone();
    assert!(email.deletable && full.deletable);
    assert!(!email.checked && !full.checked);
    assert!(!ui.get_form_selected());

    // Check and clear a row without opening it in the editor.
    ui.invoke_form_browser_toggle(email.page, email.field, email.widget);
    assert_eq!(ui.get_form_browser_checked(), 1);
    assert_eq!(ui.get_form_browser_delete_label(), "Delete selected (1)");
    assert!(browser_field_row(&browser_field_rows(&ui), "account_email").checked);
    assert!(!ui.get_form_selected(), "checking must not select the row");
    ui.set_form_browser_reveal_target(1);
    ui.invoke_action("form-browser-clear-selection".into());
    assert_eq!(ui.get_form_browser_checked(), 0);
    assert_eq!(
        ui.get_form_browser_reveal_target(),
        -1,
        "clear must drop a pending reveal target"
    );
    assert!(
        browser_field_rows(&ui).iter().all(|row| !row.checked),
        "clear must uncheck every row"
    );

    // Two checked fields, one of them in review, are one edit.
    ui.invoke_form_browser_toggle(email.page, email.field, email.widget);
    ui.invoke_form_browser_toggle(full.page, full.field, full.widget);
    assert_eq!(ui.get_form_browser_checked(), 2);
    assert_eq!(ui.get_form_browser_delete_label(), "Delete selected (2)");
    crate::capture::snapshot(&ui, "form-browser-multi-select").unwrap();
    ui.invoke_action("form-delete-selected".into());
    wait(&mut state.borrow_mut(), &ui, |s, u| {
        let rows = browser_field_rows(u);
        !u.get_file_busy()
            && u.get_form_browser_summary() == "1 field"
            && rows.len() == 1
            && rows[0].name == "member_phone"
            && u.get_form_browser_checked() == 0
            && u.get_form_selected()
            && u.get_form_name() == "member_phone"
            && s.forms.records.values().flatten().count() == 1
    });
    assert_eq!(
        state.borrow_mut().viewport.current_page,
        1,
        "the review queue must move to the remaining field"
    );
    assert_eq!(ui.get_form_browser_delete_label(), "");
    let left = browser_field_rows(&ui);
    assert!(!left.iter().any(|row| row.name == "account_email"));
    assert!(!left.iter().any(|row| row.name == "full_name"));

    // Both deleted fields return with one undo, and no row stays checked.
    ui.invoke_action("undo".into());
    wait(&mut state.borrow_mut(), &ui, |s, u| {
        let rows = browser_field_rows(u);
        !u.get_file_busy()
            && u.get_form_browser_summary() == "3 fields"
            && rows.len() == 3
            && rows.iter().any(|row| row.name == "account_email")
            && rows.iter().any(|row| row.name == "full_name")
            && s.forms.records.values().flatten().count() == 3
    });
    assert_eq!(ui.get_form_browser_checked(), 0);
    assert!(
        browser_field_rows(&ui).iter().all(|row| !row.checked),
        "undo must not restore the old check marks"
    );

    // A checked row can still be deleted on its own. Its check must go with
    // it, or the toolbar would keep a count for a field that no longer exists.
    let restored = browser_field_rows(&ui);
    let email = browser_field_row(&restored, "account_email").clone();
    ui.invoke_form_browser_toggle(email.page, email.field, email.widget);
    assert_eq!(ui.get_form_browser_checked(), 1);
    ui.invoke_form_browser_select(email.page, email.field, email.widget);
    wait(&mut state.borrow_mut(), &ui, |_, u| {
        u.get_form_selected() && u.get_form_name() == "account_email"
    });
    ui.invoke_action("form-delete".into());
    wait(&mut state.borrow_mut(), &ui, |s, u| {
        !u.get_file_busy()
            && s.forms.records.values().flatten().count() == 2
            && browser_field_rows(u).len() == 2
            && u.get_form_browser_checked() == 0
    });
    assert_eq!(ui.get_form_browser_delete_label(), "");
    assert!(
        browser_field_rows(&ui)
            .iter()
            .all(|row| !row.checked && row.name != "account_email")
    );
}

#[test]
#[serial]
fn failed_single_field_delete_keeps_its_browser_check() {
    let (_window, ui, state) = browser_three_field_form(false);
    wait_browser_rows(&state, &ui, "3 fields", 3, |_, _| true);
    let row = browser_field_row(&browser_field_rows(&ui), "account_email").clone();
    let id = viewer_core::FieldRef {
        field: row.field,
        widget: row.widget,
        page: row.page as usize,
    };
    ui.invoke_form_browser_toggle(row.page, row.field, row.widget);
    ui.invoke_form_browser_select(row.page, row.field, row.widget);
    wait(&mut state.borrow_mut(), &ui, |_, ui| {
        ui.get_form_selected() && ui.get_form_name() == "account_email"
    });

    ui.invoke_action("form-delete".into());
    assert!(ui.get_file_busy());
    assert_eq!(ui.get_form_browser_checked(), 1);
    let (document, operation) = {
        let state = state.borrow();
        (state.document.document, state.editor.operation)
    };
    let failed = Event::FileError {
        document,
        operation,
        message: "The edit exceeded the undo limit.".into(),
    };
    assert!(!state.borrow_mut().form_event(&ui, &failed));
    ui.set_file_busy(false);
    assert_eq!(
        state.borrow().forms.test_browser_checked(),
        vec![id],
        "a rejected deletion must keep the field selected for retry"
    );
    assert_eq!(ui.get_form_browser_checked(), 1);
}

fn test_form_field(page: usize, review: bool) -> viewer_core::FormField {
    let id = viewer_core::FieldRef {
        field: 1000 + page as i32,
        widget: 1000 + page as i32,
        page,
    };
    viewer_core::FormField {
        id,
        spec: viewer_core::FieldSpec {
            page,
            name: format!("page_{page}_field"),
            label: format!("Page {} field", page + 1),
            kind: viewer_core::FieldKind::Text,
            rect: viewer_core::TextRect {
                left: 40.,
                top: 40.,
                right: 240.,
                bottom: 66.,
            },
            required: false,
            read_only: false,
            options: vec![],
            group: String::new(),
            review,
            date_format: "YYYY-MM-DD".into(),
            number_format: "1,234.56".into(),
            currency: String::new(),
            decimals: 2,
        },
        value: viewer_core::FormValue::Text(String::new()),
        export_values: Vec::new(),
        export_value: String::new(),
        editable: true,
        signable: false,
        signed: false,
        authorable: true,
        reason: String::new(),
        detection: None,
        password: false,
        multi_select: false,
    }
}

#[test]
#[serial]
fn form_refresh_keeps_eighteen_active_pages_beside_pending_and_review_pages() {
    let (_, ui, state) = browser_three_field_form(false);
    wait_browser_rows(&state, &ui, "3 fields", 3, |_, _| true);
    let field = test_form_field;
    let (pending, review) = {
        let mut state = state.borrow_mut();
        for page in 0..18 {
            state.forms.records.insert(page, vec![field(page, false)]);
        }
        let pending = field(18, false);
        state.forms.browser.insert(pending.id, pending.clone());
        let review = field(19, true);
        state.forms.browser.insert(review.id, review.clone());
        (pending, review)
    };
    // Pages 0..17 are 18 active pages, above the old 16-page limit. Page 18 is
    // the pending target and page 19 is the review page. The request and the
    // records must keep all of them.
    ui.invoke_form_browser_select(pending.id.page as i32, pending.id.field, pending.id.widget);
    state.borrow_mut().action(&ui, "form-review");
    state
        .borrow_mut()
        .form_refresh(&ui, &(0..18).collect::<Vec<_>>());

    {
        let state = state.borrow();
        let wanted = state.forms.test_wanted();
        assert_eq!(wanted.first(), Some(&19), "the review page loads first");
        assert_eq!(wanted.len(), 20);
        assert!(wanted.contains(&18), "the pending page stays requested");
        for page in 0..18 {
            assert!(
                wanted.contains(&page),
                "active page {page} must stay in the request"
            );
            assert!(
                state.forms.records.contains_key(&page),
                "active page {page} must keep its form records"
            );
        }
    }
    let surfaces = ui.get_form_surfaces();
    assert_eq!(surfaces.row_count(), 18);
    assert!(
        surfaces
            .iter()
            .any(|surface| surface.label == "Page 18 field"),
        "the last active page must keep its form overlay"
    );

    // Loading the pending page and the review page must add their fields
    // without evicting any active page.
    let (document, revision) = {
        let state = state.borrow();
        (state.document.document, state.editor.revision)
    };
    assert!(state.borrow_mut().form_event(
        &ui,
        &Event::Forms {
            document,
            revision,
            page: 19,
            fields: vec![review],
        }
    ));
    assert_eq!(ui.get_form_surfaces().row_count(), 19);
    assert!(state.borrow().forms.records.contains_key(&19));
    assert!(state.borrow_mut().form_event(
        &ui,
        &Event::Forms {
            document,
            revision,
            page: 18,
            fields: vec![pending],
        }
    ));
    let surfaces = ui.get_form_surfaces();
    assert_eq!(surfaces.row_count(), 20);
    for page in 0..20 {
        assert!(
            state.borrow().forms.records.contains_key(&page),
            "page {page} must survive both extra page loads"
        );
    }
    for label in ["Page 18 field", "Page 19 field", "Page 20 field"] {
        assert!(
            surfaces.iter().any(|surface| surface.label == label),
            "{label} must keep its form overlay"
        );
    }
}

#[test]
#[serial]
fn form_refresh_keeps_sixty_four_active_pages() {
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(TestPlatform {
        window: window.clone(),
        clipboard: Rc::new(RefCell::new(String::new())),
    }))
    .unwrap();
    let ui = new_window().unwrap();
    ui.window().set_size(slint::LogicalSize::new(1180., 850.));
    ui.show().unwrap();
    let state = Rc::new(RefCell::new(State::new(
        Trace::new(Instant::now(), None).unwrap(),
        false,
    )));
    state.borrow_mut().open(&ui, fixture("thousand.pdf"));
    wait(&mut state.borrow_mut(), &ui, |_, u| {
        u.get_ready() && u.get_page_count() == 1000
    });
    state.borrow_mut().action(&ui, "form-prepare");
    wait(&mut state.borrow_mut(), &ui, |_, u| u.get_form_mode() > 0);
    {
        let mut state = state.borrow_mut();
        for page in 0..64 {
            state
                .forms
                .records
                .insert(page, vec![test_form_field(page, false)]);
        }
    }
    state
        .borrow_mut()
        .form_refresh(&ui, &(0..64).collect::<Vec<_>>());
    {
        let state = state.borrow();
        let wanted = state.forms.test_wanted();
        assert_eq!(wanted.len(), 64, "the full active budget must be requested");
        for page in 0..64 {
            assert!(
                wanted.contains(&page),
                "active page {page} must stay in the request"
            );
            assert!(
                state.forms.records.contains_key(&page),
                "active page {page} must keep its form records"
            );
        }
    }
    assert_eq!(ui.get_form_surfaces().row_count(), 64);

    // A pending selection, the review front, and a waiting navigation target
    // are three distinct off-view extras. All three must fit beside the full
    // active layout without evicting its records.
    {
        let mut state = state.borrow_mut();
        state
            .forms
            .test_set_pending_selection(64, "pending_page_field");
        state.forms.test_set_review_pages(&[65]);
        state.forms.test_set_navigation(Some((false, 66, 1, true)));
        state.forms.test_set_pending_action("form-enter-next");
    }
    state
        .borrow_mut()
        .form_refresh(&ui, &(0..64).collect::<Vec<_>>());
    {
        let state = state.borrow();
        let wanted = state.forms.test_wanted();
        assert_eq!(
            wanted.len(),
            67,
            "all three extras must fit beside the active budget"
        );
        for page in 0..64 {
            assert!(
                wanted.contains(&page),
                "active page {page} must stay in the request"
            );
            assert!(
                state.forms.records.contains_key(&page),
                "active page {page} must keep its form records"
            );
        }
        assert!(wanted.contains(&64), "the pending target stays requested");
        assert!(wanted.contains(&65), "the review page stays requested");
        assert!(
            wanted.contains(&66),
            "the navigation target stays requested"
        );
    }
    assert_eq!(
        ui.get_form_surfaces().row_count(),
        64,
        "the extra pages must not evict an active overlay"
    );
}

#[test]
#[serial]
fn review_queue_suggests_types_and_confirms_high_confidence_fields() {
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(TestPlatform {
        window: window.clone(),
        clipboard: Rc::new(RefCell::new(String::new())),
    }))
    .unwrap();
    let ui = new_window().unwrap();
    ui.window().set_size(slint::LogicalSize::new(1180., 850.));
    ui.show().unwrap();
    let state = Rc::new(RefCell::new(State::new(
        Trace::new(Instant::now(), None).unwrap(),
        false,
    )));
    let callback = state.clone();
    let weak = ui.as_weak();
    ui.on_action(move |action| {
        callback
            .borrow_mut()
            .action(&weak.upgrade().unwrap(), action.as_str())
    });
    let callback = state.clone();
    let weak = ui.as_weak();
    ui.on_form_select(move |index| {
        callback
            .borrow_mut()
            .form_select(&weak.upgrade().unwrap(), index)
    });
    let callback = state.clone();
    let weak = ui.as_weak();
    ui.on_form_hit(move |x, y| {
        callback
            .borrow_mut()
            .form_hit(&weak.upgrade().unwrap(), x, y)
    });
    let callback = state.clone();
    let weak = ui.as_weak();
    ui.on_form_field_at(move |x, y| {
        callback
            .borrow()
            .form_field_at(&weak.upgrade().unwrap(), x, y)
    });
    state.borrow_mut().open(&ui, fixture("office.pdf"));
    wait(&mut state.borrow_mut(), &ui, |_, u| u.get_ready());
    state.borrow_mut().action(&ui, "form-prepare");
    let detected = |name: &str, label: &str, top: f32, score: f32| {
        let rect = viewer_core::TextRect {
            left: 40.,
            top,
            right: 240.,
            bottom: top + 26.,
        };
        viewer_core::DetectedField {
            spec: viewer_core::FieldSpec {
                page: 0,
                name: name.into(),
                label: label.into(),
                kind: viewer_core::FieldKind::Text,
                rect,
                required: false,
                read_only: false,
                options: vec![],
                group: String::new(),
                review: true,
                date_format: "YYYY-MM-DD".into(),
                number_format: "1,234.56".into(),
                currency: String::new(),
                decimals: 2,
            },
            confidence: viewer_core::DetectionConfidence {
                score,
                origin: rect,
            },
        }
    };
    state.borrow_mut().submit_edit(
        &ui,
        pdf_engine::EditCommand::Form(viewer_core::FormEdit::CreateDetected(vec![
            // A weak caption with a clear page read is the real high-score
            // review case: the score is high, but the name may still be poor.
            detected("generic_field", "Field", 40., 0.95),
            detected("start_date", "Date of birth", 90., 0.55),
            detected("member_signature", "Signature of Member", 140., 0.55),
            detected("total_amount", "Total amount", 190., 0.55),
        ])),
    );
    wait(&mut state.borrow_mut(), &ui, |s, u| {
        !u.get_file_busy() && s.forms.records.values().flatten().count() == 4
    });
    state.borrow_mut().form_refresh(&ui, &[0]);
    wait(&mut state.borrow_mut(), &ui, |_, u| {
        u.get_form_review_count() == 4 && u.get_form_review_high_count() == 1
    });
    assert_eq!(
        ui.get_form_review_confirm_label(),
        "Confirm likely matches (1)"
    );
    let mut buffer = vec![slint::Rgb8Pixel::default(); 1180 * 850];
    let mut render = || {
        ui.window().request_redraw();
        window.draw_if_needed(|renderer| {
            renderer.render(&mut buffer, 1180);
        });
        slint::platform::update_timers_and_animations();
    };
    render();
    assert!(
        ElementHandle::find_by_accessible_label(&ui, "Confirm likely matches (1)")
            .next()
            .is_some(),
        "a positive batch count must show the confirmation action"
    );
    let index = |name: &str| {
        state
            .borrow()
            .forms
            .records
            .values()
            .flatten()
            .position(|f| f.spec.name == name)
            .unwrap() as i32
    };
    ui.invoke_form_select(index("start_date"));
    assert_eq!(ui.get_form_review_suggestion(), "Suggested type: Date");
    assert_eq!(ui.get_form_review_suggestion_action(), "Use Date");
    crate::capture::snapshot(&ui, "forms-review-queue").unwrap();
    ui.invoke_form_select(index("member_signature"));
    assert_eq!(
        ui.get_form_review_suggestion(),
        "Suggested type: Visual signature"
    );
    assert_eq!(
        ui.get_form_review_suggestion_action(),
        "Use Visual signature"
    );
    ui.set_form_value("Existing signature text".into());
    assert!(ui.get_form_review_signature_empty_required());
    assert_eq!(
        ui.get_form_review_suggestion(),
        "Suggested type: Visual signature"
    );
    assert_eq!(
        ui.get_form_review_suggestion_action(),
        "Use Visual signature",
        "the Slint visibility condition hides the action while the draft has text"
    );
    ui.invoke_action("form-use-suggested".into());
    assert!(!ui.get_file_busy());
    assert_eq!(
        ui.get_form_value(),
        "Existing signature text",
        "the conversion guard must preserve the draft"
    );
    ui.set_form_value("".into());
    let signature_id = state
        .borrow()
        .forms
        .records
        .values()
        .flatten()
        .find(|field| field.spec.name == "member_signature")
        .map(|field| field.id)
        .expect("the signature field remains selected");
    {
        let mut state = state.borrow_mut();
        if let Some(field) = state
            .forms
            .records
            .values_mut()
            .flatten()
            .find(|field| field.id == signature_id)
        {
            field.value = viewer_core::FormValue::Text("Stored signature text".into());
        }
        if let Some(field) = state.forms.browser.get_mut(&signature_id) {
            field.value = viewer_core::FormValue::Text("Stored signature text".into());
        }
    }
    state.borrow_mut().action(&ui, "form-browser-refresh");
    assert_eq!(
        ui.get_form_review_suggestion_action(),
        "",
        "stored nonempty text must also block conversion"
    );
    ui.invoke_action("form-use-suggested".into());
    assert!(!ui.get_file_busy());
    {
        let mut state = state.borrow_mut();
        if let Some(field) = state
            .forms
            .records
            .values_mut()
            .flatten()
            .find(|field| field.id == signature_id)
        {
            field.value = viewer_core::FormValue::Text(String::new());
        }
        if let Some(field) = state.forms.browser.get_mut(&signature_id) {
            field.value = viewer_core::FormValue::Text(String::new());
        }
    }
    state.borrow_mut().action(&ui, "form-browser-refresh");
    assert_eq!(
        ui.get_form_review_suggestion_action(),
        "Use Visual signature",
        "one-step conversion is available after clearing the draft"
    );
    ui.invoke_form_select(index("total_amount"));
    assert_eq!(ui.get_form_review_suggestion(), "Suggested type: Number");
    // The queue keeps its own Previous/Next inside review mode.
    ui.invoke_form_select(index("start_date"));
    ui.invoke_action("form-review-next".into());
    wait(&mut state.borrow_mut(), &ui, |_, u| {
        u.get_form_name() == "member_signature"
    });
    // A pending draft is saved first. A new browser search supersedes the
    // chosen batch and must also cancel its held continuation.
    ui.invoke_form_select(index("generic_field"));
    ui.set_form_value("saved draft".into());
    ui.invoke_action("form-confirm-high".into());
    assert!(ui.get_file_busy(), "the draft save should be in flight");
    ui.set_form_browser_query("date".into());
    ui.invoke_action("form-browser-search".into());
    wait(&mut state.borrow_mut(), &ui, |s, u| {
        !u.get_file_busy()
            && s.forms.records.values().flatten().any(|f| {
                f.spec.name == "generic_field" && f.spec.review && f.value.text() == "saved draft"
            })
            && s.forms.browser_loaded
            && u.get_form_review_count() == 4
    });
    assert!(
        !ui.get_form_status().contains("Wait for the field list"),
        "the superseded confirm action must not replay after the draft save"
    );
    ui.set_form_browser_query("".into());
    ui.invoke_action("form-browser-refresh".into());
    // With no draft in flight, the high-confidence confirmation starts fresh.
    ui.invoke_action("form-confirm-high".into());
    wait(&mut state.borrow_mut(), &ui, |s, u| {
        !u.get_file_busy()
            && s.forms.records.values().flatten().any(|f| {
                f.spec.name == "generic_field" && !f.spec.review && f.value.text() == "saved draft"
            })
            && s.forms
                .records
                .values()
                .flatten()
                .filter(|f| f.spec.review)
                .count()
                == 3
            && u.get_form_review_count() == 3
    });
    assert_eq!(ui.get_form_review_high_count(), 0);
    render();
    assert!(
        ElementHandle::find_by_accessible_label(&ui, "Confirm likely matches")
            .next()
            .is_none(),
        "a zero batch count must hide the confirmation action"
    );
    // The suggestion sets the type and clears the mark in one action. A
    // corrected label from the panel survives that action.
    ui.invoke_form_select(index("start_date"));
    ui.set_form_label("Start date".into());
    // A pending value forces a value save before the type change. The label
    // correction must survive that asynchronous save.
    ui.set_form_value("2026-01-02".into());
    ui.invoke_action("form-use-suggested".into());
    wait(&mut state.borrow_mut(), &ui, |s, u| {
        !u.get_file_busy()
            && s.forms.records.values().flatten().any(|f| {
                f.spec.name == "start_date"
                    && f.spec.label == "Start date"
                    && f.spec.kind == viewer_core::FieldKind::Date
                    && f.value.text() == "2026-01-02"
                    && !f.spec.review
            })
            && u.get_form_name() == "member_signature"
    });
    assert_eq!(
        ui.get_form_review_suggestion(),
        "Suggested type: Visual signature",
        "the queue moves to the next uncertain field"
    );
    // A printed signature line becomes a visual signature slot.
    ui.invoke_action("form-use-suggested".into());
    wait(&mut state.borrow_mut(), &ui, |s, u| {
        !u.get_file_busy()
            && s.forms.records.values().flatten().any(|f| {
                f.spec.name == "member_signature"
                    && f.spec.kind == viewer_core::FieldKind::VisualSignature
                    && !f.spec.review
            })
            && u.get_form_name() == "total_amount"
    });
    assert_eq!(
        ui.get_form_review_suggestion(),
        "Suggested type: Number",
        "the queue moves to the last uncertain field"
    );
    // Deleting the last reviewed field continues the queue to its end.
    ui.invoke_action("form-delete".into());
    wait(&mut state.borrow_mut(), &ui, |s, u| {
        !u.get_file_busy()
            && s.forms.records.values().flatten().count() == 3
            && s.forms.records.values().flatten().all(|f| !f.spec.review)
            && u.get_form_status().contains("No more uncertain fields")
    });
}

#[test]
#[serial]
fn confirming_a_review_field_outside_the_queue_front_advances_the_queue() {
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(TestPlatform {
        window: window.clone(),
        clipboard: Rc::new(RefCell::new(String::new())),
    }))
    .unwrap();
    let ui = new_window().unwrap();
    ui.window().set_size(slint::LogicalSize::new(1180., 850.));
    ui.show().unwrap();
    let state = Rc::new(RefCell::new(State::new(
        Trace::new(Instant::now(), None).unwrap(),
        false,
    )));
    let callback = state.clone();
    let weak = ui.as_weak();
    ui.on_action(move |action| {
        callback
            .borrow_mut()
            .action(&weak.upgrade().unwrap(), action.as_str())
    });
    let callback = state.clone();
    let weak = ui.as_weak();
    ui.on_form_select(move |index| {
        callback
            .borrow_mut()
            .form_select(&weak.upgrade().unwrap(), index)
    });
    let callback = state.clone();
    let weak = ui.as_weak();
    ui.on_form_hit(move |x, y| {
        callback
            .borrow_mut()
            .form_hit(&weak.upgrade().unwrap(), x, y)
    });
    let callback = state.clone();
    let weak = ui.as_weak();
    ui.on_form_field_at(move |x, y| {
        callback
            .borrow()
            .form_field_at(&weak.upgrade().unwrap(), x, y)
    });
    state.borrow_mut().open(&ui, fixture("office.pdf"));
    wait(&mut state.borrow_mut(), &ui, |_, u| u.get_ready());
    state.borrow_mut().action(&ui, "form-prepare");
    let detected = |name: &str, page: usize, top: f32| viewer_core::DetectedField {
        spec: viewer_core::FieldSpec {
            page,
            name: name.into(),
            label: name.into(),
            kind: viewer_core::FieldKind::Text,
            rect: viewer_core::TextRect {
                left: 40.,
                top,
                right: 240.,
                bottom: top + 26.,
            },
            required: false,
            read_only: false,
            options: vec![],
            group: String::new(),
            review: true,
            date_format: "YYYY-MM-DD".into(),
            number_format: "1,234.56".into(),
            currency: String::new(),
            decimals: 2,
        },
        confidence: viewer_core::DetectionConfidence {
            score: 0.55,
            origin: viewer_core::TextRect {
                left: 40.,
                top,
                right: 240.,
                bottom: top + 26.,
            },
        },
    };
    state.borrow_mut().submit_edit(
        &ui,
        pdf_engine::EditCommand::Form(viewer_core::FormEdit::CreateDetected(vec![
            detected("first_check", 0, 40.),
            detected("second_check", 1, 60.),
        ])),
    );
    wait(&mut state.borrow_mut(), &ui, |s, u| {
        !u.get_file_busy() && s.forms.records.values().flatten().count() == 2
    });
    // Select the second page first, so the queue front stays on page 0.
    state.borrow_mut().navigate(&ui, 1);
    wait(&mut state.borrow_mut(), &ui, |s, u| {
        s.viewport.current_page == 1 && s.forms.records.contains_key(&1) && !u.get_file_busy()
    });
    // Navigation keeps only the visible page's records. Request both pages
    // again so the review queue can see the page-0 field.
    state.borrow_mut().form_refresh(&ui, &[0, 1]);
    wait(&mut state.borrow_mut(), &ui, |s, _| {
        s.forms.records.contains_key(&0) && s.forms.records.contains_key(&1)
    });
    let index = state
        .borrow()
        .forms
        .records
        .values()
        .flatten()
        .position(|f| f.spec.name == "second_check")
        .unwrap() as i32;
    ui.invoke_form_select(index);
    wait(&mut state.borrow_mut(), &ui, |_, u| {
        u.get_form_name() == "second_check"
    });
    ui.invoke_action("form-confirm".into());
    // The queue must move back to the page-0 field instead of waiting for a
    // page event that will never arrive.
    wait(&mut state.borrow_mut(), &ui, |s, u| {
        !u.get_file_busy()
            && s.viewport.current_page == 0
            && s.forms
                .records
                .values()
                .flatten()
                .any(|f| f.spec.name == "first_check" && f.spec.review)
            && s.forms
                .browser
                .values()
                .any(|f| f.spec.name == "second_check" && !f.spec.review)
            && u.get_form_name() == "first_check"
    });
}

#[test]
#[serial]
fn a_confirm_that_does_not_start_keeps_the_review_state() {
    let (_window, ui, state) = browser_three_field_form(true);
    wait(&mut state.borrow_mut(), &ui, |s, u| {
        !u.get_file_busy() && s.forms.records.values().flatten().count() == 3
    });
    let index = state
        .borrow()
        .forms
        .records
        .values()
        .flatten()
        .position(|f| f.spec.name == "account_email")
        .unwrap() as i32;
    state.borrow_mut().form_select(&ui, index);
    wait(&mut state.borrow_mut(), &ui, |_, u| {
        u.get_form_name() == "account_email"
    });
    // A busy file cannot start the edit. The field must stay selected and
    // marked for review until the engine accepts a confirm.
    let operation = state.borrow().editor.operation;
    ui.set_file_busy(true);
    ui.invoke_action("form-confirm".into());
    assert_eq!(
        state.borrow().editor.operation,
        operation,
        "a busy confirm must not submit an edit operation"
    );
    assert_eq!(state.borrow().forms.test_pending_action(), None);
    assert!(
        state
            .borrow()
            .forms
            .browser
            .values()
            .any(|f| f.spec.name == "account_email" && f.spec.review)
    );
    assert_eq!(ui.get_form_name(), "account_email");
    ui.set_file_busy(false);
}

#[test]
#[serial]
fn field_browser_handles_a_large_catalog_with_accent_folded_search() {
    let (window, ui, state) = browser_three_field_form(false);
    // Let the form edit and its review scan finish before the test replaces the
    // catalog. A late scan result would otherwise overwrite the large catalog.
    wait(&mut state.borrow_mut(), &ui, |s, u| {
        !u.get_file_busy() && s.forms.records.values().flatten().count() == 3
    });
    wait(&mut state.borrow_mut(), &ui, |s, _| s.forms.browser_loaded);
    {
        let mut s = state.borrow_mut();
        s.forms.browser.clear();
        for index in 0..2_000 {
            let label = match index {
                0 => "Número de teléfono".to_string(),
                1 => "Numero de cuenta".to_string(),
                2 => "Teléfono de contacto".to_string(),
                _ => format!("Field {index}"),
            };
            let top = (index % 40) as f32 * 16.;
            let id = viewer_core::FieldRef {
                field: index + 1,
                widget: index + 1,
                page: 0,
            };
            s.forms.browser.insert(
                id,
                viewer_core::FormField {
                    id,
                    spec: viewer_core::FieldSpec {
                        page: 0,
                        name: format!("field_{index}"),
                        label,
                        kind: viewer_core::FieldKind::Text,
                        rect: viewer_core::TextRect {
                            left: 40.,
                            top,
                            right: 240.,
                            bottom: top + 12.,
                        },
                        required: false,
                        read_only: false,
                        options: vec![],
                        group: String::new(),
                        review: false,
                        date_format: "YYYY-MM-DD".into(),
                        number_format: "1,234.56".into(),
                        currency: String::new(),
                        decimals: 2,
                    },
                    value: viewer_core::FormValue::Text(String::new()),
                    export_values: vec![],
                    export_value: String::new(),
                    editable: true,
                    signable: false,
                    signed: false,
                    authorable: true,
                    reason: String::new(),
                    detection: None,
                    password: false,
                    multi_select: false,
                },
            );
        }
        s.forms.browser_loaded = true;
    }
    state.borrow_mut().action(&ui, "form-browser-refresh");
    let row_count = || ui.get_form_browser_rows().row_count();
    let field_titles = || {
        (0..ui.get_form_browser_rows().row_count())
            .filter_map(|i| ui.get_form_browser_rows().row_data(i))
            .filter(|row| row.kind == 1)
            .map(|row| row.title.to_string())
            .collect::<Vec<_>>()
    };
    assert_eq!(row_count(), 2_001, "one heading plus 2,000 fields");
    assert_eq!(ui.get_form_browser_summary(), "2000 fields");
    let model = ui.get_form_browser_rows();
    let accessible_label =
        |title: &str, value: &str, detail: &str| format!("{title}. {value}. {detail}");
    let first = model.row_data(1).expect("the first field row");
    let first_label = accessible_label(&first.title, &first.value, &first.detail);
    let last_index = model.row_count() - 1;
    assert_eq!(last_index, 2_000, "the last model row is the last field");
    let last = model.row_data(last_index).expect("the last field row");
    let last_label = accessible_label(&last.title, &last.value, &last.detail);

    // The 2,001-row model must not make 2,001 widgets. The first row is in
    // the instantiated window, while the last row is not.
    ui.window().request_redraw();
    let mut buffer = vec![slint::Rgb8Pixel::default(); 1180 * 850];
    window.draw_if_needed(|renderer| {
        renderer.render(&mut buffer, 1180);
    });
    let first_handle = ElementHandle::find_by_accessible_label(&ui, &first_label)
        .next()
        .unwrap_or_else(|| panic!("the first visible row must exist: {first_label}"));
    assert!(
        ElementHandle::find_by_accessible_label(&ui, &last_label)
            .next()
            .is_none(),
        "a row far below the viewport must not be created: {last_label}"
    );
    crate::capture::snapshot(&ui, "form-browser-large").unwrap();

    // Wheel scrolling must reach the end and create its rows on demand.
    let origin = first_handle.absolute_position();
    let size = first_handle.size();
    ui.window().dispatch_event(WindowEvent::PointerScrolled {
        position: slint::LogicalPosition::new(
            origin.x + size.width / 2.,
            origin.y + size.height / 2.,
        ),
        delta_x: 0.,
        delta_y: -100_000.,
    });
    ui.window().request_redraw();
    window.draw_if_needed(|renderer| {
        renderer.render(&mut buffer, 1180);
    });
    assert!(
        ElementHandle::find_by_accessible_label(&ui, &last_label)
            .next()
            .is_some(),
        "scrolling to the end must create the last row: {last_label}"
    );
    assert!(
        ElementHandle::find_by_accessible_label(&ui, &first_label)
            .next()
            .is_none(),
        "the first row must be released after scrolling away: {first_label}"
    );
    assert_browser_row_in_view(&ui, &last);

    // A checkbox edit rebuilds the model. The checked-action row takes space
    // above the list, so the scroll must follow the last checked row. A reader
    // can then select several rows without jumping back to the top.
    let visible_before = ui.get_form_browser_visible_height();
    let checkbox_label = format!("Select for deletion {}. {}", last.title, last.detail);
    let checkbox = ElementHandle::find_by_accessible_label(&ui, &checkbox_label)
        .next()
        .unwrap_or_else(|| panic!("the last row checkbox must exist: {checkbox_label}"));
    let origin = checkbox.absolute_position();
    let size = checkbox.size();
    let center =
        slint::LogicalPosition::new(origin.x + size.width / 2.0, origin.y + size.height / 2.0);
    ui.window().dispatch_event(WindowEvent::PointerPressed {
        position: center,
        button: PointerEventButton::Left,
    });
    ui.window().dispatch_event(WindowEvent::PointerReleased {
        position: center,
        button: PointerEventButton::Left,
    });
    assert_eq!(ui.get_form_browser_checked(), 1);
    // One draw must measure the smaller list and keep the checked row whole.
    ui.window().request_redraw();
    window.draw_if_needed(|renderer| {
        renderer.render(&mut buffer, 1180);
    });
    assert_eq!(ui.get_form_browser_delete_label(), "Delete selected (1)");
    assert!(
        ElementHandle::find_by_accessible_label(&ui, "Delete selected (1)")
            .next()
            .is_some(),
        "the checked-action controls must be in the UI"
    );
    assert!(
        ui.get_form_browser_visible_height() < visible_before,
        "the checked-action controls must take space from the list: before {visible_before}, after {}",
        ui.get_form_browser_visible_height()
    );
    assert!(
        ElementHandle::find_by_accessible_label(&ui, &last_label)
            .next()
            .is_some(),
        "a model rebuild must keep the last row in view: {last_label}"
    );
    assert_browser_row_in_view(&ui, &last);
    let content_height = ui.get_form_browser_content_height();
    let visible_height = ui.get_form_browser_visible_height();
    let scroll = ui.get_form_browser_scroll_y();
    let end_scroll = content_height - visible_height;
    assert!(
        (scroll + end_scroll).abs() < 0.5,
        "the checked last row must leave the list at its end: scroll {scroll}, end {end_scroll} (content {content_height}, visible {visible_height})"
    );
    assert!(
        ElementHandle::find_by_accessible_label(&ui, &first_label)
            .next()
            .is_none(),
        "a model rebuild must not jump back to the first row: {first_label}"
    );
    assert!(
        browser_field_rows(&ui)
            .last()
            .is_some_and(|row| row.checked),
        "the last row must stay checked after the rebuild"
    );

    // Both directions of accent folding match. Case does not matter.
    ui.set_form_browser_query("numero".into());
    state.borrow_mut().action(&ui, "form-browser-refresh");
    assert_eq!(field_titles(), ["Número de teléfono", "Numero de cuenta"]);
    assert_eq!(ui.get_form_browser_summary(), "2 / 2000 fields");
    ui.set_form_browser_query("NÚMERO".into());
    state.borrow_mut().action(&ui, "form-browser-refresh");
    assert_eq!(field_titles(), ["Número de teléfono", "Numero de cuenta"]);
    ui.set_form_browser_query("telefono".into());
    state.borrow_mut().action(&ui, "form-browser-refresh");
    assert_eq!(
        field_titles(),
        ["Número de teléfono", "Teléfono de contacto"]
    );

    // Type into the real search field. The list must not rebuild before the
    // typing pause ends, and the edited handler must update the query.
    ui.set_form_browser_query("".into());
    state.borrow_mut().action(&ui, "form-browser-refresh");
    assert_eq!(row_count(), 2_001);
    ui.window().request_redraw();
    let mut buffer = vec![slint::Rgb8Pixel::default(); 1180 * 850];
    window.draw_if_needed(|renderer| {
        renderer.render(&mut buffer, 1180);
    });
    let search = ElementHandle::find_by_accessible_label(&ui, "Search fields")
        .next()
        .expect("the search field must be in the UI");
    let origin = search.absolute_position();
    let size = search.size();
    let center =
        slint::LogicalPosition::new(origin.x + size.width / 2.0, origin.y + size.height / 2.0);
    ui.window().dispatch_event(WindowEvent::PointerPressed {
        position: center,
        button: PointerEventButton::Left,
    });
    ui.window().dispatch_event(WindowEvent::PointerReleased {
        position: center,
        button: PointerEventButton::Left,
    });
    for c in "zzz".chars() {
        press_key(&ui, c.to_string().into());
    }
    assert_eq!(ui.get_form_browser_query(), "zzz");
    assert_eq!(row_count(), 2_001, "the list must wait for the pause");
    assert_eq!(ui.get_form_browser_summary(), "2000 fields");
    std::thread::sleep(Duration::from_millis(200));
    state.borrow_mut().tick(&ui);
    assert_eq!(
        ui.get_form_browser_summary(),
        "No fields match. Search fields “zzz”"
    );
    assert!(ui.get_form_browser_filtered_empty());

    // Keyboard focus can pass rows that the virtualized list has not created.
    // The list scrolls by the smallest amount that keeps the focused row whole.
    ui.set_form_browser_query("".into());
    state.borrow_mut().action(&ui, "form-browser-refresh");
    assert_eq!(
        row_count(),
        2_001,
        "the reset list lost rows: visible={} catalog={} summary={:?}",
        ui.get_form_browser_visible_rows().row_count(),
        state.borrow().forms.browser.len(),
        ui.get_form_browser_summary()
    );
    let mut settle = || {
        ui.window().request_redraw();
        window.draw_if_needed(|renderer| {
            renderer.render(&mut buffer, 1180);
        });
        slint::platform::update_timers_and_animations();
    };
    // The earlier wheel check left the list at the end. Start a fresh list at
    // the top so the first field row is instantiated for keyboard focus.
    ui.set_form_browser_scroll_y(0.);
    settle();
    ui.invoke_focus_browser_row(1);
    for _ in 0..20 {
        settle();
        if ui.get_form_browser_focus_row() == 1 {
            break;
        }
    }
    assert_eq!(
        ui.get_form_browser_focus_row(),
        1,
        "the first field row must take focus"
    );

    // Wheel scrolling replaces the visible-row window. The focused row must
    // keep keyboard focus instead of sending later arrow keys to the document.
    // Scroll by the overscan margin: the window's far edge must pass new rows
    // while the focused row stays inside it.
    let first_window = ui.get_form_browser_window_last();
    ui.set_form_browser_scroll_y(-120.);
    for _ in 0..20 {
        settle();
        if ui.get_form_browser_window_last() > first_window {
            break;
        }
    }
    assert!(
        ui.get_form_browser_window_last() > first_window,
        "the wheel scroll must move the virtual window"
    );
    for _ in 0..20 {
        settle();
        if ui.get_form_browser_focus_row() == 1 {
            break;
        }
    }
    assert_eq!(
        ui.get_form_browser_focus_row(),
        1,
        "wheel scrolling must keep the focused row"
    );
    ui.set_form_browser_scroll_y(-40.);
    settle();

    let mut focused = 1;
    for _ in 0..12 {
        press_key(&ui, Key::DownArrow.into());
        focused += 1;
        for _ in 0..20 {
            settle();
            if ui.get_form_browser_focus_row() == focused {
                break;
            }
        }
        assert_eq!(
            ui.get_form_browser_focus_row(),
            focused,
            "Down must step to model row {focused} (scroll {}, visible {})",
            ui.get_form_browser_scroll_y(),
            ui.get_form_browser_visible_height()
        );
    }
    assert!(
        ui.get_form_browser_scroll_y() < 0.,
        "focus must move below the first viewport"
    );
    let target = ui
        .get_form_browser_rows()
        .row_data(focused as usize)
        .expect("the focused field row");
    assert_browser_row_in_view(&ui, &target);

    press_key(&ui, Key::UpArrow.into());
    for _ in 0..20 {
        settle();
        if ui.get_form_browser_focus_row() == focused - 1 {
            break;
        }
    }
    assert_eq!(
        ui.get_form_browser_focus_row(),
        focused - 1,
        "Up must step back one row"
    );
    crate::capture::snapshot(&ui, "form-browser-keyboard").unwrap();
}

#[test]
#[serial]
fn field_browser_keyboard_crosses_section_headings_and_scrolls_back() {
    let (window, ui, state) = browser_three_field_form(false);
    wait(&mut state.borrow_mut(), &ui, |s, u| {
        !u.get_file_busy() && s.forms.records.values().flatten().count() == 3
    });
    // Let the first review scan finish before the test replaces the catalog.
    wait(&mut state.borrow_mut(), &ui, |s, _| s.forms.browser_loaded);
    {
        let mut s = state.borrow_mut();
        s.forms.browser.clear();
        for index in 0..30 {
            let section = ["Alpha", "Beta", "Gamma"][index / 10];
            let id = viewer_core::FieldRef {
                field: index as i32 + 1,
                widget: index as i32 + 1,
                page: 0,
            };
            s.forms.browser.insert(
                id,
                viewer_core::FormField {
                    id,
                    spec: viewer_core::FieldSpec {
                        page: 0,
                        name: format!("field_{index}"),
                        label: format!("{section} · Field {index}"),
                        kind: viewer_core::FieldKind::Text,
                        rect: viewer_core::TextRect {
                            left: 40.,
                            top: (index % 20) as f32 * 12.,
                            right: 240.,
                            bottom: (index % 20) as f32 * 12. + 10.,
                        },
                        required: false,
                        read_only: false,
                        options: vec![],
                        group: String::new(),
                        review: false,
                        date_format: "YYYY-MM-DD".into(),
                        number_format: "1,234.56".into(),
                        currency: String::new(),
                        decimals: 2,
                    },
                    value: viewer_core::FormValue::Text(String::new()),
                    export_values: vec![],
                    export_value: String::new(),
                    editable: true,
                    signable: false,
                    signed: false,
                    authorable: true,
                    reason: String::new(),
                    detection: None,
                    password: false,
                    multi_select: false,
                },
            );
        }
        s.forms.browser_loaded = true;
    }
    state.borrow_mut().action(&ui, "form-browser-refresh");
    assert_eq!(ui.get_form_browser_summary(), "30 fields");
    assert_eq!(browser_field_rows(&ui).len(), 30);
    let model = ui.get_form_browser_rows();
    assert_eq!(model.row_count(), 33, "three headings plus 30 fields");
    let headers = (0..model.row_count())
        .filter_map(|index| model.row_data(index))
        .filter(|row| row.kind == 0)
        .map(|row| row.title)
        .collect::<Vec<_>>();
    assert_eq!(
        headers,
        vec!["Alpha · 10 fields", "Beta · 10 fields", "Gamma · 10 fields",]
    );

    let mut buffer = vec![slint::Rgb8Pixel::default(); 1180 * 850];
    let mut settle = || {
        ui.window().request_redraw();
        window.draw_if_needed(|renderer| {
            renderer.render(&mut buffer, 1180);
        });
        slint::platform::update_timers_and_animations();
    };
    ui.set_form_browser_scroll_y(0.);
    settle();
    let heading = ElementHandle::find_by_accessible_label(&ui, "Alpha · 10 fields")
        .next()
        .expect("the first section heading must be in the UI");
    assert!(
        (heading.size().height - 24.).abs() < 0.5,
        "the section heading must keep its compact height: {}",
        heading.size().height
    );
    ui.invoke_focus_browser_row(1);
    for _ in 0..20 {
        settle();
        if ui.get_form_browser_focus_row() == 1 {
            break;
        }
    }
    assert_eq!(ui.get_form_browser_focus_row(), 1);

    // Model row 11 is the Beta heading. Twelve Down presses must skip it, then
    // two more Down presses leave the first viewport.
    let mut focused = 1;
    for _ in 0..12 {
        press_key(&ui, Key::DownArrow.into());
        focused += 1;
        if focused == 11 {
            focused = 12;
        }
        for _ in 0..20 {
            settle();
            if ui.get_form_browser_focus_row() == focused {
                break;
            }
        }
        assert_eq!(
            ui.get_form_browser_focus_row(),
            focused,
            "Down must skip headings and land on model row {focused}"
        );
        let row = model.row_data(focused as usize).expect("the focused row");
        assert_browser_row_in_view(&ui, &row);
    }
    assert_eq!(focused, 14);
    assert!(
        ui.get_form_browser_scroll_y() < 0.,
        "focus must move below the first viewport"
    );

    // Moving back up crosses the same heading and scrolls the row into view.
    for _ in 0..7 {
        press_key(&ui, Key::UpArrow.into());
        focused -= 1;
        if focused == 11 {
            focused = 10;
        }
        for _ in 0..20 {
            settle();
            if ui.get_form_browser_focus_row() == focused {
                break;
            }
        }
        assert_eq!(
            ui.get_form_browser_focus_row(),
            focused,
            "Up must skip headings and land on model row {focused}"
        );
        let row = model.row_data(focused as usize).expect("the focused row");
        assert_browser_row_in_view(&ui, &row);
    }
    assert_eq!(focused, 6);

    // Reach the last field across another heading. Down must stop there and
    // leave the last row whole, even when the list cannot scroll further.
    while focused < 32 {
        press_key(&ui, Key::DownArrow.into());
        focused += 1;
        if focused == 11 || focused == 22 {
            focused += 1;
        }
        for _ in 0..20 {
            settle();
            if ui.get_form_browser_focus_row() == focused {
                break;
            }
        }
        assert_eq!(
            ui.get_form_browser_focus_row(),
            focused,
            "Down must reach model row {focused}"
        );
        let row = model.row_data(focused as usize).expect("the focused row");
        assert_browser_row_in_view(&ui, &row);
    }
    press_key(&ui, Key::DownArrow.into());
    settle();
    assert_eq!(
        ui.get_form_browser_focus_row(),
        32,
        "Down must stop at the end"
    );
}

#[test]
#[serial]
fn field_browser_keeps_keyboard_focus_after_select_and_check() {
    let (window, ui, state) = browser_three_field_form(false);
    wait_browser_rows(&state, &ui, "3 fields", 3, |_, _| true);
    let mut buffer = vec![slint::Rgb8Pixel::default(); 1180 * 850];
    let mut settle = || {
        ui.window().request_redraw();
        window.draw_if_needed(|renderer| {
            renderer.render(&mut buffer, 1180);
        });
        slint::platform::update_timers_and_animations();
    };
    settle();

    let rows = browser_field_rows(&ui);
    let first = rows[0].clone();
    let second = rows[1].clone();
    let third = rows[2].clone();
    let model = ui.get_form_browser_rows();
    let row_of = |target: &crate::FormBrowserRow| {
        (0..model.row_count())
            .find(|index| {
                model.row_data(*index).is_some_and(|row| {
                    row.kind == 1
                        && row.page == target.page
                        && row.field == target.field
                        && row.widget == target.widget
                })
            })
            .expect("the browser row")
    };
    let first_row = row_of(&first) as i32;
    let second_row = row_of(&second) as i32;
    let third_row = row_of(&third) as i32;

    ui.invoke_focus_browser_row(first_row);
    for _ in 0..20 {
        settle();
        if ui.get_form_browser_focus_row() == first_row {
            break;
        }
    }
    assert_eq!(ui.get_form_browser_focus_row(), first_row);
    press_key(&ui, Key::Return.into());
    wait(&mut state.borrow_mut(), &ui, |_, u| {
        u.get_form_selected() && u.get_form_name() == first.name
    });
    for _ in 0..20 {
        settle();
        if ui.get_form_browser_focus_row() == first_row {
            break;
        }
    }
    assert_eq!(
        ui.get_form_browser_focus_row(),
        first_row,
        "selecting a row must keep browser keyboard focus"
    );
    press_key(&ui, Key::DownArrow.into());
    for _ in 0..20 {
        settle();
        if ui.get_form_browser_focus_row() == second_row {
            break;
        }
    }
    assert_eq!(
        ui.get_form_browser_focus_row(),
        second_row,
        "Down after selecting must reach the next field"
    );

    ui.invoke_form_browser_toggle(second.page, second.field, second.widget);
    assert_eq!(ui.get_form_browser_checked(), 1);
    for _ in 0..20 {
        settle();
        if ui.get_form_browser_focus_row() == second_row {
            break;
        }
    }
    assert_eq!(
        ui.get_form_browser_focus_row(),
        second_row,
        "checking a row must keep browser keyboard focus"
    );
    press_key(&ui, Key::DownArrow.into());
    for _ in 0..20 {
        settle();
        if ui.get_form_browser_focus_row() == third_row {
            break;
        }
    }
    assert_eq!(
        ui.get_form_browser_focus_row(),
        third_row,
        "Down after checking must reach the next field"
    );

    // A keyboard user can tab to a row checkbox and press Space. The rebuild
    // must return focus to the row so the next checkbox stays reachable.
    ui.invoke_focus_browser_row(second_row);
    for _ in 0..20 {
        settle();
        if ui.get_form_browser_focus_row() == second_row {
            break;
        }
    }
    press_key(&ui, Key::Tab.into());
    for _ in 0..20 {
        settle();
        if ui.get_form_browser_focus_row() == second_row {
            break;
        }
    }
    assert_eq!(
        ui.get_form_browser_focus_row(),
        second_row,
        "Tab must keep the row selected for its checkbox"
    );
    press_key(&ui, " ".into());
    wait(&mut state.borrow_mut(), &ui, |_, u| {
        u.get_form_browser_checked() == 0
    });
    for _ in 0..20 {
        settle();
        if ui.get_form_browser_focus_row() == second_row {
            break;
        }
    }
    assert_eq!(
        ui.get_form_browser_focus_row(),
        second_row,
        "Space on a checkbox must return focus to its row"
    );
    press_key(&ui, Key::Tab.into());
    settle();
    press_key(&ui, " ".into());
    wait(&mut state.borrow_mut(), &ui, |_, u| {
        u.get_form_browser_checked() == 1
    });
    for _ in 0..20 {
        settle();
        if ui.get_form_browser_focus_row() == second_row {
            break;
        }
    }
    assert_eq!(ui.get_form_browser_focus_row(), second_row);
}

#[test]
#[serial]
fn form_reopen_resets_browser_scroll() {
    let (_, ui, state) = browser_three_field_form(false);
    wait_browser_rows(&state, &ui, "3 fields", 3, |_, _| true);
    ui.set_form_browser_scroll_y(-40.);
    ui.set_form_browser_reveal_target(2);
    state.borrow_mut().action(&ui, "form-close");
    state.borrow_mut().action(&ui, "form-fill");
    assert_eq!(ui.get_form_browser_scroll_y(), 0.);
    assert_eq!(ui.get_form_browser_reveal_target(), -1);
}

#[test]
#[serial]
fn field_browser_searches_filters_groups_and_zooms_to_a_field() {
    let (_, ui, state) = browser_three_field_form(true);
    let rows = || {
        let model = ui.get_form_browser_rows();
        (0..model.row_count())
            .filter_map(|i| model.row_data(i))
            .collect::<Vec<_>>()
    };
    let fields = || {
        rows()
            .into_iter()
            .filter(|row| row.kind == 1)
            .collect::<Vec<_>>()
    };
    let kind_filter = |kind: viewer_core::FieldKind| {
        viewer_core::FieldKind::ALL
            .iter()
            .position(|other| *other == kind)
            .unwrap() as i32
            + 1
    };
    let refresh = || state.borrow_mut().action(&ui, "form-browser-refresh");

    wait(&mut state.borrow_mut(), &ui, |s, u| {
        !u.get_file_busy() && s.forms.records.values().flatten().count() == 0
    });
    state.borrow_mut().navigate(&ui, 0);
    state.borrow_mut().form_refresh(&ui, &[0, 1]);
    wait(&mut state.borrow_mut(), &ui, |s, u| {
        !u.get_file_busy()
            && s.forms.records.values().flatten().count() == 3
            && u.get_form_browser_rows().row_count() == 6
            && u.get_form_browser_summary() == "3 fields"
    });

    // Only the per-kind labels carry counts; the aggregates stay bare.
    let labels = ui.get_form_kind_filter_labels();
    assert_eq!(labels.row_data(0).unwrap().as_str(), "All types");
    assert_eq!(labels.row_data(1).unwrap().as_str(), "Text (3)");

    // The list opens grouped by section, so related fields stay together.
    assert_eq!(ui.get_form_browser_group(), 1);
    let headers = rows()
        .into_iter()
        .filter(|row| row.kind == 0)
        .map(|row| row.title)
        .collect::<Vec<_>>();
    assert_eq!(
        headers,
        vec![
            "No section · 1 field",
            "Account · 1 field",
            "Member 1 · 1 field",
        ]
    );
    let blank_row = fields().into_iter().next().expect("a field row");
    assert_eq!(blank_row.value, "Blank");
    assert!(blank_row.blank);
    crate::capture::snapshot(&ui, "form-field-browser").unwrap();

    // Type narrows the list to one kind. The test fields are all text.
    ui.set_form_browser_kind(kind_filter(viewer_core::FieldKind::Text));
    refresh();
    assert_eq!(fields().len(), 3);
    ui.set_form_browser_kind(kind_filter(viewer_core::FieldKind::Checkbox));
    refresh();
    assert!(fields().is_empty());
    assert_eq!(
        ui.get_form_browser_summary(),
        "No fields match. Type “Checkbox”"
    );
    assert!(ui.get_form_browser_filtered_empty());

    // A catalog that is still loading is not a filtered-empty state yet:
    // the rows may only be missing because later pages have not arrived.
    state.borrow_mut().forms.browser_loaded = false;
    refresh();
    assert!(!ui.get_form_browser_filtered_empty());
    assert_eq!(
        ui.get_form_browser_summary(),
        "No fields match. Type “Checkbox” · Loading fields…"
    );
    state.borrow_mut().forms.browser_loaded = true;
    refresh();
    assert!(ui.get_form_browser_filtered_empty());

    ui.set_form_browser_kind(0);
    refresh();
    assert!(!ui.get_form_browser_filtered_empty());

    // Page grouping remains available from the Group by control.
    ui.set_form_browser_group(0);
    refresh();
    assert!(rows()[0].title.contains("2 fields"));

    // Search by label. The list keeps a heading for the group that remains.
    ui.set_form_browser_query("email".into());
    refresh();
    let email = rows();
    assert_eq!(email.len(), 2);
    assert_eq!(email[1].title, "Account · Email");
    let labels = ui.get_form_kind_filter_labels();
    assert_eq!(
        labels.row_data(1).unwrap().as_str(),
        "Text (1)",
        "Type counts must follow the active search before the Type choice"
    );

    // Search matches the stable field name and section, not only the label.
    ui.set_form_browser_query("member_phone".into());
    refresh();
    let phone_match = rows();
    assert_eq!(phone_match.len(), 2);
    assert_eq!(phone_match[1].name, "member_phone");
    ui.set_form_browser_query("account".into());
    refresh();
    let account_match = rows();
    assert_eq!(account_match.len(), 2);
    assert!(account_match[1].title.contains("Email"));

    // Empty, review, and required filters are independent of the search text.
    ui.set_form_browser_query("".into());
    ui.set_form_browser_group(1);
    ui.set_form_browser_filter(1);
    refresh();
    let empty = fields();
    assert_eq!(empty.len(), 3);
    assert!(empty.iter().all(|row| row.blank && row.value == "Blank"));

    ui.set_form_browser_filter(2);
    refresh();
    let review = fields();
    assert_eq!(review.len(), 1);
    assert!(review[0].title.contains("Email"));
    let labels = ui.get_form_kind_filter_labels();
    assert_eq!(
        labels.row_data(1).unwrap().as_str(),
        "Text (1)",
        "Type counts must follow the active Show filter"
    );

    ui.set_form_browser_filter(3);
    refresh();
    let required = fields();
    assert_eq!(required.len(), 2);
    assert!(required[0].title.contains("Full name"));

    ui.set_form_browser_filter(0);

    // The browser catalog still names a field after its page is evicted.
    state.borrow_mut().form_refresh(&ui, &[0]);
    wait(&mut state.borrow_mut(), &ui, |s, _| {
        !s.forms.records.contains_key(&1)
    });
    ui.set_form_browser_query("phone".into());
    refresh();
    let row = fields()
        .into_iter()
        .find(|row| row.title == "Member 1 · Phone")
        .expect("the catalog must keep fields on unloaded pages");
    assert!(row.blank, "a new field starts blank on an unloaded page");
    assert_eq!(row.value, "Blank");
    assert_eq!(state.borrow_mut().viewport.current_page, 0);

    // Selecting the row loads its page, selects the field, and zooms in.
    ui.invoke_form_browser_select(row.page, row.field, row.widget);
    wait(&mut state.borrow_mut(), &ui, |_, u| {
        u.get_form_selected() && u.get_form_name() == "member_phone"
    });
    assert_eq!(state.borrow_mut().viewport.current_page, 1);
    assert_eq!(ui.get_current_page_number(), 2);
    assert_eq!(ui.get_form_section(), "Member 1");
    assert!(state.borrow_mut().viewport.zoom > 1.0);
    wait(&mut state.borrow_mut(), &ui, |_, u| {
        u.get_zoom_percent() > 100
    });
    crate::capture::snapshot(&ui, "form-field-browser-zoom").unwrap();

    // A filled field shows a short value, not the blank marker.
    let long_value = "A very long phone note that needs shortening";
    ui.set_form_value(long_value.into());
    state.borrow_mut().action(&ui, "form-commit");
    wait(&mut state.borrow_mut(), &ui, |s, u| {
        !u.get_file_busy()
            && s.forms
                .records
                .values()
                .flatten()
                .any(|f| f.spec.name == "member_phone" && f.value.text() == long_value)
    });
    ui.set_form_browser_query("member_phone".into());
    refresh();
    let row = fields().into_iter().next().expect("the filled field row");
    assert!(!row.blank);
    assert_eq!(row.value.chars().count(), 29);
    assert!(row.value.ends_with('…'));
    crate::capture::snapshot(&ui, "form-field-browser-value").unwrap();

    // The Empty filter excludes the filled field but keeps the other blanks.
    ui.set_form_browser_query("".into());
    ui.set_form_browser_filter(1);
    refresh();
    let empty_rows = fields();
    assert!(empty_rows.iter().all(|row| row.blank));
    assert!(!empty_rows.iter().any(|row| row.name == "member_phone"));
    crate::capture::snapshot(&ui, "form-field-browser-empty").unwrap();
    ui.set_form_browser_filter(0);

    // A draft on the selected field must be saved before a field on an
    // evicted page takes over, or the click would drop the typed value.
    state.borrow_mut().form_refresh(&ui, &[1]);
    wait(&mut state.borrow_mut(), &ui, |s, _| {
        !s.forms.records.contains_key(&0)
    });
    ui.set_form_browser_query("".into());
    refresh();
    // The first review scan after the edit may still be in flight. Wait for it
    // before the test reads catalog-only rows.
    wait(&mut state.borrow_mut(), &ui, |_, u| {
        !u.get_form_browser_summary().contains("Loading fields")
            && (0..u.get_form_browser_rows().row_count())
                .filter_map(|i| u.get_form_browser_rows().row_data(i))
                .any(|row| row.kind == 1 && row.name == "full_name")
    });
    let full_name = fields()
        .into_iter()
        .find(|row| row.name == "full_name")
        .expect("the catalog must keep the first page field");
    ui.set_form_value("Changed phone".into());
    ui.invoke_form_browser_select(full_name.page, full_name.field, full_name.widget);
    wait(&mut state.borrow_mut(), &ui, |_, u| {
        u.get_form_selected() && u.get_form_name() == "full_name"
    });
    assert_eq!(state.borrow_mut().viewport.current_page, 0);

    // The browser keeps the last value when its page is no longer loaded.
    state.borrow_mut().form_refresh(&ui, &[0]);
    wait(&mut state.borrow_mut(), &ui, |s, _| {
        !s.forms.records.contains_key(&1)
    });
    ui.set_form_browser_query("member_phone".into());
    refresh();
    wait(&mut state.borrow_mut(), &ui, |_, u| {
        (0..u.get_form_browser_rows().row_count())
            .filter_map(|i| u.get_form_browser_rows().row_data(i))
            .any(|row| row.kind == 1 && row.name == "member_phone" && row.value == "Changed phone")
    });
    // The draft save can reach the catalog just after the row returns.
    wait(&mut state.borrow_mut(), &ui, |_, u| {
        (0..u.get_form_browser_rows().row_count())
            .filter_map(|i| u.get_form_browser_rows().row_data(i))
            .any(|row| row.kind == 1 && row.name == "member_phone" && row.value == "Changed phone")
    });
    let phone = fields().into_iter().next().expect("the unloaded phone row");
    assert!(!phone.blank);
    assert_eq!(phone.value, "Changed phone");

    state.borrow_mut().navigate(&ui, 1);
    wait(&mut state.borrow_mut(), &ui, |s, _| {
        s.forms.records.contains_key(&1)
    });
    assert!(
        state.borrow().forms.records[&1]
            .iter()
            .any(|f| f.spec.name == "member_phone" && f.value.text() == "Changed phone"),
        "the browser click must not drop the open draft"
    );

    // A signature-only view is ready before signing.
    let signature = |name: &str, label: &str, kind, top: f32| viewer_core::FieldSpec {
        page: 0,
        name: name.into(),
        label: label.into(),
        kind,
        rect: viewer_core::TextRect {
            left: 40.,
            top,
            right: 240.,
            bottom: top + 40.,
        },
        required: false,
        read_only: false,
        options: vec![],
        group: String::new(),
        review: false,
        date_format: "YYYY-MM-DD".into(),
        number_format: "1,234.56".into(),
        currency: String::new(),
        decimals: 2,
    };
    // A chosen Type must survive the catalog and count update below.
    ui.set_form_browser_query("".into());
    ui.set_form_browser_filter(0);
    ui.set_form_browser_group(1);
    ui.set_form_browser_kind(kind_filter(viewer_core::FieldKind::Text));
    refresh();
    assert_eq!(fields().len(), 3);

    state.borrow_mut().submit_edit(
        &ui,
        pdf_engine::EditCommand::Form(viewer_core::FormEdit::Create(vec![
            signature(
                "signature",
                "Signature",
                viewer_core::FieldKind::VisualSignature,
                40.,
            ),
            signature(
                "digital_signature",
                "Digital signature",
                viewer_core::FieldKind::DigitalSignature,
                90.,
            ),
        ])),
    );
    wait(&mut state.borrow_mut(), &ui, |s, _| {
        s.forms
            .records
            .values()
            .flatten()
            .filter(|f| {
                matches!(
                    f.spec.kind,
                    viewer_core::FieldKind::VisualSignature
                        | viewer_core::FieldKind::DigitalSignature
                )
            })
            .count()
            == 2
    });
    ui.set_form_browser_query("".into());
    ui.set_form_browser_filter(0);
    ui.set_form_browser_group(1);
    state.borrow_mut().form_refresh(&ui, &[0, 1]);
    refresh();
    let text_filter = kind_filter(viewer_core::FieldKind::Text) as usize;
    // Type labels count the rows that pass search and Show before the Type
    // choice itself. Wait for the catalog rebuild after the edit and for the
    // Text rows it must show.
    wait(&mut state.borrow_mut(), &ui, |_, u| {
        let labels = u.get_form_kind_filter_labels();
        labels
            .row_data(labels.row_count() - 1)
            .is_some_and(|label| label.as_str() == "All signatures")
            && labels
                .row_data(text_filter)
                .is_some_and(|label| label.as_str() == "Text (3)")
            && fields().len() == 3
    });
    assert_eq!(
        ui.get_form_browser_kind(),
        kind_filter(viewer_core::FieldKind::Text),
        "a label update must keep the chosen Type"
    );
    let text_rows = fields();
    assert_eq!(text_rows.len(), 3, "the Text filter still limits the list");
    assert!(
        text_rows.iter().all(|row| !row.title.contains("Signature")),
        "the Text filter must not show a Signature row"
    );

    ui.set_form_browser_kind(kind_filter(viewer_core::FieldKind::VisualSignature));
    refresh();
    wait(&mut state.borrow_mut(), &ui, |_, u| {
        (0..u.get_form_browser_rows().row_count())
            .filter_map(|i| u.get_form_browser_rows().row_data(i))
            .any(|row| row.kind == 1 && row.title == "Signature")
            && fields().len() == 1
    });
    let signature_rows = fields();
    assert_eq!(signature_rows.len(), 1);
    assert_eq!(signature_rows[0].title, "Signature");
    let labels = ui.get_form_kind_filter_labels();
    let visual = kind_filter(viewer_core::FieldKind::VisualSignature) as usize;
    let digital = kind_filter(viewer_core::FieldKind::DigitalSignature) as usize;
    assert_eq!(
        labels.row_data(visual).unwrap().as_str(),
        "Visual signature (1)"
    );
    assert_eq!(
        labels.row_data(digital).unwrap().as_str(),
        "Digital signature (1)"
    );
    assert_eq!(
        labels.row_data(labels.row_count() - 1).unwrap().as_str(),
        "All signatures"
    );

    // The filtered row opens the visual signature action before signing.
    ui.invoke_form_browser_select(
        signature_rows[0].page,
        signature_rows[0].field,
        signature_rows[0].widget,
    );
    wait(&mut state.borrow_mut(), &ui, |_, u| {
        u.get_form_selected() && u.get_form_name() == "signature"
    });
    ui.invoke_action("form-sign-type".into());
    assert!(ui.get_signature_visible());
    ui.invoke_action("form-sign-cancel".into());

    // All signatures is the last Type choice and keeps both kinds together.
    let all_signatures = ui.get_form_kind_filter_labels().row_count() as i32 - 1;
    ui.set_form_browser_kind(all_signatures);
    refresh();
    let both = fields();
    assert_eq!(both.len(), 2);
    assert_eq!(both[0].title, "Signature");
    assert_eq!(both[1].title, "Digital signature");
    crate::capture::snapshot(&ui, "form-field-browser-signatures").unwrap();

    // Search combines with the type filter.
    ui.set_form_browser_query("digital".into());
    refresh();
    let digital = fields();
    assert_eq!(digital.len(), 1);
    assert_eq!(digital[0].title, "Digital signature");
    ui.set_form_browser_query("".into());
    ui.set_form_browser_kind(0);
}

#[test]
#[serial]
fn field_browser_filtered_empty_restores_constraints_and_search_focus() {
    let (window, ui, state) = browser_three_field_form(true);
    let kind_filter = |kind: viewer_core::FieldKind| {
        viewer_core::FieldKind::ALL
            .iter()
            .position(|other| *other == kind)
            .unwrap() as i32
            + 1
    };
    let refresh = || state.borrow_mut().action(&ui, "form-browser-refresh");

    wait(&mut state.borrow_mut(), &ui, |s, u| {
        !u.get_file_busy() && s.forms.records.values().flatten().count() == 0
    });
    state.borrow_mut().navigate(&ui, 0);
    state.borrow_mut().form_refresh(&ui, &[0, 1]);
    wait(&mut state.borrow_mut(), &ui, |s, u| {
        !u.get_file_busy()
            && s.forms.records.values().flatten().count() == 3
            && u.get_form_browser_rows().row_count() == 6
            && u.get_form_browser_summary() == "3 fields"
    });

    ui.set_form_browser_scroll_y(-20.);
    ui.set_form_browser_query("zzz".into());
    ui.set_form_browser_filter(2);
    ui.set_form_browser_kind(kind_filter(viewer_core::FieldKind::Checkbox));
    refresh();
    assert!(browser_field_rows(&ui).is_empty());
    assert!(ui.get_form_browser_filtered_empty());
    assert_eq!(
        ui.get_form_browser_summary(),
        "No fields match. Search fields “zzz” · Show “Needs review” · Type “Checkbox”"
    );

    let mut buffer = vec![slint::Rgb8Pixel::default(); 1180 * 850];
    let mut settle = || {
        ui.window().request_redraw();
        window.draw_if_needed(|renderer| {
            renderer.render(&mut buffer, 1180);
        });
        slint::platform::update_timers_and_animations();
    };
    wait(&mut state.borrow_mut(), &ui, |_, u| !u.get_file_busy());
    for _ in 0..5 {
        settle();
    }
    let clear = ElementHandle::find_by_accessible_label(&ui, "Show all fields")
        .next()
        .expect("the filtered-empty state must offer Show all fields");
    assert_eq!(clear.accessible_enabled(), Some(true));
    clear.invoke_accessible_default_action();

    assert_eq!(ui.get_form_browser_query(), "");
    assert_eq!(ui.get_form_browser_filter(), 0);
    assert_eq!(ui.get_form_browser_kind(), 0);
    assert_eq!(ui.get_form_browser_scroll_y(), 0.);
    assert!(!ui.get_form_browser_filtered_empty());
    assert_eq!(ui.get_form_browser_summary(), "3 fields");

    // The one-shot panel focus hook must put keyboard input back in Search,
    // not leave it on a button that disappeared with the empty state.
    for _ in 0..5 {
        settle();
    }
    press_key(&ui, "z".into());
    assert_eq!(ui.get_form_browser_query(), "z");

    ui.set_form_browser_query("zzz".into());
    state.borrow_mut().forms.test_mark_partial_scan();
    refresh();
    assert!(browser_field_rows(&ui).is_empty());
    assert!(!ui.get_form_browser_filtered_empty());
    assert_eq!(
        ui.get_form_browser_summary(),
        "No fields match. Search fields “zzz” The field list may be incomplete."
    );
}

#[test]
#[serial]
fn browser_checked_action_respects_the_measured_minimum_list_height() {
    let (window, ui, state) = browser_three_field_form(false);
    wait_browser_rows(&state, &ui, "3 fields", 3, |_, _| true);
    let row = browser_field_rows(&ui)
        .into_iter()
        .next()
        .expect("a deletable field row");
    #[cfg(target_os = "macos")]
    ui.global::<Theme>().set_apple(true);

    ui.window().dispatch_event(WindowEvent::Resized {
        size: slint::LogicalSize::new(700., 360.),
    });
    let mut buffer = vec![slint::Rgb8Pixel::default(); 700 * 360];
    let mut settle = || {
        ui.window().request_redraw();
        window.draw_if_needed(|renderer| {
            renderer.render(&mut buffer, 700);
        });
        slint::platform::update_timers_and_animations();
    };
    let floor = ui.get_form_browser_heading_height() + 2. * ui.get_form_browser_row_height() + 8.;
    for _ in 0..10 {
        settle();
        if (ui.get_form_browser_visible_height() - floor).abs() < 0.5 {
            break;
        }
    }
    assert!(
        (ui.get_form_browser_visible_height() - floor).abs() < 0.5,
        "the short panel must sit at the measured floor: visible {}, floor {floor}",
        ui.get_form_browser_visible_height()
    );

    ui.invoke_form_browser_toggle(row.page, row.field, row.widget);
    assert_eq!(ui.get_form_browser_checked(), 1);
    assert_eq!(
        ui.get_form_browser_reveal_target(),
        -1,
        "a list already at its floor must not keep a deferred reveal target"
    );
    for _ in 0..5 {
        settle();
    }
    assert!(
        (ui.get_form_browser_visible_height() - floor).abs() < 0.5,
        "the checked-action row must not change the floor height: visible {}, floor {floor}",
        ui.get_form_browser_visible_height()
    );
}

#[test]
#[serial]
fn form_help_toggle_reveals_and_hides_keyboard_help() {
    let (window, ui, state) = browser_three_field_form(false);
    wait_browser_rows(&state, &ui, "3 fields", 3, |_, _| true);
    let help_text = format!(
        "Click a field on the page and type. In a list, Tab and the arrow keys move between choices. Elsewhere, Tab moves to the next field. F6 moves between the page and this panel. {}+Shift+C checks the form.",
        crate::shortcuts::modifier_name()
    );
    let mut buffer = vec![slint::Rgb8Pixel::default(); 1180 * 850];
    let mut settle = || {
        ui.window().request_redraw();
        window.draw_if_needed(|renderer| {
            renderer.render(&mut buffer, 1180);
        });
        slint::platform::update_timers_and_animations();
    };
    let click = |label: &str| {
        let button = ElementHandle::find_by_accessible_label(&ui, label)
            .next()
            .unwrap_or_else(|| panic!("the {label} button must be in the UI"));
        let origin = button.absolute_position();
        let size = button.size();
        let center =
            slint::LogicalPosition::new(origin.x + size.width / 2.0, origin.y + size.height / 2.0);
        ui.window().dispatch_event(WindowEvent::PointerPressed {
            position: center,
            button: PointerEventButton::Left,
        });
        ui.window().dispatch_event(WindowEvent::PointerReleased {
            position: center,
            button: PointerEventButton::Left,
        });
    };

    settle();
    assert!(!ui.get_form_help_open());
    assert!(
        ElementHandle::find_by_accessible_label(&ui, &help_text)
            .next()
            .is_none(),
        "the full keyboard help must start hidden"
    );
    click("Keyboard help");
    settle();
    assert!(ui.get_form_help_open());
    assert!(
        ElementHandle::find_by_accessible_label(&ui, &help_text)
            .next()
            .is_some(),
        "the help toggle must reveal the full keyboard help"
    );
    click("Keyboard help");
    settle();
    assert!(!ui.get_form_help_open());
    assert!(
        ElementHandle::find_by_accessible_label(&ui, &help_text)
            .next()
            .is_none(),
        "the help toggle must hide the full keyboard help again"
    );
}

#[test]
#[serial]
fn browser_keeps_catalog_fields_when_a_new_revision_starts() {
    let (_, ui, state) = browser_three_field_form(false);
    wait(&mut state.borrow_mut(), &ui, |s, u| {
        !u.get_file_busy()
            && s.forms.records.values().flatten().count() == 3
            && u.get_form_browser_summary() == "3 fields"
    });

    // Page 1 is unloaded, so only the catalog holds its field.
    state.borrow_mut().form_refresh(&ui, &[0]);
    wait(&mut state.borrow_mut(), &ui, |s, _| {
        !s.forms.records.contains_key(&1)
    });
    ui.set_form_browser_query("member_phone".into());
    state.borrow_mut().action(&ui, "form-browser-refresh");
    let rows = || {
        let model = ui.get_form_browser_rows();
        (0..model.row_count())
            .filter_map(|i| model.row_data(i))
            .filter(|row| row.kind == 1)
            .collect::<Vec<_>>()
    };
    assert_eq!(rows().len(), 1);
    assert_eq!(rows()[0].name, "member_phone");

    // A new revision drops the page records. The catalog must keep the known
    // field while the review scan runs, or the list briefly loses it.
    let event = changed_event(state.borrow().document.document);
    assert!(state.borrow_mut().form_event(&ui, &event));
    assert!(!state.borrow().forms.records.contains_key(&1));
    assert!(
        ui.get_form_browser_summary().contains("Loading fields"),
        "the new revision must still be loading: {}",
        ui.get_form_browser_summary()
    );
    let kept = rows();
    assert_eq!(
        kept.len(),
        1,
        "the catalog must keep the field from the unloaded page: {kept:#?}"
    );
    assert_eq!(kept[0].name, "member_phone");
}

#[test]
#[serial]
fn browser_selects_an_unloaded_field_after_saving_a_draft() {
    let (window, ui, state) = browser_three_field_form(false);
    wait(&mut state.borrow_mut(), &ui, |s, u| {
        !u.get_file_busy()
            && s.forms.records.values().flatten().count() == 3
            && u.get_form_browser_summary() == "3 fields"
    });
    let rows = || {
        let model = ui.get_form_browser_rows();
        (0..model.row_count())
            .filter_map(|i| model.row_data(i))
            .filter(|row| row.kind == 1)
            .collect::<Vec<_>>()
    };

    // Select the field that will hold the changed draft.
    let phone = rows()
        .into_iter()
        .find(|row| row.name == "member_phone")
        .expect("the page-1 field row");
    ui.invoke_form_browser_select(phone.page, phone.field, phone.widget);
    wait(&mut state.borrow_mut(), &ui, |_, u| {
        u.get_form_selected() && u.get_form_name() == "member_phone"
    });
    // The stored value is still blank, so the draft is a real change.
    assert!(phone.blank, "the draft must differ from the stored value");
    ui.set_form_value("Draft phone".into());

    // The target field is on a page that is no longer loaded.
    state.borrow_mut().form_refresh(&ui, &[1]);
    wait(&mut state.borrow_mut(), &ui, |s, _| {
        !s.forms.records.contains_key(&0)
    });
    state.borrow_mut().action(&ui, "form-browser-refresh");
    let target = rows()
        .into_iter()
        .find(|row| row.name == "full_name")
        .expect("the unloaded target row");
    assert_eq!(target.page, 0);
    let mut buffer = vec![slint::Rgb8Pixel::default(); 1180 * 850];
    let mut settle = || {
        ui.window().request_redraw();
        window.draw_if_needed(|renderer| {
            renderer.render(&mut buffer, 1180);
        });
        slint::platform::update_timers_and_animations();
        std::thread::sleep(std::time::Duration::from_millis(10));
    };
    let target_model = ui.get_form_browser_rows();
    let target_row = (0..target_model.row_count())
        .find(|index| {
            target_model
                .row_data(*index)
                .is_some_and(|row| row.kind == 1 && row.name == "full_name")
        })
        .expect("the unloaded target row index") as i32;
    ui.set_form_browser_scroll_y(0.);
    settle();
    ui.invoke_focus_browser_row(target_row);
    for _ in 0..20 {
        settle();
        if ui.get_form_browser_focus_row() == target_row {
            break;
        }
    }
    assert_eq!(ui.get_form_browser_focus_row(), target_row);

    // The click starts the draft save and holds the target. The target row
    // must be selected once its page arrives.
    ui.invoke_form_browser_select(target.page, target.field, target.widget);
    assert!(ui.get_file_busy(), "the changed draft must start a save");
    // The target waits for its page and must not be selected before then.
    assert!(
        !rows()
            .iter()
            .any(|row| row.selected && row.name == "full_name"),
        "the unloaded target must not be selected before its page arrives"
    );
    wait(&mut state.borrow_mut(), &ui, |s, u| {
        s.forms.records.contains_key(&0)
            && u.get_form_selected()
            && u.get_form_name() == "full_name"
    });
    assert_eq!(state.borrow().viewport.current_page, 0);
    state.borrow_mut().action(&ui, "form-browser-refresh");
    let selected = rows()
        .into_iter()
        .filter(|row| row.selected)
        .collect::<Vec<_>>();
    assert_eq!(
        selected.len(),
        1,
        "only the target row must be selected: {selected:#?}"
    );
    assert_eq!(selected[0].name, "full_name");

    // The browser row must get focus back after its page load and rebuild.
    let focused_model = ui.get_form_browser_rows();
    let focused_target = (0..focused_model.row_count())
        .find(|index| {
            focused_model
                .row_data(*index)
                .is_some_and(|row| row.kind == 1 && row.name == "full_name")
        })
        .expect("the loaded target row index") as i32;
    for _ in 0..20 {
        settle();
        if ui.get_form_browser_focus_row() == focused_target {
            break;
        }
    }
    assert_eq!(
        ui.get_form_browser_focus_row(),
        focused_target,
        "focus must return to the browser row after its page loads"
    );
    // The post-save selection must keep the list in view, not scroll the
    // panel to the editor. Settle any focus scroll before the check.
    let label = format!("{}. {}. {}", target.title, target.value, target.detail);
    let row = ElementHandle::find_by_accessible_label(&ui, &label)
        .next()
        .expect("the target row must be in the UI");
    let top = row.absolute_position().y;
    let bottom = top + row.size().height;
    assert!(
        top >= 0.0 && bottom <= ui.window().size().height as f32,
        "the target row must stay in view: {top}..{bottom}"
    );

    // The draft itself reached the document, so the save was not dropped.
    wait(&mut state.borrow_mut(), &ui, |_, _| {
        rows()
            .iter()
            .any(|row| row.name == "member_phone" && row.value == "Draft phone")
    });
}

#[test]
#[serial]
fn browser_applies_deferred_selection_and_focus_when_file_busy_clears() {
    let (window, ui, state) = browser_three_field_form(false);
    wait_browser_rows(&state, &ui, "3 fields", 3, |_, _| true);
    state.borrow_mut().form_refresh(&ui, &[1]);
    wait(&mut state.borrow_mut(), &ui, |s, _| {
        !s.forms.records.contains_key(&0)
    });
    state.borrow_mut().action(&ui, "form-browser-refresh");
    let target = browser_field_rows(&ui)
        .into_iter()
        .find(|row| row.name == "full_name")
        .expect("the unloaded target row");
    assert_eq!(target.page, 0);
    let model = ui.get_form_browser_rows();
    let target_row = (0..model.row_count())
        .find(|index| {
            model
                .row_data(*index)
                .is_some_and(|row| row.kind == 1 && row.name == "full_name")
        })
        .expect("the target row index") as i32;
    let mut buffer = vec![slint::Rgb8Pixel::default(); 1180 * 850];
    let mut settle = || {
        ui.window().request_redraw();
        window.draw_if_needed(|renderer| {
            renderer.render(&mut buffer, 1180);
        });
        slint::platform::update_timers_and_animations();
        std::thread::sleep(std::time::Duration::from_millis(10));
    };
    ui.set_form_browser_scroll_y(0.);
    settle();
    ui.invoke_focus_browser_row(target_row);
    for _ in 0..20 {
        settle();
        if ui.get_form_browser_focus_row() == target_row {
            break;
        }
    }
    assert_eq!(ui.get_form_browser_focus_row(), target_row);

    // The page arrives while a save is busy, so the selection and its focus
    // must wait. FileDone clears busy and must retry both.
    ui.invoke_form_browser_select(target.page, target.field, target.widget);
    ui.set_file_busy(true);
    wait(&mut state.borrow_mut(), &ui, |s, _| {
        s.forms.records.contains_key(&0)
    });
    assert!(!ui.get_form_selected());
    ui.set_file_busy(false);
    let document = state.borrow().document.document;
    let operation = state.borrow().editor.operation;
    let done = Event::FileDone {
        document,
        operation,
        path: "out.pdf".into(),
        kind: pdf_engine::FileAction::Save,
        written: true,
        stamp: None,
    };
    assert!(!state.borrow_mut().form_event(&ui, &done));
    settle();
    assert!(ui.get_form_selected());
    assert_eq!(ui.get_form_name(), "full_name");
    assert_eq!(ui.get_form_browser_focus_row(), target_row);
}

#[test]
#[serial]
fn browser_focus_returns_to_the_list_when_a_form_load_or_save_fails() {
    let (window, ui, state) = browser_three_field_form(false);
    wait_browser_rows(&state, &ui, "3 fields", 3, |_, _| true);
    // Unload page 2 so selecting the target needs a page read that can fail.
    state.borrow_mut().form_refresh(&ui, &[0]);
    wait(&mut state.borrow_mut(), &ui, |s, _| {
        !s.forms.records.contains_key(&1)
    });
    state.borrow_mut().action(&ui, "form-browser-refresh");
    let target = browser_field_rows(&ui)
        .into_iter()
        .find(|row| row.name == "member_phone")
        .expect("the unloaded target row");
    assert_eq!(target.page, 1);
    let model = ui.get_form_browser_rows();
    let target_row = (0..model.row_count())
        .find(|index| {
            model
                .row_data(*index)
                .is_some_and(|row| row.kind == 1 && row.name == "member_phone")
        })
        .expect("the target row index") as i32;
    let mut buffer = vec![slint::Rgb8Pixel::default(); 1180 * 850];
    let mut settle = || {
        ui.window().request_redraw();
        window.draw_if_needed(|renderer| {
            renderer.render(&mut buffer, 1180);
        });
        slint::platform::update_timers_and_animations();
        std::thread::sleep(std::time::Duration::from_millis(10));
    };
    ui.set_form_browser_scroll_y(0.);
    settle();
    ui.invoke_focus_browser_row(target_row);
    for _ in 0..20 {
        settle();
        if ui.get_form_browser_focus_row() == target_row {
            break;
        }
    }
    assert_eq!(ui.get_form_browser_focus_row(), target_row);
    let lose_focused_row = || {
        // Keep another field so the rebuild destroys only the target row.
        ui.set_form_browser_query("Full name".into());
        state.borrow_mut().action(&ui, "form-browser-refresh");
        let names = browser_field_rows(&ui)
            .into_iter()
            .map(|row| row.name.to_string())
            .collect::<Vec<_>>();
        assert!(names.iter().any(|name| name == "full_name"));
        assert!(
            !names.iter().any(|name| name == "member_phone"),
            "the target row must leave the model"
        );
    };
    let show_all_rows = || {
        ui.set_form_browser_query("".into());
        state.borrow_mut().action(&ui, "form-browser-refresh");
        let names = browser_field_rows(&ui)
            .into_iter()
            .map(|row| row.name.to_string())
            .collect::<Vec<_>>();
        assert!(
            names.iter().any(|name| name == "member_phone"),
            "the target row must return to the model"
        );
    };

    let document = state.borrow().document.document;
    let operation = state.borrow().editor.operation;
    // A form page read fails as ReaderError. The rebuilt row delegates lose
    // focus; the pending request must put keyboard focus back on the row.
    ui.invoke_form_browser_select(target.page, target.field, target.widget);
    for _ in 0..5 {
        settle();
    }
    // Remove the focused row from the list, as a real rebuild does. The old
    // delegate is destroyed and takes its keyboard focus with it.
    lose_focused_row();
    for _ in 0..5 {
        settle();
    }
    assert_ne!(
        ui.get_form_browser_focus_row(),
        target_row,
        "the removed row must lose keyboard focus"
    );
    // Put the row back while the page read is still pending. Only the failure
    // may move focus back to the target row.
    show_all_rows();
    for _ in 0..5 {
        settle();
    }
    assert_ne!(ui.get_form_browser_focus_row(), target_row);
    let page_error = Event::ReaderError {
        document,
        operation: "forms",
        page: Some(target.page as usize),
        message: "Could not read the page.".into(),
    };
    assert!(!state.borrow_mut().form_event(&ui, &page_error));
    for _ in 0..20 {
        settle();
        if ui.get_form_browser_focus_row() == target_row {
            break;
        }
    }
    assert_eq!(
        ui.get_form_browser_focus_row(),
        target_row,
        "a failed page load must put keyboard focus back in the list"
    );

    // A failed form save reports FileError. It must restore focus the same
    // way.
    ui.invoke_form_browser_select(target.page, target.field, target.widget);
    for _ in 0..5 {
        settle();
    }
    lose_focused_row();
    for _ in 0..5 {
        settle();
    }
    assert_ne!(
        ui.get_form_browser_focus_row(),
        target_row,
        "the removed row must lose keyboard focus"
    );
    show_all_rows();
    for _ in 0..5 {
        settle();
    }
    assert_ne!(ui.get_form_browser_focus_row(), target_row);
    let save_error = Event::FileError {
        document,
        operation,
        message: "The save failed.".into(),
    };
    assert!(!state.borrow_mut().form_event(&ui, &save_error));
    for _ in 0..20 {
        settle();
        if ui.get_form_browser_focus_row() == target_row {
            break;
        }
    }
    assert_eq!(
        ui.get_form_browser_focus_row(),
        target_row,
        "a failed form save must put keyboard focus back in the list"
    );
}

#[test]
#[serial]
fn another_action_clears_the_chosen_confirmation_continuation() {
    let (_window, ui, state) = browser_three_field_form(false);
    wait_browser_rows(&state, &ui, "3 fields", 3, |_, _| true);
    let id = state
        .borrow()
        .forms
        .browser
        .keys()
        .next()
        .copied()
        .expect("a browser field");
    state
        .borrow_mut()
        .forms
        .test_set_chosen_confirmation(vec![id]);
    state.borrow_mut().form_action(&ui, "form-language");
    let state = state.borrow();
    assert!(
        !state.forms.test_confirmation_is_chosen(),
        "another action must drop the chosen batch"
    );
    assert_eq!(
        state.forms.test_pending_action(),
        None,
        "the held confirmation action must not replay without its batch"
    );
}

#[test]
#[serial]
fn file_done_does_not_replay_navigation_before_the_page_loads() {
    let (_window, ui, state) = browser_three_field_form(false);
    wait_browser_rows(&state, &ui, "3 fields", 3, |_, _| true);
    state.borrow_mut().form_refresh(&ui, &[0]);
    wait(&mut state.borrow_mut(), &ui, |s, _| {
        !s.forms.records.contains_key(&1)
    });
    let row = browser_field_rows(&ui)
        .into_iter()
        .find(|row| row.name == "account_email")
        .expect("the last field on page 1");
    ui.invoke_form_browser_select(row.page, row.field, row.widget);
    ui.invoke_action("form-next".into());
    state.borrow_mut().form_refresh(&ui, &[0]);
    let target = state
        .borrow()
        .forms
        .test_navigation()
        .map(|(_, page, _, _)| page);
    assert_eq!(target, Some(1), "Next waits for the page 2 fields");
    assert_eq!(
        state.borrow().forms.test_pending_action(),
        Some("form-enter-next")
    );

    let (document, operation) = {
        let state = state.borrow();
        (state.document.document, state.editor.operation)
    };
    let done = Event::FileDone {
        document,
        operation,
        path: "out.pdf".into(),
        kind: pdf_engine::FileAction::Save,
        written: true,
        stamp: None,
    };
    assert!(!state.borrow_mut().form_event(&ui, &done));
    let state_now = state.borrow();
    assert_eq!(
        state_now
            .forms
            .test_navigation()
            .map(|(_, page, _, _)| page),
        Some(1),
        "FileDone must not advance past an unloaded target page"
    );
    assert_eq!(
        state_now.forms.test_pending_action(),
        Some("form-enter-next"),
        "the navigation action must stay pending"
    );
    drop(state_now);

    // A failed read cannot resume a continuation for that page.
    let failed = Event::ReaderError {
        document,
        operation: "forms",
        page: Some(1),
        message: "Could not read the page.".into(),
    };
    assert!(!state.borrow_mut().form_event(&ui, &failed));
    assert_eq!(state.borrow().forms.test_navigation(), None);
    assert_eq!(state.borrow().forms.test_pending_action(), None);

    // Build a new continuation, then close the panel. FileDone must not
    // move the reader or replay the action after the panel is gone.
    ui.invoke_action("form-next".into());
    assert_eq!(
        state
            .borrow()
            .forms
            .test_navigation()
            .map(|(_, page, _, _)| page),
        Some(2),
        "ordinary navigation must skip the page that just failed"
    );
    ui.set_form_mode(0);
    assert!(!state.borrow_mut().form_event(&ui, &done));
    assert_eq!(state.borrow().forms.test_navigation(), None);
    assert_eq!(state.borrow().forms.test_pending_action(), None);
}

/// A form edit acknowledgement with the fields the form handlers read.
fn changed_event(document: u64) -> pdf_engine::Event {
    pdf_engine::Event::Changed {
        document,
        operation: 0,
        revision: 0,
        generation: 0,
        info: pdf_engine::DocumentInfo {
            can_form: true,
            has_form: true,
            can_edit: true,
            signed: false,
            pages: 2,
            first_page: viewer_core::PageSize {
                width: 612.,
                height: 792.,
            },
            can_copy: true,
            can_annotate: true,
            can_assemble: true,
        },
        dirty: true,
        can_undo: true,
        can_redo: false,
        focus_page: None,
    }
}

/// A form with review fields on pages 0, 1, and 2. The middle page lets a
/// review step wait on a page that is not the queue front.
fn browser_review_form_on_three_pages() -> (Rc<MinimalSoftwareWindow>, AppWindow, Rc<RefCell<State>>)
{
    let (window, ui, state) = browser_three_field_form(true);
    wait_browser_rows(&state, &ui, "3 fields", 3, |_, _| true);
    let phone = browser_field_row(&browser_field_rows(&ui), "member_phone").clone();
    let phone_field = state
        .borrow()
        .forms
        .browser
        .get(&viewer_core::FieldRef {
            field: phone.field,
            widget: phone.widget,
            page: phone.page as usize,
        })
        .expect("the phone field")
        .clone();
    let mut phone_spec = phone_field.spec.clone();
    phone_spec.review = true;
    state.borrow_mut().submit_edit(
        &ui,
        pdf_engine::EditCommand::Form(viewer_core::FormEdit::Update {
            id: phone_field.id,
            spec: phone_spec,
        }),
    );
    wait(&mut state.borrow_mut(), &ui, |_, u| {
        !u.get_file_busy() && u.get_form_review_count() == 2 && browser_field_rows(u).len() == 3
    });
    let mut third = phone_field.spec;
    third.page = 2;
    third.name = "third_page_field".into();
    third.label = "Third page field".into();
    third.review = true;
    state.borrow_mut().submit_edit(
        &ui,
        pdf_engine::EditCommand::Form(viewer_core::FormEdit::Create(vec![third])),
    );
    wait(&mut state.borrow_mut(), &ui, |_, u| {
        !u.get_file_busy() && u.get_form_review_count() == 3 && browser_field_rows(u).len() == 4
    });
    (window, ui, state)
}

fn load_three_review_pages(ui: &AppWindow, state: &Rc<RefCell<State>>) {
    state.borrow_mut().form_refresh(ui, &[0, 1, 2]);
    wait(&mut state.borrow_mut(), ui, |s, _| {
        [0, 1, 2]
            .into_iter()
            .all(|page| s.forms.records.contains_key(&page))
    });
}

#[test]
#[serial]
fn file_done_does_not_replay_review_next_before_the_page_loads() {
    let (_window, ui, state) = browser_review_form_on_three_pages();
    select_browser_row(&state, &ui, "account_email");
    state.borrow_mut().form_refresh(&ui, &[0]);
    wait(&mut state.borrow_mut(), &ui, |s, _| {
        !s.forms.records.contains_key(&1) && !s.forms.records.contains_key(&2)
    });
    ui.invoke_action("form-review-next".into());
    assert_eq!(
        state
            .borrow()
            .forms
            .test_navigation()
            .map(|(_, page, _, _)| page),
        Some(1),
        "review Next waits for the page 2 fields"
    );
    assert_eq!(
        state.borrow().forms.test_pending_action(),
        Some("form-enter-next")
    );

    // A second press before the page arrives must not skip it.
    ui.invoke_action("form-review-next".into());
    assert_eq!(
        state
            .borrow()
            .forms
            .test_navigation()
            .map(|(_, page, _, _)| page),
        Some(1),
        "a second review Next must not skip the unloaded page"
    );
    assert_eq!(
        state.borrow().forms.test_pending_action(),
        Some("form-enter-next")
    );

    // A draft save holds the review step in pending_action. FileDone can
    // arrive before the target page read.
    state
        .borrow_mut()
        .forms
        .test_set_pending_action("form-review-next");
    let (document, operation) = {
        let state = state.borrow();
        (state.document.document, state.editor.operation)
    };
    let done = Event::FileDone {
        document,
        operation,
        path: "out.pdf".into(),
        kind: pdf_engine::FileAction::Save,
        written: true,
        stamp: None,
    };
    assert!(!state.borrow_mut().form_event(&ui, &done));
    assert_eq!(
        state
            .borrow()
            .forms
            .test_navigation()
            .map(|(_, page, _, _)| page),
        Some(1),
        "FileDone must not skip the unloaded review page"
    );
    assert_eq!(
        state.borrow().forms.test_pending_action(),
        Some("form-review-next"),
        "the review action must stay pending"
    );

    // A failed read of the review target clears the continuation.
    let failed = Event::ReaderError {
        document,
        operation: "forms",
        page: Some(1),
        message: "Could not read the page.".into(),
    };
    assert!(!state.borrow_mut().form_event(&ui, &failed));
    assert_eq!(state.borrow().forms.test_navigation(), None);
    assert_eq!(state.borrow().forms.test_pending_action(), None);
}

#[test]
#[serial]
fn file_done_does_not_replay_review_previous_before_the_page_loads() {
    let (_window, ui, state) = browser_review_form_on_three_pages();
    select_browser_row(&state, &ui, "third_page_field");
    state.borrow_mut().form_refresh(&ui, &[0, 2]);
    wait(&mut state.borrow_mut(), &ui, |s, _| {
        !s.forms.records.contains_key(&1)
    });
    ui.invoke_action("form-review-previous".into());
    assert_eq!(
        state
            .borrow()
            .forms
            .test_navigation()
            .map(|(_, page, _, _)| page),
        Some(1),
        "review Previous waits for the page 2 fields"
    );
    assert_eq!(
        state.borrow().forms.test_pending_action(),
        Some("form-enter-previous")
    );

    // A draft save holds the review step in pending_action. FileDone can
    // arrive before the target page read.
    state
        .borrow_mut()
        .forms
        .test_set_pending_action("form-review-previous");
    let (document, operation) = {
        let state = state.borrow();
        (state.document.document, state.editor.operation)
    };
    let done = Event::FileDone {
        document,
        operation,
        path: "out.pdf".into(),
        kind: pdf_engine::FileAction::Save,
        written: true,
        stamp: None,
    };
    assert!(!state.borrow_mut().form_event(&ui, &done));
    assert_eq!(
        state
            .borrow()
            .forms
            .test_navigation()
            .map(|(_, page, _, _)| page),
        Some(1),
        "FileDone must not skip the unloaded review page"
    );
    assert_eq!(
        state.borrow().forms.test_pending_action(),
        Some("form-review-previous"),
        "the review action must stay pending"
    );

    // A failed read of the review target clears the continuation.
    let failed = Event::ReaderError {
        document,
        operation: "forms",
        page: Some(1),
        message: "Could not read the page.".into(),
    };
    assert!(!state.borrow_mut().form_event(&ui, &failed));
    assert_eq!(state.borrow().forms.test_navigation(), None);
    assert_eq!(state.borrow().forms.test_pending_action(), None);
}

#[test]
#[serial]
fn changed_form_requests_the_page_a_review_step_still_needs() {
    let (_window, ui, state) = browser_review_form_on_three_pages();
    select_browser_row(&state, &ui, "account_email");
    state.borrow_mut().form_refresh(&ui, &[0]);
    wait(&mut state.borrow_mut(), &ui, |s, _| {
        !s.forms.records.contains_key(&1) && !s.forms.records.contains_key(&2)
    });
    let (email, phone) = {
        let state = state.borrow();
        let field = |name: &str| {
            state
                .forms
                .browser
                .values()
                .find(|field| field.spec.name == name)
                .unwrap_or_else(|| panic!("the {name} field"))
                .clone()
        };
        (field("account_email"), field("member_phone"))
    };
    ui.invoke_action("form-review-next".into());
    assert_eq!(
        state
            .borrow()
            .forms
            .test_navigation()
            .map(|(_, page, _, _)| page),
        Some(1),
        "review Next waits for the page 2 fields"
    );

    // The reader leaves the page that was loading. A save's Changed event
    // clears the page records and the request built from the active layout.
    state.borrow_mut().navigate(&ui, 0);
    state
        .borrow_mut()
        .forms
        .test_set_pending_action("form-review-next");
    let document = state.borrow().document.document;
    assert!(state.borrow_mut().form_event(&ui, &changed_event(document)));
    assert!(!state.borrow().forms.records.contains_key(&1));
    assert!(
        state.borrow().forms.test_wanted().is_empty(),
        "Changed must clear the previous request"
    );

    // The continuation still needs page 2, so the rebuilt request must
    // include it even though the active layout no longer does.
    state.borrow_mut().form_refresh(&ui, &[0]);
    assert!(
        state.borrow().forms.test_wanted().contains(&1),
        "the page a review step waits for must stay requested"
    );

    // The selected field's own page still has to reload after Changed. Its
    // Forms event clears the pending selection but must not resume the
    // review step before the target page arrives.
    let (document, revision) = {
        let state = state.borrow();
        (state.document.document, state.editor.revision)
    };
    assert!(state.borrow_mut().form_event(
        &ui,
        &Event::Forms {
            document,
            revision,
            page: 0,
            fields: vec![email],
        }
    ));
    assert!(!state.borrow().forms.test_has_pending());

    // FileDone cannot replay the step before the page arrives.
    let (document, operation) = {
        let state = state.borrow();
        (state.document.document, state.editor.operation)
    };
    let done = Event::FileDone {
        document,
        operation,
        path: "out.pdf".into(),
        kind: pdf_engine::FileAction::Save,
        written: true,
        stamp: None,
    };
    assert!(!state.borrow_mut().form_event(&ui, &done));
    assert_eq!(
        state.borrow().forms.test_pending_action(),
        Some("form-review-next"),
        "the review action must stay pending until its page arrives"
    );

    // The requested page resumes the queue instead of leaving it stuck.
    assert!(state.borrow_mut().form_event(
        &ui,
        &Event::Forms {
            document,
            revision,
            page: 1,
            fields: vec![phone],
        }
    ));
    assert_eq!(
        ui.get_form_name().as_str(),
        "member_phone",
        "the waiting review step must resume on the loaded page"
    );
    assert_eq!(state.borrow().forms.test_pending_action(), None);
    assert_eq!(state.borrow().forms.test_navigation(), None);
}

#[test]
#[serial]
fn review_next_replaces_a_target_changed_left_unrequested() {
    let (_window, ui, state) = browser_review_form_on_three_pages();
    select_browser_row(&state, &ui, "account_email");
    state.borrow_mut().form_refresh(&ui, &[0]);
    wait(&mut state.borrow_mut(), &ui, |s, _| {
        !s.forms.records.contains_key(&1) && !s.forms.records.contains_key(&2)
    });
    let (email, phone) = {
        let state = state.borrow();
        let field = |name: &str| {
            state
                .forms
                .browser
                .values()
                .find(|field| field.spec.name == name)
                .unwrap_or_else(|| panic!("the {name} field"))
                .clone()
        };
        (field("account_email"), field("member_phone"))
    };
    ui.invoke_action("form-review-next".into());
    assert_eq!(
        state
            .borrow()
            .forms
            .test_navigation()
            .map(|(_, page, _, _)| page),
        Some(1)
    );

    state.borrow_mut().navigate(&ui, 0);
    state
        .borrow_mut()
        .forms
        .test_set_pending_action("form-review-next");
    let document = state.borrow().document.document;
    assert!(state.borrow_mut().form_event(&ui, &changed_event(document)));
    assert!(state.borrow().forms.test_wanted().is_empty());

    // The target is no longer requested. A new press must replace the stale
    // continuation instead of being swallowed by the page guard.
    ui.invoke_action("form-review-next".into());
    assert_eq!(
        state.borrow().forms.test_pending_action(),
        Some("form-enter-next"),
        "a new review press must start a fresh navigation"
    );
    assert_eq!(
        state
            .borrow()
            .forms
            .test_navigation()
            .map(|(_, page, _, _)| page),
        Some(1)
    );

    state.borrow_mut().form_refresh(&ui, &[0]);
    let (document, revision) = {
        let state = state.borrow();
        (state.document.document, state.editor.revision)
    };
    assert!(state.borrow_mut().form_event(
        &ui,
        &Event::Forms {
            document,
            revision,
            page: 0,
            fields: vec![email],
        }
    ));
    assert!(state.borrow_mut().form_event(
        &ui,
        &Event::Forms {
            document,
            revision,
            page: 1,
            fields: vec![phone],
        }
    ));
    assert_eq!(
        ui.get_form_name().as_str(),
        "member_phone",
        "the replacement review step must resume on its page"
    );
    assert_eq!(state.borrow().forms.test_pending_action(), None);
}

#[test]
#[serial]
fn form_focus_left_cancels_a_delayed_focus_restore() {
    let (_window, ui, state) = browser_three_field_form(false);
    wait_browser_rows(&state, &ui, "3 fields", 3, |_, _| true);
    state.borrow_mut().form_refresh(&ui, &[0]);
    wait(&mut state.borrow_mut(), &ui, |s, _| {
        s.forms.records.contains_key(&0)
    });
    let callback = state.clone();
    ui.on_form_focus_left(move || callback.borrow_mut().form_focus_left());

    // A checkbox edit and a keyboard handle move both wait for FileDone.
    state
        .borrow_mut()
        .forms
        .test_set_pending_focus(0, "account_email", true, Some(false));
    let before_handle = ui.get_form_handle_focus_request();
    ui.invoke_form_focus_left();
    assert_eq!(
        state.borrow().forms.test_pending_focus(),
        Some((false, None)),
        "leaving the control must drop both delayed focus requests"
    );

    let (document, operation) = {
        let state = state.borrow();
        (state.document.document, state.editor.operation)
    };
    let done = Event::FileDone {
        document,
        operation,
        path: "out.pdf".into(),
        kind: pdf_engine::FileAction::Save,
        written: true,
        stamp: None,
    };
    assert!(!state.borrow_mut().form_event(&ui, &done));
    assert!(!ui.get_form_edit_focus_pending());
    assert!(!ui.get_form_value_focus_pending());
    assert_eq!(
        ui.get_form_handle_focus_request(),
        before_handle,
        "FileDone must not focus a handle the reader left"
    );
    assert_eq!(ui.get_form_name().as_str(), "account_email");

    // Without leaving the control, the handle focus restore still runs.
    state
        .borrow_mut()
        .forms
        .test_set_pending_focus(0, "account_email", false, Some(false));
    let before_handle = ui.get_form_handle_focus_request();
    assert!(!state.borrow_mut().form_event(&ui, &done));
    assert_eq!(
        ui.get_form_handle_focus_request(),
        before_handle + 1,
        "a handle that kept focus must receive its restore request"
    );
}

#[test]
#[serial]
fn find_clears_a_delayed_list_focus_restore() {
    let (_window, ui, state) = browser_three_field_form(false);
    wait_browser_rows(&state, &ui, "3 fields", 3, |_, _| true);
    ui.set_form_list_focus(true);
    state
        .borrow_mut()
        .forms
        .test_set_pending_focus(0, "account_email", true, None);

    state.borrow_mut().action(&ui, "find");
    assert!(ui.get_search_visible());
    assert!(!ui.get_form_list_focus(), "Find leaves the option list");
    assert!(!ui.get_form_value_focus_pending());
    assert!(!ui.get_form_edit_focus_pending());
    assert_eq!(
        state.borrow().forms.test_pending_focus(),
        Some((false, None)),
        "Find must drop the delayed focus restore"
    );
}

#[test]
#[serial]
fn programmatic_document_focus_keeps_a_pending_form_restore() {
    let (_window, ui, state) = browser_three_field_form(false);
    wait_browser_rows(&state, &ui, "3 fields", 3, |_, _| true);
    let callback = state.clone();
    ui.on_form_focus_left(move || callback.borrow_mut().form_focus_left());
    state
        .borrow_mut()
        .forms
        .test_set_pending_focus(0, "account_email", true, None);

    // Changed and FileDone move focus to the document before the form
    // handlers run. That programmatic move must not cancel the restore.
    ui.set_programmatic_focus(true);
    ui.invoke_form_focus_left_user();
    assert_eq!(
        state.borrow().forms.test_pending_focus(),
        Some((true, None)),
        "the form restore must survive the document focus move"
    );

    // The same callback still cancels when the reader actually leaves.
    ui.set_programmatic_focus(false);
    ui.invoke_form_focus_left_user();
    assert_eq!(
        state.borrow().forms.test_pending_focus(),
        Some((false, None)),
        "a user focus move must cancel the restore"
    );
}

#[test]
#[serial]
fn form_review_clears_an_older_navigation_continuation() {
    let (_window, ui, state) = browser_review_form_on_three_pages();
    select_browser_row(&state, &ui, "account_email");
    state.borrow_mut().form_refresh(&ui, &[0]);
    wait(&mut state.borrow_mut(), &ui, |s, _| {
        !s.forms.records.contains_key(&1) && !s.forms.records.contains_key(&2)
    });
    ui.invoke_action("form-review-next".into());
    assert_eq!(
        state.borrow().forms.test_pending_action(),
        Some("form-enter-next")
    );

    // The main Review action starts from the queue front. The older Next
    // continuation must not replay after it selects a field.
    ui.invoke_action("form-review".into());
    assert_ne!(
        state.borrow().forms.test_pending_action(),
        Some("form-enter-next"),
        "Review must replace the older navigation continuation"
    );
    assert_eq!(
        ui.get_form_name().as_str(),
        "account_email",
        "Review must select the queue-front field"
    );
}

#[test]
#[serial]
fn a_new_navigation_action_clears_a_queued_review() {
    let (_window, ui, state) = browser_review_form_on_three_pages();

    // Review can wait on an unloaded queue front with no navigation target.
    state
        .borrow_mut()
        .forms
        .test_set_pending_action("form-review");
    state.borrow_mut().forms.test_set_navigation(None);
    ui.invoke_action("form-next".into());
    assert_ne!(
        state.borrow().forms.test_pending_action(),
        Some("form-review"),
        "ordinary Next must replace the queued Review action"
    );

    state
        .borrow_mut()
        .forms
        .test_set_pending_action("form-review");
    state.borrow_mut().forms.test_set_navigation(None);
    ui.invoke_action("form-review-next".into());
    assert_ne!(
        state.borrow().forms.test_pending_action(),
        Some("form-review"),
        "Review Next must replace the queued Review action"
    );
}

#[test]
#[serial]
fn failed_review_queue_front_clears_main_review_continuation() {
    let (_window, ui, state) = browser_review_form_on_three_pages();
    {
        let mut state = state.borrow_mut();
        state.forms.records.remove(&1);
        state.forms.test_set_review_pages(&[1, 2]);
        state.forms.test_set_pending_action("form-review");
        state.forms.test_set_navigation(None);
        state.form_refresh(&ui, &[0]);
        assert!(
            state.forms.test_wanted().contains(&1),
            "the queue-front page should be requested before its read fails"
        );
    }
    let (document, revision) = {
        let state = state.borrow();
        (state.document.document, state.editor.revision)
    };
    let failed = Event::ReaderError {
        document,
        operation: "forms",
        page: Some(1),
        message: "Could not read the page.".into(),
    };
    assert!(state.borrow_mut().form_event(&ui, &failed));
    assert_eq!(
        state.borrow().forms.test_pending_action(),
        None,
        "a failed queue-front read must cancel the main Review continuation"
    );
    assert_eq!(
        state.borrow().forms.test_review_pages(),
        vec![2],
        "the failed page must be dropped from the review queue"
    );
    assert!(
        !state.borrow().forms.test_wanted().contains(&1),
        "the failed page must leave the current request set"
    );

    let page_zero = state
        .borrow()
        .forms
        .records
        .get(&0)
        .cloned()
        .expect("the unrelated page remains loaded");
    let unrelated = Event::Forms {
        document,
        revision,
        page: 0,
        fields: page_zero,
    };
    assert!(state.borrow_mut().form_event(&ui, &unrelated));
    assert_eq!(state.borrow().forms.test_pending_action(), None);
    assert_eq!(state.borrow().forms.test_review_pages(), vec![2]);
    assert_eq!(state.borrow().forms.test_navigation(), None);
}

#[test]
#[serial]
fn form_refresh_clears_a_navigation_target_past_the_last_page() {
    let (_window, ui, state) = browser_review_form_on_three_pages();
    {
        let mut state = state.borrow_mut();
        state
            .forms
            .test_set_navigation(Some((false, ui.get_page_count() as usize, 1, true)));
        state.forms.test_set_pending_action("form-enter-next");
    }
    state.borrow_mut().form_refresh(&ui, &[0]);
    assert_eq!(
        state.borrow().forms.test_navigation(),
        None,
        "an out-of-range target cannot receive a page event"
    );
    assert_eq!(
        state.borrow().forms.test_pending_action(),
        None,
        "the stuck continuation must be cleared"
    );
}

#[test]
#[serial]
fn review_queue_drops_a_page_past_the_end_of_the_document() {
    let (_window, ui, state) = browser_review_form_on_three_pages();
    let last_valid = ui.get_page_count().max(1) as usize - 1;
    ui.set_page_count(last_valid as i32);
    {
        let mut state = state.borrow_mut();
        state.forms.records.remove(&last_valid);
        state.forms.test_set_review_pages(&[last_valid]);
        state.forms.test_set_pending_action("form-review");
    }
    ui.invoke_action("form-review".into());
    assert!(
        !state
            .borrow()
            .forms
            .test_review_pages()
            .contains(&last_valid),
        "an out-of-range page must leave the review queue"
    );
    assert!(
        !state.borrow().forms.test_wanted().contains(&last_valid),
        "the out-of-range page must not be requested"
    );
    assert_ne!(
        state
            .borrow()
            .forms
            .test_navigation()
            .map(|(_, page, _, _)| page),
        Some(last_valid),
        "review navigation must not wait for the deleted page"
    );
}

#[test]
#[serial]
fn partial_review_scan_blocks_the_high_confidence_batch() {
    let (_window, ui, state) = browser_review_form_on_three_pages();
    {
        let mut state = state.borrow_mut();
        let mark = |field: &mut viewer_core::FormField| {
            if field.spec.name == "account_email" {
                field.detection = Some(viewer_core::DetectionConfidence {
                    score: 0.95,
                    origin: field.spec.rect,
                });
            }
        };
        for field in state.forms.records.values_mut().flatten() {
            mark(field);
        }
        for field in state.forms.browser.values_mut() {
            mark(field);
        }
    }
    ui.invoke_action("form-browser-refresh".into());
    assert_eq!(ui.get_form_review_high_count(), 1);
    assert_eq!(
        ui.get_form_review_confirm_label(),
        "Confirm likely matches (1)"
    );
    state.borrow_mut().forms.test_mark_partial_scan();
    ui.invoke_action("form-browser-refresh".into());
    assert_eq!(
        ui.get_form_review_high_count(),
        0,
        "a partial scan must hide the batch count"
    );
    assert_eq!(ui.get_form_review_confirm_label(), "Confirm likely matches");
    ui.invoke_action("form-confirm-high".into());
    assert!(
        ui.get_form_status()
            .contains("Some pages could not be read"),
        "{}",
        ui.get_form_status()
    );
    assert!(
        !state.borrow().forms.test_confirmation_is_chosen(),
        "a partial scan must not choose a batch"
    );
}

#[test]
#[serial]
fn truncated_review_catalog_confirms_only_current_page_records() {
    let (_window, ui, state) = browser_review_form_on_three_pages();
    wait(&mut state.borrow_mut(), &ui, |s, _| {
        !s.forms.records.values().flatten().next().is_none()
    });
    let (document, revision, mut verified) = {
        let state = state.borrow();
        let field = state
            .forms
            .browser
            .values()
            .find(|field| field.spec.name == "account_email")
            .expect("the reviewed field")
            .clone();
        (state.document.document, state.editor.revision, field)
    };
    verified.spec.review = true;
    verified.detection = Some(viewer_core::DetectionConfidence {
        score: 0.95,
        origin: verified.spec.rect,
    });
    let mut omitted = test_form_field(8, true);
    omitted.detection = Some(viewer_core::DetectionConfidence {
        score: 0.99,
        origin: omitted.spec.rect,
    });
    let verified_id = verified.id;
    {
        let mut state = state.borrow_mut();
        state.forms.records.clear();
        state
            .forms
            .records
            .insert(verified.spec.page, vec![verified.clone()]);
        state.forms.browser.clear();
        state.forms.browser.insert(omitted.id, omitted);
    }

    let truncated = Event::ReviewCount {
        document,
        revision,
        count: 2_001,
        catalog: vec![verified],
        complete: true,
        truncated: true,
        pages: vec![0],
    };
    assert!(state.borrow_mut().form_event(&ui, &truncated));
    assert_eq!(ui.get_form_review_high_count(), 1);
    assert!(
        ui.get_form_review_confirm_label()
            .starts_with("Confirm likely matches on loaded pages"),
        "the batch button must state its scope"
    );

    ui.invoke_action("form-confirm-high".into());
    assert_eq!(
        state.borrow().forms.test_confirmation_ids(),
        Some(vec![verified_id]),
        "omitted catalog rows must not enter the confirmation batch"
    );
}

#[test]
#[serial]
fn detection_done_resumes_a_pending_review_step() {
    let (_window, ui, state) = browser_review_form_on_three_pages();
    select_browser_row(&state, &ui, "account_email");
    let (document, operation) = {
        let state = state.borrow();
        (state.document.document, state.editor.operation)
    };
    state
        .borrow_mut()
        .forms
        .test_set_pending_action("form-review-next");
    ui.set_file_busy(true);
    let done = Event::DetectionDone {
        document,
        operation,
        count: 0,
        review_pages: vec![1],
        cached_pages: 0,
    };
    assert!(state.borrow_mut().form_event(&ui, &done));
    assert_eq!(
        state.borrow().forms.test_pending_action(),
        None,
        "detection completion must resume the pending review step"
    );
    assert_eq!(
        ui.get_form_name().as_str(),
        "member_phone",
        "detection must resume the queued review step, not start a new one"
    );
}

#[test]
#[serial]
fn form_issues_done_resumes_a_pending_review_step() {
    let (_window, ui, state) = browser_review_form_on_three_pages();
    load_three_review_pages(&ui, &state);
    select_browser_row(&state, &ui, "account_email");
    let (document, revision) = {
        let state = state.borrow();
        (state.document.document, state.editor.revision)
    };
    state
        .borrow_mut()
        .forms
        .test_set_pending_action("form-review-next");
    state.borrow_mut().forms.test_set_held_check("form-print");
    ui.set_file_busy(true);
    let done = Event::FormIssues {
        document,
        revision,
        issues: vec![],
        scanned: 1,
        complete: true,
        truncated: false,
    };
    assert!(state.borrow_mut().form_event(&ui, &done));
    assert_eq!(
        state.borrow().forms.test_pending_action(),
        None,
        "check completion must resume the pending review step"
    );
    assert_eq!(ui.get_form_name(), "member_phone");
}

#[test]
#[serial]
fn delete_clears_an_idless_pending_selection() {
    let (_window, ui, state) = browser_three_field_form(false);
    wait_browser_rows(&state, &ui, "3 fields", 3, |_, _| true);
    state.borrow_mut().form_refresh(&ui, &[0]);
    wait(&mut state.borrow_mut(), &ui, |s, _| {
        s.forms
            .records
            .values()
            .flatten()
            .any(|field| field.spec.name == "account_email")
    });
    let (document, email, full) = {
        let state = state.borrow();
        let id = |name: &str| {
            state
                .forms
                .browser
                .values()
                .find(|field| field.spec.name == name)
                .expect("the browser field")
                .id
        };
        (
            state.document.document,
            id("account_email"),
            id("full_name"),
        )
    };
    let changed = || pdf_engine::Event::Changed {
        document,
        operation: 0,
        revision: 0,
        generation: 0,
        info: pdf_engine::DocumentInfo {
            can_form: true,
            has_form: true,
            can_edit: true,
            signed: false,
            pages: 2,
            first_page: viewer_core::PageSize {
                width: 612.,
                height: 792.,
            },
            can_copy: true,
            can_annotate: true,
            can_assemble: true,
        },
        dirty: true,
        can_undo: true,
        can_redo: false,
        focus_page: None,
    };

    // A field created after the last review scan is missing from the catalog.
    // The page records still know its name, so the delete must clear the
    // idless pending target from them before the page reloads.
    state.borrow_mut().forms.browser.remove(&email);
    state
        .borrow_mut()
        .forms
        .test_set_pending_selection(0, "account_email");
    state.borrow_mut().forms.test_set_deleting(vec![email]);
    assert!(state.borrow_mut().form_event(&ui, &changed()));
    assert!(
        !state.borrow().forms.test_has_pending(),
        "a deleted target in the page records must clear the pending selection"
    );

    // A catalog target clears at once as well, not when the page reloads.
    state
        .borrow_mut()
        .forms
        .test_set_pending_selection(0, "full_name");
    state.borrow_mut().forms.test_set_deleting(vec![full]);
    assert!(state.borrow_mut().form_event(&ui, &changed()));
    assert!(
        !state.borrow().forms.test_has_pending(),
        "a deleted catalog target must clear the pending selection"
    );
}

#[test]
#[serial]
fn check_cancel_resumes_a_pending_review_step() {
    let (_window, ui, state) = browser_review_form_on_three_pages();
    load_three_review_pages(&ui, &state);
    select_browser_row(&state, &ui, "account_email");
    state
        .borrow_mut()
        .forms
        .test_set_pending_action("form-review-next");
    state.borrow_mut().forms.test_set_held_check("form-print");
    ui.set_file_busy(true);
    ui.invoke_action("form-check-cancel".into());
    assert!(
        !ui.get_file_busy(),
        "cancel must release the check busy state"
    );
    assert_eq!(
        state.borrow().forms.test_pending_action(),
        None,
        "cancel must resume the pending review step"
    );
    assert_eq!(ui.get_form_name(), "member_phone");
}

#[test]
#[serial]
fn incomplete_check_resumes_a_pending_review_step() {
    let (_window, ui, state) = browser_review_form_on_three_pages();
    load_three_review_pages(&ui, &state);
    select_browser_row(&state, &ui, "account_email");
    let (document, revision) = {
        let state = state.borrow();
        (state.document.document, state.editor.revision)
    };
    state
        .borrow_mut()
        .forms
        .test_set_pending_action("form-review-next");
    state.borrow_mut().forms.test_set_held_check("form-print");
    ui.set_file_busy(true);
    let done = Event::FormIssues {
        document,
        revision,
        issues: vec![],
        scanned: 1,
        complete: false,
        truncated: false,
    };
    assert!(state.borrow_mut().form_event(&ui, &done));
    assert_eq!(
        state.borrow().forms.test_pending_action(),
        None,
        "the incomplete hold must resume the pending review step"
    );
    assert_eq!(ui.get_form_name(), "member_phone");
}

#[test]
#[serial]
fn check_problems_resume_a_pending_review_step() {
    let (_window, ui, state) = browser_review_form_on_three_pages();
    load_three_review_pages(&ui, &state);
    select_browser_row(&state, &ui, "account_email");
    let (document, revision) = {
        let state = state.borrow();
        (state.document.document, state.editor.revision)
    };
    state
        .borrow_mut()
        .forms
        .test_set_pending_action("form-review-next");
    state.borrow_mut().forms.test_set_held_check("form-print");
    ui.set_file_busy(true);
    let done = Event::FormIssues {
        document,
        revision,
        issues: vec![viewer_core::FormIssue {
            id: viewer_core::FieldRef {
                field: 0,
                widget: 0,
                page: 0,
            },
            name: "account_email".into(),
            label: "Account · Email".into(),
            problem: viewer_core::FormProblem::MissingRequired,
            detail: String::new(),
        }],
        scanned: 1,
        complete: true,
        truncated: false,
    };
    assert!(state.borrow_mut().form_event(&ui, &done));
    assert_eq!(
        state.borrow().forms.test_pending_action(),
        None,
        "the check result must resume the pending review step"
    );
    assert_eq!(ui.get_form_name(), "member_phone");
}

#[test]
#[serial]
fn review_next_is_not_dropped_during_an_ordinary_page_load() {
    let (_window, ui, state) = browser_review_form_on_three_pages();
    select_browser_row(&state, &ui, "account_email");
    state.borrow_mut().form_refresh(&ui, &[0]);
    wait(&mut state.borrow_mut(), &ui, |s, _| {
        !s.forms.records.contains_key(&1)
    });
    ui.invoke_action("form-next".into());
    assert_eq!(
        state
            .borrow()
            .forms
            .test_navigation()
            .map(|(_, page, _, _)| page),
        Some(1),
        "ordinary Next waits for the page 2 fields"
    );
    ui.invoke_action("form-review-next".into());
    assert_eq!(
        state
            .borrow()
            .forms
            .test_navigation()
            .map(|(_, page, _, _)| page),
        Some(1),
        "review Next must not skip the page that is loading"
    );
    assert_eq!(
        state.borrow().forms.test_pending_action(),
        Some("form-review-next"),
        "the review press must wait for the page"
    );
    state.borrow_mut().form_refresh(&ui, &[1]);
    wait(&mut state.borrow_mut(), &ui, |_, ui| {
        ui.get_form_selected() && ui.get_form_name() == "member_phone"
    });
}

#[test]
#[serial]
fn selecting_a_browser_row_cancels_waiting_review_next() {
    let (_window, ui, state) = browser_review_form_on_three_pages();
    select_browser_row(&state, &ui, "account_email");
    state.borrow_mut().form_refresh(&ui, &[0]);
    wait(&mut state.borrow_mut(), &ui, |s, _| {
        !s.forms.records.contains_key(&1) && !s.forms.records.contains_key(&2)
    });

    ui.invoke_action("form-review-next".into());
    assert_eq!(
        state
            .borrow()
            .forms
            .test_navigation()
            .map(|(_, page, _, _)| page),
        Some(1)
    );
    assert_eq!(
        state.borrow().forms.test_pending_action(),
        Some("form-enter-next")
    );

    let target = browser_field_row(&browser_field_rows(&ui), "third_page_field").clone();
    ui.invoke_form_browser_select(target.page, target.field, target.widget);
    assert_eq!(state.borrow().forms.test_navigation(), None);
    assert_eq!(state.borrow().forms.test_pending_action(), None);

    // The review page may still arrive after the newer browser selection.
    // It must not replay the old Next action when the selected page arrives.
    state.borrow_mut().form_refresh(&ui, &[0, 1, 2]);
    wait(&mut state.borrow_mut(), &ui, |_, u| {
        u.get_form_selected() && u.get_form_name() == "third_page_field"
    });
    assert_eq!(state.borrow().forms.test_pending_action(), None);
    assert_eq!(state.borrow().forms.test_navigation(), None);
}

#[test]
#[serial]
fn ordinary_next_field_skips_a_failed_form_page() {
    let (_window, ui, state) = browser_review_form_on_three_pages();
    // Finish every page read before simulating the failure: the app rightly
    // lets a successful read clear an earlier one, so a read of page 1 still in
    // progress would undo it. The engine counts review fields one page per
    // turn, so its answer arrives after the page reads queued ahead of it.
    load_three_review_pages(&ui, &state);
    ui.set_form_review_count(0);
    let (document, revision) = {
        let state = state.borrow();
        (state.document.document, state.editor.revision)
    };
    state.borrow().engine.review_count(document, revision);
    wait(&mut state.borrow_mut(), &ui, |_, u| {
        u.get_form_review_count() == 3
    });
    assert!(!state.borrow_mut().form_event(
        &ui,
        &Event::ReaderError {
            document,
            operation: "forms",
            page: Some(1),
            message: "Could not read the page.".into(),
        }
    ));
    // Drop the page's loaded fields; the failed mark keeps it unrequested.
    state.borrow_mut().form_refresh(&ui, &[0, 2]);
    wait(&mut state.borrow_mut(), &ui, |s, _| {
        s.forms.records.contains_key(&0)
            && !s.forms.records.contains_key(&1)
            && s.forms.records.contains_key(&2)
    });
    assert!(
        state.borrow().forms.failed_pages.contains(&1),
        "the failed page is still recorded so navigation skips it"
    );
    select_browser_row(&state, &ui, "account_email");
    wait(&mut state.borrow_mut(), &ui, |_, u| {
        u.get_form_name() == "account_email"
    });
    ui.invoke_action("form-next".into());
    wait(&mut state.borrow_mut(), &ui, |_, u| {
        u.get_form_name() == "third_page_field"
    });
    assert_eq!(
        state.borrow().forms.test_pending_action(),
        None,
        "the failed page must not leave navigation waiting for records"
    );
}

#[test]
#[serial]
fn failed_page_read_is_removed_from_wanted_for_retry() {
    let (_window, ui, state) = browser_three_field_form(false);
    wait_browser_rows(&state, &ui, "3 fields", 3, |_, _| true);
    state.borrow_mut().form_refresh(&ui, &[0]);
    wait(&mut state.borrow_mut(), &ui, |s, _| {
        !s.forms.records.contains_key(&1)
    });
    let row = browser_field_rows(&ui)
        .into_iter()
        .find(|row| row.name == "member_phone")
        .expect("the unloaded page 2 field");
    ui.invoke_form_browser_select(row.page, row.field, row.widget);
    state.borrow_mut().form_refresh(&ui, &[0]);
    assert!(
        state.borrow().forms.test_wanted().contains(&1),
        "the selection requests the unloaded page"
    );
    assert!(state.borrow().forms.test_has_pending());

    let document = state.borrow().document.document;
    let failed = Event::ReaderError {
        document,
        operation: "forms",
        page: Some(1),
        message: "Could not read the page.".into(),
    };
    assert!(!state.borrow_mut().form_event(&ui, &failed));
    assert!(
        state.borrow().forms.test_wanted().contains(&1),
        "the failed page stays wanted as intent without being requested"
    );
    assert_eq!(state.borrow().forms.test_failed_pages(), vec![1]);
    assert!(!state.borrow().forms.test_has_pending());

    {
        let state = state.borrow();
        assert_eq!(
            crate::app::forms::requestable_form_pages(
                state.forms.test_wanted(),
                &state.forms.failed_pages,
            ),
            vec![0],
            "the failed page is suppressed from engine requests"
        );
    }
    state.borrow_mut().form_refresh(&ui, &[0]);
    assert!(
        !state.borrow().forms.test_wanted().contains(&1),
        "the canceled selection no longer keeps the failed page wanted"
    );
    assert_eq!(
        state.borrow().forms.test_failed_pages(),
        vec![1],
        "the failure marker remains until an explicit retry"
    );
    ui.invoke_form_browser_select(row.page, row.field, row.widget);
    state.borrow_mut().form_refresh(&ui, &[0]);
    assert!(
        state.borrow().forms.test_wanted().contains(&1)
            && !state.borrow().forms.failed_pages.contains(&1),
        "a second click clears the failure and retries the page"
    );
}

#[test]
#[serial]
fn browser_focus_does_not_return_after_tab_or_a_shortcut_and_a_failure() {
    let (window, ui, state) = browser_three_field_form(false);
    wait_browser_rows(&state, &ui, "3 fields", 3, |_, _| true);
    // Unload page 1 so the target must arrive from a later Forms event.
    state.borrow_mut().form_refresh(&ui, &[1]);
    wait(&mut state.borrow_mut(), &ui, |s, _| {
        !s.forms.records.contains_key(&0)
    });
    state.borrow_mut().action(&ui, "form-browser-refresh");
    let target = browser_field_rows(&ui)
        .into_iter()
        .find(|row| row.name == "full_name")
        .expect("the unloaded target row");
    assert_eq!(target.page, 0);
    let model = ui.get_form_browser_rows();
    let target_row = (0..model.row_count())
        .find(|index| {
            model
                .row_data(*index)
                .is_some_and(|row| row.kind == 1 && row.name == "full_name")
        })
        .expect("the target row index") as i32;
    let mut buffer = vec![slint::Rgb8Pixel::default(); 1180 * 850];
    let mut settle = || {
        ui.window().request_redraw();
        window.draw_if_needed(|renderer| {
            renderer.render(&mut buffer, 1180);
        });
        slint::platform::update_timers_and_animations();
        std::thread::sleep(std::time::Duration::from_millis(10));
    };
    ui.set_form_browser_scroll_y(0.);
    settle();
    ui.invoke_focus_browser_row(target_row);
    for _ in 0..20 {
        settle();
        if ui.get_form_browser_focus_row() == target_row {
            break;
        }
    }
    assert_eq!(ui.get_form_browser_focus_row(), target_row);
    let document = state.borrow().document.document;
    let operation = state.borrow().editor.operation;

    // Moving to a different browser row while the selected page is pending
    // cancels the delayed focus restore for the original row.
    ui.invoke_form_browser_select(target.page, target.field, target.widget);
    let rows = ui.get_form_browser_rows();
    let next_row = (target_row as usize + 1..rows.row_count())
        .find(|index| rows.row_data(*index).is_some_and(|row| row.kind == 1))
        .expect("a following field row") as i32;
    ui.invoke_form_browser_step(target_row, 1);
    for _ in 0..20 {
        settle();
        if ui.get_form_browser_focus_row() == next_row {
            break;
        }
    }
    assert_eq!(ui.get_form_browser_focus_row(), next_row);
    let page_error = Event::ReaderError {
        document,
        operation: "forms",
        page: Some(target.page as usize),
        message: "Could not read the page.".into(),
    };
    assert!(!state.borrow_mut().form_event(&ui, &page_error));
    for _ in 0..20 {
        settle();
    }
    assert_eq!(
        ui.get_form_browser_focus_row(),
        next_row,
        "a failed load must not steal focus from the row the user moved to"
    );

    ui.invoke_focus_browser_row(target_row);
    for _ in 0..20 {
        settle();
        if ui.get_form_browser_focus_row() == target_row {
            break;
        }
    }

    // The target waits for its page. A user who tabs to another control
    // cancels the delayed restore, even when the page read then fails.
    ui.invoke_form_browser_select(target.page, target.field, target.widget);
    press_key(&ui, Key::Tab.into());
    press_key(&ui, Key::Tab.into());
    for _ in 0..20 {
        settle();
    }
    assert_ne!(
        ui.get_form_browser_focus_row(),
        target_row,
        "a delayed focus restore must not take focus from the user"
    );
    let page_error = Event::ReaderError {
        document,
        operation: "forms",
        page: Some(target.page as usize),
        message: "Could not read the page.".into(),
    };
    assert!(!state.borrow_mut().form_event(&ui, &page_error));
    for _ in 0..20 {
        settle();
    }
    assert_ne!(
        ui.get_form_browser_focus_row(),
        target_row,
        "a failed page read must not take focus from the user"
    );

    // F6 moves focus from the browser to the document. A page read failure
    // must not move it back to the browser.
    ui.invoke_focus_browser_row(target_row);
    for _ in 0..20 {
        settle();
        if ui.get_form_browser_focus_row() == target_row {
            break;
        }
    }
    assert_eq!(ui.get_form_browser_focus_row(), target_row);
    ui.invoke_form_browser_select(target.page, target.field, target.widget);
    for _ in 0..5 {
        settle();
    }
    press_key(&ui, Key::F6.into());
    for _ in 0..20 {
        settle();
    }
    assert_ne!(
        ui.get_form_browser_focus_row(),
        target_row,
        "F6 must take focus out of the browser"
    );
    assert!(!state.borrow_mut().form_event(&ui, &page_error));
    for _ in 0..20 {
        settle();
    }
    assert_ne!(
        ui.get_form_browser_focus_row(),
        target_row,
        "a failed page read after F6 must not take focus from the document"
    );
    // Prove the document still owns the keyboard after the failure.
    let page_before = ui.get_current_page_number();
    press_key(&ui, Key::PageDown.into());
    assert_eq!(
        ui.get_current_page_number(),
        page_before + 1,
        "PageDown must still move the document after F6 and a failed page read"
    );

    // Find moves focus to Search. A failed save must not put it back in the
    // browser after the user leaves.
    ui.invoke_focus_browser_row(target_row);
    for _ in 0..20 {
        settle();
        if ui.get_form_browser_focus_row() == target_row {
            break;
        }
    }
    assert_eq!(ui.get_form_browser_focus_row(), target_row);
    ui.invoke_form_browser_select(target.page, target.field, target.widget);
    for _ in 0..5 {
        settle();
    }
    ui.invoke_action("find".into());
    for _ in 0..10 {
        settle();
    }
    assert!(ui.get_search_visible());
    assert_ne!(
        ui.get_form_browser_focus_row(),
        target_row,
        "the Find shortcut must take focus out of the browser"
    );
    // Prove Search owns the keyboard before the failure, then prove it still
    // owns it after the failure.
    press_key(&ui, "x".into());
    assert_eq!(ui.get_search_query(), "x");
    let save_error = Event::FileError {
        document,
        operation,
        message: "The save failed.".into(),
    };
    assert!(!state.borrow_mut().form_event(&ui, &save_error));
    for _ in 0..20 {
        settle();
    }
    press_key(&ui, "y".into());
    assert_eq!(ui.get_search_query(), "xy");
    assert_ne!(
        ui.get_form_browser_focus_row(),
        target_row,
        "a failed save must not take focus from Search"
    );
}

#[test]
#[serial]
fn browser_shows_a_prefilled_field_after_its_page_is_unloaded() {
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(TestPlatform {
        window,
        clipboard: Rc::new(RefCell::new(String::new())),
    }))
    .unwrap();
    let ui = new_window().unwrap();
    ui.window().set_size(slint::LogicalSize::new(1180., 850.));
    ui.show().unwrap();
    let state = Rc::new(RefCell::new(State::new(
        Trace::new(Instant::now(), None).unwrap(),
        false,
    )));
    state
        .borrow_mut()
        .open(&ui, fixture("interactive-merge.pdf"));
    wait(&mut state.borrow_mut(), &ui, |_, u| {
        u.get_ready() && u.get_page_count() == 2
    });
    // Prepare Form shows the existing prefilled field without detection.
    state.borrow_mut().action(&ui, "form-prepare");
    state.borrow_mut().form_refresh(&ui, &[0, 1]);
    let value_row = |ui: &AppWindow| {
        (0..ui.get_form_browser_rows().row_count())
            .filter_map(|i| ui.get_form_browser_rows().row_data(i))
            .find(|row| row.kind == 1 && row.name == "shared_name")
    };
    wait(&mut state.borrow_mut(), &ui, |s, u| {
        u.get_form_mode() == 1
            && !u.get_file_busy()
            && !u.get_form_browser_summary().contains("Loading fields")
            && s.forms.records.contains_key(&0)
            && value_row(u).is_some()
    });
    let loaded = value_row(&ui).expect("the prefilled field row");
    assert!(!loaded.blank, "the PDF value must not start blank");
    assert_eq!(loaded.value, "Preserved café");
    assert_eq!(loaded.page, 0, "the fixture field is on page 0");

    // Unload the page that holds the field, then rebuild the list from the
    // catalog. The catalog value must survive without the page records.
    state.borrow_mut().form_refresh(&ui, &[1]);
    wait(&mut state.borrow_mut(), &ui, |s, _| {
        !s.forms.records.contains_key(&0) && s.forms.records.contains_key(&1)
    });
    state.borrow_mut().action(&ui, "form-browser-refresh");
    let unloaded = value_row(&ui).expect("the prefilled field row");
    assert!(
        !unloaded.blank,
        "an unloaded page must not turn a real value into Blank"
    );
    assert_eq!(unloaded.value, "Preserved café");
    crate::capture::snapshot(&ui, "form-browser-prefilled-unloaded").unwrap();
}

#[test]
#[serial]
fn form_browser_handles_the_operating_agreement_at_a_narrow_size() {
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(TestPlatform {
        window,
        clipboard: Rc::new(RefCell::new(String::new())),
    }))
    .unwrap();
    let ui = new_window().unwrap();
    ui.window().set_size(slint::LogicalSize::new(680., 480.));
    ui.show().unwrap();
    let state = Rc::new(RefCell::new(State::new(
        Trace::new(Instant::now(), None).unwrap(),
        false,
    )));
    let callback = state.clone();
    let weak = ui.as_weak();
    ui.on_action(move |action| {
        callback
            .borrow_mut()
            .action(&weak.upgrade().unwrap(), action.as_str())
    });
    let callback = state.clone();
    let weak = ui.as_weak();
    ui.on_form_browser_select(move |page, field, widget| {
        callback
            .borrow_mut()
            .form_browser_select(&weak.upgrade().unwrap(), page, field, widget)
    });
    state
        .borrow_mut()
        .open(&ui, fixture("operating-agreement.pdf"));
    wait(&mut state.borrow_mut(), &ui, |_, u| {
        u.get_ready() && u.get_page_count() == 7
    });
    // Prepare Form shows the existing fields without starting detection.
    state.borrow_mut().action(&ui, "form-prepare");
    wait(&mut state.borrow_mut(), &ui, |_, u| {
        u.get_form_mode() == 1
            && !u.get_file_busy()
            && !u.get_form_browser_summary().contains("Loading fields")
            && u.get_form_browser_rows().row_count() > 30
    });
    crate::capture::snapshot(&ui, "form-browser-agreement").unwrap();

    let rows = ui.get_form_browser_rows();
    let headers = (0..rows.row_count())
        .filter_map(|i| rows.row_data(i))
        .filter(|row| row.kind == 0)
        .map(|row| row.title)
        .collect::<Vec<_>>();
    let fields = (0..rows.row_count())
        .filter_map(|i| rows.row_data(i))
        .filter(|row| row.kind == 1)
        .collect::<Vec<_>>();
    assert_eq!(headers.len(), 1, "section headings: {headers:?}");
    assert!(
        headers[0].starts_with("No section · "),
        "the list opens grouped by section: {headers:?}"
    );
    assert!(fields.len() >= 30, "browser fields: {}", fields.len());
    assert!(
        fields.iter().all(|row| !row.value.is_empty()),
        "every field row needs a value or a blank marker"
    );

    // Search by a long-list label, then select a field on a late page that
    // was not loaded by the first paint.
    let target = fields.last().unwrap().clone();
    assert!(target.page > 0);
    ui.set_form_browser_query(target.title.to_lowercase().into());
    state.borrow_mut().action(&ui, "form-browser-refresh");
    assert!(
        (0..ui.get_form_browser_rows().row_count())
            .filter_map(|i| ui.get_form_browser_rows().row_data(i))
            .any(|row| row.kind == 1 && row.page == target.page && row.name == target.name),
        "the searched list must keep {:?}",
        target.title
    );
    ui.set_form_browser_query("".into());
    state.borrow_mut().action(&ui, "form-browser-refresh");
    ui.invoke_form_browser_select(target.page, target.field, target.widget);
    wait(&mut state.borrow_mut(), &ui, |_, u| {
        u.get_form_selected() && u.get_form_name() == target.name
    });
    assert_eq!(
        state.borrow_mut().viewport.current_page,
        target.page as usize
    );
    assert!(state.borrow_mut().viewport.zoom > 1.0);
}

#[test]
#[serial]
fn browser_target_survives_an_unrelated_page_read_failure_during_save() {
    let (_, ui, state) = browser_three_field_form(false);
    wait_browser_rows(&state, &ui, "3 fields", 3, |_, _| true);
    state.borrow_mut().form_refresh(&ui, &[0]);
    wait(&mut state.borrow_mut(), &ui, |s, _| {
        !s.forms.records.contains_key(&1)
    });
    select_browser_row(&state, &ui, "full_name");
    ui.set_form_value("Draft name".into());
    let target = browser_field_row(&browser_field_rows(&ui), "member_phone").clone();

    // Committing the editor field starts a save and records its page as
    // pending. The browser target is on a different, unloaded page.
    ui.invoke_form_browser_select(target.page, target.field, target.widget);
    assert!(ui.get_file_busy());
    let page_error = Event::ReaderError {
        document: state.borrow().document.document,
        operation: "forms",
        page: Some(0),
        message: "Could not read the editor page.".into(),
    };
    assert!(!state.borrow_mut().form_event(&ui, &page_error));

    wait(&mut state.borrow_mut(), &ui, |_, u| {
        !u.get_file_busy() && u.get_form_selected() && u.get_form_name() == "member_phone"
    });
    assert_eq!(
        state.borrow().viewport.current_page,
        target.page as usize,
        "the unrelated error must not cancel the browser's page target"
    );
}

#[test]
#[serial]
fn unrelated_form_response_does_not_resume_save_held_ordinary_next() {
    let (_, ui, state) = browser_three_field_form(false);
    wait_browser_rows(&state, &ui, "3 fields", 3, |_, _| true);
    state.borrow_mut().form_refresh(&ui, &[0]);
    wait(&mut state.borrow_mut(), &ui, |s, _| {
        !s.forms.records.contains_key(&1)
    });
    let last_page_zero_field = state
        .borrow()
        .forms
        .records
        .values()
        .flatten()
        .position(|field| field.spec.name == "account_email")
        .expect("the last field on page 1") as i32;
    state.borrow_mut().form_select(&ui, last_page_zero_field);
    state.borrow_mut().action(&ui, "form-next");
    assert_eq!(
        state
            .borrow()
            .forms
            .test_navigation()
            .map(|(_, page, _, _)| page),
        Some(1)
    );

    state
        .borrow_mut()
        .forms
        .test_set_pending_action("form-next");
    state.borrow_mut().form_refresh(&ui, &[0]);
    assert!(state.borrow().forms.test_wanted().contains(&1));
    let (document, revision, fields) = {
        let state = state.borrow();
        (
            state.document.document,
            state.editor.revision,
            state.forms.records[&0].clone(),
        )
    };
    let unrelated = Event::Forms {
        document,
        revision,
        page: 0,
        fields,
    };
    assert!(state.borrow_mut().form_event(&ui, &unrelated));
    assert_eq!(
        state.borrow().forms.test_pending_action(),
        Some("form-next"),
        "an unrelated Forms response must not resume ordinary Next"
    );
    assert_eq!(
        state
            .borrow()
            .forms
            .test_navigation()
            .map(|(_, page, _, _)| page),
        Some(1)
    );

    let done = Event::FileDone {
        document,
        operation: state.borrow().editor.operation,
        path: "out.pdf".into(),
        kind: pdf_engine::FileAction::Save,
        written: true,
        stamp: None,
    };
    assert!(!state.borrow_mut().form_event(&ui, &done));
    assert_eq!(
        state.borrow().forms.test_pending_action(),
        Some("form-next"),
        "FileDone must not resume ordinary Next before the target records"
    );
}

#[test]
#[serial]
fn review_next_clears_stale_save_held_ordinary_next() {
    let (_, ui, state) = browser_review_form_on_three_pages();
    select_browser_row(&state, &ui, "account_email");
    state.borrow_mut().form_refresh(&ui, &[0]);
    wait(&mut state.borrow_mut(), &ui, |s, _| {
        !s.forms.records.contains_key(&1)
    });
    state.borrow_mut().action(&ui, "form-next");
    assert_eq!(
        state
            .borrow()
            .forms
            .test_navigation()
            .map(|(_, page, _, _)| page),
        Some(1)
    );
    let third = state
        .borrow()
        .forms
        .browser
        .values()
        .find(|field| field.spec.name == "third_page_field")
        .expect("the third-page review field")
        .clone();
    state
        .borrow_mut()
        .forms
        .test_set_pending_action("form-next");
    state.borrow_mut().navigate(&ui, 0);
    {
        let mut state = state.borrow_mut();
        state.forms.records.remove(&1);
        state.forms.records.insert(2, vec![third]);
        state.forms.wanted = vec![0, 2];
        state.forms.test_set_review_pages(&[2]);
        for field in state.forms.browser.values_mut() {
            if field.spec.page == 1 {
                field.spec.review = false;
            }
        }
    }

    ui.invoke_action("form-review-next".into());
    assert_eq!(
        state.borrow().forms.test_pending_action(),
        None,
        "Review must not leave a stale ordinary Next continuation behind"
    );
    assert_eq!(state.borrow().forms.test_navigation(), None);
}

#[test]
#[serial]
fn navigation_waits_for_target_forms_and_abandons_failed_targets() {
    let (_, ui, state) = browser_three_field_form(false);
    wait_browser_rows(&state, &ui, "3 fields", 3, |_, _| true);
    state.borrow_mut().form_refresh(&ui, &[0]);
    wait(&mut state.borrow_mut(), &ui, |s, _| {
        !s.forms.records.contains_key(&1)
    });
    let last_page_zero_field = state
        .borrow()
        .forms
        .records
        .values()
        .flatten()
        .position(|field| field.spec.name == "account_email")
        .expect("the last field on page 1") as i32;
    state.borrow_mut().form_select(&ui, last_page_zero_field);
    state.borrow_mut().action(&ui, "form-next");
    assert_eq!(ui.get_current_page_number(), 2);
    assert!(!state.borrow().forms.records.contains_key(&1));

    let document = state.borrow().document.document;
    let operation = state.borrow().editor.operation;
    let done = Event::FileDone {
        document,
        operation,
        path: "out.pdf".into(),
        kind: pdf_engine::FileAction::Save,
        written: true,
        stamp: None,
    };
    state.borrow_mut().form_event(&ui, &done);
    assert_eq!(
        ui.get_current_page_number(),
        2,
        "FileDone must not advance past a target whose form records have not arrived"
    );

    let page_error = Event::ReaderError {
        document,
        operation: "forms",
        page: Some(1),
        message: "Could not read the target page.".into(),
    };
    assert!(!state.borrow_mut().form_event(&ui, &page_error));
    state.borrow_mut().form_event(&ui, &done);
    assert_eq!(
        ui.get_current_page_number(),
        2,
        "an unrelated later FileDone must not replay navigation for the failed page"
    );

    let target = browser_field_row(&browser_field_rows(&ui), "member_phone").clone();
    ui.invoke_form_browser_select(target.page, target.field, target.widget);
    wait(&mut state.borrow_mut(), &ui, |_, u| {
        u.get_form_selected() && u.get_form_name() == "member_phone"
    });
    let revision_error = Event::ReaderError {
        document,
        operation: "forms",
        page: Some(target.page as usize),
        message: "Could not read the page.".into(),
    };
    assert!(!state.borrow_mut().form_event(&ui, &revision_error));
    assert!(
        state
            .borrow()
            .forms
            .failed_pages
            .contains(&(target.page as usize))
    );
    ui.set_form_value("555-0101".into());
    state.borrow_mut().action(&ui, "form-commit");
    wait(&mut state.borrow_mut(), &ui, |s, u| {
        !u.get_file_busy()
            && s.forms
                .records
                .values()
                .flatten()
                .any(|field| field.spec.name == "member_phone" && field.value.text() == "555-0101")
            && !s.forms.failed_pages.contains(&(target.page as usize))
    });
}

#[test]
#[serial]
fn non_navigation_continuations_ignore_unrelated_navigation_waits() {
    let (_, ui, state) = browser_three_field_form(false);
    wait_browser_rows(&state, &ui, "3 fields", 3, |_, _| true);
    state.borrow_mut().form_refresh(&ui, &[0]);
    wait(&mut state.borrow_mut(), &ui, |s, _| {
        !s.forms.records.contains_key(&1)
    });

    let (document, revision, fields) = {
        let state = state.borrow();
        (
            state.document.document,
            state.editor.revision,
            state.forms.records[&0].clone(),
        )
    };
    state
        .borrow_mut()
        .forms
        .test_set_navigation(Some((false, 1, 1, false)));
    state
        .borrow_mut()
        .forms
        .test_set_pending_action("form-confirm-high");
    let unrelated_forms = Event::Forms {
        document,
        revision,
        page: 0,
        fields,
    };
    assert!(state.borrow_mut().form_event(&ui, &unrelated_forms));
    assert_ne!(
        state.borrow().forms.test_pending_action(),
        Some("form-confirm-high"),
        "an unrelated Forms response must not strand a non-navigation action"
    );

    state
        .borrow_mut()
        .forms
        .test_set_navigation(Some((false, 1, 1, false)));
    state
        .borrow_mut()
        .forms
        .test_set_pending_action("form-confirm-high");
    let file_done = Event::FileDone {
        document,
        operation: state.borrow().editor.operation,
        path: "out.pdf".into(),
        kind: pdf_engine::FileAction::Save,
        written: true,
        stamp: None,
    };
    state.borrow_mut().form_event(&ui, &file_done);
    assert_ne!(
        state.borrow().forms.test_pending_action(),
        Some("form-confirm-high"),
        "FileDone must resume non-navigation actions despite stale navigation"
    );
}

#[test]
#[serial]
fn failed_review_step_cancels_only_its_matching_page_continuation() {
    let (_, ui, state) = browser_three_field_form(false);
    wait_browser_rows(&state, &ui, "3 fields", 3, |_, _| true);
    let document = state.borrow().document.document;
    state
        .borrow_mut()
        .forms
        .test_set_navigation(Some((false, 1, 1, true)));
    state
        .borrow_mut()
        .forms
        .test_set_pending_action("form-review-next");

    let unrelated_error = Event::ReaderError {
        document,
        operation: "forms",
        page: Some(0),
        message: "Could not read an unrelated page.".into(),
    };
    assert!(!state.borrow_mut().form_event(&ui, &unrelated_error));
    assert_eq!(
        state.borrow().forms.test_pending_action(),
        Some("form-review-next"),
        "an unrelated page error must leave the review continuation queued"
    );

    let target_error = Event::ReaderError {
        document,
        operation: "forms",
        page: Some(1),
        message: "Could not read the review target.".into(),
    };
    assert!(!state.borrow_mut().form_event(&ui, &target_error));
    assert_eq!(state.borrow().forms.test_pending_action(), None);
    assert_eq!(state.borrow().forms.test_navigation(), None);
}

#[test]
#[serial]
fn reopening_and_form_first_retry_failed_pages() {
    let (_, ui, state) = browser_three_field_form(false);
    wait_browser_rows(&state, &ui, "3 fields", 3, |_, _| true);
    state.borrow_mut().form_refresh(&ui, &[1]);
    wait(&mut state.borrow_mut(), &ui, |s, _| {
        !s.forms.records.contains_key(&0)
    });

    let document = state.borrow().document.document;
    let page_error = Event::ReaderError {
        document,
        operation: "forms",
        page: Some(0),
        message: "Could not read page 1.".into(),
    };
    assert!(!state.borrow_mut().form_event(&ui, &page_error));
    assert!(state.borrow().forms.failed_pages.contains(&0));

    state.borrow_mut().action(&ui, "form-close");
    state.borrow_mut().action(&ui, "form-fill");
    assert!(
        !state.borrow().forms.failed_pages.contains(&0),
        "reopening Form is an explicit retry"
    );
    state.borrow_mut().form_refresh(&ui, &[0]);
    wait(&mut state.borrow_mut(), &ui, |s, _| {
        s.forms.records.contains_key(&0)
    });

    state.borrow_mut().form_refresh(&ui, &[1]);
    wait(&mut state.borrow_mut(), &ui, |s, _| {
        !s.forms.records.contains_key(&0)
    });
    assert!(!state.borrow_mut().form_event(&ui, &page_error));
    assert!(state.borrow().forms.failed_pages.contains(&0));

    state.borrow_mut().action(&ui, "form-first");
    assert!(
        !state.borrow().forms.failed_pages.contains(&0),
        "Go to first field is an explicit retry"
    );
    state.borrow_mut().form_refresh(&ui, &[0]);
    wait(&mut state.borrow_mut(), &ui, |_, u| {
        u.get_form_selected() && u.get_form_name() == "full_name"
    });
}

#[test]
#[serial]
fn failed_browser_page_restores_review_hint_and_can_be_retried() {
    let (_, ui, state) = browser_three_field_form(true);
    wait_browser_rows(&state, &ui, "3 fields", 3, |_, _| true);
    select_browser_row(&state, &ui, "account_email");
    ui.set_form_label("Date of birth".into());
    state.borrow_mut().action(&ui, "form-properties");
    wait(&mut state.borrow_mut(), &ui, |s, u| {
        !u.get_file_busy()
            && s.forms.records.values().flatten().any(|field| {
                field.spec.name == "account_email"
                    && field.spec.label == "Date of birth"
                    && field.spec.review
            })
            && u.get_form_review_suggestion() == "Suggested type: Date"
    });

    state.borrow_mut().form_refresh(&ui, &[0]);
    wait(&mut state.borrow_mut(), &ui, |s, _| {
        !s.forms.records.contains_key(&1)
    });
    let target = browser_field_row(&browser_field_rows(&ui), "member_phone").clone();
    ui.invoke_form_browser_select(target.page, target.field, target.widget);
    assert!(
        ui.get_form_review_suggestion().is_empty(),
        "a pending selection temporarily hides the old field's suggestion"
    );
    // Include the target in the outstanding request before injecting failure.
    state.borrow_mut().form_refresh(&ui, &[0]);
    let page_error = Event::ReaderError {
        document: state.borrow().document.document,
        operation: "forms",
        page: Some(target.page as usize),
        message: "Could not read the page.".into(),
    };
    assert!(!state.borrow_mut().form_event(&ui, &page_error));
    assert_eq!(
        ui.get_form_review_suggestion(),
        "Suggested type: Date",
        "clearing the failed pending selection must refresh review controls"
    );
    let mut wanted = state.borrow().forms.wanted.clone();
    wanted.sort_unstable();
    assert!(wanted.contains(&(target.page as usize)));
    assert!(
        state
            .borrow()
            .forms
            .failed_pages
            .contains(&(target.page as usize)),
        "the failure must be tracked separately from the wanted pages"
    );
    state.borrow_mut().form_refresh(&ui, &[0, 1]);
    let mut refreshed_wanted = state.borrow().forms.wanted.clone();
    refreshed_wanted.sort_unstable();
    assert_eq!(
        refreshed_wanted, wanted,
        "an unchanged refresh must not restart the failed page batch"
    );
    let submitted = {
        let state = state.borrow();
        crate::app::forms::requestable_form_pages(&state.forms.wanted, &state.forms.failed_pages)
    };
    assert_eq!(
        submitted,
        vec![0],
        "the engine request excludes the failed page while keeping healthy pages"
    );

    ui.invoke_form_browser_select(target.page, target.field, target.widget);
    state.borrow_mut().form_refresh(&ui, &[0]);
    assert!(
        state
            .borrow()
            .forms
            .wanted
            .contains(&(target.page as usize))
            && !state
                .borrow()
                .forms
                .failed_pages
                .contains(&(target.page as usize)),
        "an explicit selection clears the failed state and retries the page"
    );
    wait(&mut state.borrow_mut(), &ui, |_, u| {
        u.get_form_selected() && u.get_form_name() == "member_phone"
    });
}

#[test]
#[serial]
fn selecting_loaded_browser_row_clears_failed_page_marker() {
    let (_, ui, state) = browser_three_field_form(true);
    wait_browser_rows(&state, &ui, "3 fields", 3, |_, _| true);
    let row = browser_field_row(&browser_field_rows(&ui), "full_name").clone();
    select_browser_row(&state, &ui, "full_name");
    let page = row.page as usize;
    assert!(state.borrow().forms.records.contains_key(&page));

    let page_error = Event::ReaderError {
        document: state.borrow().document.document,
        operation: "forms",
        page: Some(page),
        message: "Could not read the page.".into(),
    };
    assert!(!state.borrow_mut().form_event(&ui, &page_error));
    assert!(state.borrow().forms.failed_pages.contains(&page));

    ui.invoke_form_browser_select(row.page, row.field, row.widget);
    assert!(
        !state.borrow().forms.failed_pages.contains(&page),
        "selecting a loaded row must clear its failed-page marker"
    );
    state.borrow_mut().action(&ui, "form-review");
    wait(&mut state.borrow_mut(), &ui, |_, ui| {
        ui.get_form_selected() && ui.get_form_name() == "account_email"
    });
}

#[test]
#[serial]
fn find_does_not_focus_an_issue_field_that_loads_later() {
    let (_, ui, state) = browser_three_field_form(true);
    wait_browser_rows(&state, &ui, "3 fields", 3, |_, _| true);
    state.borrow_mut().action(&ui, "form-check");
    wait(&mut state.borrow_mut(), &ui, |_, u| {
        !u.get_form_checking() && u.get_form_issues().row_count() > 0
    });
    state.borrow_mut().form_refresh(&ui, &[0]);
    wait(&mut state.borrow_mut(), &ui, |s, _| {
        !s.forms.records.contains_key(&1)
    });
    let issues = ui.get_form_issues();
    let issue = (0..issues.row_count())
        .find(|index| {
            issues
                .row_data(*index)
                .is_some_and(|row| row.title.starts_with("Page 2"))
        })
        .expect("an issue on the unloaded second page") as i32;
    state.borrow_mut().form_issue_select(&ui, issue);
    state.borrow_mut().action(&ui, "find");
    assert!(ui.get_search_visible());
    wait(&mut state.borrow_mut(), &ui, |_, u| {
        u.get_form_selected() && u.get_form_name() == "member_phone"
    });
    press_key(&ui, "x".into());
    assert_eq!(
        ui.get_search_query(),
        "x",
        "the issue field's delayed selection must not take focus from Search"
    );
}

#[test]
#[serial]
fn late_successful_forms_response_clears_failed_page_state() {
    let (_, ui, state) = browser_three_field_form(false);
    wait_browser_rows(&state, &ui, "3 fields", 3, |_, _| true);
    state.borrow_mut().form_refresh(&ui, &[0]);
    wait(&mut state.borrow_mut(), &ui, |s, _| {
        !s.forms.records.contains_key(&1)
    });

    let target = browser_field_row(&browser_field_rows(&ui), "member_phone").clone();
    ui.invoke_form_browser_select(target.page, target.field, target.widget);
    state.borrow_mut().form_refresh(&ui, &[0]);

    let page = target.page as usize;
    let (document, revision, fields) = {
        let state = state.borrow();
        (
            state.document.document,
            state.editor.revision,
            state
                .forms
                .browser
                .values()
                .filter(|field| field.id.page == page)
                .cloned()
                .collect::<Vec<_>>(),
        )
    };
    assert!(
        !fields.is_empty(),
        "the browser catalog has the page fields"
    );

    let page_error = Event::ReaderError {
        document,
        operation: "forms",
        page: Some(page),
        message: "Could not read the page.".into(),
    };
    assert!(!state.borrow_mut().form_event(&ui, &page_error));
    assert!(state.borrow().forms.failed_pages.contains(&page));
    assert!(state.borrow().forms.wanted.contains(&page));

    let late_success = Event::Forms {
        document,
        revision,
        page,
        fields,
    };
    assert!(state.borrow_mut().form_event(&ui, &late_success));
    assert!(!state.borrow().forms.failed_pages.contains(&page));
    assert!(
        state
            .borrow()
            .forms
            .records
            .get(&page)
            .is_some_and(|fields| !fields.is_empty()),
        "the successful response must populate the page records"
    );
}

#[test]
#[serial]
fn signature_dialogs_localize_the_certificate_note_and_word_the_overage() {
    slint::platform::set_platform(Box::new(TestPlatform {
        window: MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer),
        clipboard: Rc::new(RefCell::new(String::new())),
    }))
    .unwrap();
    // new_window wires the count and overage-format callbacks the note depends on.
    let ui = new_window().unwrap();
    let mut state = State::new(Trace::new(Instant::now(), None).unwrap(), false);

    // The built-in copy, shown before settings are applied, counts one cleanly.
    ui.set_digital_reason("x".repeat(201).into());
    assert_eq!(
        ui.get_digital_limit_note(),
        "Reason exceeds the 200-character limit by 1."
    );

    ui.set_form_locale(1);
    let event = pdf_engine::Event::SignatureInspected {
        document: state.document.document,
        operation: state.editor.operation,
        integrity: pdf_engine::SignatureIntegrity {
            signer: "Signer".into(),
            integrity_verified: true,
            certificate_trust_evaluated: false,
            details: pdf_engine::SignatureDetails::default(),
        },
    };
    assert!(state.form_event(&ui, &event));
    assert!(ui.get_signature_details_visible());
    assert_eq!(
        ui.get_signature_details_message(),
        "La firma coincide con este archivo, pero no se pudo leer su certificado para mostrarlo."
    );
}

#[test]
#[serial]
fn signing_dialog_long_output_path_keeps_controls_on_screen() {
    slint::platform::set_platform(Box::new(TestPlatform {
        window: MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer),
        clipboard: Rc::new(RefCell::new(String::new())),
    }))
    .unwrap();
    let ui = new_window().unwrap();
    ui.window().set_size(slint::LogicalSize::new(680., 480.));
    ui.show().unwrap();
    ui.set_digital_target(format!("/{}signed.pdf", "a folder name/".repeat(214)).into());
    ui.set_digital_password("secret".into());
    ui.set_digital_visible(true);
    let _ = ui.window().take_snapshot().unwrap();
    crate::capture::snapshot(&ui, "signing-dialog-long-path").unwrap();

    // The dialog keeps a 20px margin inside the window.
    let form = ui.get_form_text();
    for label in [form.sign_password, form.cancel, form.sign_apply] {
        let element = ElementHandle::find_by_accessible_label(&ui, &label)
            .next()
            .unwrap_or_else(|| panic!("{label} is not on screen"));
        let bottom = element.absolute_position().y + element.size().height;
        assert!(bottom <= 460., "{label} ends at {bottom}");
    }
}

#[test]
#[serial]
fn signing_dialog_long_output_path_scrolls_from_the_keyboard() {
    slint::platform::set_platform(Box::new(TestPlatform {
        window: MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer),
        clipboard: Rc::new(RefCell::new(String::new())),
    }))
    .unwrap();
    let ui = new_window().unwrap();
    ui.window().set_size(slint::LogicalSize::new(680., 480.));
    ui.show().unwrap();
    #[cfg(target_os = "macos")]
    ui.global::<Theme>().set_apple(true);
    let actions = Rc::new(RefCell::new(Vec::<String>::new()));
    let log = actions.clone();
    ui.on_action(move |action| log.borrow_mut().push(action.to_string()));
    let path = |folders| format!("/{}signed.pdf", "a folder name/".repeat(folders));
    let open = |target: &str| {
        ui.set_digital_visible(false);
        let _ = ui.window().take_snapshot().unwrap();
        ui.set_digital_target(target.into());
        ui.set_digital_password("".into());
        ui.set_digital_visible(true);
        let _ = ui.window().take_snapshot().unwrap();
        actions.borrow_mut().clear();
    };
    let offset = || {
        let _ = ui.window().take_snapshot().unwrap();
        ui.get_digital_target_offset()
    };

    // A path taller than its box sits just before the target picker and password.
    let long = path(214);
    open(&long);
    press_key(&ui, Key::Backtab.into());
    press_key(&ui, Key::Backtab.into());
    press_key(&ui, Key::DownArrow.into());
    assert_eq!(offset(), -16.);
    press_key(&ui, Key::UpArrow.into());
    assert_eq!(offset(), 0.);
    press_key(&ui, Key::PageDown.into());
    assert_eq!(offset(), -ui.get_digital_target_page());
    press_key(&ui, Key::End.into());
    let end = offset();
    assert!(end < -300., "End stopped at {end}");
    press_key(&ui, Key::DownArrow.into());
    assert_eq!(offset(), end, "scrolling stops at the last line");
    crate::capture::snapshot(&ui, "signing-dialog-long-path-end").unwrap();
    press_key(&ui, Key::Home.into());
    assert_eq!(offset(), 0.);
    press_key(&ui, Key::Tab.into());
    press_key(&ui, Key::Tab.into());
    press_key(&ui, "p".into());
    assert_eq!(ui.get_digital_password(), "p");
    press_key(&ui, Key::Backtab.into());
    press_key(&ui, Key::Escape.into());
    assert_eq!(actions.borrow().as_slice(), ["form-digital-cancel"]);

    // Reopening starts at the top again.
    open(&long);
    assert_eq!(offset(), 0.);

    // A path that fits adds no stop (only target and certificate pickers sit between Sign PDF and password).
    let short = path(1);
    open(&short);
    press_key(&ui, Key::Backtab.into());
    press_key(&ui, Key::Backtab.into());
    press_key(&ui, Key::Backtab.into());
    press_key(&ui, " ".into());
    assert_eq!(actions.borrow().as_slice(), ["form-digital-apply"]);

    // A taller window shows more of the path before it has to scroll.
    let medium = path(30);
    open(&medium);
    assert_eq!(ui.get_digital_target_page(), 64.);
    ui.window().set_size(slint::LogicalSize::new(680., 900.));
    open(&medium);
    assert!(
        ui.get_digital_target_page() > 64.,
        "{}",
        ui.get_digital_target_page()
    );
    press_key(&ui, Key::Backtab.into());
    press_key(&ui, Key::Backtab.into());
    press_key(&ui, Key::Backtab.into());
    press_key(&ui, " ".into());
    assert_eq!(actions.borrow().as_slice(), ["form-digital-apply"]);

    // A path that fits the capped box keeps every line visible. Cupertino's
    // 4px ScrollView inset must not turn a fitting path into a clipped one.
    #[cfg(target_os = "macos")]
    {
        ui.window().set_size(slint::LogicalSize::new(680., 480.));
        let near = (1..20)
            .map(path)
            .find(|candidate| {
                open(candidate);
                (44.0..=64.0).contains(&ui.get_digital_target_content())
            })
            .expect("a path that fits the capped destination box");
        open(&near);
        assert_eq!(
            ui.get_digital_target_page(),
            ui.get_digital_target_content()
        );
    }
}

#[test]
#[serial]
fn highlight_drag_selects_text_and_the_toolbar_marks_the_selection() {
    let dir = std::env::temp_dir().join(format!(
        "pdfree-highlight-select-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("office.pdf");
    std::fs::copy(fixture("office.pdf"), &path).unwrap();
    let (ui, state) = settings_harness(1180., 850.);
    state.borrow_mut().open(&ui, path);
    wait(&mut state.borrow_mut(), &ui, |state, u| {
        u.get_ready() && state.tools.test_text(0).is_some()
    });
    ui.set_highlight_color(1); // green

    let page_rect = state.borrow().viewport.layout.pages[0];
    let text = state.borrow().tools.test_text(0).unwrap();
    let glyphs: Vec<_> = text
        .glyphs
        .iter()
        .filter(|g| !g.ch.is_whitespace())
        .take(8)
        .collect();
    let (a, b) = (glyphs[0].bounds, glyphs[3].bounds);
    let to_doc = |x: f32, y: f32| (page_rect.x + x * 96.0 / 72.0, page_rect.y + y * 96.0 / 72.0);
    let (x0, y0) = to_doc(a.left, (a.top + a.bottom) / 2.0);
    let (x1, y1) = to_doc(b.right, (b.top + b.bottom) / 2.0);
    state.borrow_mut().reader_pointer(&ui, x0, y0, 0);
    state.borrow_mut().reader_pointer(&ui, x1, y1, 2);
    assert!(
        !ui.get_selection_text().is_empty(),
        "dragging must select text"
    );
    assert!(
        ui.get_highlight_bar_visible(),
        "a one-page selection must show the floating color bar"
    );
    assert_eq!(
        annotation_count(&state.borrow()),
        0,
        "releasing a drag must not add a highlight"
    );

    ui.invoke_action("toggle-highlight".into());
    wait_annotations(&state, &ui, 1);
    assert!(
        !ui.get_highlight_bar_visible(),
        "highlighting clears the selection and hides the color bar"
    );
    wait(&mut state.borrow_mut(), &ui, |state, u| {
        u.get_ready() && state.tools.test_text(0).is_some()
    });

    // A second drag still only selects. Highlighting is a follow-up action.
    let (c, d) = (glyphs[4].bounds, glyphs[7].bounds);
    let (x2, y2) = to_doc(c.left, (c.top + c.bottom) / 2.0);
    let (x3, y3) = to_doc(d.right, (d.top + d.bottom) / 2.0);
    state.borrow_mut().reader_pointer(&ui, x2, y2, 0);
    state.borrow_mut().reader_pointer(&ui, x3, y3, 2);
    assert_eq!(annotation_count(&state.borrow()), 1);
    ui.invoke_action("toggle-highlight".into());
    wait_annotations(&state, &ui, 2);

    ui.invoke_action("toggle-highlight".into());
    assert_eq!(
        ui.get_file_message(),
        "Select text on a page, then choose Highlight."
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
#[serial]
fn clicking_a_highlight_opens_its_dialog_so_delete_can_remove_it() {
    let dir = std::env::temp_dir().join(format!(
        "pdfree-highlight-click-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("office.pdf");
    std::fs::copy(fixture("office.pdf"), &path).unwrap();
    let (ui, state) = settings_harness(1180., 850.);
    state.borrow_mut().open(&ui, path);
    wait(&mut state.borrow_mut(), &ui, |state, u| {
        u.get_ready() && state.tools.test_text(0).is_some()
    });

    ui.set_highlight_color(0);
    let page_rect = state.borrow().viewport.layout.pages[0];
    let text = state.borrow().tools.test_text(0).unwrap();
    let glyphs: Vec<_> = text
        .glyphs
        .iter()
        .filter(|g| !g.ch.is_whitespace())
        .take(8)
        .collect();
    let to_doc = |x: f32, y: f32| (page_rect.x + x * 96.0 / 72.0, page_rect.y + y * 96.0 / 72.0);
    let (a, b, c, d) = (
        glyphs[0].bounds,
        glyphs[3].bounds,
        glyphs[4].bounds,
        glyphs[7].bounds,
    );
    let (x0, y0) = to_doc(a.left, (a.top + a.bottom) / 2.0);
    let (x1, y1) = to_doc(b.right, (b.top + b.bottom) / 2.0);
    let (x2, y2) = to_doc(c.left, (c.top + c.bottom) / 2.0);
    let (x3, y3) = to_doc(d.right, (d.top + d.bottom) / 2.0);
    state.borrow_mut().reader_pointer(&ui, x0, y0, 0);
    state.borrow_mut().reader_pointer(&ui, x1, y1, 2);
    ui.invoke_action("annotate-highlight".into());
    wait_annotations(&state, &ui, 1);
    wait(&mut state.borrow_mut(), &ui, |state, u| {
        u.get_ready()
            && state.tools.test_text(0).is_some()
            && state
                .editor
                .notes
                .values()
                .flatten()
                .any(|item| matches!(item.annotation, viewer_core::Annotation::Highlight { .. }))
    });
    state.borrow_mut().reader_pointer(&ui, x2, y2, 0);
    state.borrow_mut().reader_pointer(&ui, x3, y3, 2);
    ui.invoke_action("annotate-highlight".into());
    wait_annotations(&state, &ui, 2);
    wait(&mut state.borrow_mut(), &ui, |state, _| {
        state
            .editor
            .notes
            .values()
            .flatten()
            .filter(|item| matches!(item.annotation, viewer_core::Annotation::Highlight { .. }))
            .count()
            == 2
    });

    let (cx, cy) = to_doc((a.left + b.right) / 2.0, (a.top + a.bottom) / 2.0);
    state.borrow_mut().reader_click(&ui, cx, cy);
    assert!(
        ui.get_highlight_visible(),
        "clicking a highlight must open its dialog"
    );
    edit_action(&state, &ui, "delete-annotation");
    wait_annotations(&state, &ui, 1);

    let (cx, cy) = to_doc((c.left + d.right) / 2.0, (c.top + c.bottom) / 2.0);
    state.borrow_mut().reader_click(&ui, cx, cy);
    assert!(ui.get_highlight_visible());
    edit_action(&state, &ui, "delete-annotation");
    wait_annotations(&state, &ui, 0);

    edit_action(&state, &ui, "undo");
    wait_annotations(&state, &ui, 1);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
#[serial]
fn undo_to_a_clean_revision_clears_the_save_banner() {
    let (ui, state) = settings_harness(1180., 850.);
    let dir = std::env::temp_dir().join(format!(
        "pdfree-undo-banner-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("text.pdf");
    std::fs::copy(fixture("text.pdf"), &path).unwrap();
    state.borrow_mut().open(&ui, path);
    wait(&mut state.borrow_mut(), &ui, |state, ui| {
        ui.get_ready() && state.tools.test_text(0).is_some()
    });
    let page_rect = state.borrow().viewport.layout.pages[0];
    let text = state.borrow().tools.test_text(0).unwrap();
    let glyphs: Vec<_> = text
        .glyphs
        .iter()
        .filter(|g| !g.ch.is_whitespace())
        .take(4)
        .collect();
    let to_doc = |x: f32, y: f32| (page_rect.x + x * 96.0 / 72.0, page_rect.y + y * 96.0 / 72.0);
    let (x0, y0) = to_doc(
        glyphs[0].bounds.left,
        (glyphs[0].bounds.top + glyphs[0].bounds.bottom) / 2.0,
    );
    let (x1, y1) = to_doc(
        glyphs[3].bounds.right,
        (glyphs[3].bounds.top + glyphs[3].bounds.bottom) / 2.0,
    );
    state.borrow_mut().reader_pointer(&ui, x0, y0, 0);
    state.borrow_mut().reader_pointer(&ui, x1, y1, 2);
    ui.invoke_action("toggle-highlight".into());
    wait_annotations(&state, &ui, 1);
    assert!(ui.get_dirty_document());
    edit_action(&state, &ui, "undo");
    wait_annotations(&state, &ui, 0);
    assert!(!ui.get_dirty_document());
    assert_eq!(
        ui.get_file_message(),
        "",
        "undoing the last edit must leave no leftover save reminder"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
#[serial]
fn opening_another_document_replaces_the_caption_name() {
    let (ui, state) = settings_harness(1180., 850.);
    state.borrow_mut().open(&ui, fixture("text.pdf"));
    wait(&mut state.borrow_mut(), &ui, |_, ui| ui.get_ready());
    assert_eq!(ui.get_document_name(), "text.pdf");
    state.borrow_mut().open(&ui, fixture("office.pdf"));
    wait(&mut state.borrow_mut(), &ui, |_, ui| {
        ui.get_ready() && ui.get_document_name() == "office.pdf"
    });
    assert_eq!(ui.get_document_name(), "office.pdf");
    assert_eq!(ui.get_page_count(), 20);
}

#[test]
#[serial]
fn commands_from_a_form_field_take_the_palette_search() {
    let (window, ui, state) = form_focus_harness();
    state
        .borrow_mut()
        .open(&ui, fixture("operating-agreement.pdf"));
    wait(&mut state.borrow_mut(), &ui, |_, ui| {
        ui.get_ready() && ui.get_page_count() == 7
    });
    ui.invoke_action("form-fill".into());
    wait(&mut state.borrow_mut(), &ui, |state, ui| {
        ui.get_form_mode() == 1 && state.forms.records.values().flatten().any(|f| f.editable)
    });
    let index = state
        .borrow()
        .forms
        .records
        .values()
        .flatten()
        .position(|f| f.editable && f.spec.kind.is_text())
        .expect("the agreement has an editable text field");
    ui.invoke_form_select(index as i32);
    draw_form_window(&window);
    ui.window().dispatch_event(WindowEvent::KeyPressed {
        text: Key::Control.into(),
    });
    press_key(&ui, "k".into());
    ui.window().dispatch_event(WindowEvent::KeyReleased {
        text: Key::Control.into(),
    });
    assert!(ui.get_deck_visible());
    draw_form_window(&window);
    press_key(&ui, "s".into());
    press_key(&ui, "e".into());
    assert_eq!(
        ui.get_deck_query(),
        "se",
        "typing after Ctrl+K must land in the command search"
    );
}

#[test]
#[serial]
fn tab_into_a_form_field_accepts_typing() {
    let (window, ui, state) = form_focus_harness();
    state.borrow_mut().open(&ui, fixture("flat-form.pdf"));
    wait(&mut state.borrow_mut(), &ui, |_, ui| ui.get_ready());
    ui.invoke_action("form-fill".into());
    wait(&mut state.borrow_mut(), &ui, |state, ui| {
        !ui.get_form_detecting() && state.forms.records.values().flatten().count() > 1
    });
    let first = state
        .borrow()
        .forms
        .records
        .values()
        .flatten()
        .position(|f| f.spec.label == "Date")
        .expect("Date field");
    ui.invoke_form_select(first as i32);
    draw_form_window(&window);
    press_key(&ui, Key::Tab.into());
    wait(&mut state.borrow_mut(), &ui, |_, ui| {
        ui.get_form_label() == "Taken by"
    });
    draw_form_window(&window);
    press_key(&ui, "A".into());
    press_key(&ui, "c".into());
    assert_eq!(
        ui.get_form_value(),
        "Ac",
        "Tab must leave the keyboard in the next field"
    );
}

fn form_focus_harness() -> (Rc<MinimalSoftwareWindow>, AppWindow, Rc<RefCell<State>>) {
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(TestPlatform {
        window: window.clone(),
        clipboard: Rc::new(RefCell::new(String::new())),
    }))
    .unwrap();
    let ui = new_window().unwrap();
    ui.window().set_size(slint::LogicalSize::new(1180., 850.));
    ui.show().unwrap();
    let state = Rc::new(RefCell::new(State::new(
        Trace::new(Instant::now(), None).unwrap(),
        false,
    )));
    let (shared, weak) = (state.clone(), ui.as_weak());
    ui.on_action(move |action| {
        shared
            .borrow_mut()
            .action(&weak.upgrade().unwrap(), action.as_str());
    });
    let (shared, weak) = (state.clone(), ui.as_weak());
    ui.on_form_select(move |index| {
        shared
            .borrow_mut()
            .form_select(&weak.upgrade().unwrap(), index);
    });
    let (shared, weak) = (state.clone(), ui.as_weak());
    ui.on_form_hit(move |x, y| {
        shared.borrow_mut().form_hit(&weak.upgrade().unwrap(), x, y);
    });
    let (shared, weak) = (state.clone(), ui.as_weak());
    ui.on_form_field_at(move |x, y| {
        shared
            .borrow()
            .form_field_at(&weak.upgrade().unwrap(), x, y)
    });
    let (shared, weak) = (state.clone(), ui.as_weak());
    ui.on_deck_update(move |text| {
        shared
            .borrow_mut()
            .update_deck(&weak.upgrade().unwrap(), text.as_str());
    });
    (window, ui, state)
}

fn draw_form_window(window: &MinimalSoftwareWindow) {
    slint::platform::update_timers_and_animations();
    let mut buffer = vec![slint::Rgb8Pixel::default(); 1180 * 850];
    window.draw_if_needed(|renderer| {
        renderer.render(&mut buffer, 1180);
    });
}

#[test]
#[serial]
fn highlight_toolbar_marks_the_current_selection() {
    let (ui, state) = settings_harness(1180., 850.);
    let dir = std::env::temp_dir().join(format!(
        "pdfree-highlight-toggle-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("text.pdf");
    std::fs::copy(fixture("text.pdf"), &path).unwrap();
    state.borrow_mut().open(&ui, path);
    wait(&mut state.borrow_mut(), &ui, |state, ui| {
        ui.get_ready() && state.tools.test_text(0).is_some()
    });
    ui.invoke_action("toggle-highlight".into());
    assert_eq!(
        ui.get_file_message(),
        "Select text on a page, then choose Highlight."
    );
    assert_eq!(annotation_count(&state.borrow()), 0);

    ui.invoke_action("select-all".into());
    wait(&mut state.borrow_mut(), &ui, |_, ui| {
        !ui.get_selection_text().is_empty()
    });
    assert!(ui.get_highlight_bar_visible());
    ui.invoke_action("toggle-highlight".into());
    wait_annotations(&state, &ui, 1);
    assert!(
        ui.get_selection_text().is_empty(),
        "Highlight must consume the current selection"
    );

    let page_rect = state.borrow().viewport.layout.pages[0];
    wait(&mut state.borrow_mut(), &ui, |state, ui| {
        ui.get_ready() && state.tools.test_text(0).is_some()
    });
    let text = state.borrow().tools.test_text(0).unwrap();
    let glyphs: Vec<_> = text
        .glyphs
        .iter()
        .filter(|g| !g.ch.is_whitespace())
        .take(4)
        .collect();
    let to_doc = |x: f32, y: f32| (page_rect.x + x * 96.0 / 72.0, page_rect.y + y * 96.0 / 72.0);
    let (x0, y0) = to_doc(
        glyphs[0].bounds.left,
        (glyphs[0].bounds.top + glyphs[0].bounds.bottom) / 2.0,
    );
    let (x1, y1) = to_doc(
        glyphs[3].bounds.right,
        (glyphs[3].bounds.top + glyphs[3].bounds.bottom) / 2.0,
    );
    state.borrow_mut().reader_pointer(&ui, x0, y0, 0);
    state.borrow_mut().reader_pointer(&ui, x1, y1, 2);
    assert_eq!(
        annotation_count(&state.borrow()),
        1,
        "dragging after Highlight must only select text"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
#[serial]
fn ctrl_shift_h_highlights_the_current_selection() {
    let (ui, state) = settings_harness(1180., 850.);
    let dir = std::env::temp_dir().join(format!(
        "pdfree-highlight-shortcut-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("text.pdf");
    std::fs::copy(fixture("text.pdf"), &path).unwrap();
    state.borrow_mut().open(&ui, path);
    wait(&mut state.borrow_mut(), &ui, |state, ui| {
        ui.get_ready() && state.tools.test_text(0).is_some()
    });
    ui.invoke_action("select-all".into());
    wait(&mut state.borrow_mut(), &ui, |_, ui| {
        !ui.get_selection_text().is_empty()
    });
    ui.invoke_focus_document();
    ui.window().dispatch_event(WindowEvent::KeyPressed {
        text: Key::Control.into(),
    });
    ui.window().dispatch_event(WindowEvent::KeyPressed {
        text: Key::Shift.into(),
    });
    press_key(&ui, "h".into());
    ui.window().dispatch_event(WindowEvent::KeyReleased {
        text: Key::Shift.into(),
    });
    ui.window().dispatch_event(WindowEvent::KeyReleased {
        text: Key::Control.into(),
    });
    wait_annotations(&state, &ui, 1);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
#[serial]
fn commands_search_for_highlight_prefers_the_highlight_tool() {
    let (ui, state) = settings_harness(1180., 850.);
    state.borrow_mut().open(&ui, fixture("text.pdf"));
    wait(&mut state.borrow_mut(), &ui, |state, ui| {
        ui.get_ready() && state.tools.test_text(0).is_some()
    });
    ui.invoke_action("select-all".into());
    wait(&mut state.borrow_mut(), &ui, |_, ui| {
        !ui.get_selection_text().is_empty()
    });
    ui.invoke_action("command-deck".into());
    state.borrow_mut().update_deck(&ui, "highlight");
    let first = ui.get_deck_rows().row_data(0).unwrap();
    assert_eq!(first.label, "Highlight");
    assert!(first.available);
}

#[test]
#[serial]
fn clicking_a_highlighted_link_follows_the_link() {
    let dir = std::env::temp_dir().join(format!(
        "pdfree-highlight-link-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("navigation.pdf");
    std::fs::copy(fixture("navigation.pdf"), &path).unwrap();
    let (ui, state) = settings_harness(1180., 850.);
    state.borrow_mut().open(&ui, path);
    wait(&mut state.borrow_mut(), &ui, |state, ui| {
        ui.get_ready()
            && ui.get_can_annotate()
            && state.navigation.test_links(0).is_some()
            && state.tools.test_text(0).is_some()
    });
    let internal = state
        .borrow()
        .navigation
        .test_links(0)
        .unwrap()
        .into_iter()
        .find(|link| {
            matches!(
                link.destination,
                viewer_core::LinkDestination::Internal { page: 1, .. }
            )
        })
        .unwrap();
    state.borrow_mut().submit_edit(
        &ui,
        pdf_engine::EditCommand::Add(viewer_core::Annotation::Highlight {
            page: 0,
            rects: vec![internal.bounds],
            rgb: [1.0, 0.85, 0.0],
            opacity: 0.4,
        }),
    );
    wait_annotations(&state, &ui, 1);
    wait(&mut state.borrow_mut(), &ui, |state, ui| {
        ui.get_ready() && state.navigation.test_links(0).is_some()
    });
    let page = state.borrow().viewport.layout.pages[0];
    let scale = state.borrow().viewport.zoom * 96. / 72.;
    let cx = page.x + (internal.bounds.left + internal.bounds.right) / 2. * scale;
    let cy = page.y + (internal.bounds.top + internal.bounds.bottom) / 2. * scale;
    state.borrow_mut().reader_click(&ui, cx, cy);
    assert_eq!(
        ui.get_page_entry(),
        "2",
        "a highlighted link must still navigate"
    );
    assert!(
        !ui.get_highlight_visible(),
        "following a highlighted link must leave the highlight dialog closed"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
#[serial]
fn highlight_bar_stays_inside_the_visible_viewport() {
    let (ui, state) = settings_harness(900., 700.);
    state.borrow_mut().open(&ui, fixture("text.pdf"));
    wait(&mut state.borrow_mut(), &ui, |state, ui| {
        ui.get_ready() && state.tools.test_text(0).is_some()
    });
    for _ in 0..6 {
        ui.invoke_action("zoom-in".into());
        wait(&mut state.borrow_mut(), &ui, |state, ui| {
            ui.get_ready() && state.tools.test_text(0).is_some()
        });
    }
    assert!(
        ui.get_document_width() > ui.get_view_width(),
        "the zoomed page must be wider than the viewport"
    );
    ui.invoke_action("select-all".into());
    wait(&mut state.borrow_mut(), &ui, |_, ui| {
        !ui.get_selection_text().is_empty() && ui.get_highlight_bar_visible()
    });
    let vis_left = (-ui.get_scroll_x()).max(0.);
    let vis_top = (-ui.get_scroll_y()).max(0.);
    let vis_right = vis_left + ui.get_view_width();
    let vis_bottom = vis_top + ui.get_view_height();
    assert!(ui.get_highlight_bar_x() >= vis_left - 0.5);
    assert!(ui.get_highlight_bar_x() + 134. <= vis_right + 0.5);
    assert!(ui.get_highlight_bar_y() >= vis_top - 0.5);
    assert!(ui.get_highlight_bar_y() + 38. <= vis_bottom + 0.5);

    let max_scroll = (ui.get_document_width() - ui.get_view_width()).max(0.);
    ui.set_scroll_x(-max_scroll);
    ui.invoke_action("select-all".into());
    wait(&mut state.borrow_mut(), &ui, |_, ui| {
        ui.get_highlight_bar_visible()
    });
    let vis_left = (-ui.get_scroll_x()).max(0.);
    let vis_right = vis_left + ui.get_view_width();
    assert!(ui.get_highlight_bar_x() >= vis_left - 0.5);
    assert!(ui.get_highlight_bar_x() + 134. <= vis_right + 0.5);
}

#[test]
#[serial]
fn clicking_a_blank_margin_does_not_arm_the_highlight_bar() {
    let (ui, state) = settings_harness(1180., 850.);
    state.borrow_mut().open(&ui, fixture("text.pdf"));
    wait(&mut state.borrow_mut(), &ui, |state, ui| {
        ui.get_ready() && state.tools.test_text(0).is_some()
    });
    let page = state.borrow().viewport.layout.pages[0];
    let x = page.x + 8.;
    let y = page.y + 8.;
    state.borrow_mut().reader_pointer(&ui, x, y, 0);
    state.borrow_mut().reader_pointer(&ui, x, y, 2);
    state.borrow_mut().reader_click(&ui, x, y);
    assert!(
        ui.get_selection_text().is_empty(),
        "a plain click must not keep a nearest-glyph selection"
    );
    assert!(
        !ui.get_highlight_bar_visible(),
        "a plain click must not show the highlight colors"
    );

    let text = state.borrow().tools.test_text(0).unwrap();
    let glyphs: Vec<_> = text
        .glyphs
        .iter()
        .filter(|g| !g.ch.is_whitespace())
        .take(4)
        .collect();
    let scale = state.borrow().viewport.zoom * 96.0 / 72.0;
    let (x0, y0) = (
        page.x + glyphs[0].bounds.left * scale,
        page.y + (glyphs[0].bounds.top + glyphs[0].bounds.bottom) / 2.0 * scale,
    );
    let (x1, y1) = (
        page.x + glyphs[3].bounds.right * scale,
        page.y + (glyphs[3].bounds.top + glyphs[3].bounds.bottom) / 2.0 * scale,
    );
    state.borrow_mut().reader_pointer(&ui, x0, y0, 0);
    state.borrow_mut().reader_pointer(&ui, x1, y1, 2);
    assert!(!ui.get_selection_text().is_empty());
    assert!(ui.get_highlight_bar_visible());
}

#[test]
#[serial]
fn highlight_clears_armed_note_placement() {
    let (ui, state) = settings_harness(1180., 850.);
    state.borrow_mut().open(&ui, fixture("text.pdf"));
    wait(&mut state.borrow_mut(), &ui, |state, ui| {
        ui.get_ready() && ui.get_can_annotate() && state.tools.test_text(0).is_some()
    });
    ui.invoke_action("annotate-note".into());
    assert!(ui.get_note_placement());
    ui.invoke_action("toggle-highlight".into());
    assert!(
        !ui.get_note_placement(),
        "choosing Highlight must leave note placement"
    );
    assert_eq!(
        ui.get_file_message(),
        "Select text on a page, then choose Highlight."
    );

    let page = state.borrow().viewport.layout.pages[0];
    let text = state.borrow().tools.test_text(0).unwrap();
    let glyphs: Vec<_> = text
        .glyphs
        .iter()
        .filter(|g| !g.ch.is_whitespace())
        .take(4)
        .collect();
    let scale = state.borrow().viewport.zoom * 96.0 / 72.0;
    let (x0, y0) = (
        page.x + glyphs[0].bounds.left * scale,
        page.y + (glyphs[0].bounds.top + glyphs[0].bounds.bottom) / 2.0 * scale,
    );
    let (x1, y1) = (
        page.x + glyphs[3].bounds.right * scale,
        page.y + (glyphs[3].bounds.top + glyphs[3].bounds.bottom) / 2.0 * scale,
    );
    state.borrow_mut().reader_pointer(&ui, x0, y0, 0);
    state.borrow_mut().reader_pointer(&ui, x1, y1, 2);
    assert!(
        !ui.get_selection_text().is_empty(),
        "after Highlight, dragging must select text"
    );
    assert!(!ui.get_note_visible());
}
