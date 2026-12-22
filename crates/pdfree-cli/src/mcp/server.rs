//! The protocol side: what the server says about itself, and tool dispatch.

use super::config::McpPolicy;
use super::discovery::INSTRUCTIONS;
use super::errors::operation_error;
use super::tools::{Shared, execute};
use pdfree_automation::AutoError;
use rmcp::model::{
    CallToolRequestParams, CallToolResponse, CallToolResult, Implementation, ListToolsResult,
    PaginatedRequestParams, ServerCapabilities, ServerConfig, Tool,
};
use rmcp::service::RequestContext;
use rmcp::{ErrorData, RoleServer, ServerHandler};
use std::sync::Arc;

#[derive(Clone)]
pub struct PdfreeMcpServer {
    shared: Arc<Shared>,
}

impl PdfreeMcpServer {
    pub fn new(policy: McpPolicy) -> Self {
        Self {
            shared: Arc::new(Shared::new(policy)),
        }
    }

    pub fn shared(&self) -> &Arc<Shared> {
        &self.shared
    }
}

impl ServerHandler for PdfreeMcpServer {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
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
        let work = execute(
            Arc::clone(&self.shared),
            Arc::clone(spec),
            request.arguments.unwrap_or_default(),
            context.ct.cancelled_owned(),
        );
        let result = work.await.map_err(operation_error)?;
        Ok(CallToolResult::structured(result).into())
    }
}
