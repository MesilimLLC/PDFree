use super::*;
use crate::app::new_window;
use i_slint_backend_testing::ElementHandle;
use slint::Model;
use slint::platform::{
    Clipboard, Key, Platform, PlatformError, PointerEventButton, WindowAdapter, WindowEvent,
    software_renderer::{MinimalSoftwareWindow, RepaintBufferType},
};
use std::{cell::RefCell, rc::Rc, time::Instant};

#[test]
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
    ui.window().dispatch_event(WindowEvent::KeyPressed {
        text: Key::Control.into(),
    });
    press_key(&ui, "k".into());
    ui.window().dispatch_event(WindowEvent::KeyReleased {
        text: Key::Control.into(),
    });
    assert!(ui.get_deck_visible());
    press_key(&ui, Key::Escape.into());
    assert!(!ui.get_deck_visible());
    assert!(ui.get_search_visible());
    press_key(&ui, "b".into());
    assert_eq!(ui.get_search_query(), "ab");
}

#[test]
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
    ui.set_page_range("5000".into());
    state.action(&ui, "rotate-left");
    assert!(!ui.get_page_tools_message().is_empty());
    assert_eq!(ui.get_file_message(), "Existing reader status");
    state.action(&ui, "close-page-tools");
    assert!(!ui.get_page_tools_visible());
    assert!(ui.get_page_tools_message().is_empty());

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
    assert_eq!(ui.get_detection_status(), "No new fields found · page 1.");
    assert!(!ui.get_form_status().contains("No new fields"));
}

#[test]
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

#[test]
fn motion_settings_route_from_deck_and_obey_windows() {
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(TestPlatform {
        window,
        clipboard: Rc::new(RefCell::new(String::new())),
    }))
    .unwrap();
    let ui = AppWindow::new().unwrap();
    ui.window().set_size(slint::LogicalSize::new(680., 480.));
    ui.show().unwrap();
    let mut state = State::new(Trace::new(Instant::now(), None).unwrap(), false);
    state.action(&ui, "command-deck");
    state.update_deck(&ui, "motion settings");
    assert!(ui.get_deck_rows().row_data(0).unwrap().available);
    let action = state.accept_deck(&ui, 0).unwrap();
    assert_eq!(action, "motion-settings");
    state.action(&ui, action);
    assert!(ui.get_motion_settings_visible());
    assert!(!ui.get_deck_visible());
    state.action(&ui, "toggle-theme");
    assert!(!ui.get_dark_mode(), "modal blocks background actions");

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
    press_key(&ui, Key::Escape.into());
    assert!(!ui.get_motion_settings_visible());
    assert!(ui.get_help_title().is_empty());
}

#[test]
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
        !u.get_file_busy() && u.get_form_status().contains("font")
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
    let mut state = state.borrow_mut();
    let fields = state.forms.records.values().flatten().collect::<Vec<_>>();
    let first = fields.iter().find(|f| f.spec.name == "first").unwrap();
    let second = fields.iter().find(|f| f.spec.name == "second").unwrap();
    assert_eq!(first.value.text(), "First");
    assert_eq!(second.value.text(), "");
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
    let mut state = state.borrow_mut();
    let fields = state.forms.records.values().flatten().collect::<Vec<_>>();
    let first = fields.iter().find(|f| f.spec.name == "first").unwrap();
    let second = fields.iter().find(|f| f.spec.name == "second").unwrap();
    assert_eq!(first.value.text(), "First");
    assert_eq!(second.value.text(), "");
}

#[test]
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
    #[cfg(target_os = "linux")]
    {
        let _ = std::fs::remove_dir(first.parent().unwrap());
        let _ = std::fs::remove_dir(second.parent().unwrap());
        state.borrow_mut().editor.print_directory = None;
    }
}

