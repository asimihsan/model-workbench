//! Compare three ways of investigating the same pair of policies.
//! The split query is a human hint. It need not exclude every shared failure.
use model_workbench_protocol::contrast::{distinguish, v1};
use serde_json::Value;
use std::{fs, process::Command};

const CLI: &str = env!("CARGO_BIN_EXE_model-workbench");
const PARCEL: &str = include_str!("../../../examples/parcel-signature/two_reasons.model");
const LEASE: &str = include_str!("../../../examples/lease-cancellation/lease_cancellation.model");
struct Case {
    name: &'static str,
    source: String,
    original: &'static str,
    split: &'static str,
    calls: usize,
}
fn cases() -> [Case; 2] {
    let parcel = PARCEL.replace(
        "  scenario Old",
        "  invariant NoWetLoss = signed == {} or (all p in Parcel: state[p] != Wet)
  check NoWetLoss in Old expect violation
  check NoWetLoss in New expect violation
  scenario Old",
    );
    let lease = LEASE
        .replace("  invariant Exclusive =", "  predicate SingleOwner =")
        .replace(
            "  invariant LeadNeverCanceled",
            "  invariant Exclusive = SingleOwner
  invariant ServiceSafe = SingleOwner and not (reserve in canceled)
  invariant LeadNeverCanceled",
        )
        .replace(
            "  check Defined in Safe",
            "  scenario Old extends Named { bind clearLeaseOnCancel = false }
  scenario New extends Named { bind clearLeaseOnCancel = true }
  check ServiceSafe in Old expect violation
  check ServiceSafe in New expect violation
  check Exclusive in Old expect holds
  check Exclusive in New expect violation
  check Defined in Safe",
        );
    [
        Case {
            name: "parcel",
            source: parcel,
            original: "NothingLost",
            split: "NoWetLoss",
            calls: 3,
        },
        Case {
            name: "lease",
            source: lease,
            original: "ServiceSafe",
            split: "Exclusive",
            calls: 6,
        },
    ]
}
const ARMS: [&str; 3] = ["ordinary", "paired", "split"];

fn arguments<'a>(case: &Case, path: &'a str, arm: &str) -> [&'a str; 13] {
    [
        "contrast",
        path,
        "--property",
        if arm == "split" {
            case.split
        } else {
            case.original
        },
        "--baseline",
        "New",
        "--alternative",
        "Old",
        "--mode",
        if arm == "paired" {
            "distinguish"
        } else {
            "behavior"
        },
        "--work-limit",
        "5000000",
        "--json",
    ]
}

fn inspect(case: &Case, arm: &str, bytes: &[u8]) -> u64 {
    let value: Value = serde_json::from_slice(bytes).unwrap();
    let units = |n: &Value| n.as_str().unwrap().parse::<u64>().unwrap();
    let (report, work) = if arm == "paired" {
        distinguish::Report::decode(bytes).unwrap();
        assert_eq!(value["result"]["status"], "distinguished");
        let p = &value["progress"];
        (
            &value["result"]["verification"],
            units(&p["search_work"]) + units(&p["verification_charge"]),
        )
    } else {
        v1::Report::decode(bytes).unwrap();
        (&value, units(&value["work"]))
    };
    assert_eq!(report["status"], "complete");
    assert_eq!(report["baseline"]["replay"]["status"], "verified");
    let assessment = &report["assessment"];
    if arm == "ordinary" {
        assert_eq!(assessment["disposition"], "survives");
    } else {
        assert_eq!(assessment["disposition"], "blocked");
        assert_eq!(report["baseline"]["replay"]["calls"], case.calls);
        assert_eq!(assessment["path"]["blocked_step"]["call"], case.calls);
        assert_eq!(
            assessment["path"]["blocked_step"]["action"],
            if case.name == "parcel" {
                "sign"
            } else {
                "claim"
            }
        );
    }
    assert_eq!(
        report["alternative"]["result"]["verdict"],
        if arm == "split" && case.name == "lease" {
            "holds"
        } else {
            "violation"
        }
    );
    assert!(work > 0 && work <= 5_000_000);
    work
}

