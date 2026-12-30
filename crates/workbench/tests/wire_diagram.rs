use model_workbench::wire::execute_json;
use model_workbench_protocol::diagram::Diagram;
use serde_json::{Value, json};

fn call(request: &Value) -> Value {
    serde_json::from_str(&execute_json(&request.to_string())).unwrap()
}

#[test]
fn drawings_require_a_complete_source_bound_replay() {
    for (source, scenario, property, looping) in [
        (
            include_str!("../../../examples/fair-lock/fair_lock.model"),
            "Weak",
            "NoStarvation",
            true,
        ),
        (
            include_str!("../../../examples/rollback/rollback.model"),
            "reorderable",
            "ConvergedWhenQuiescent",
            false,
        ),
    ] {
        let checked = call(
            &json!({"operation":"check_verified", "source":source, "scenario":scenario,
            "property":property, "solver":"auto"}),
        );
        let trace = checked["report"]["trace"].as_str().unwrap();
        let mut request = json!({"operation":"replay", "source":source, "trace":trace});
        let replay = call(&request);
        assert_eq!(replay["ok"], true);
        let expected = &replay["report"];
        request["operation"] = json!("replay_diagram");
        request["work_limit"] = expected["work"].clone();
        let drawn = call(&request);
        assert_eq!(drawn["ok"], true, "{drawn}");
        let report = &drawn["report"];
        let Diagram::Replay {
            steps,
            work,
            mermaid,
            lasso,
            ..
        } = serde_json::from_value(report.clone()).unwrap();
        for key in ["selection", "trace_sha256", "lasso", "work"] {
            assert_eq!(report[key], expected[key]);
        }
        assert_eq!(
            report["source_sha256"],
            checked["report"]["result"]["source_sha256"]
        );
        assert_eq!(
            steps,
            expected["witness"]["steps"].as_array().unwrap().len()
        );
        assert_eq!(lasso.is_some(), looping);
        assert_eq!(mermaid.contains("loop "), looping);
        assert!(mermaid.contains("replayed"));
        let mut session = model_workbench::wire::Session::default();
        let mut full = request.clone();
        full["detail"] = json!("full");
        let response: Value =
            serde_json::from_str(&session.execute_json(&full.to_string())).unwrap();
        let expanded = &response["report"];
        assert!(session.matches_diagram(source, &expanded.to_string()));
        assert!(!session.matches_diagram(source, &report.to_string()));
        assert!(
            !session.matches_diagram(source, &expanded.to_string().replace("initial", "altered"))
        );
        let text = expanded["mermaid"].as_str().unwrap();
        assert!(text.contains("initial<br/>"));
        if !looping {
            assert!(text.contains("order=Reorderable"));
        }
        assert!(!mermaid.contains("initial<br/>"));
        for key in ["selection", "steps", "trace_sha256", "lasso", "work"] {
            assert_eq!(expanded[key], report[key]);
        }
        full["detail"] = json!("explained");
        assert_eq!(call(&full), drawn);
        for invalid in [
            json!({"full":null}),
            json!({"explained":null}),
            json!(null),
            json!("unknown"),
        ] {
            full["detail"] = invalid;
            assert_eq!(call(&full)["ok"], false, "{:?}", full["detail"]);
        }
        let mut short = request.clone();
        short["work_limit"] = json!((work.0 - 1).to_string());
        short["detail"] = json!("full");
        let failure = call(&short);
        assert_eq!(failure["error"]["kind"], "cutoff");
        assert!(failure.get("report").is_none());
        request["source"] = json!(format!("{source}\n"));
        assert_eq!(call(&request)["ok"], false);
        request["source"] = json!(source);
        request["trace"] = json!(trace.replace(property, "NotThisProperty"));
        assert_eq!(call(&request)["ok"], false);
    }
}

#[test]
fn long_replays_never_return_a_partial_drawing() {
    for steps in [128, 129] {
        let phases = (0..=steps)
            .map(|i| format!("P{i}"))
            .collect::<Vec<_>>()
            .join(", ");
        let actions = (0..steps)
            .map(|i| {
                format!(
                    "action advance{i}() when phase == P{i} {{ phase := P{} }}\n",
                    i + 1
                )
            })
            .collect::<String>();
        let source = format!(
            "model Pipeline {{
            enum Phase {{ {phases} }}
            var phase: Phase
            init {{ phase == P0 }}
            {actions}
            predicate Done = phase == P{steps}
            scenario Run {{}}
            find reachable Done in Run
        }}"
        );
        let checked = call(
            &json!({"operation":"check_verified", "source":source, "scenario":"Run",
            "property":"Done", "solver":"auto", "options":{"work_limit":"10000000"}}),
        );
        assert_eq!(checked["ok"], true, "{checked}");
        let trace = &checked["report"]["trace"];
        let mut request = json!({"operation":"replay", "source":source, "trace":trace});
        let replay = call(&request);
        assert_eq!(
            replay["report"]["witness"]["steps"]
                .as_array()
                .unwrap()
                .len(),
            steps
        );
        request["operation"] = json!("replay_diagram");
        let drawn = call(&request);
        if steps == 128 {
            assert_eq!(drawn["report"]["steps"], steps, "{drawn}");
            assert!(
                drawn["report"]["mermaid"]
                    .as_str()
                    .unwrap()
                    .contains("advance127")
            );
        } else {
            assert_eq!(drawn["error"]["kind"], "cutoff");
            assert!(drawn.get("report").is_none());
        }
    }
}

#[test]
fn a_single_step_can_reach_the_exact_diagram_byte_limit() {
    fn draw(extra: usize, detail: &str) -> Value {
        let source = format!(
            "model Delivery {{
            var delivered: Bool
            init {{ not delivered }}
            action deliver{}() when not delivered {{ delivered := true }}
            predicate Done = delivered
            scenario Run {{}}
            find reachable Done in Run
        }}",
            "a".repeat(extra)
        );
        let checked = call(
            &json!({"operation":"check_verified", "source":source, "scenario":"Run",
            "property":"Done", "solver":"auto"}),
        );
        assert_eq!(checked["ok"], true, "{checked}");
        call(
            &json!({"operation":"replay_diagram","detail":detail, "source":source, "trace":checked["report"]["trace"]}),
        )
    }
    let limit = 48 * 1024;
    for detail in ["explained", "full"] {
        let draw = |extra| draw(extra, detail);
        let pad = limit - draw(0)["report"]["mermaid"].as_str().unwrap().len();
        assert_eq!(
            draw(pad)["report"]["mermaid"].as_str().unwrap().len(),
            limit
        );
        for extra in [pad + 1, limit + 1] {
            let error = draw(extra);
            assert_eq!(error["error"]["kind"], "cutoff");
            assert!(error.get("report").is_none());
        }
    }
}