#[test]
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
            && u.get_form_status().starts_with("No new fields found")
    });
    // Now select all seven pages and detect the printed blanks.
    ui.set_form_scan_pages("1-7".into());
    ui.invoke_action("form-detect".into());
    wait(&mut state.borrow_mut(), &ui, |_, u| {
        !u.get_file_busy() && !u.get_form_detecting() && u.get_form_status().starts_with("Created ")
    });
    assert!(ui.get_form_status().starts_with("Created 14 fields"), "the selected page range must add the printed blanks: {}", ui.get_form_status()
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
            && u.get_form_status().starts_with("No new fields found")
    });
    assert!(!ui.get_form_status().contains("Reused cached"), "{}: the first run must not use the cache", ui.get_form_status()
    );
    state.borrow_mut().open(&ui, path);
    wait(&mut state.borrow_mut(), &ui, |_, u| u.get_ready());
    ui.invoke_action("form-prepare".into());
    ui.invoke_action("form-detect".into());
    wait(&mut state.borrow_mut(), &ui, |_, u| {
        !u.get_file_busy()
            && !u.get_form_detecting()
            && u.get_form_status().contains("Reused cached results")
    });
    assert!(ui.get_form_status().contains("no page recognition was needed"), "{}", ui.get_form_status()
    );
}

