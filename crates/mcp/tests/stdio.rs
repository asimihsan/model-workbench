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
                "fetch",
                "model_workbench_check",
                "model_workbench_check_all",
                "model_workbench_check_recording",
                "model_workbench_check_reduced_safety",
                "model_workbench_check_verified",
                "model_workbench_compare_fairness",
                "model_workbench_compare_scenarios",
                "model_workbench_continuation_check",
                "model_workbench_continuation_choices",
                "model_workbench_contrast",
                "model_workbench_describe",
                "model_workbench_inspect_fairness",
                "model_workbench_inspect_property",
                "model_workbench_inspect_reduction",
                "model_workbench_invariant_coverage",
                "model_workbench_pending_coverage",
                "model_workbench_recording_continuation",
                "model_workbench_recording_response",
                "model_workbench_relax_fairness",
                "model_workbench_replay",
                "model_workbench_replay_diagram",
                "model_workbench_resolve_bundle",
                "model_workbench_shorten_loop",
                "search",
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
        let comparison = payload(
            &client,
            "model_workbench_compare_scenarios",
            json!({
                "source": SOURCE, "scenarios": ["reorderable", "fifo"],
                "property": "ConvergedWhenQuiescent", "solver": "auto", "work_limit": "500000",
            }),
        )
        .await
        .structured_content
        .unwrap();
        assert_eq!(comparison["report"]["baseline"], "reorderable");
        assert_eq!(
            comparison["report"]["rows"][0]["report"]["result"]["verdict"],
            "violation"
        );
        assert_eq!(
            comparison["report"]["rows"][1]["report"]["result"]["verdict"],
            "holds"
        );
        assert_eq!(
            comparison["report"]["rows"][1]["changes"]["bindings"],
            json!(["order"])
        );

        let all = payload(
            &client,
            "model_workbench_check_all",
            json!({
                "source": SOURCE, "scenarios": ["fifo"], "properties": ["ConvergedWhenQuiescent"],
                "solver": "auto", "work_limit": "500000",
            }),
        )
        .await
        .structured_content
        .unwrap();
        assert_eq!(all["report"]["selection"]["missing_combinations"], "0");
        assert_eq!(all["report"]["rows"].as_array().unwrap().len(), 1);
        assert_eq!(
            all["report"]["rows"][0]["report"]["result"]["verdict"],
            "holds"
        );
        let too_much = payload(
            &client,
            "model_workbench_compare_scenarios",
            json!({
                "source": SOURCE, "scenarios": ["fifo", "reorderable"],
                "property": "ConvergedWhenQuiescent", "solver": "auto", "work_limit": "2500001",
            }),
        )
        .await;
        assert_eq!(too_much.is_error, Some(true));

        let diagram = payload(
            &client,
            "model_workbench_replay_diagram",
            json!({
                "source": SOURCE, "trace": trace, "work_limit": "500000",
            }),
        )
        .await;
        assert_eq!(diagram.structured_content.unwrap()["ok"], true);
        let inspect = payload(
            &client,
            "model_workbench_inspect_property",
            json!({
                "source": SOURCE, "scenario": "fifo", "property": "ConvergedWhenQuiescent",
                "work_limit": "500000",
            }),
        )
        .await;
        assert_eq!(inspect.structured_content.unwrap()["ok"], true);
        let inbox = include_str!("../../../examples/durable-inbox/durable_inbox.model");
        let mut batch = json!({
            "source": inbox.replace("First, Second", "First"),
            "scenarios": ["Safe"], "properties": ["Defined", "AtMostOnce"],
            "solver": "auto", "work_limit": "500000",
        });
        let shared = payload(&client, "model_workbench_check_all", batch.clone()).await
            .structured_content.unwrap();
        assert_eq!(shared["report"]["shared_groups"], "1", "{shared}");
        assert_eq!(shared["report"]["rows"][0]["query"]["property"], "AtMostOnce");
        assert_eq!(shared["report"]["rows"][1]["query"]["property"], "Defined");
        batch["share_safety"] = json!(false);
        let independent = payload(&client, "model_workbench_check_all", batch).await
            .structured_content.unwrap();
        assert_eq!(independent["report"]["shared_groups"], "0");
        for index in 0..2 {
            for result in [&shared, &independent] {
                let row = &result["report"]["rows"][index];
                assert_eq!(row["query"]["kind"], "invariant");
                assert_eq!(row["report"]["result"]["verdict"], "holds");
            }
        }

        let recorded = payload(&client, "model_workbench_check_recording", json!({
            "source": inbox, "scenario": "Safe", "work_limit": "2559",
            "mapping_kind": "observation",
            "mapping": include_str!("../../../examples/durable-inbox/recordings/mapping.json"),
            "recording": include_str!("../../../examples/durable-inbox/recordings/atomic.recording.json"),
        })).await.structured_content.unwrap();
        assert_eq!(recorded["report"]["result"]["status"], "matched");

        let resolved = payload(&client, "model_workbench_resolve_bundle", json!({
            "entry": "rollback",
            "bundle": include_str!("../../../examples/rollback/releases.bundle.json"),
        })).await.structured_content.unwrap();
        assert_eq!(resolved["ok"], true);
        assert!(resolved["report"]["source"].as_str().unwrap().contains("enum Release"));

        client.cancel().await.unwrap();
    })
    .await
    .expect("MCP round trip timed out");
}
