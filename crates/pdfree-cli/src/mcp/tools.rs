//! Tool definitions and the one path that runs them.

use super::config::{Gate, McpPolicy};
use super::sessions::McpSessions;
use pdfree_automation::{AutoError, AutomationSession};
use rmcp::handler::server::common::{schema_for_input, schema_for_output};
use rmcp::model::{JsonObject, Tool, ToolAnnotations};
use schemars::JsonSchema;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

/// What a tool does to files and documents, for its annotations.
#[derive(Clone, Copy)]
pub enum Effect {
    /// Changes nothing.
    Reads,
    /// Changes what is open, or creates files. Nothing on disk is replaced.
    Adds,
    /// Replaces document content or a file.
    Replaces,
    /// Deletes files outright. Deleting twice changes nothing the second
    /// time, so the effect is idempotent.
    Deletes,
}

type Run = Box<dyn Fn(&Call, JsonObject) -> Result<Value, AutoError> + Send + Sync>;

pub struct ToolSpec {
    pub tool: Tool,
    pub gate: Gate,
    /// Whether a client that supports tasks gets one for this tool.
    pub task: bool,
    run: Run,
}

impl ToolSpec {
    /// A tool available in every mode that changes nothing; the methods below
    /// say otherwise.
    pub fn new<I, O>(
        name: &'static str,
        description: &'static str,
        handler: fn(&Call, I) -> Result<O, AutoError>,
    ) -> Self
    where
        I: DeserializeOwned + JsonSchema + 'static,
        O: Serialize + JsonSchema + 'static,
    {
        let mut input = schema_for_input::<I>().expect("tool inputs are object structs");
        // Some clients refuse an object schema that leaves this out.
        Arc::make_mut(&mut input)
            .entry("properties")
            .or_insert_with(|| Value::Object(JsonObject::new()));
        let schema = Arc::clone(&input);
        Self {
            tool: Tool::new(name, description, input)
                .with_raw_output_schema(schema_for_output::<O>()),
            gate: Gate::Always,
            task: false,
            run: Box::new(move |call, arguments| {
                let result = handler(call, parse(&schema, arguments)?)?;
                serde_json::to_value(result).map_err(|_| {
                    AutoError::engine("the tool result could not be represented as JSON")
                })
            }),
        }
        .effect(Effect::Reads)
    }

    pub fn gate(mut self, gate: Gate) -> Self {
        self.gate = gate;
        self
    }

    pub fn effect(mut self, effect: Effect) -> Self {
        let annotations = ToolAnnotations::new().open_world(false);
        self.tool.annotations = Some(match effect {
            Effect::Reads => annotations.read_only(true).idempotent(true),
            Effect::Adds => annotations
                .read_only(false)
                .destructive(false)
                .idempotent(false),
            Effect::Replaces => annotations
                .read_only(false)
                .destructive(true)
                .idempotent(false),
            Effect::Deletes => annotations
                .read_only(false)
                .destructive(true)
                .idempotent(true),
        });
        self
    }

    pub fn with_task(mut self) -> Self {
        self.task = true;
        self
    }
}

/// Every tool this server has, whatever the policy.
pub fn all_tools() -> Vec<ToolSpec> {
    let mut tools = vec![super::discovery::capabilities_tool()];
    tools.extend(super::tools_read::tools());
    tools.extend(super::tools_write::tools());
    tools.extend(super::tools_advanced::tools());
    tools
}

/// Read a tool's arguments. serde quotes the values it rejects, and those can
/// be document text or a misplaced password, so messages only use names from
/// the schema.
fn parse<I: DeserializeOwned>(schema: &JsonObject, arguments: JsonObject) -> Result<I, AutoError> {
    let accepted: Vec<&str> = schema
        .get("properties")
        .and_then(Value::as_object)
        .into_iter()
        .flat_map(|properties| properties.keys().map(String::as_str))
        .collect();
    if !arguments
        .keys()
        .all(|name| accepted.contains(&name.as_str()))
    {
        return Err(AutoError::invalid_input(if accepted.is_empty() {
            "this tool takes no arguments".to_owned()
        } else {
            format!(
                "unknown argument; this tool accepts: {}",
                accepted.join(", ")
            )
        }));
    }
    serde_json::from_value(Value::Object(arguments)).map_err(|error| {
        let error = error.to_string();
        AutoError::invalid_input(if error.starts_with("missing field `") {
            error
        } else {
            "an argument has the wrong type; see the tool's input schema".to_owned()
        })
    })
}

/// Everything the tools of one server share.
pub struct Shared {
    pub policy: McpPolicy,
    pub sessions: McpSessions,
    /// The tools the policy allows.
    pub tools: Vec<Arc<ToolSpec>>,
}

impl Shared {
    pub fn new(policy: McpPolicy) -> Self {
        Self {
            sessions: McpSessions::new(policy.max_docs),
            tools: all_tools()
                .into_iter()
                .filter(|spec| policy.allows(spec.gate))
                .map(Arc::new)
                .collect(),
            policy,
        }
    }

    pub fn tool(&self, name: &str) -> Option<&Arc<ToolSpec>> {
        self.tools.iter().find(|spec| spec.tool.name == name)
    }
}

/// One tool call, as its handler sees it.
pub struct Call {
    pub shared: Arc<Shared>,
    cancellation: Arc<Cancellation>,
}