#[test]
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
    let position = || {
        slint::LogicalPosition::new(
            ui.get_view_x() + ui.get_view_width() / 2.,
            ui.get_view_y() + ui.get_view_height() / 2.,
        )
    };

    // Insert a page after the last page, then move away from it. The change
    // is below the view, so undo and redo must keep the exact scroll.
    state.borrow_mut().navigate(&ui, 19);
    state.borrow_mut().tick(&ui);
    edit_action(&state, &ui, "blank-page");
    assert_eq!(ui.get_page_count(), 21);
    state.borrow_mut().navigate(&ui, 10);
    state.borrow_mut().tick(&ui);
    settle_view(&state, &ui, &window, &mut buffer);
    let insert_top = ui.get_scroll_y();
    ui.window().dispatch_event(WindowEvent::PointerScrolled {
        position: position(),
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
    state.borrow_mut().action(&ui, "close-page-tools");
    state.borrow_mut().navigate(&ui, 10);
    state.borrow_mut().tick(&ui);
    settle_view(&state, &ui, &window, &mut buffer);
    let delete_top = ui.get_scroll_y();
    ui.window().dispatch_event(WindowEvent::PointerScrolled {
        position: position(),
        delta_x: 0.,
        delta_y: -180.,
    });
    settle_view(&state, &ui, &window, &mut buffer);
    let delete_scroll = ui.get_scroll_y();
    assert!(
        delete_scroll < delete_top - 100.0,
        "the wheel must scroll the view before undo: {delete_top} -> {delete_scroll}"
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
            "Reader flow timed out: {} / {} / {} / forms: {}",
            ui.get_status(),
            ui.get_search_status(),
            ui.get_file_message(),
            ui.get_form_status()
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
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
    assert!(state.borrow().tools.selected_highlight().is_none());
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
    edit_action(state, ui, "annotate-highlight");
    wait_annotations(state, ui, 1);
    assert!(state.borrow().editor.notes.values().flatten().any(|a| matches!(&a.annotation,viewer_core::Annotation::Highlight{rects,..} if rects.iter().all(|r|r.right<=clipped_width&&r.left>=0.0))));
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
    ui.set_motion_settings_visible(true);
    ui.set_help_title("Motion settings".into());
    assert!(!state.borrow_mut().request_close(ui));
    assert!(ui.get_pending_open() && ui.get_pending_close());
    assert!(!ui.get_page_tools_visible());
    assert!(!ui.get_motion_settings_visible());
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
        ui.get_page_tools_message()
            .contains("Close Manage pages, then press Ctrl+S")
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
    let mut request = None;
    while Instant::now() < deadline {
        state.tick(&ui);
        if let Some(document) = state.take_certificate_request() {
            request = Some(document);
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert_eq!(
        request,
        Some(state.document.document),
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
    state.action(&ui, "form-digital-cancel");
    assert!(!ui.get_digital_visible());
    assert!(!ui.get_digital_signing());

    drop(state);
    drop(ui);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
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

    // An unchanged export must import again by Name, even after the label
    // changed: the exported button state is a value the field accepts.
    state
        .borrow_mut()
        .values_dialog_result(&ui, 1, ValuesDialog::Import, Some(export.clone()));
    wait(&mut state.borrow_mut(), &ui, |_, u| {
        u.get_form_status().contains("Importing") && !u.get_form_status().contains("did not match")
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
    assert_eq!(labels.row_data(0).unwrap().as_str(), "Todos los tipos (0)");
    assert_eq!(labels.row_data(1).unwrap().as_str(), "Texto (0)");
    assert_eq!(
        labels.row_data(labels.row_count() - 1).unwrap().as_str(),
        "Todas las firmas (0)"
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

#[test]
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

    // The Type list counts every field in the catalog.
    let labels = ui.get_form_kind_filter_labels();
    assert_eq!(labels.row_data(0).unwrap().as_str(), "All types (3)");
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
    assert_eq!(ui.get_form_browser_summary(), "No fields match.");
    ui.set_form_browser_kind(0);
    refresh();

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
    // The type label counts the whole catalog, not the filtered rows. Wait for
    // the catalog rebuild after the edit and for the Text rows it must show.
    wait(&mut state.borrow_mut(), &ui, |_, u| {
        let labels = u.get_form_kind_filter_labels();
        labels
            .row_data(labels.row_count() - 1)
            .is_some_and(|label| label.as_str() == "All signatures (2)")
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
        "All signatures (2)"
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
    let event = pdf_engine::Event::Changed {
        document: state.borrow().document.document,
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

    // The post-save selection must keep the list in view, not scroll the
    // panel to the editor. Settle any focus scroll before the check.
    let mut buffer = vec![slint::Rgb8Pixel::default(); 1180 * 850];
    for _ in 0..20 {
        ui.window().request_redraw();
        window.draw_if_needed(|renderer| {
            renderer.render(&mut buffer, 1180);
        });
        slint::platform::update_timers_and_animations();
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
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
    let next = ui.get_deck_index();
    assert!(
        next > 1
            && ui
                .get_deck_rows()
                .row_data(next as usize)
                .unwrap()
                .available
    );
    state.step_deck(&ui, -1);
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
    let mut request = None;
    while Instant::now() < deadline {
        state.tick(&ui);
        if let Some(document) = state.take_certificate_request() {
            request = Some(document);
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert_eq!(
        request,
        Some(state.document.document),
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
    state.action(&ui, "form-digital-cancel");
    assert!(!ui.get_digital_visible());
    assert!(!ui.get_digital_signing());

    drop(state);
    drop(ui);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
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

    // An unchanged export must import again by Name, even after the label
    // changed: the exported button state is a value the field accepts.
    state
        .borrow_mut()
        .values_dialog_result(&ui, 1, ValuesDialog::Import, Some(export.clone()));
    wait(&mut state.borrow_mut(), &ui, |_, u| {
        u.get_form_status().contains("Importing") && !u.get_form_status().contains("did not match")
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
    assert_eq!(labels.row_data(0).unwrap().as_str(), "Todos los tipos (0)");
    assert_eq!(labels.row_data(1).unwrap().as_str(), "Texto (0)");
    assert_eq!(
        labels.row_data(labels.row_count() - 1).unwrap().as_str(),
        "Todas las firmas (0)"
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

#[test]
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

    // The Type list counts every field in the catalog.
    let labels = ui.get_form_kind_filter_labels();
    assert_eq!(labels.row_data(0).unwrap().as_str(), "All types (3)");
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
    assert_eq!(ui.get_form_browser_summary(), "No fields match.");
    ui.set_form_browser_kind(0);
    refresh();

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
    // The type label counts the whole catalog, not the filtered rows. Wait for
    // the catalog rebuild after the edit and for the Text rows it must show.
    wait(&mut state.borrow_mut(), &ui, |_, u| {
        let labels = u.get_form_kind_filter_labels();
        labels
            .row_data(labels.row_count() - 1)
            .is_some_and(|label| label.as_str() == "All signatures (2)")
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
        "All signatures (2)"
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
    let event = pdf_engine::Event::Changed {
        document: state.borrow().document.document,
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

    // The post-save selection must keep the list in view, not scroll the
    // panel to the editor. Settle any focus scroll before the check.
    let mut buffer = vec![slint::Rgb8Pixel::default(); 1180 * 850];
    for _ in 0..20 {
        ui.window().request_redraw();
        window.draw_if_needed(|renderer| {
            renderer.render(&mut buffer, 1180);
        });
        slint::platform::update_timers_and_animations();
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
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
