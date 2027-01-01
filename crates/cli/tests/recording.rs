#[path = "recording/operations.rs"]
mod operations;

#[path = "recording/tutorial.rs"]
mod tutorial;

#[path = "recording/response.rs"]
mod response;

use std::fs;
use std::path::Path;
use std::process::{Command, Output};

use model_workbench::RecordingCheck;
use schemars::{SchemaGenerator, generate::SchemaSettings};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

const SOURCE: &str = include_str!("../../../examples/durable-inbox/durable_inbox.model");

fn digest(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>()
}

fn atom(sort: &str, name: &str) -> Value {
    json!({"kind":"atom","value":{"sort":sort,"name":name}})
}

fn arg(name: &str, value: Value) -> Value {
    json!({"name":name,"value":value})
}

fn request(name: &str) -> Value {
    arg("request", atom("Request", name))
}

fn state(phase: &str, first: &str, second: &str) -> Value {
    json!([
        arg("phase", atom("Phase", phase)),
        arg(
            "applications",
            json!({"kind":"map","value":[
                [atom("Request","First"),atom("Count",first)],
                [atom("Request","Second"),atom("Count",second)]
            ]})
        )
    ])
}

fn alternative(action: &str, reply: &str, argument: bool) -> Value {
    let arguments = if argument {
        json!([{"parameter":"r","input":"request"}])
    } else {
        json!([])
    };
    json!({"action":action,"when":[],"arguments":arguments,"reply":{"kind":"literal","value":reply}})
}

fn mapping() -> Value {
    json!({
        "schema":"model-workbench/observation-mapping/v1",
        "revision":"inbox-projection-1",
        "fields":[{"field":"phase","required":true},{"field":"applications","required":true},
                  {"field":"inbox","required":false}],
        "commands":[
            {"command":"submit","parameters":["request"],"alternatives":[alternative("submit","submitted",true)]},
            {"command":"deliver","parameters":["request"],"alternatives":[
                alternative("commit","applied",true),alternative("duplicate","duplicate",true)
            ]},
            {"command":"crash","parameters":[],"alternatives":[alternative("crash","crashed",false)]},
            {"command":"recover","parameters":[],"alternatives":[alternative("recover","recovered",false)]}
        ]
    })
}

fn recording(mapping_bytes: &[u8]) -> Value {
    json!({
        "schema":"model-workbench/recording/v1",
        "source_sha256":digest(SOURCE.as_bytes()),
        "scenario":"Safe",
        "property":"AtMostOnce",
        "instance": {
            "scope": {
                "Request":["First","Second"],"Count":["Never","Once","Repeated"],
                "Policy":["Atomic","EffectFirst","VolatileDedup","VolatileEffect"],
                "Phase":["Running","Down","Restarted"],
                "Write":["Idle","AwaitingMarker(First)","AwaitingMarker(Second)"]
            },
            "bindings":[arg("policy", atom("Policy","Atomic"))]
        },
        "implementation_revision":"receiver-1",
        "mapping_revision":"inbox-projection-1",
        "mapping_sha256":digest(mapping_bytes),
        "initial":state("Running","Never","Never"),
        "steps":[
            {"command":"submit","arguments":[request("Second")],"reply":"submitted","destination":state("Running","Never","Never")},
            {"command":"deliver","arguments":[request("Second")],"reply":"applied","destination":state("Running","Never","Once")},
            {"command":"crash","arguments":[],"reply":"crashed","destination":state("Down","Never","Once")},
            {"command":"recover","arguments":[],"reply":"recovered","destination":state("Restarted","Never","Once")},
            {"command":"deliver","arguments":[request("Second")],"reply":"duplicate","destination":state("Restarted","Never","Once")},
            {"command":"submit","arguments":[request("First")],"reply":"submitted","destination":state("Restarted","Never","Once")},
            {"command":"deliver","arguments":[request("First")],"reply":"applied","destination":state("Restarted","Once","Once")}
        ],
        "completion":"complete"
    })
}

fn write_inputs(dir: &Path, model: &str, mapping: &[u8], recording: &[u8]) {
    fs::write(dir.join("inbox.model"), model).unwrap();
    fs::write(dir.join("mapping.json"), mapping).unwrap();
    fs::write(dir.join("recording.json"), recording).unwrap();
}

