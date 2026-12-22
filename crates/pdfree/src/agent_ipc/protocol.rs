//! JSON-RPC 2.0 over newline-delimited frames. Checking a frame and running it
//! are separate steps: socket threads check, the UI thread runs.

use super::{
    actions::{action_allowed, action_catalog, action_spec},
    auth::token_equals,
    state::GuiStateSnapshot,
};
use serde_json::{Map, Value, json};
use std::path::PathBuf;

pub const PROTOCOL_VERSION: &str = "1";
/// Longest request line, without its line break.
pub const MAX_FRAME_BYTES: usize = 64 * 1024;
/// The limit the find bar itself has.
const MAX_QUERY_BYTES: usize = 512;

const PARSE_ERROR: i32 = -32700;
const INVALID_REQUEST: i32 = -32600;
const METHOD_NOT_FOUND: i32 = -32601;
const INVALID_PARAMS: i32 = -32602;
const UNAUTHORIZED: i32 = -32001;
const FORBIDDEN: i32 = -32002;
const UNAVAILABLE: i32 = -32003;
const REJECTED: i32 = -32004;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum IpcMode {
    Read,
    Control,
    Full,
}

impl IpcMode {
    pub fn name(self) -> &'static str {
        match self {
            Self::Read => "read",
            Self::Control => "control",
            Self::Full => "full",
        }
    }

    /// Whether an action from the catalog may run in this mode.
    pub fn allows_action(self, action: &str) -> bool {
        self != Self::Read && action_allowed(action, self == Self::Full)
    }
}

pub fn parse_mode(value: &str) -> Result<IpcMode, String> {
    match value {
        "read" => Ok(IpcMode::Read),
        "control" => Ok(IpcMode::Control),
        "full" => Ok(IpcMode::Full),
        _ => Err("The agent IPC mode must be read, control or full.".into()),
    }
}

/// The window's choice list uses this order, with "off" first.
const CHOICES: [Option<IpcMode>; 4] = [
    None,
    Some(IpcMode::Read),
    Some(IpcMode::Control),
    Some(IpcMode::Full),
];

pub fn mode_from_choice(index: i32) -> Option<IpcMode> {
    usize::try_from(index)
        .ok()
        .and_then(|index| CHOICES.get(index).copied())
        .flatten()
}

pub fn mode_choice(mode: Option<IpcMode>) -> i32 {
    CHOICES
        .iter()
        .position(|choice| *choice == mode)
        .map_or(0, |index| index as i32)
}

/// An accepted call with its checked parameters.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum IpcMethod {
    State,
    Open(PathBuf),
    /// 1-based page.
    Navigate(usize),
    Search(String),
    InvokeAction(&'static str),
}

/// Every method, and whether `read` mode has it.
const METHODS: &[(&str, bool)] = &[
    ("system.hello", true),
    ("gui.capabilities", true),
    ("gui.state", true),
    ("gui.open", false),
    ("gui.navigate", false),
    ("gui.search", false),
    ("gui.invoke_action", false),
];

/// A call that passed authentication, the mode check and validation.
#[derive(Clone, Debug)]
pub struct ValidatedRequest {
    /// `None` for a notification, which gets no answer.
    pub id: Option<Value>,
    pub mode: IpcMode,
    pub method: IpcMethod,
}

pub enum FrameDecision {
    Respond(String),
    RespondAndClose(String),
    Close,
    Ignore,
    Dispatch(ValidatedRequest),
}

/// One connection's authentication state. It has no `Debug` output, because it
/// holds the token.
pub struct IpcSession {
    mode: IpcMode,
    token: String,
    authenticated: bool,
}

impl IpcSession {
    pub fn new(mode: IpcMode, token: &str) -> Self {
        Self {
            mode,
            token: token.into(),
            authenticated: false,
        }
    }

    pub fn authenticated(&self) -> bool {
        self.authenticated
    }
}

