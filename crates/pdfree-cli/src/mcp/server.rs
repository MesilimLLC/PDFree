//! The protocol side: what the server says about itself, and tool dispatch.

use super::config::McpPolicy;
use super::discovery::INSTRUCTIONS;
use super::errors::operation_error;
use super::tools::{Shared, execute};
use super::{prompts, resources, tasks};
use pdfree_automation::AutoError;
use rmcp::model::{
    CallToolRequestParams, CallToolResponse, CallToolResult, CancelTaskParams, CreateTaskResult,
    GetPromptRequestParams, GetPromptResponse, GetTaskParams, GetTaskResult, Implementation,
    ListPromptsResult, ListResourcesResult, ListToolsResult, PaginatedRequestParams,
    ReadResourceRequestParams, ReadResourceResponse, ServerCapabilities, ServerConfig, Tool,
    UpdateTaskParams,
};
use rmcp::service::RequestContext;
use rmcp::task_manager::TaskManager;
use rmcp::{ErrorData, RoleServer, ServerHandler};
use std::sync::Arc;

#[derive(Clone)]
pub struct PdfreeMcpServer {
    shared: Arc<Shared>,
    tasks: TaskManager,
}

/// Task-manager failures are all the same to a client: the ID names nothing
/// live. The error stays fixed rather than quoting the submitted ID, and the
/// body keeps the documented shape.
fn task_unknown() -> ErrorData {
    operation_error(AutoError::not_found(
        "no live task has that ID; it is unknown or already expired",
    ))
}

impl PdfreeMcpServer {
    pub fn new(policy: McpPolicy) -> Self {
        Self {
            shared: Arc::new(Shared::new(policy)),
            tasks: TaskManager::new(),
        }
    }

    pub fn shared(&self) -> &Arc<Shared> {
        &self.shared
    }
}

impl ServerHandler for PdfreeMcpServer {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(
            ServerCapabilities::builder()
                .enable_tools()
                .enable_resources()
                .enable_prompts()
                .enable_tasks()
                .build(),
        )
        .with_server_info(
            Implementation::new("pdfree", env!("CARGO_PKG_VERSION")).with_title("PDFree"),
        )
        .with_instructions(INSTRUCTIONS)
    }

    async fn list_tools(
        &self,
        _: Option<PaginatedRequestParams>,
        _: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, ErrorData> {
        Ok(ListToolsResult::with_all_items(
            self.shared
                .tools
                .iter()
                .map(|spec| spec.tool.clone())
                .collect(),
        ))
    }

    fn get_tool(&self, name: &str) -> Option<Tool> {
        self.shared.tool(name).map(|spec| spec.tool.clone())
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        let Some(spec) = self.shared.tool(&request.name) else {
            return Err(operation_error(AutoError::invalid_input(
                "this server does not offer that tool; tools/list has the ones it does",
            )));
        };
        let shared = Arc::clone(&self.shared);
        let spec = Arc::clone(spec);
        let arguments = request.arguments.unwrap_or_default();
        if spec.task
            && context
                .client_capabilities()
                .is_some_and(|client| client.supports_tasks())
        {
            let task = tasks::spawn(&self.tasks, shared, spec, arguments);
            return Ok(CreateTaskResult::new(task).into());
        }
        let result = execute(shared, spec, arguments, context.ct.cancelled_owned())
            .await
            .map_err(operation_error)?;
        Ok(CallToolResult::structured(result).into())
    }

    async fn list_resources(
        &self,
        _: Option<PaginatedRequestParams>,
        _: RequestContext<RoleServer>,
    ) -> Result<ListResourcesResult, ErrorData> {
        Ok(ListResourcesResult::with_all_items(resources::list()))
    }

    async fn read_resource(
        &self,
        request: ReadResourceRequestParams,
        _: RequestContext<RoleServer>,
    ) -> Result<ReadResourceResponse, ErrorData> {
        resources::read(&request.uri).map(Into::into)
    }

    async fn list_prompts(
        &self,
        _: Option<PaginatedRequestParams>,
        _: RequestContext<RoleServer>,
    ) -> Result<ListPromptsResult, ErrorData> {
        Ok(ListPromptsResult::with_all_items(prompts::list()))
    }

    async fn get_prompt(
        &self,
        request: GetPromptRequestParams,
        _: RequestContext<RoleServer>,
    ) -> Result<GetPromptResponse, ErrorData> {
        prompts::get(&request.name, &request.arguments.unwrap_or_default()).map(Into::into)
    }

    async fn get_task(
        &self,
        request: GetTaskParams,
        _: RequestContext<RoleServer>,
    ) -> Result<GetTaskResult, ErrorData> {
        self.tasks
            .get_task(&request.task_id)
            .map(GetTaskResult::new)
            .map_err(|_| task_unknown())
    }

    async fn update_task(
        &self,
        request: UpdateTaskParams,
        _: RequestContext<RoleServer>,
    ) -> Result<(), ErrorData> {
        self.tasks
            .update_task(&request.task_id, request.input_responses)
            .map_err(|_| task_unknown())
    }

    async fn cancel_task(
        &self,
        request: CancelTaskParams,
        _: RequestContext<RoleServer>,
    ) -> Result<(), ErrorData> {
        self.tasks
            .cancel_task(&request.task_id)
            .map_err(|_| task_unknown())
    }
}
