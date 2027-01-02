// SPDX-License-Identifier: MPL-2.0

use std::process::Stdio;

use rmcp::{
    ServiceExt,
    model::{CallToolRequestParams, CallToolResult},
    transport::TokioChildProcess,
};
use serde_json::{Value, json};
use tokio::{
    process::Command,
    time::{Duration, timeout},
};

const SOURCE: &str = include_str!("../../../examples/rollback/rollback.model");

async fn payload(
    client: &rmcp::service::RunningService<rmcp::RoleClient, ()>,
    tool: &'static str,
    arguments: Value,
) -> CallToolResult {
    client
        .call_tool(
            CallToolRequestParams::new(tool).with_arguments(arguments.as_object().unwrap().clone()),
        )
        .await
        .unwrap()
}

#[tokio::test]
async fn rollback_tools_round_trip() {
    timeout(Duration::from_secs(30), async {
        let mut command = Command::new(env!("CARGO_BIN_EXE_model-workbench-mcp"));
        command.stderr(Stdio::inherit()).kill_on_drop(true);
        let client = ().serve(TokioChildProcess::new(command).unwrap()).await.unwrap();

        let tools = client.list_all_tools().await.unwrap();
        let mut names: Vec<_> = tools.iter().map(|t| t.name.as_ref()).collect();
        names.sort_unstable();
        assert_eq!(
            names,
            [
                "model_workbench_check",
                "model_workbench_contrast",
                "model_workbench_describe",
                "model_workbench_replay",
            ]
        );
        assert!(
            tools
                .iter()
                .all(|tool| tool.input_schema.get("additionalProperties") == Some(&json!(false)))
        );

        let model = payload(
            &client,
            "model_workbench_describe",
            json!({"source": SOURCE}),
        )
        .await;
        assert_eq!(model.structured_content.unwrap()["ok"], true);
        let mut check = json!({
            "source": SOURCE,
            "scenario": "reorderable",
            "property": "ConvergedWhenQuiescent",
            "work_limit": "500000"
        });
        let compact = payload(&client, "model_workbench_check", check.clone()).await;
        let compact = compact.structured_content.unwrap();
        assert_eq!(compact["report"]["outcome"], "violation");
        assert!(compact["report"].get("trace").is_none());
        assert!(compact["report"].get("instance_artifact").is_none());

        check["include_trace"] = json!(true);
        let result = payload(&client, "model_workbench_check", check.clone()).await;
        let result = result.structured_content.unwrap();
        assert_eq!(result["ok"], true);
        assert_eq!(result["report"]["outcome"], "violation");
        let trace = result["report"]["trace"].as_str().unwrap();
        let mut replay = json!({"source": SOURCE, "trace": trace, "work_limit": "500000"});
        let valid = payload(&client, "model_workbench_replay", replay.clone()).await;
        assert_eq!(valid.structured_content.unwrap()["ok"], true);
        replay["source"] = json!(format!("{SOURCE}\n"));
        let stale = payload(&client, "model_workbench_replay", replay).await;
        assert_eq!(stale.is_error, Some(true));
        assert_eq!(stale.structured_content.unwrap()["ok"], false);
        check["scenario"] = json!("fifo");
        check["work_limit"] = json!("1237");
        let cutoff = payload(&client, "model_workbench_check", check.clone()).await;
        assert_eq!(
            cutoff.structured_content.unwrap()["report"]["outcome"],
            "cutoff"
        );
        check["work_limit"] = json!("1238");
        let holds = payload(&client, "model_workbench_check", check).await;
        assert_eq!(
            holds.structured_content.unwrap()["report"]["outcome"],
            "holds"
        );

        let contrast = payload(
            &client,
            "model_workbench_contrast",
            json!({
                "source": SOURCE,
                "property": "ConvergedWhenQuiescent",
                "work_limit": "500000",
                "baseline": "reorderable",
                "alternative": "fifo",
                "mode": "behavior"
            }),
        )
        .await;
        let contrast = contrast.structured_content.unwrap();
        assert_eq!(
            contrast["report"]["assessment"]["path"]["blocked_step"]["call"],
            3
        );
        client.cancel().await.unwrap();
    })
    .await
    .expect("MCP round trip timed out");
}