#[test]
fn ordinary_and_manual_controls() {
    let temp = tempfile::tempdir().unwrap();
    for case in cases() {
        let path = temp.path().join("case.model");
        fs::write(&path, &case.source).unwrap();
        let doc = model_workbench::prepare(&case.source).unwrap();
        let mut distinctive_witness = None;
        for arm in ARMS {
            let directory = tempfile::tempdir().unwrap();
            let output = Command::new(CLI)
                .args(arguments(&case, path.to_str().unwrap(), arm))
                .arg("--trace-dir")
                .arg(directory.path())
                .output()
                .unwrap();
            assert!(output.status.success(), "{arm} {output:?}");
            inspect(&case, arm, &output.stdout);
            let trace = fs::read(directory.path().join("01-baseline.trace.json")).unwrap();
            let witness = model_workbench::replay(&doc, &trace, None).unwrap().witness;
            if arm == "paired" {
                distinctive_witness = Some(witness);
            } else if arm == "split" {
                // The split property is narrower. Ensure it really found
                // the same concrete history as the original paired query.
                assert_eq!(Some(witness), distinctive_witness, "{}", case.name);
            }
        }
    }
}

#[cfg(all(target_os = "linux", not(debug_assertions)))]
#[test]
#[ignore = "fresh-process release measurements, run explicitly with --release"]
fn measure_distinguishing_schedules() {
    use sha2::{Digest, Sha256};
    use std::fmt::Write as _;
    let digest = |bytes: &[u8]| {
        let mut hex = String::with_capacity(64);
        for byte in Sha256::digest(bytes) {
            write!(hex, "{byte:02x}").unwrap();
        }
        hex
    };
    println!(
        "{}",
        serde_json::json!({
            "binary_sha256": digest(&fs::read(CLI).unwrap()),
            "architecture": std::env::consts::ARCH,
            "trials_per_arm": 30,
            "wall_limit_seconds": 10,
            "rss_limit_kib": 256 * 1024,
        })
    );
    let temp = tempfile::tempdir().unwrap();
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let capture = r#"
import json
import os
import sys
from dataclasses import asdict
from pathlib import Path
from measure_process import run_process

cpu = min(os.sched_getaffinity(0))
os.sched_setaffinity(0, {cpu})
output = Path(sys.argv[1])
errors = output.with_suffix(".stderr")
command = sys.argv[2:]
measurement = run_process(command, output.parent, output, errors, 10, 256 * 1024)
print(json.dumps({"cpu": cpu, **asdict(measurement)}))
if measurement.exit_code != 0 or measurement.limit is not None:
    sys.stderr.write(errors.read_text())
    sys.exit(1)
"#;
    for case in cases() {
        let path = temp.path().join("case.model");
        fs::write(&path, &case.source).unwrap();
        let source_sha256 = digest(case.source.as_bytes());
        for trial in 0..30 {
            // Rotate the first arm to balance warm caches across treatments.
            for index in 0..ARMS.len() {
                let arm = ARMS[(trial + index) % ARMS.len()];
                let report = temp.path().join("report.json");
                let output = Command::new("python3")
                    .env("PYTHONPATH", root.join("examples/authorization-scale"))
                    .args(["-B", "-c", capture])
                    .arg(&report)
                    .arg(CLI)
                    .args(arguments(&case, path.to_str().unwrap(), arm))
                    .output()
                    .unwrap();
                assert!(output.status.success(), "{output:?}");
                let measurement: Value = serde_json::from_slice(&output.stdout).unwrap();
                let bytes = fs::read(&report).unwrap();
                let work = inspect(&case, arm, &bytes);
                println!(
                    "{}",
                    serde_json::json!({
                        "case":case.name, "arm":arm, "trial":trial,
                        "source_sha256":source_sha256, "report_sha256":digest(&bytes),
                        "work":work, "measurement":measurement
                    })
                );
            }
        }
    }
}