/// Why the window did not run a request.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum GuiError {
    /// The window cannot do this right now.
    Unavailable(&'static str),
    /// A parameter does not fit the open document.
    Invalid(String),
}

pub trait GuiControl {
    fn snapshot(&mut self) -> GuiStateSnapshot;
    fn open(&mut self, path: PathBuf) -> Result<(), GuiError>;
    fn navigate(&mut self, page_1_based: usize) -> Result<(), GuiError>;
    fn search(&mut self, query: String) -> Result<(), GuiError>;
    fn invoke_action(&mut self, action: &str) -> Result<(), GuiError>;
}

fn success(id: &Value, result: Value) -> String {
    json!({"jsonrpc": "2.0", "id": id, "result": result}).to_string()
}

/// Messages are fixed text. Echoing the request could repeat a token that was
/// sent in the wrong place.
fn failure(id: &Value, code: i32, message: &str) -> String {
    json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}}).to_string()
}

/// Answer for a frame that is too long to read.
pub fn oversized_frame() -> String {
    failure(
        &Value::Null,
        INVALID_REQUEST,
        "The request is longer than 64 KiB.",
    )
}

pub fn invalid_utf8() -> String {
    failure(&Value::Null, PARSE_ERROR, "The request is not valid UTF-8.")
}

/// Answer for a request the window did not take up in time. It did not run.
pub fn window_did_not_respond(id: &Value) -> String {
    failure(
        id,
        UNAVAILABLE,
        "The window did not respond in time. The request was not run.",
    )
}

/// Check one frame. This never touches the window.
pub fn validate_frame(frame: &str, session: &mut IpcSession) -> FrameDecision {
    match check_frame(frame, session) {
        Ok(decision) => decision,
        // Before authentication a mistake ends the connection.
        Err(Refusal { id, code, message }) => match id {
            Some(id) if session.authenticated => {
                FrameDecision::Respond(failure(&id, code, message))
            }
            Some(id) => FrameDecision::RespondAndClose(failure(&id, code, message)),
            None if session.authenticated => FrameDecision::Ignore,
            None => FrameDecision::Close,
        },
    }
}

struct Refusal {
    /// `None` for a notification.
    id: Option<Value>,
    code: i32,
    message: &'static str,
}

