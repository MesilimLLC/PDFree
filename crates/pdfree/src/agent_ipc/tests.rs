use super::{
    actions::{ActionRisk, action_allowed, action_catalog, action_spec},
    auth::{load_or_create_token, token_equals},
    config::{AgentIpcConfig, prepare, requested_mode, save_mode, saved_mode, socket_name},
    protocol::{
        FrameDecision, GuiControl, GuiError, IpcMethod, IpcMode, IpcSession, ValidatedRequest,
        handle_frame, mode_choice, mode_from_choice, validate_frame,
    },
    server::{GuiIpcJob, JobClaim, send_line_within, start},
    state::GuiStateSnapshot,
    ui_bridge::{drain_ipc_jobs, snapshot},
};
use crate::{AppWindow, app::State, trace::Trace};
use interprocess::local_socket::{GenericNamespaced, Stream, prelude::*};
use serde_json::{Value, json};

// Share the reader suite's lock: Window::open also creates native UI and engine
// state during test setup.
use serial_test::serial;
use slint::ComponentHandle;
use slint::platform::{
    Platform, PlatformError, WindowAdapter,
    software_renderer::{MinimalSoftwareWindow, RepaintBufferType},
};
use std::{
    cell::RefCell,
    collections::BTreeSet,
    io::{BufRead, BufReader, Write},
    path::{Path, PathBuf},
    rc::Rc,
    sync::mpsc::{Receiver, channel},
    time::{Duration, Instant},
};

const TOKEN: &str = "sentinel-agent-token-0123456789";

#[derive(Default)]
struct FakeControl {
    calls: Vec<String>,
}

impl GuiControl for FakeControl {
    fn snapshot(&mut self) -> GuiStateSnapshot {
        GuiStateSnapshot {
            ready: true,
            current_page_number: 1,
            ..Default::default()
        }
    }
    fn open(&mut self, _: PathBuf) -> Result<(), GuiError> {
        self.calls.push("open".into());
        Ok(())
    }
    fn navigate(&mut self, page: usize) -> Result<(), GuiError> {
        self.calls.push(format!("navigate {page}"));
        Ok(())
    }
    fn search(&mut self, query: String) -> Result<(), GuiError> {
        self.calls.push(format!("search {query}"));
        Ok(())
    }
    fn invoke_action(&mut self, action: &str) -> Result<(), GuiError> {
        self.calls.push(action.into());
        Ok(())
    }
}

fn request(id: u32, method: &str, params: Value) -> String {
    json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}).to_string()
}

fn hello(token: &str) -> String {
    request(
        1,
        "system.hello",
        json!({"protocol_version": "1", "token": token}),
    )
}

fn parsed(response: Option<String>) -> Value {
    serde_json::from_str(&response.expect("a response")).unwrap()
}

fn signed_in(mode: IpcMode) -> IpcSession {
    let mut session = IpcSession::new(mode, TOKEN);
    let response = parsed(handle_frame(
        &hello(TOKEN),
        &mut session,
        &mut FakeControl::default(),
    ));
    assert_eq!(response["result"]["ok"], true);
    session
}

