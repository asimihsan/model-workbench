// SPDX-License-Identifier: MPL-2.0

use std::{num::NonZeroUsize, sync::Arc};

use mcp_server_kit::ServerError;
use rmcp::{
    ErrorData, RoleServer, ServerHandler,
    handler::server::router::tool::ToolRouter,
    model::{
        CallToolResult, ContentBlock, GetSkillRequestParams, GetSkillResult, Implementation,
        ListResourcesResult, ListSkillsResult, PaginatedRequestParams, ReadResourceRequestParams,
        ReadResourceResponse, ServerCapabilities, ServerConfig,
    },
    service::RequestContext,
    tool_handler,
};
use serde::Serialize;
use serde_json::Value;
use tokio::sync::Semaphore;

mod batch;
mod docs;
#[cfg(unix)]
mod hosted;
mod skills;
mod tools;

const MAX_INPUT_BYTES: NonZeroUsize = NonZeroUsize::new(32 * 1024 * 1024).unwrap();
const MAX_RESULT_BYTES: usize = 4 * 1024 * 1024;

#[derive(Clone)]
struct Workbench {
    tool_router: ToolRouter<Self>,
    permits: Arc<Semaphore>,
}

impl Workbench {
    async fn execute(&self, request: impl Serialize + Send) -> CallToolResult {
        let Ok(request) = serde_json::to_string(&request) else {
            return tool_error("Failed to encode the engine request.");
        };
        self.run(move || present(&model_workbench::wire::execute_json(&request)))
            .await
    }

    async fn run(
        &self,
        operation: impl FnOnce() -> CallToolResult + Send + 'static,
    ) -> CallToolResult {
        let Ok(permit) = self.permits.clone().try_acquire_owned() else {
            return tool_error("Model Workbench is busy. Retry after the active check finishes.");
        };
        match tokio::task::spawn_blocking(move || {
            let _permit = permit;
            operation()
        })
        .await
        {
            Ok(result) => result,
            Err(_) => tool_error("The engine failed to finish the request."),
        }
    }
}

fn present(reply: &str) -> CallToolResult {
    let Ok(mut value) = serde_json::from_str::<Value>(reply) else {
        return tool_error("The engine returned an invalid JSON reply.");
    };
    // The wire's full check report includes attachments by default. The MCP
    // tool advertises explicit opt-in and the other variants carry those flags.
    if let Some(report) = value.get_mut("report").and_then(Value::as_object_mut)
        && report.get("kind").and_then(Value::as_str) == Some("check")
    {
        for key in ["trace", "instance_artifact", "instance", "witness", "lasso"] {
            report.remove(key);
        }
    }
    present_value(value)
}

fn present_value(value: Value) -> CallToolResult {
    let result = match value["ok"].as_bool() {
        Some(true) => CallToolResult::structured(value),
        Some(false) => CallToolResult::structured_error(value),
        None => return tool_error("The engine returned an invalid reply."),
    };
    match serde_json::to_vec(&result) {
        Ok(json) if json.len() <= MAX_RESULT_BYTES => result,
        _ => tool_error("The encoded tool result exceeds the MCP output limit."),
    }
}

fn tool_error(message: &str) -> CallToolResult {
    CallToolResult::error(vec![ContentBlock::text(message)])
}

#[tool_handler(router = self.tool_router)]
impl ServerHandler for Workbench {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().enable_resources().enable_skills().build())
            .with_server_info(Implementation::new("model-workbench-mcp", env!("CARGO_PKG_VERSION")))
            .with_instructions(
                "Use the model-checking skill when available. For syntax, tutorials or runnable examples, call search then fetch. For an example model, pass the fetched text unchanged to model_workbench_describe, then run the declared scenario and property. State the finite scope and assumptions. A replay validates one path. A cutoff is inconclusive.",
            )
    }

    async fn list_skills(
        &self,
        _request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> Result<ListSkillsResult, ErrorData> {
        Ok(skills::list())
    }

    async fn get_skill(
        &self,
        request: GetSkillRequestParams,
        _context: RequestContext<RoleServer>,
    ) -> Result<GetSkillResult, ErrorData> {
        skills::get(&request.uri)
    }

    async fn list_resources(
        &self,
        _request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> Result<ListResourcesResult, ErrorData> {
        Ok(skills::resources())
    }

    async fn read_resource(
        &self,
        request: ReadResourceRequestParams,
        _context: RequestContext<RoleServer>,
    ) -> Result<ReadResourceResponse, ErrorData> {
        skills::read(&request.uri).map(Into::into)
    }
}

#[tokio::main]
async fn main() -> Result<(), ServerError> {
    let server = Workbench {
        tool_router: Workbench::tool_router() + Workbench::docs_router(),
        permits: Arc::new(Semaphore::new(1)),
    };
    let mut args = std::env::args_os().skip(1);
    match args.next() {
        None => mcp_server_kit::serve_stdio(server, MAX_INPUT_BYTES).await,
        #[cfg(unix)]
        Some(flag) if flag == "--unix-socket" => {
            let path = args
                .next()
                .filter(|_| args.next().is_none())
                .ok_or_else(usage)?;
            hosted::serve(server, std::path::Path::new(&path)).await
        }
        _ => Err(usage().into()),
    }
}

fn usage() -> std::io::Error {
    #[cfg(unix)]
    let message = "Usage: model-workbench-mcp [--unix-socket ABSOLUTE_PATH]";
    #[cfg(not(unix))]
    let message = "Usage: model-workbench-mcp";
    std::io::Error::new(std::io::ErrorKind::InvalidInput, message)
}
