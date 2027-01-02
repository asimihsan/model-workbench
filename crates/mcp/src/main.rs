// SPDX-License-Identifier: MPL-2.0

use std::{num::NonZeroUsize, sync::Arc};

use mcp_server_kit::ServerError;
use model_workbench_protocol::tools::{
    contrast::ContrastToolArguments, describe::DescribeToolArguments,
    ordinary_check::OrdinaryCheckToolArguments, replay::ReplayToolArguments,
};
use rmcp::{
    ServerHandler,
    handler::server::{router::tool::ToolRouter, wrapper::Parameters},
    model::{CallToolResult, ContentBlock, Implementation, ServerCapabilities, ServerConfig},
    tool, tool_handler, tool_router,
};
use serde::Serialize;
use serde_json::Value;
use tokio::sync::Semaphore;

const MAX_INPUT_BYTES: NonZeroUsize = NonZeroUsize::new(8 * 1024 * 1024).unwrap();
const MAX_RESULT_BYTES: usize = 4 * 1024 * 1024;

struct Workbench {
    tool_router: ToolRouter<Self>,
    permits: Arc<Semaphore>,
}

#[tool_router]
impl Workbench {
    #[tool(
        description = "List the supplied model's declarations, scenarios and properties.",
        annotations(
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn model_workbench_describe(
        &self,
        Parameters(input): Parameters<DescribeToolArguments>,
    ) -> CallToolResult {
        self.execute(input.engine_request()).await
    }

    #[tool(
        description = "Check one property in one scenario with a fixed work allowance. A cutoff is inconclusive.",
        annotations(
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn model_workbench_check(
        &self,
        Parameters(input): Parameters<OrdinaryCheckToolArguments>,
    ) -> CallToolResult {
        self.execute(input.engine_request()).await
    }

    #[tool(
        description = "Replay exact trace JSON against the original model source.",
        annotations(
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn model_workbench_replay(
        &self,
        Parameters(input): Parameters<ReplayToolArguments>,
    ) -> CallToolResult {
        self.execute(input.engine_request()).await
    }

    #[tool(
        description = "Compare a baseline scenario with an alternative and report their evidence separately.",
        annotations(
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn model_workbench_contrast(
        &self,
        Parameters(input): Parameters<ContrastToolArguments>,
    ) -> CallToolResult {
        self.execute(input.engine_request()).await
    }

    async fn execute(&self, request: impl Serialize + Send) -> CallToolResult {
        let Ok(permit) = self.permits.clone().try_acquire_owned() else {
            return tool_error("Model Workbench is busy. Retry after the active check finishes.");
        };
        let Ok(request) = serde_json::to_string(&request) else {
            return tool_error("Failed to encode the engine request.");
        };
        match tokio::task::spawn_blocking(move || {
            let _permit = permit;
            let reply = model_workbench::wire::execute_json(&request);
            present(&reply)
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
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new("model-workbench-mcp", env!("CARGO_PKG_VERSION")))
            .with_instructions(
                "Analyze user-supplied Model Workbench source. State the finite scenario and property checked. A replay validates one path. A work cutoff is inconclusive.",
            )
    }
}

#[tokio::main]
async fn main() -> Result<(), ServerError> {
    mcp_server_kit::serve_stdio(
        Workbench {
            tool_router: Workbench::tool_router(),
            permits: Arc::new(Semaphore::new(1)),
        },
        MAX_INPUT_BYTES,
    )
    .await
}