fn check_frame(frame: &str, session: &mut IpcSession) -> Result<FrameDecision, Refusal> {
    let anonymous = |code, message| Refusal {
        id: Some(Value::Null),
        code,
        message,
    };
    let frame: Value = serde_json::from_str(frame)
        .map_err(|_| anonymous(PARSE_ERROR, "The request is not valid JSON."))?;
    let Value::Object(mut frame) = frame else {
        return Err(anonymous(
            INVALID_REQUEST,
            "A request must be one JSON object. Batches are not supported.",
        ));
    };
    let id = frame.remove("id");
    if matches!(
        id,
        Some(Value::Bool(_) | Value::Array(_) | Value::Object(_))
    ) {
        return Err(anonymous(
            INVALID_REQUEST,
            "The request id must be a string, a number or null.",
        ));
    }
    if frame.get("jsonrpc").and_then(Value::as_str) != Some("2.0") {
        return Err(Refusal {
            id: Some(id.unwrap_or(Value::Null)),
            code: INVALID_REQUEST,
            message: "The jsonrpc member must be \"2.0\".",
        });
    }
    let Some(Value::String(method)) = frame.remove("method") else {
        return Err(Refusal {
            id: Some(id.unwrap_or(Value::Null)),
            code: INVALID_REQUEST,
            message: "The method member must be a string.",
        });
    };
    let refuse = |code, message| Refusal {
        id: id.clone(),
        code,
        message,
    };
    let params = match frame.remove("params") {
        None => Map::new(),
        Some(Value::Object(params)) => params,
        Some(_) => return Err(refuse(INVALID_PARAMS, "The params must be a JSON object.")),
    };
    if method == "system.hello" {
        return hello(id.as_ref(), &params, session);
    }
    if !session.authenticated {
        return Err(refuse(UNAUTHORIZED, "Send system.hello first."));
    }
    let Some((_, readable)) = METHODS.iter().find(|(name, _)| *name == method) else {
        return Err(refuse(METHOD_NOT_FOUND, "There is no such method."));
    };
    if !readable && session.mode == IpcMode::Read {
        return Err(refuse(FORBIDDEN, "This mode only allows reading."));
    }
    let mut params = Params(params);
    let invalid = |message| refuse(INVALID_PARAMS, message);
    let call = match method.as_str() {
        "gui.capabilities" => {
            params.finish().map_err(invalid)?;
            return Ok(id.as_ref().map_or(FrameDecision::Ignore, |id| {
                FrameDecision::Respond(success(id, capabilities(session.mode)))
            }));
        }
        "gui.state" => {
            params.finish().map_err(invalid)?;
            IpcMethod::State
        }
        "gui.open" => params.path().map_err(invalid)?,
        "gui.navigate" => params.page().map_err(invalid)?,
        "gui.search" => params.query().map_err(invalid)?,
        _ => {
            let name = params.action().map_err(invalid)?;
            let Some(action) = action_spec(&name) else {
                return Err(refuse(REJECTED, "There is no such action."));
            };
            if !session.mode.allows_action(action.name) {
                return Err(refuse(FORBIDDEN, "This action needs full mode."));
            }
            IpcMethod::InvokeAction(action.name)
        }
    };
    Ok(FrameDecision::Dispatch(ValidatedRequest {
        id,
        mode: session.mode,
        method: call,
    }))
}

fn hello(
    id: Option<&Value>,
    params: &Map<String, Value>,
    session: &mut IpcSession,
) -> Result<FrameDecision, Refusal> {
    let known = params
        .get("token")
        .and_then(Value::as_str)
        .is_some_and(|token| token_equals(&session.token, token));
    // A wrong token gets no answer at all, only a closed connection.
    let (Some(id), true) = (id, known) else {
        session.authenticated = false;
        return Ok(FrameDecision::Close);
    };
    let refuse = |message| Refusal {
        id: Some(id.clone()),
        code: INVALID_PARAMS,
        message,
    };
    if params.get("protocol_version").and_then(Value::as_str) != Some(PROTOCOL_VERSION) {
        return Err(refuse("The protocol_version must be \"1\"."));
    }
    if params
        .keys()
        .any(|key| !matches!(key.as_str(), "token" | "protocol_version"))
    {
        return Err(refuse("The params have an unknown member."));
    }
    session.authenticated = true;
    Ok(FrameDecision::Respond(success(
        id,
        json!({
            "ok": true,
            "protocol_version": PROTOCOL_VERSION,
            "mode": session.mode.name(),
            "server": {"name": "pdfree", "version": env!("CARGO_PKG_VERSION")},
        }),
    )))
}

fn capabilities(mode: IpcMode) -> Value {
    let methods: Vec<_> = METHODS
        .iter()
        .filter(|(_, readable)| *readable || mode != IpcMode::Read)
        .map(|(name, _)| *name)
        .collect();
    let actions: Vec<_> = action_catalog()
        .iter()
        .filter(|action| mode.allows_action(action.name))
        .map(|action| {
            json!({
                "name": action.name,
                "risk": action.risk.name(),
                "summary": action.summary,
            })
        })
        .collect();
    json!({
        "protocol_version": PROTOCOL_VERSION,
        "mode": mode.name(),
        "server": {"name": "pdfree", "version": env!("CARGO_PKG_VERSION")},
        "methods": methods,
        "actions": actions,
    })
}

/// Parameters not read yet. Leftovers are refused, so a misspelt name is not
/// silently dropped.
struct Params(Map<String, Value>);