fn run(dir: &Path, scenario: &str, options: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_model-workbench"))
        .current_dir(dir)
        .args([
            "check-recording",
            "inbox.model",
            "--scenario",
            scenario,
            "--mapping",
            "mapping.json",
            "--recording",
            "recording.json",
        ])
        .args(options)
        .output()
        .unwrap()
}

fn report(out: Output, code: i32) -> Value {
    assert_eq!(
        out.status.code(),
        Some(code),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    model_workbench::decode_recording_check(&out.stdout)
        .expect("generated evidence must load in the shared reader");
    let report: Value = serde_json::from_slice(&out.stdout).unwrap();
    let generator: SchemaGenerator = SchemaSettings::draft2020_12().into_generator();
    let schema = serde_json::to_value(generator.into_root_schema_for::<RecordingCheck>()).unwrap();
    let validator = jsonschema::validator_for(&schema).unwrap();
    assert!(validator.is_valid(&report), "{report}");
    report
}

#[test]
fn recording_checks_an_alternate_order_and_an_exact_shared_budget() {
    let dir = tempfile::tempdir().unwrap();
    let mapping_bytes = serde_json::to_vec(&mapping()).unwrap();
    let recording = recording(&mapping_bytes);
    write_inputs(
        dir.path(),
        SOURCE,
        &mapping_bytes,
        &serde_json::to_vec(&recording).unwrap(),
    );
    let checked = report(run(dir.path(), "Safe", &["--json"]), 0);
    assert_eq!(checked["result"]["status"], "matched");
    assert_eq!(checked["result"]["steps"], 7);
    assert_eq!(checked["result"]["path"]["steps"][4]["action"], "duplicate");
    let exact = checked["work"].as_str().unwrap().parse::<u64>().unwrap();
    let short = (exact - 1).to_string();
    let result = report(
        run(dir.path(), "Safe", &["--json", "--work-limit", &short]),
        3,
    );
    assert_eq!(result["result"]["reason"], "budget");
    let result = report(
        run(
            dir.path(),
            "Safe",
            &["--json", "--work-limit", &exact.to_string()],
        ),
        0,
    );
    assert_eq!(result["work"].as_str().unwrap(), exact.to_string());

    let wrong_mapping = run(dir.path(), "Safe", &["--explain-path"]);
    assert_eq!(wrong_mapping.status.code(), Some(2));
    let diagnostic = String::from_utf8_lossy(&wrong_mapping.stderr);
    assert!(
        diagnostic.contains("--mapping") && diagnostic.contains("--explain-path"),
        "{diagnostic}"
    );
}

#[test]
fn overlapping_reply_alternatives_share_one_grounded_transition() {
    let dir = tempfile::tempdir().unwrap();
    for replies in [["submitted", "accepted"], ["accepted", "submitted"]] {
        let mut mapping = mapping();
        mapping["commands"][0]["alternatives"] =
            json!(replies.map(|reply| alternative("submit", reply, true)));
        let bytes = serde_json::to_vec(&mapping).unwrap();
        let mut capture = recording(&bytes);
        for reply in ["submitted", "accepted", "rejected"] {
            capture["steps"][0]["reply"] = json!(reply);
            write_inputs(
                dir.path(),
                SOURCE,
                &bytes,
                &serde_json::to_vec(&capture).unwrap(),
            );
            let code = i32::from(reply == "rejected");
            let checked = report(run(dir.path(), "Safe", &["--json"]), code);
            if code == 0 {
                assert_eq!(checked["result"]["steps"], 7);
                assert_eq!(checked["result"]["path"]["steps"][0]["action"], "submit");
            } else {
                assert_eq!(checked["result"]["step"], 1);
                let candidates = checked["result"]["expected_examples"].as_array().unwrap();
                assert_eq!(candidates.len(), replies.len());
                for (candidate, expected) in candidates.iter().zip(replies) {
                    assert_eq!(candidate["reply"], expected);
                }
            }
        }

        capture["steps"][0]["reply"] = json!("accepted");
        capture["steps"][0]["destination"] = state("Down", "Never", "Never");
        write_inputs(
            dir.path(),
            SOURCE,
            &bytes,
            &serde_json::to_vec(&capture).unwrap(),
        );
        let mismatch = report(run(dir.path(), "Safe", &["--json"]), 1);
        assert_eq!(mismatch["result"]["step"], 1);
    }
}

#[test]
fn recording_reports_first_disagreement_and_distinguishes_capture_interruption() {
    let dir = tempfile::tempdir().unwrap();
    let bytes = serde_json::to_vec(&mapping()).unwrap();
    let mut recording = recording(&bytes);
    recording["steps"][4]["reply"] = json!("applied");
    recording["steps"][4]["destination"] = state("Restarted", "Never", "Repeated");
    recording["steps"][5]["destination"] = Value::Null;
    recording["completion"] = json!("interrupted");
    write_inputs(
        dir.path(),
        SOURCE,
        &bytes,
        &serde_json::to_vec(&recording).unwrap(),
    );
    let checked = report(run(dir.path(), "Safe", &["--json"]), 1);
    assert_eq!(checked["result"]["step"], 5);
    assert_eq!(checked["result"]["observed"]["reply"], "applied");
    assert_eq!(
        checked["result"]["expected_examples"][0]["reply"],
        "duplicate"
    );
    let text = run(dir.path(), "Safe", &[]);
    assert_eq!(text.status.code(), Some(1));
    assert!(
        String::from_utf8(text.stdout)
            .unwrap()
            .contains("mismatch at step 5 (deliver)")
    );

    recording["steps"].as_array_mut().unwrap().truncate(4);
    write_inputs(
        dir.path(),
        SOURCE,
        &bytes,
        &serde_json::to_vec(&recording).unwrap(),
    );
    let checked = report(run(dir.path(), "Safe", &["--json"]), 3);
    assert_eq!(checked["result"]["step"], 5);
    assert_eq!(checked["result"]["reason"], "interrupted");
}

#[test]
fn recording_rejects_wrong_identity_and_wrong_type_even_when_no_edge_matches() {
    let dir = tempfile::tempdir().unwrap();
    let bytes = serde_json::to_vec(&mapping()).unwrap();
    let original = recording(&bytes);
    let valid = serde_json::to_vec(&original).unwrap();
    write_inputs(dir.path(), SOURCE, &bytes, &valid);
    assert_eq!(run(dir.path(), "Other", &["--json"]).status.code(), Some(2));
    write_inputs(dir.path(), &format!("{SOURCE}\n"), &bytes, &valid);
    assert_eq!(run(dir.path(), "Safe", &["--json"]).status.code(), Some(2));
    let changed_bytes = [bytes.as_slice(), b"\n"].concat();
    write_inputs(dir.path(), SOURCE, &changed_bytes, &valid);
    assert_eq!(run(dir.path(), "Safe", &["--json"]).status.code(), Some(2));

    let mut malformed = original;
    malformed["steps"][0]["destination"][0]["value"] = atom("Request", "Second");
    write_inputs(
        dir.path(),
        SOURCE,
        &bytes,
        &serde_json::to_vec(&malformed).unwrap(),
    );
    let error = run(dir.path(), "Safe", &["--json"]);
    assert_eq!(error.status.code(), Some(2));
    assert!(
        String::from_utf8(error.stderr)
            .unwrap()
            .contains("outside the domain")
    );
}

#[test]
fn reply_rules_can_resolve_ambiguous_destinations_and_preserve_explicit_stutter() {
    let source = r#"
model Switch {
  var on: Bool
  init { not on }
  action choose() where { true }
  invariant Defined = true
  scenario S {}
  check Defined in S
}
"#;
    let reply = json!({"kind":"destination","field":"on","cases":[
        {"value":{"kind":"bool","value":true},"reply":"on"},
        {"value":{"kind":"bool","value":false},"reply":"off"}
    ]});
    let guard = |value| arg("change", json!({"kind":"bool","value":value}));
    let mapping = json!({
        "schema": "model-workbench/observation-mapping/v1",
        "revision":"switch-1",
        "fields":[{"field":"on","required":false}],
        "commands":[{
            "command":"sample","parameters":["change"],"alternatives":[
                {"action":"choose","arguments":[],"when":[guard(true)],"reply":reply},
                {"action":"@stutter","arguments":[],"when":[guard(false)],"reply":reply}
            ]
        }]
    });
    let bytes = serde_json::to_vec(&mapping).unwrap();
    let mut recording = json!({
        "schema":"model-workbench/recording/v1",
        "source_sha256":digest(source.as_bytes()),
        "scenario":"S",
        "property":"Defined",
        "instance":{"scope":{},"bindings":[]},
        "implementation_revision":"switch-1",
        "mapping_revision":"switch-1",
        "mapping_sha256":digest(&bytes),
        "initial":[],
        "steps":[
            {"command":"sample","arguments":[guard(true)],"reply":"on","destination":[]},
            {"command":"sample","arguments":[guard(false)],"reply":"on","destination":[]}
        ],
        "completion":"complete"
    });
    let dir = tempfile::tempdir().unwrap();
    write_inputs(
        dir.path(),
        source,
        &bytes,
        &serde_json::to_vec(&recording).unwrap(),
    );
    let checked = report(run(dir.path(), "S", &["--json"]), 0);
    assert_eq!(
        checked["result"]["path"]["steps"][0]["destination"][0]["value"]["value"],
        true
    );
    assert_eq!(checked["result"]["path"]["steps"][1]["action"], "@stutter");

    // A model with no admissible start is an invalid conformance target.
    let no_initial = source.replace("init { not on }", "init { false }");
    recording["source_sha256"] = json!(digest(no_initial.as_bytes()));
    write_inputs(
        dir.path(),
        &no_initial,
        &bytes,
        &serde_json::to_vec(&recording).unwrap(),
    );
    let error = run(dir.path(), "S", &["--json"]);
    assert_eq!(error.status.code(), Some(2));
    assert!(
        String::from_utf8(error.stderr)
            .unwrap()
            .contains("no initial state")
    );
}

#[test]
fn recorded_values_are_validated_before_fanout_or_selector_dispatch() {
    let dir = tempfile::tempdir().unwrap();
    let mut fanout = mapping();
    fanout["commands"][0]["alternatives"] =
        Value::Array(vec![alternative("submit", "submitted", true); 16]);
    let bytes = serde_json::to_vec(&fanout).unwrap();
    let mut oversized = recording(&bytes);
    oversized["steps"][0]["arguments"][0]["value"] =
        json!({"kind":"seq","value":vec![json!({"kind":"bool","value":true}); 4097]});
    let encoded = serde_json::to_vec(&oversized).unwrap();
    assert!(encoded.len() < model_workbench::RECORDING_BYTE_LIMIT);
    write_inputs(dir.path(), SOURCE, &bytes, &encoded);
    let error = run(dir.path(), "Safe", &["--json"]);
    assert_eq!(error.status.code(), Some(2));
    assert!(
        String::from_utf8(error.stderr)
            .unwrap()
            .contains("materialization limit")
    );

    let malformed =
        json!({"kind":"set","value":[{"kind":"bool","value":true},{"kind":"bool","value":true}]});
    let mut selector = mapping();
    selector["commands"][2]["parameters"] = json!(["selector"]);
    let bytes = serde_json::to_vec(&selector).unwrap();
    let mut invalid = recording(&bytes);
    invalid["steps"][2]["arguments"] = json!([arg("selector", malformed.clone())]);
    write_inputs(
        dir.path(),
        SOURCE,
        &bytes,
        &serde_json::to_vec(&invalid).unwrap(),
    );
    let error = run(dir.path(), "Safe", &["--json"]);
    assert_eq!(error.status.code(), Some(2));
    assert!(
        String::from_utf8(error.stderr)
            .unwrap()
            .contains("duplicate or out-of-order")
    );

    selector["commands"][2]["alternatives"][0]["when"] = json!([arg("selector", malformed)]);
    let bytes = serde_json::to_vec(&selector).unwrap();
    let invalid = recording(&bytes);
    write_inputs(
        dir.path(),
        SOURCE,
        &bytes,
        &serde_json::to_vec(&invalid).unwrap(),
    );
    let error = run(dir.path(), "Safe", &["--json"]);
    assert_eq!(error.status.code(), Some(2));
    assert!(
        String::from_utf8(error.stderr)
            .unwrap()
            .contains("duplicate or out-of-order")
    );
}
