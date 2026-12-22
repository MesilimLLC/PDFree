//! The socket itself. One thread accepts, and each connection gets a thread
//! that reads a line, checks it, and waits for the window's answer.

use super::{
    config::AgentIpcConfig,
    protocol::{
        FrameDecision, IpcSession, MAX_FRAME_BYTES, ValidatedRequest, invalid_utf8,
        oversized_frame, validate_frame, window_did_not_respond,
    },
};
use interprocess::local_socket::{
    GenericNamespaced, Listener, ListenerNonblockingMode, ListenerOptions, Stream, prelude::*,
};
use serde_json::Value;
use std::{
    io::{Read, Write},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU8, AtomicUsize, Ordering},
        mpsc::{Receiver, RecvTimeoutError, Sender, channel},
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};

/// Connections served at once. More are closed as they arrive.
const MAX_CONNECTIONS: usize = 8;
/// How often waiting threads look at the stop flag.
const WRITE_TIMEOUT: Duration = Duration::from_secs(10);
const WRITE_POLL: Duration = Duration::from_millis(2);
/// The buffer size `interprocess` asks Windows for.
const WRITE_CHUNK: usize = 512;
const POLL: Duration = Duration::from_millis(20);
/// Time a new connection has to authenticate.
const HELLO_TIMEOUT: Duration = Duration::from_secs(10);
/// Time the window has to take up a request.
const WINDOW_TIMEOUT: Duration = Duration::from_secs(30);

const WAITING: u8 = 0;
const TAKEN: u8 = 1;
const ABANDONED: u8 = 2;

/// Settles who owns a queued request: the window that is about to run it, or
/// the connection that stopped waiting. Exactly one of them gets it, so a
/// request reported as not run never runs later.
#[derive(Clone, Default)]
pub struct JobClaim(Arc<AtomicU8>);

impl JobClaim {
    fn claim(&self, state: u8) -> bool {
        self.0
            .compare_exchange(WAITING, state, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
    }

    /// The window is about to run the request.
    pub fn take(&self) -> bool {
        self.claim(TAKEN)
    }

    /// The connection gave up on it.
    pub fn abandon(&self) -> bool {
        self.claim(ABANDONED)
    }
}

/// A checked request on its way to the UI thread.
pub struct GuiIpcJob {
    pub request: ValidatedRequest,
    pub respond: Sender<String>,
    pub claim: JobClaim,
}

/// Dropping this stops accepting and ends the open connections.
pub struct AgentIpcServer {
    stop: Arc<AtomicBool>,
    accept: Option<JoinHandle<()>>,
}

impl Drop for AgentIpcServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(accept) = self.accept.take() {
            let _ = accept.join();
        }
    }
}

/// Listen on the configured name and send accepted requests to `jobs`.
pub fn start(config: AgentIpcConfig, jobs: Sender<GuiIpcJob>) -> Result<AgentIpcServer, String> {
    let listener = listen(&config.socket_name)
        .map_err(|error| format!("Could not open the agent socket ({}).", error.kind()))?;
    let stop = Arc::new(AtomicBool::new(false));
    let thread_stop = stop.clone();
    let accept = std::thread::Builder::new()
        .name("pdfree-agent-ipc".into())
        .spawn(move || accept_loop(&listener, &Arc::new(config), &jobs, &thread_stop))
        .map_err(|error| format!("Could not start the agent socket ({}).", error.kind()))?;
    Ok(AgentIpcServer {
        stop,
        accept: Some(accept),
    })
}

fn listen(name: &str) -> std::io::Result<Listener> {
    let options = || -> std::io::Result<ListenerOptions<'_>> {
        Ok(ListenerOptions::new()
            .name(name.to_ns_name::<GenericNamespaced>()?)
            .nonblocking(ListenerNonblockingMode::Accept))
    };
    #[cfg(unix)]
    {
        use interprocess::os::unix::local_socket::ListenerOptionsExt;
        match options()?.mode(0o600).create_sync() {
            // Some systems cannot set a mode on a socket. The token still
            // protects it there. Any other failure is a real one.
            Err(error) if error.kind() == std::io::ErrorKind::Unsupported => {}
            result => return result,
        }
    }
    options()?.create_sync()
}

struct Slot(Arc<AtomicUsize>);