impl Call {
    /// The document behind a handle. Cancelling the call now cancels it too.
    pub fn session(&self, handle: &str) -> Result<AutomationSession, AutoError> {
        let session = self.shared.sessions.get(handle)?;
        self.works_on(handle, &session);
        Ok(session)
    }

    pub fn works_on(&self, handle: &str, session: &AutomationSession) {
        let mut state = self.cancellation.lock();
        state.document = Some((handle.to_owned(), session.clone()));
        if state.requested {
            session.cancel();
        }
    }
}

/// Runs on the worker thread, because releasing an engine waits for it.
impl Drop for Call {
    fn drop(&mut self) {
        let document = self.cancellation.lock().document.take();
        if let Some((handle, session)) = document
            && session.is_cancelled()
        {
            self.shared.sessions.retire(&handle);
        }
    }
}

/// Links a cancel request from the client to the document the call works on.
#[derive(Default)]
struct Cancellation(Mutex<CancellationState>);

#[derive(Default)]
struct CancellationState {
    requested: bool,
    document: Option<(String, AutomationSession)>,
}

impl Cancellation {
    fn cancel(&self) {
        let mut state = self.lock();
        state.requested = true;
        if let Some((_, session)) = &state.document {
            session.cancel();
        }
    }

    fn lock(&self) -> MutexGuard<'_, CancellationState> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Cancels the work of a call whose future is dropped before it finishes. After
/// it finishes there is no document left to cancel.
struct CancelOnDrop(Arc<Cancellation>);

impl Drop for CancelOnDrop {
    fn drop(&mut self) {
        self.0.cancel();
    }
}

/// Run a tool on a blocking thread. Cancelling is cooperative: the document is
/// told to stop, and the outcome is whatever the tool then returns. A file that
/// was already published is therefore still reported.
pub async fn execute(
    shared: Arc<Shared>,
    spec: Arc<ToolSpec>,
    arguments: JsonObject,
    cancelled: impl Future<Output = ()>,
) -> Result<Value, AutoError> {
    let cancellation = Arc::new(Cancellation::default());
    let guard = CancelOnDrop(Arc::clone(&cancellation));
    let mut work = tokio::task::spawn_blocking(move || {
        let call = Call {
            shared,
            cancellation,
        };
        (spec.run)(&call, arguments)
    });
    let finished = tokio::select! {
        finished = &mut work => finished,
        () = cancelled => {
            guard.0.cancel();
            work.await
        }
    };
    finished.unwrap_or_else(|_| Err(AutoError::engine("the tool failed unexpectedly")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mcp::types::{CloseResult, NoInput, OpenInput};

    #[test]
    fn no_tool_accepts_a_password_value() {
        for spec in all_tools() {
            let properties = spec.tool.input_schema["properties"].as_object().unwrap();
            for name in properties.keys() {
                assert!(
                    !name.contains("password") || name.ends_with("_env"),
                    "{} takes a secret through {name}",
                    spec.tool.name
                );
            }
        }
    }

    #[test]
    fn task_tools_are_exactly_the_documented_set() {
        let mut names: Vec<_> = all_tools()
            .into_iter()
            .filter(|spec| spec.task)
            .map(|spec| spec.tool.name)
            .collect();
        names.sort_unstable();
        assert_eq!(
            names,
            [
                "pdfree_annotations",
                "pdfree_apply_ops",
                "pdfree_detect_forms",
                "pdfree_extract",
                "pdfree_forms",
                "pdfree_links",
                "pdfree_print",
                "pdfree_render_page",
                "pdfree_save_as",
                "pdfree_search",
                "pdfree_sign",
                "pdfree_split",
                "pdfree_text",
            ]
        );
    }

    /// A cancel can arrive just after a file was published. The caller must
    /// still learn that the file exists.
    #[test]
    fn a_result_that_beats_cancellation_is_still_reported() {
        fn publishes_after_cancel(call: &Call, _: NoInput) -> Result<CloseResult, AutoError> {
            while !call.cancellation.lock().requested {
                std::thread::yield_now();
            }
            Ok(CloseResult {
                document: "published".to_owned(),
                closed: true,
            })
        }
        let policy = McpPolicy {
            read_only: false,
            allow_in_place_save: false,
            allow_rename: false,
            allow_signing: false,
            allow_print: false,
            max_docs: 1,
            timeout_ms: 1_000,
        };
        let spec = ToolSpec::new("publish", "test", publishes_after_cancel);
        let result = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap()
            .block_on(execute(
                Arc::new(Shared::new(policy)),
                Arc::new(spec),
                JsonObject::new(),
                std::future::ready(()),
            ));
        let Ok(result) = result else {
            panic!("the published result was lost");
        };
        assert_eq!(result["document"], "published");
    }

    #[test]
    fn argument_errors_never_quote_what_was_sent() {
        let schema = schema_for_input::<OpenInput>().unwrap();
        for arguments in [
            serde_json::json!({"path": "a.pdf", "password": "sentinel-open-password"}),
            serde_json::json!({"path": ["sentinel-open-password"]}),
            serde_json::json!({"password_env": "sentinel-open-password"}),
        ] {
            let Value::Object(arguments) = arguments else {
                unreachable!()
            };
            let Err(error) = parse::<OpenInput>(&schema, arguments) else {
                panic!("invalid arguments were accepted");
            };
            assert_eq!(error.code, "invalid_input");
            assert!(!error.message.contains("sentinel"), "{}", error.message);
        }
    }
}
