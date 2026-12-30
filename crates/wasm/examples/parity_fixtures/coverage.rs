use serde_json::{Value, json};

fn row<'a>(rows: &'a Value, name: &str) -> &'a Value {
    rows.as_array()
        .unwrap()
        .iter()
        .find(|r| r["action"] == name)
        .unwrap()
}

fn one_short(report: &Value) -> Value {
    let work = report["work"].as_str().unwrap().parse::<u64>().unwrap();
    json!(work.checked_sub(1).unwrap().to_string())
}

pub(super) fn fixtures(cases: &mut Vec<Value>) {
    let rollback = include_str!("../../../../examples/rollback/rollback.model");
    let mut request = json!({"operation":"invariant_coverage","source":rollback,
        "scenario":"fifo","property":"ConvergedWhenQuiescent","work_limit":"5000000"});
    let full = super::add(cases, request.clone());
    let report = &full["report"];
    assert_eq!(report["verdict"], "holds");
    assert_eq!(report["states"], "6");
    assert_eq!(
        report["branches"]["sites"][0]["entered"],
        json!([true, true])
    );
    assert_eq!(
        row(&report["actions"]["rows"], "deliver")["finding"],
        "changing"
    );

    request["source"] =
        json!(rollback.replace("when queueCanTake(", "when false and queueCanTake("));
    let blocked = super::add(cases, request.clone());
    let report = &blocked["report"];
    assert_eq!(report["verdict"], "holds");
    assert_eq!(report["states"], "3");
    assert_eq!(
        report["branches"]["sites"][0]["entered"],
        json!([true, false])
    );
    assert_eq!(
        row(&report["actions"]["rows"], "deliver")["finding"],
        "disabled"
    );

    request["work_limit"] = one_short(report);
    let partial = super::add(cases, request.clone());
    assert_eq!(partial["report"]["verdict"], "cutoff");
    assert_eq!(partial["report"]["branches"]["exhaustive"], false);
    assert_eq!(
        row(&partial["report"]["actions"]["rows"], "deliver")["finding"],
        "unknown"
    );

    request["operation"] = json!("pending_coverage");
    request["work_limit"] = json!("5000000");
    let invalid = super::add(cases, request);
    assert_eq!(invalid["ok"], false);
    assert_eq!(invalid["error"]["kind"], "input");

    let starter = include_str!("../../../../site/docs/backup-upload.model");
    let mut request = json!({"operation":"pending_coverage","source":starter,
        "scenario":"Standard","property":"BackupFinishes","work_limit":"5000"});
    let full = super::add(cases, request.clone());
    let report = &full["report"];
    assert_eq!(report["verdict"], "holds");
    assert_eq!(report["exhaustive"], true);
    let drop = row(&report["rows"], "connectionDrops");
    assert_eq!(drop["named"], "1");
    assert_eq!(drop["pending"], "0");
    for limit in [json!("0"), one_short(report)] {
        request["work_limit"] = limit;
        let short = super::add(cases, request.clone());
        assert_eq!(short["report"]["verdict"], "cutoff");
        assert_eq!(short["report"]["exhaustive"], false);
    }
    request["work_limit"] = json!("5000");
    request["source"] = json!(starter.replace("when uploaded and", "when not uploaded and"));
    let broken = super::add(cases, request.clone());
    assert_eq!(broken["report"]["verdict"], "violation");
    assert_eq!(
        row(&broken["report"]["rows"], "connectionDrops")["pending"],
        "1"
    );
    request["source"] = json!(include_str!("../../../../site/docs/backup-reconnect.model"));
    let repaired = super::add(cases, request);
    assert_eq!(repaired["report"]["verdict"], "holds");
    assert_eq!(repaired["report"]["exhaustive"], true);
    for name in ["connectionDrops", "reconnect"] {
        assert_eq!(row(&repaired["report"]["rows"], name)["pending"], "1");
    }
    assert_eq!(
        row(&repaired["report"]["rows"], "upload")["discharging"],
        "2"
    );

    // A planning cutoff precedes even the first state. Retain the action inventory.
    let startup = include_str!("../../../../examples/startup/startup.model");
    let early = super::add(
        cases,
        json!({"operation":"pending_coverage","source":startup,
        "scenario":"Fair","property":"EventuallyStarted","work_limit":"1"}),
    );
    assert_eq!(early["report"]["verdict"], "cutoff");
    assert_eq!(early["report"]["states"], "0");
    assert_eq!(early["report"]["exhaustive"], false);
    assert_eq!(early["report"]["rows"].as_array().unwrap().len(), 2);
}