impl Slot {
    fn take(open: &Arc<AtomicUsize>) -> Option<Self> {
        if open.fetch_add(1, Ordering::AcqRel) < MAX_CONNECTIONS {
            Some(Self(open.clone()))
        } else {
            open.fetch_sub(1, Ordering::AcqRel);
            None
        }
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

fn accept_loop(
    listener: &Listener,
    config: &Arc<AgentIpcConfig>,
    jobs: &Sender<GuiIpcJob>,
    stop: &Arc<AtomicBool>,
) {
    let open = Arc::new(AtomicUsize::new(0));
    while !stop.load(Ordering::Acquire) {
        // Nobody is waiting, or a client left before it was accepted.
        let Ok(stream) = listener.accept() else {
            std::thread::sleep(POLL);
            continue;
        };
        let Some(slot) = Slot::take(&open) else {
            continue;
        };
        let (config, jobs, stop) = (config.clone(), jobs.clone(), stop.clone());
        let _ = std::thread::Builder::new()
            .name("pdfree-agent-client".into())
            .spawn(move || {
                let _slot = slot;
                serve(stream, &config, &jobs, &stop);
            });
    }
}

fn serve(mut stream: Stream, config: &AgentIpcConfig, jobs: &Sender<GuiIpcJob>, stop: &AtomicBool) {
    if prepare_stream(&stream).is_err() {
        return;
    }
    let connected = Instant::now();
    let mut session = IpcSession::new(config.mode, &config.token);
    let mut pending = Vec::new();
    let mut chunk = [0u8; 4096];
    loop {
        while let Some(end) = pending.iter().position(|byte| *byte == b'\n') {
            let line: Vec<u8> = pending.drain(..=end).collect();
            let line = &line[..end];
            let line = line.strip_suffix(b"\r").unwrap_or(line);
            if !answer(&mut stream, line, &mut session, jobs, stop) {
                return;
            }
        }
        if pending.len() > MAX_FRAME_BYTES + usize::from(pending.ends_with(b"\r")) {
            refuse_frame(&mut stream, &session, &oversized_frame(), stop);
            return;
        }
        if stop.load(Ordering::Acquire)
            || (!session.authenticated() && connected.elapsed() >= HELLO_TIMEOUT)
        {
            return;
        }
        match read_some(&mut stream, &mut chunk) {
            Ok(Some(0)) | Err(_) => return,
            Ok(Some(count)) => pending.extend_from_slice(&chunk[..count]),
            Ok(None) => {}
        }
    }
}

/// Handle one line. Returns false when the connection should end.
fn answer(
    stream: &mut Stream,
    line: &[u8],
    session: &mut IpcSession,
    jobs: &Sender<GuiIpcJob>,
    stop: &AtomicBool,
) -> bool {
    if line.len() > MAX_FRAME_BYTES {
        refuse_frame(stream, session, &oversized_frame(), stop);
        return false;
    }
    let Ok(line) = std::str::from_utf8(line) else {
        refuse_frame(stream, session, &invalid_utf8(), stop);
        return false;
    };
    match validate_frame(line, session) {
        FrameDecision::Respond(response) => send_line(stream, &response, stop),
        FrameDecision::RespondAndClose(response) => {
            send_line(stream, &response, stop);
            false
        }
        FrameDecision::Close => false,
        FrameDecision::Ignore => true,
        FrameDecision::Dispatch(request) => {
            let id = request.id.clone();
            let (respond, response) = channel();
            let claim = JobClaim::default();
            let job = GuiIpcJob {
                request,
                respond,
                claim: claim.clone(),
            };
            if jobs.send(job).is_err() {
                return false;
            }
            match wait_for_window(&response, &claim, id.as_ref(), stop) {
                Answer::Send(response) => send_line(stream, &response, stop),
                Answer::Nothing => true,
                Answer::Stop => false,
            }
        }
    }
}

enum Answer {
    Send(String),
    Nothing,
    Stop,
}

fn wait_for_window(
    response: &Receiver<String>,
    claim: &JobClaim,
    id: Option<&Value>,
    stop: &AtomicBool,
) -> Answer {
    let queued = Instant::now();
    loop {
        match response.recv_timeout(POLL) {
            Ok(response) => return Answer::Send(response),
            // A notification: the window ran it and had nothing to say.
            Err(RecvTimeoutError::Disconnected) => return Answer::Nothing,
            Err(RecvTimeoutError::Timeout) => {}
        }
        if stop.load(Ordering::Acquire) {
            claim.abandon();
            return Answer::Stop;
        }
        // If the window has already started, its real answer is on the way.
        if queued.elapsed() >= WINDOW_TIMEOUT && claim.abandon() {
            return id.map_or(Answer::Nothing, |id| {
                Answer::Send(window_did_not_respond(id))
            });
        }
    }
}

/// Explain a bad frame to a client that proved itself. Others are just closed.
fn refuse_frame(stream: &mut Stream, session: &IpcSession, response: &str, stop: &AtomicBool) {
    if session.authenticated() {
        send_line(stream, response, stop);
    }
}

/// Send one line. A client that stops reading must not keep its thread and its
/// connection slot, so this gives up after a while or when the server stops.
fn send_line(stream: &mut Stream, response: &str, stop: &AtomicBool) -> bool {
    send_line_within(stream, response, stop, WRITE_TIMEOUT)
}

/// `send_line` with the time limit given, so tests need not wait for the real one.
pub(super) fn send_line_within(
    stream: &mut Stream,
    response: &str,
    stop: &AtomicBool,
    limit: Duration,
) -> bool {
    let mut line = Vec::with_capacity(response.len() + 1);
    line.extend_from_slice(response.as_bytes());
    line.push(b'\n');
    let started = Instant::now();
    let mut rest = line.as_slice();
    // Checked before every write: a client that takes a little at a time must
    // not stretch the limit.
    while !rest.is_empty() && !stop.load(Ordering::Acquire) && started.elapsed() < limit {
        // Windows takes nothing from a non-blocking write that does not fit,
        // so offer no more than the pipe's buffer holds.
        match stream.write(&rest[..rest.len().min(WRITE_CHUNK)]) {
            Ok(0) => std::thread::sleep(WRITE_POLL),
            Ok(count) => rest = &rest[count..],
            Err(error) if retry(&error) => {}
            Err(_) => break,
        }
    }
    if rest.is_empty() {
        true
    } else {
        discard_unsent(stream);
        false
    }
}

fn retry(error: &std::io::Error) -> bool {
    use std::io::ErrorKind::{Interrupted, TimedOut, WouldBlock};
    matches!(error.kind(), WouldBlock | TimedOut | Interrupted)
}

/// Closing a pipe with unread data normally waits in the background for the
/// client to read it. This client has had its chance.
#[cfg(windows)]
fn discard_unsent(stream: &Stream) {
    let Stream::NamedPipe(pipe) = stream;
    pipe.inner().assume_flushed();
}

#[cfg(unix)]
fn discard_unsent(_: &Stream) {}

#[cfg(unix)]
fn prepare_stream(stream: &Stream) -> std::io::Result<()> {
    stream.set_recv_timeout(Some(POLL))?;
    stream.set_send_timeout(Some(POLL))
}

/// Read what has arrived. `None` means nothing has yet, and 0 means the client
/// closed the connection.
#[cfg(unix)]
fn read_some(stream: &mut Stream, buffer: &mut [u8]) -> std::io::Result<Option<usize>> {
    use std::io::ErrorKind::{Interrupted, TimedOut, WouldBlock};
    match stream.read(buffer) {
        Ok(count) => Ok(Some(count)),
        Err(error) if matches!(error.kind(), WouldBlock | TimedOut | Interrupted) => Ok(None),
        Err(error) => Err(error),
    }
}

/// Named pipes have no timeouts. Non-blocking mode is what lets a write give up.
#[cfg(windows)]
fn prepare_stream(stream: &Stream) -> std::io::Result<()> {
    stream.set_nonblocking(true)
}

/// Read what has arrived. `None` means nothing has yet, and 0 means the client
/// closed the connection. Named pipes have no read timeout, so look first and
/// read only when that cannot block.
#[cfg(windows)]
fn read_some(stream: &mut Stream, buffer: &mut [u8]) -> std::io::Result<Option<usize>> {
    use std::os::windows::io::{AsHandle, AsRawHandle};
    use windows_sys::Win32::System::Pipes::PeekNamedPipe;
    let Stream::NamedPipe(pipe) = &*stream;
    let mut available = 0u32;
    // The handle is borrowed from the open stream, and every pointer except the
    // byte count is null, which the function allows.
    let ok = unsafe {
        PeekNamedPipe(
            pipe.as_handle().as_raw_handle(),
            std::ptr::null_mut(),
            0,
            std::ptr::null_mut(),
            &mut available,
            std::ptr::null_mut(),
        )
    };
    if ok == 0 {
        // The client is gone.
        return Ok(Some(0));
    }
    if available == 0 {
        std::thread::sleep(POLL);
        return Ok(None);
    }
    stream.read(buffer).map(Some)
}