#[test]
#[serial]
fn catalog_covers_exactly_the_actions_in_the_window() {
    let ui = include_str!("../../ui/app.slint");
    let mut used = BTreeSet::new();
    for call in ui.split("root.action(").skip(1) {
        let arguments = call.split(')').next().unwrap();
        used.extend(arguments.split('"').skip(1).step_by(2));
    }
    // Only the Command Deck starts this one, so the window file never names it.
    assert!(include_str!("../workbench.rs").contains(r#""read-page-text", "","#));
    used.insert("read-page-text");
    assert!(include_str!("../workbench.rs").contains(r#""make-searchable", "","#));
    used.insert("make-searchable");
    let listed: Vec<_> = action_catalog().iter().map(|action| action.name).collect();
    assert!(listed.is_sorted(), "binary search needs a sorted catalog");
    let listed: BTreeSet<_> = listed.into_iter().collect();
    assert_eq!(used, listed);
}

#[test]
#[serial]
fn actions_that_change_things_are_not_safe() {
    for name in [
        "save",
        "save-as",
        "print",
        "undo",
        "open",
        "close-document",
        "pending-discard",
        "pending-save",
        "form-next",
        "form-close",
        "thumbnails",
        "bookmarks",
        "clear-recents",
        "confirm-delete-pages",
    ] {
        assert_eq!(
            action_spec(name).unwrap().risk,
            ActionRisk::FullOnly,
            "{name}"
        );
        assert!(!action_allowed(name, false));
        assert!(action_allowed(name, true));
    }
    assert!(!action_allowed("no-such-action", true));
}

#[test]
#[serial]
fn a_wrong_or_missing_token_closes_without_an_answer() {
    for frame in [
        hello("sentinel-WRONG-token-0123456789"),
        request(1, "system.hello", json!({"protocol_version": "1"})),
    ] {
        let mut session = IpcSession::new(IpcMode::Full, TOKEN);
        assert!(matches!(
            validate_frame(&frame, &mut session),
            FrameDecision::Close
        ));
        assert!(!session.authenticated());
    }
    let mut session = IpcSession::new(IpcMode::Full, TOKEN);
    let response = parsed(handle_frame(
        &request(1, "gui.state", json!({})),
        &mut session,
        &mut FakeControl::default(),
    ));
    assert_eq!(response["error"]["code"], -32001);
    assert!(!token_equals(TOKEN, ""));
    assert!(!token_equals("", ""));
}

#[test]
#[serial]
fn modes_limit_methods_and_actions_and_errors_do_not_echo_input() {
    let mut control = FakeControl::default();
    let mut read = signed_in(IpcMode::Read);
    let response = parsed(handle_frame(
        &request(2, "gui.navigate", json!({"page": 1})),
        &mut read,
        &mut control,
    ));
    assert_eq!(response["error"]["code"], -32002);

    let mut safe = signed_in(IpcMode::Control);
    for (params, code) in [
        (json!({"action": "save"}), -32002),
        (json!({"action": "no-such-action"}), -32004),
        (json!({"action": "next", "extra": 1}), -32602),
    ] {
        let response = parsed(handle_frame(
            &request(3, "gui.invoke_action", params),
            &mut safe,
            &mut control,
        ));
        assert_eq!(response["error"]["code"], code);
    }
    let response = handle_frame(
        &request(4, "gui.open", json!({"path": TOKEN})),
        &mut safe,
        &mut control,
    )
    .unwrap();
    assert!(!response.contains(TOKEN), "{response}");
    assert!(control.calls.is_empty());

    handle_frame(
        &request(5, "gui.invoke_action", json!({"action": "next"})),
        &mut safe,
        &mut control,
    );
    assert_eq!(control.calls, ["next"]);
}

#[test]
#[serial]
fn malformed_frames_get_the_standard_codes() {
    let mut session = signed_in(IpcMode::Control);
    for (frame, code) in [
        ("{", -32700),
        ("[]", -32600),
        (r#"{"jsonrpc":"1.0","id":1,"method":"gui.state"}"#, -32600),
        (r#"{"jsonrpc":"2.0","id":1,"method":"gui.none"}"#, -32601),
    ] {
        let response = parsed(handle_frame(
            frame,
            &mut session,
            &mut FakeControl::default(),
        ));
        assert_eq!(response["error"]["code"], code, "{frame}");
    }
    assert!(
        handle_frame(
            r#"{"jsonrpc":"2.0","method":"gui.state"}"#,
            &mut session,
            &mut FakeControl::default()
        )
        .is_none(),
        "a notification gets no answer"
    );
}

#[test]
#[serial]
fn mode_socket_name_and_token_settings_are_checked() {
    assert_eq!(
        requested_mode(Some("read"), Some("full"), None).unwrap(),
        Some(IpcMode::Read)
    );
    assert_eq!(requested_mode(None, Some(""), None).unwrap(), None);
    assert!(requested_mode(Some("bad"), None, None).is_err());
    let saved = Some(IpcMode::Full);
    assert_eq!(requested_mode(None, Some(""), saved).unwrap(), saved);
    assert_eq!(
        requested_mode(None, Some("read"), saved).unwrap(),
        Some(IpcMode::Read)
    );
    assert_eq!(requested_mode(Some("off"), None, saved).unwrap(), None);
    assert_eq!(requested_mode(None, Some("off"), saved).unwrap(), None);

    let file = std::env::temp_dir().join(format!("pdfree-agent-mode-{}", std::process::id()));
    // The order of the labels in the panel, spelled out: a swap would grant more
    // than the person picked.
    let labels = r#"model: ["Off", "Read only", "Control", "Full"];"#;
    assert!(include_str!("../../ui/app.slint").contains(labels));
    let modes = [
        None,
        Some(IpcMode::Read),
        Some(IpcMode::Control),
        Some(IpcMode::Full),
    ];
    for (index, mode) in (0..).zip(modes) {
        assert_eq!(mode_from_choice(index), mode);
        save_mode(Some(&file), mode).unwrap();
        assert_eq!(saved_mode(Some(&file)), mode);
        assert_eq!(mode_choice(mode), index);
    }
    for text in ["", "ful", "FULL", "full control"] {
        std::fs::write(&file, text).unwrap();
        assert_eq!(saved_mode(Some(&file)), None, "{text}");
    }
    std::fs::remove_file(&file).unwrap();
    assert_eq!(saved_mode(Some(&file)), None);
    assert!(save_mode(None, saved).is_err());
    assert_eq!(
        socket_name(None, Some("a user/x")).unwrap(),
        "pdfree-agent-auserx"
    );
    assert_eq!(socket_name(None, None).unwrap(), "pdfree-agent-user");
    assert!(socket_name(Some("no spaces allowed"), None).is_err());
    assert!(prepare(IpcMode::Read, None, None, Some("short"), None).is_err());
    assert!(prepare(IpcMode::Read, None, None, None, None).is_err());
}

struct TestDirectory(PathBuf);

impl TestDirectory {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("pdfree-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }
}

impl Drop for TestDirectory {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
#[serial]
fn a_token_file_is_created_once_and_never_overwritten() {
    let directory = TestDirectory::new("agent-token");
    let token = load_or_create_token(Some(&directory.0), None).unwrap();
    assert_eq!(token.len(), 64);
    assert_eq!(
        load_or_create_token(Some(&directory.0), None).unwrap(),
        token
    );
    let path = directory.0.join("agent-token");
    std::fs::write(&path, "sentinel-not-a-token").unwrap();
    let error = load_or_create_token(Some(&directory.0), None).unwrap_err();
    assert!(!error.contains("sentinel"), "{error}");
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        "sentinel-not-a-token"
    );
}

fn connect(name: &str) -> BufReader<Stream> {
    BufReader::new(Stream::connect(name.to_ns_name::<GenericNamespaced>().unwrap()).unwrap())
}

fn send(client: &mut BufReader<Stream>, frame: &str) {
    client.get_mut().write_all(frame.as_bytes()).unwrap();
    client.get_mut().write_all(b"\n").unwrap();
}

/// The next line, or `None` once the server has closed the connection.
fn receive(client: &mut BufReader<Stream>) -> Option<String> {
    let mut line = String::new();
    match client.read_line(&mut line) {
        Ok(0) | Err(_) => None,
        Ok(_) => Some(line),
    }
}

#[test]
#[serial]
fn the_socket_authenticates_dispatches_and_survives_bad_frames() {
    let name = format!("pdfree-test-ipc-{}", std::process::id());
    let (jobs, queue) = channel::<GuiIpcJob>();
    let server = start(
        AgentIpcConfig {
            mode: IpcMode::Control,
            socket_name: name.clone(),
            token: TOKEN.into(),
        },
        jobs,
    )
    .unwrap();

    let mut client = connect(&name);
    send(&mut client, &hello(TOKEN));
    assert!(receive(&mut client).unwrap().contains("\"ok\":true"));
    send(&mut client, &request(2, "gui.state", json!({})));
    let job = queue.recv_timeout(Duration::from_secs(10)).unwrap();
    assert_eq!(job.request.method, IpcMethod::State);
    assert!(job.claim.take());
    job.respond.send("{\"done\":true}".into()).unwrap();
    assert_eq!(receive(&mut client).unwrap(), "{\"done\":true}\n");

    let mut stranger = connect(&name);
    send(&mut stranger, &hello("sentinel-WRONG-token-0123456789"));
    assert_eq!(receive(&mut stranger), None);

    let mut flood = connect(&name);
    // The server may close before everything is written.
    let _ = flood.get_mut().write_all(&vec![b'x'; 70 * 1024]);
    assert_eq!(receive(&mut flood), None);

    // A reply larger than the pipe's buffer still arrives whole.
    let large = "x".repeat(200 * 1024);
    send(&mut client, &request(3, "gui.state", json!({})));
    let job = queue.recv_timeout(Duration::from_secs(10)).unwrap();
    job.respond.send(large.clone()).unwrap();
    assert_eq!(receive(&mut client).unwrap().trim_end(), large);

    let mut next = connect(&name);
    send(&mut next, &hello(TOKEN));
    assert!(receive(&mut next).is_some(), "the server still listens");
    drop(server);
}

struct TestPlatform(Rc<MinimalSoftwareWindow>);

impl Platform for TestPlatform {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, PlatformError> {
        Ok(self.0.clone())
    }
}

struct Window {
    ui: AppWindow,
    state: Rc<RefCell<State>>,
}

impl Window {
    fn open(fixture: &str) -> Self {
        slint::platform::set_platform(Box::new(TestPlatform(MinimalSoftwareWindow::new(
            RepaintBufferType::NewBuffer,
        ))))
        .unwrap();
        let ui = crate::app::new_window().unwrap();
        ui.window().set_size(slint::LogicalSize::new(900., 700.));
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
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/corpus")
            .join(fixture);
        state.borrow_mut().open(&ui, path);
        let window = Self { ui, state };
        window.wait(|ui| ui.get_ready() || ui.get_password_required());
        window
    }

    fn wait(&self, done: impl Fn(&AppWindow) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(20);
        while !done(&self.ui) {
            slint::platform::update_timers_and_animations();
            self.state.borrow_mut().tick(&self.ui);
            assert!(Instant::now() < deadline, "{}", self.ui.get_status());
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// Queue one request and run it as the timer would.
    fn run(&self, mode: IpcMode, method: IpcMethod) -> Value {
        let (queue, receiver) = channel();
        let response = queue_job(&queue, mode, method);
        drain_ipc_jobs(&self.ui, &self.state, &receiver);
        serde_json::from_str(&response.try_recv().expect("a response")).unwrap()
    }
}

fn queue_job(
    queue: &std::sync::mpsc::Sender<GuiIpcJob>,
    mode: IpcMode,
    method: IpcMethod,
) -> Receiver<String> {
    let (respond, response) = channel();
    queue
        .send(GuiIpcJob {
            request: ValidatedRequest {
                id: Some(json!(1)),
                mode,
                method,
            },
            respond,
            claim: JobClaim::default(),
        })
        .unwrap();
    response
}

#[test]
#[serial]
fn ipc_state_navigation_and_search_use_the_live_window() {
    let window = Window::open("navigation.pdf");
    let state = window.run(IpcMode::Read, IpcMethod::State);
    assert_eq!(state["result"]["ready"], true);
    assert_eq!(state["result"]["current_page_number"], 1);
    for absent in [
        "password",
        "note_text",
        "form_value",
        "search_query",
        "page_text",
    ] {
        assert!(state["result"].get(absent).is_none(), "{absent}");
    }
    let moved = window.run(IpcMode::Control, IpcMethod::Navigate(2));
    assert_eq!(moved["result"]["accepted"], true);
    window.wait(|ui| ui.get_current_page_number() == 2);
    let beyond = window.run(IpcMode::Control, IpcMethod::Navigate(10_000));
    assert_eq!(beyond["error"]["code"], -32602);
    window.run(IpcMode::Control, IpcMethod::Search("PDFree".into()));
    assert!(window.ui.get_search_visible());
    assert_eq!(window.ui.get_search_query(), "PDFree");
    assert_eq!(snapshot(&window.ui).current_page_number, 2);
}

#[test]
#[serial]
fn password_cancel_is_refused_when_no_password_is_asked_for() {
    let window = Window::open("blank.pdf");
    let refused = window.run(IpcMode::Full, IpcMethod::InvokeAction("password-cancel"));
    assert_eq!(refused["error"]["code"], -32003);
    assert!(window.ui.get_ready(), "the document must stay open");

    // A client that left must not stop the requests behind it.
    let (queue, receiver) = channel();
    drop(queue_job(&queue, IpcMode::Control, IpcMethod::State));
    let next = queue_job(&queue, IpcMode::Control, IpcMethod::State);
    drain_ipc_jobs(&window.ui, &window.state, &receiver);
    assert!(next.try_recv().is_ok());
}

#[test]
#[serial]
fn a_client_that_stops_reading_does_not_hold_a_write() {
    use interprocess::local_socket::{ListenerOptions, traits::Listener as _};
    use std::sync::atomic::AtomicBool;
    let name = format!("pdfree-test-stall-{}", std::process::id());
    let listener = ListenerOptions::new()
        .name(name.as_str().to_ns_name::<GenericNamespaced>().unwrap())
        .create_sync()
        .unwrap();
    let _client = connect(&name);
    let mut stream = listener.accept().unwrap();
    #[cfg(windows)]
    stream.set_nonblocking(true).unwrap();
    #[cfg(unix)]
    stream
        .set_send_timeout(Some(Duration::from_millis(20)))
        .unwrap();
    let stop = AtomicBool::new(false);
    // A spent limit stops even a write that could make progress.
    assert!(!send_line_within(&mut stream, "x", &stop, Duration::ZERO));
    // Nothing is read, so only the limit can end this one.
    let large = "x".repeat(4 * 1024 * 1024);
    let limit = Duration::from_millis(200);
    assert!(!send_line_within(&mut stream, &large, &stop, limit));
}
