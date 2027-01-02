// SPDX-License-Identifier: MPL-2.0

use rmcp::{
    ClientHandler, ServiceExt,
    model::{
        CallToolRequestParams, ClientConfig, GetSkillRequestParams, ProtocolVersion,
        ReadResourceRequestParams, ResourceContents, SkillResources,
    },
    service::{ClientLifecycleMode, ClientServiceExt},
    transport::TokioChildProcess,
};
use serde_json::{Value, json};
use tokio::{
    process::Command,
    time::{Duration, timeout},
};

const SKILL_URI: &str = "skill://model-checking/SKILL.md";

#[tokio::test]
async fn discover_skill_and_check_a_searched_example() {
    timeout(Duration::from_secs(30), async {
        let mut command = Command::new(env!("CARGO_BIN_EXE_model-workbench-mcp"));
        command.kill_on_drop(true);
        let client = ()
            .serve_with_lifecycle(
                TokioChildProcess::new(command).unwrap(),
                ClientLifecycleMode::Discover {
                    preferred_versions: vec![ProtocolVersion::V_2026_07_28],
                },
            )
            .await
            .unwrap();

        let result = client.list_skills(None).await.unwrap();
        assert_eq!(result.skills.len(), 1);
        let skill = client
            .get_skill(GetSkillRequestParams::new(SKILL_URI))
            .await
            .unwrap()
            .skill;
        assert_eq!(result.skills[0], skill);
        assert_eq!(skill.frontmatter.name, "model-checking");
        let SkillResources::Files(files) = skill.resources else {
            panic!("expected the exact release manifest");
        };
        let expected = [
            (
                SKILL_URI,
                include_str!("../../../skills/model-checking/SKILL.md"),
            ),
            (
                "skill://model-checking/references/outcomes.md",
                include_str!("../../../skills/model-checking/references/outcomes.md"),
            ),
            (
                "skill://model-checking/references/verification.md",
                include_str!("../../../skills/model-checking/references/verification.md"),
            ),
            (
                "skill://model-checking/references/review.md",
                include_str!("../../../skills/model-checking/references/review.md"),
            ),
        ];
        assert_eq!(files.len(), expected.len());
        for (uri, original) in expected {
            let file = files.iter().find(|file| file.uri == uri).unwrap();
            let read = client
                .read_resource(ReadResourceRequestParams::new(uri))
                .await
                .unwrap();
            let [ResourceContents::TextResourceContents { text, .. }] = read.contents.as_slice()
            else {
                panic!("expected Markdown text");
            };
            file.verify(text.as_bytes()).unwrap();
            assert_eq!(text, original);
        }
        assert!(
            client
                .read_resource(ReadResourceRequestParams::new("file:///etc/passwd"))
                .await
                .is_err()
        );

        let call = |name: &'static str, args: Value| {
            client.call_tool(
                CallToolRequestParams::new(name).with_arguments(args.as_object().unwrap().clone()),
            )
        };
        let found = call("search", json!({"query": "rollback"})).await.unwrap();
        let found_json = found.structured_content.unwrap();
        assert_eq!(found_json["results"][0]["id"], "example/rollback");
        let text = found.content[0].as_text().unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(&text.text).unwrap(),
            found_json
        );
        let model = call("fetch", json!({"id": found_json["results"][0]["id"]}))
            .await
            .unwrap()
            .structured_content
            .unwrap();
        assert_eq!(
            model["text"],
            include_str!("../../../examples/rollback/rollback.model")
        );
        assert_eq!(model["metadata"]["kind"], "model/source");
        let description = call("model_workbench_describe", json!({"source": model["text"]}))
            .await
            .unwrap()
            .structured_content
            .unwrap();
        assert_eq!(description["ok"], true);
        let check = call(
            "model_workbench_check",
            json!({
                "source": model["text"], "scenario": model["metadata"]["scenario"],
                "property": model["metadata"]["property"], "work_limit": "100000",
            }),
        )
        .await
        .unwrap()
        .structured_content
        .unwrap();
        assert_eq!(check["report"]["outcome"], "violation");

        for (query, prefix) in [
            ("language and interfaces", "docs/reference/"),
            ("two-service startup", "tutorial-source/"),
        ] {
            let found = call("search", json!({"query": query}))
                .await
                .unwrap()
                .structured_content
                .unwrap();
            assert!(
                found["results"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|result| result["id"].as_str().unwrap().starts_with(prefix)),
                "{found}"
            );
        }
        assert!(
            call("fetch", json!({"id": "../../../semantics.md"}))
                .await
                .is_err()
        );
        let structural = call("search", json!({"query": "publishing requires staging"}))
            .await
            .unwrap()
            .structured_content
            .unwrap();
        let id = structural["results"]
            .as_array()
            .unwrap()
            .iter()
            .map(|row| &row["id"])
            .find(|id| {
                id.as_str()
                    .unwrap()
                    .starts_with("docs/structural-evidence/")
            })
            .unwrap();
        let guide = call("fetch", json!({"id": id}))
            .await
            .unwrap()
            .structured_content
            .unwrap();
        assert!(
            guide["text"]
                .as_str()
                .unwrap()
                .contains("tutorial-source/publishing")
        );
        let model = call("fetch", json!({"id": "tutorial-source/publishing"}))
            .await
            .unwrap()
            .structured_content
            .unwrap();
        assert_eq!(
            model["text"],
            include_str!("../../../examples/structural-proof/publishing.model")
        );
        let guide = call("fetch", json!({"id": "docs/models/durable-inbox/1"}))
            .await
            .unwrap()
            .structured_content
            .unwrap();
        assert!(
            guide["text"]
                .as_str()
                .unwrap()
                .contains("example/durable-inbox")
        );
        client.cancel().await.unwrap();
    })
    .await
    .expect("MCP discovery round trip timed out");
}

struct LegacyClient;

impl ClientHandler for LegacyClient {
    fn get_info(&self) -> ClientConfig {
        ClientConfig::default().with_protocol_version(ProtocolVersion::V_2025_11_25)
    }
}

#[tokio::test]
async fn legacy_clients_can_read_docs_as_text() {
    timeout(Duration::from_secs(30), async {
        let mut command = Command::new(env!("CARGO_BIN_EXE_model-workbench-mcp"));
        command.kill_on_drop(true);
        let client = LegacyClient
            .serve(TokioChildProcess::new(command).unwrap())
            .await
            .unwrap();
        let search = client
            .call_tool(
                CallToolRequestParams::new("search")
                    .with_arguments(json!({"query": "rollback"}).as_object().unwrap().clone()),
            )
            .await
            .unwrap();
        let text: Value = serde_json::from_str(&search.content[0].as_text().unwrap().text).unwrap();
        let id = text["results"][0]["id"].as_str().unwrap();
        let fetched = client
            .call_tool(
                CallToolRequestParams::new("fetch")
                    .with_arguments(json!({"id": id}).as_object().unwrap().clone()),
            )
            .await
            .unwrap();
        let text: Value =
            serde_json::from_str(&fetched.content[0].as_text().unwrap().text).unwrap();
        assert_eq!(
            text["text"],
            include_str!("../../../examples/rollback/rollback.model")
        );
        client.cancel().await.unwrap();
    })
    .await
    .expect("legacy MCP round trip timed out");
}
