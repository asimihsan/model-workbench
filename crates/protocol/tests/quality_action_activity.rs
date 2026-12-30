use model_workbench_protocol::quality::v3::ActionActivity;
use serde_json::{Value, json};

fn object(exhaustive: bool, named: u64, changing: u64, finding: &str) -> Value {
    json!({
        "exhaustive": exhaustive,
        "initialized_instances": "1",
        "rows": [{
            "action": "deliver",
            "named": named.to_string(),
            "changing": changing.to_string(),
            "finding": finding,
        }],
    })
}

#[test]
fn only_evidence_consistent_findings_decode() {
    for exhaustive in [false, true] {
        for named in 0..=3 {
            for changing in 0..=3 {
                let expected = match (exhaustive, named, changing) {
                    (_, named, changing) if changing > named => None,
                    (_, _, 1..) => Some("changing"),
                    (false, _, 0) => Some("unknown"),
                    (true, 0, 0) => Some("disabled"),
                    (true, _, 0) => Some("enabled_no_change"),
                };
                for finding in ["changing", "unknown", "disabled", "enabled_no_change"] {
                    let artifact = object(exhaustive, named, changing, finding);
                    let decoded = ActionActivity::decode(artifact.to_string().as_bytes());
                    assert_eq!(decoded.is_ok(), expected == Some(finding), "{artifact}");
                    if let Ok(decoded) = decoded {
                        assert_eq!(serde_json::to_value(decoded).unwrap(), artifact);
                    }
                }
            }
        }
    }
}

#[test]
fn exact_counts_and_unique_object_rows_are_required() {
    let mut artifact = object(true, u64::MAX, (1 << 53) + 1, "changing");
    let decoded = ActionActivity::decode(artifact.to_string().as_bytes()).unwrap();
    assert_eq!(decoded.rows()[0].named.0, u64::MAX);
    assert_eq!(decoded.rows()[0].changing.0, (1 << 53) + 1);

    artifact["initialized_instances"] = json!("0");
    assert!(ActionActivity::decode(artifact.to_string().as_bytes()).is_err());
    artifact["initialized_instances"] = json!("1");
    let previous = artifact["rows"][0].clone();
    artifact["rows"].as_array_mut().unwrap().push(previous);
    assert!(ActionActivity::decode(artifact.to_string().as_bytes()).is_err());
    artifact["rows"] = json!([["deliver", "1", "1", "changing"]]);
    assert!(ActionActivity::decode(artifact.to_string().as_bytes()).is_err());
    assert!(
        ActionActivity::decode(
            br#"{"exhaustive":false,"exhaustive":true,"initialized_instances":"1","rows":[]}"#
        )
        .is_err()
    );
    assert!(ActionActivity::decode(br#"[false,"1",[]]"#).is_err());
}

#[test]
fn interruption_before_initialization_can_contain_only_unknown_rows() {
    let mut artifact = object(false, 1, 1, "changing");
    artifact["initialized_instances"] = json!("0");
    assert!(ActionActivity::decode(artifact.to_string().as_bytes()).is_err());
    let mut artifact = object(false, 0, 0, "unknown");
    artifact["initialized_instances"] = json!("0");
    assert!(ActionActivity::decode(artifact.to_string().as_bytes()).is_ok());
}

#[test]
fn pending_counts_are_per_obligation_and_absence_requires_completion() {
    use model_workbench_protocol::quality::live::{PendingFinding::*, PendingReport};
    for verdict in ["holds", "cutoff", "violation"] {
        for exhaustive in [true, false] {
            for named in 0..=2 {
                for pending in 0..=3 {
                    for discharge in 0..=4 {
                        let mut value = json!({"kind":"pending_coverage_v1","source_sha256":"a".repeat(64),
                            "scenario":"Standard","property":"BackupFinishes","work_limit":"10","work":"10",
                            "verdict":verdict,"exhaustive":exhaustive,"states":"2",
                            "rows":[{"action":"upload","named":named.to_string(),"pending":pending.to_string(),"discharging":discharge.to_string()}]});
                        let report: PendingReport = serde_json::from_value(value.clone()).unwrap();
                        let valid = (!exhaustive || verdict == "holds")
                            && discharge <= pending
                            && (named != 0 || pending == 0);
                        assert_eq!(report.consistent(), valid, "{value}");
                        if valid {
                            let expected = match (pending, exhaustive, named) {
                                (1.., _, _) => Observed,
                                (_, false, _) => Unknown,
                                (_, true, 0) => Disabled,
                                _ => OutsideOnly,
                            };
                            assert_eq!(report.findings().next().unwrap().1, expected);
                            if verdict == "cutoff" {
                                for field in ["states", "work"] {
                                    let mut empty = value.clone();
                                    empty[field] = json!("0");
                                    assert_eq!(
                                        serde_json::from_value::<PendingReport>(empty)
                                            .unwrap()
                                            .consistent(),
                                        named == 0 && field == "states"
                                    );
                                }
                            }
                            if pending > 1 {
                                let mut too_many = value.clone();
                                too_many["work"] = json!("1");
                                assert!(
                                    !serde_json::from_value::<PendingReport>(too_many)
                                        .unwrap()
                                        .consistent()
                                );
                            }
                            let mut impossible = value.clone();
                            impossible["rows"][0]["named"] = json!(u64::MAX.to_string());
                            assert!(
                                !serde_json::from_value::<PendingReport>(impossible)
                                    .unwrap()
                                    .consistent()
                            );
                            let duplicate = value["rows"][0].clone();
                            value["rows"].as_array_mut().unwrap().push(duplicate);
                            assert!(
                                !serde_json::from_value::<PendingReport>(value)
                                    .unwrap()
                                    .consistent()
                            );
                        }
                    }
                }
            }
        }
    }
}