impl Params {
    fn finish(&self) -> Result<(), &'static str> {
        if self.0.is_empty() {
            Ok(())
        } else {
            Err("The params have an unknown member.")
        }
    }

    fn text(&mut self, name: &str) -> Option<String> {
        match self.0.remove(name) {
            Some(Value::String(value)) => Some(value),
            _ => None,
        }
    }

    fn path(&mut self) -> Result<IpcMethod, &'static str> {
        let path = self
            .text("path")
            .filter(|path| !path.contains('\0'))
            .map(PathBuf::from)
            .ok_or("The path must be a string.")?;
        self.finish()?;
        if !path.is_absolute() {
            return Err("The path must be absolute.");
        }
        if !path
            .extension()
            .is_some_and(|extension| extension.eq_ignore_ascii_case("pdf"))
        {
            return Err("The path must name a PDF file.");
        }
        // This runs on the connection's own thread, so a slow disk does not
        // hold up the window.
        if !path.is_file() {
            return Err("There is no such file.");
        }
        Ok(IpcMethod::Open(path))
    }

    fn page(&mut self) -> Result<IpcMethod, &'static str> {
        let page = self
            .0
            .remove("page")
            .and_then(|page| page.as_u64())
            .and_then(|page| usize::try_from(page).ok())
            .filter(|page| *page > 0)
            .ok_or("The page must be a whole number from 1.")?;
        self.finish()?;
        Ok(IpcMethod::Navigate(page))
    }

    fn query(&mut self) -> Result<IpcMethod, &'static str> {
        let query = self.text("query").ok_or("The query must be a string.")?;
        self.finish()?;
        if query.len() > MAX_QUERY_BYTES || query.contains('\0') {
            return Err("The query can have at most 512 UTF-8 bytes and no null characters.");
        }
        Ok(IpcMethod::Search(query))
    }

    fn action(&mut self) -> Result<String, &'static str> {
        let action = self.text("action").ok_or("The action must be a string.")?;
        self.finish()?;
        Ok(action)
    }
}

/// Run an accepted request. Only the UI thread calls this.
pub fn execute_request(request: ValidatedRequest, control: &mut dyn GuiControl) -> Option<String> {
    let outcome = match request.method {
        IpcMethod::State => {
            let id = request.id?;
            return Some(success(&id, state_json(control)));
        }
        IpcMethod::Open(path) => control.open(path),
        IpcMethod::Navigate(page) => control.navigate(page),
        IpcMethod::Search(query) => control.search(query),
        IpcMethod::InvokeAction(action) => {
            // The socket thread checked this already. Check again where the
            // action really runs.
            if request.mode.allows_action(action) {
                control.invoke_action(action)
            } else {
                Err(GuiError::Unavailable("This action needs full mode."))
            }
        }
    };
    let id = request.id?;
    Some(match outcome {
        // Accepted, not finished: opening, searching and saving continue in the
        // background, and some actions only ask the person a question.
        Ok(()) => success(&id, json!({"accepted": true, "state": state_json(control)})),
        Err(GuiError::Unavailable(message)) => failure(&id, UNAVAILABLE, message),
        Err(GuiError::Invalid(message)) => failure(&id, INVALID_PARAMS, &message),
    })
}

fn state_json(control: &mut dyn GuiControl) -> Value {
    serde_json::to_value(control.snapshot()).unwrap_or(Value::Null)
}

/// Check and run a frame in one step, for tests without a socket.
#[cfg(test)]
pub fn handle_frame(
    frame: &str,
    session: &mut IpcSession,
    control: &mut dyn GuiControl,
) -> Option<String> {
    match validate_frame(frame, session) {
        FrameDecision::Respond(response) | FrameDecision::RespondAndClose(response) => {
            Some(response)
        }
        FrameDecision::Close | FrameDecision::Ignore => None,
        FrameDecision::Dispatch(request) => execute_request(request, control),
    }
}
