use super::*;
use std::fmt::Write as _;

#[test]
fn progress_counts_retired_cells_and_checked_evidence_without_changing_reports() {
    for limit in ["0", "171", "1000000"] {
        let options = ["--json", "--work-limit", limit, "--cell-work-limit", "800"];
        let plain = run(EVENTS, &options);
        assert!(!String::from_utf8_lossy(&plain.stderr).contains("sensitivity progress:"));
        let report: Value = serde_json::from_slice(&plain.stdout).unwrap();
        let mut expected =
            "sensitivity progress: processed=0/16 completed=0 verified_replays=0 work=0\n"
                .to_owned();
        let mut cells = 0;
        let mut complete = 0;
        let mut verified = 0;
        let mut charged = 0u64;
        let work = |value: &Value| value.as_str().map_or(0, |units| units.parse().unwrap());
        for row in report["rows"].as_array().unwrap() {
            for cell in row["cells"].as_array().unwrap() {
                cells += 1;
                complete += usize::from(matches!(
                    cell["status"].as_str(),
                    Some("holds" | "violation")
                ));
                verified += usize::from(cell["evidence"]["status"] == "verified");
                charged += work(&cell["work"])
                    + work(&cell["evidence"]["work"])
                    + work(&cell["evidence"]["reserved_work"]);
                writeln!(
                    expected,
                    "sensitivity progress: processed={cells}/16 completed={complete} verified_replays={verified} work={charged}"
                ).unwrap();
            }
        }
        assert_eq!(charged, work(&report["charged_work"]));
        let mut prior = None;
        for jobs in ["1", "2", "4", "8"] {
            let verbose = run(
                EVENTS,
                &[&options[..], &["--progress", "--jobs", jobs]].concat(),
            );
            assert_eq!(verbose.status, plain.status);
            assert_eq!(verbose.stdout, plain.stdout);
            let stderr = String::from_utf8(verbose.stderr).unwrap();
            assert_eq!(stderr, expected, "allowance {limit}");
            if let Some(before) = &prior {
                assert_eq!(before, &stderr);
            }
            prior = Some(stderr);
        }
    }
}
