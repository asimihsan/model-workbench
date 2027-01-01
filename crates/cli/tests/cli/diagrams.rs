use std::fs;

use super::support::{LOCK, assert_run};

#[test]
fn check_and_replay_write_a_mermaid_diagram() {
    let temp = tempfile::tempdir().unwrap();
    let trace = temp.path().join("trace.json");
    let style = temp.path().join("style.json");
    let checked = temp.path().join("checked.mmd");
    let replayed = temp.path().join("replayed.mmd");
    fs::write(
        &style,
        r#"{"actions": {"request": {"from": "Client", "to": "Lock", "label": "{c} asks for the lock"}},
            "properties": {"BothWaiting": "both clients wait"}}"#,
    )
    .unwrap();
    let style = style.to_str().unwrap();
    let check = [
        "check",
        LOCK,
        "--scenario",
        "Weak",
        "--property",
        "BothWaiting",
        "--trace",
        trace.to_str().unwrap(),
        "--mermaid",
        checked.to_str().unwrap(),
        "--diagram-style",
        style,
        "--caption",
        "Both clients end up waiting",
    ];
    assert_run(&check, 0, &["verdict=found"]);
    let diagram = fs::read_to_string(&checked).unwrap();
    assert!(
        diagram.starts_with("---\ntitle: \"Both clients end up waiting\"\n---\nsequenceDiagram\n")
    );
    assert!(diagram.contains("participant p0 as Client\n    participant p1 as Lock\n"));
    assert!(
        diagram.contains("p0->>p1: 1. alice asks for the lock\n"),
        "{diagram}"
    );
    assert!(diagram.ends_with("reached BothWaiting: both clients wait\n"));
    let replay = [
        "replay",
        LOCK,
        trace.to_str().unwrap(),
        "--mermaid",
        replayed.to_str().unwrap(),
        "--diagram-style",
        style,
        "--caption",
        "Both clients end up waiting",
    ];
    assert_run(&replay, 0, &["verdict=valid-replay"]);
    assert_eq!(
        fs::read_to_string(&replayed)
            .unwrap()
            .replace("replayed BothWaiting", "reached BothWaiting"),
        diagram
    );
    // An existing diagram is kept; the report still prints before the command fails.
    assert_run(&replay, 2, &["verdict=valid-replay", "cannot publish"]);
}

#[test]
fn drawing_flags_are_validated_and_misses_are_reported() {
    let base = [
        "check",
        LOCK,
        "--scenario",
        "Weak",
        "--property",
        "BothWaiting",
    ];
    for flags in [
        &["--lane", "request=Client:Lock"][..],
        &["--caption", "x"][..],
        &["--diagram-detail", "full"][..],
        &["--diagram-style", "style.json"][..],
    ] {
        assert_run(&[&base[..], flags].concat(), 2, &["requires --mermaid"]);
    }
    let temp = tempfile::tempdir().unwrap();
    let out = temp.path().join("d.mmd");
    let out = out.to_str().unwrap();
    for bad in [
        "request",
        "request=Client",
        "=Client:Lock",
        "request=:Lock",
        "request=A:B:C",
    ] {
        assert_run(
            &[&base[..], &["--mermaid", out, "--lane", bad][..]].concat(),
            2,
            &["--lane requires ACTION=FROM:TO"],
        );
    }
    assert_run(
        &[
            &base[..],
            &[
                "--mermaid",
                out,
                "--lane",
                "request=A:B",
                "--lane",
                "request=C:D",
            ][..],
        ]
        .concat(),
        2,
        &["--lane repeats action request"],
    );
    assert_run(
        &[
            &base[..],
            &["--mermaid", out, "--diagram-detail", "verbose"][..],
        ]
        .concat(),
        2,
        &[
            "invalid value 'verbose' for '--diagram-detail <DETAIL>'",
            "possible values: explained, full",
        ],
    );
    assert_run(
        &[&base[..], &["--mermaid", out, "--lane", "nosuch=A:B"][..]].concat(),
        0,
        &["note: style or lane action nosuch matched no step of this witness"],
    );
    let bad_style = temp.path().join("bad.json");
    fs::write(&bad_style, r#"{"bad": 1}"#).unwrap();
    let misspelt = temp.path().join("misspelt.json");
    fs::write(&misspelt, r#"{"variables": {"phse": "phase"}}"#).unwrap();
    assert_run(
        &[
            "check",
            LOCK,
            "--scenario",
            "Weak",
            "--property",
            "MutualExclusion",
            "--mermaid",
            out,
            "--diagram-style",
            bad_style.to_str().unwrap(),
        ],
        2,
        &["diagram style"],
    );
    let misspelt_out = temp.path().join("misspelt.mmd");
    assert_run(
        &[
            &base[..],
            &[
                "--mermaid",
                misspelt_out.to_str().unwrap(),
                "--diagram-style",
                misspelt.to_str().unwrap(),
            ][..],
        ]
        .concat(),
        0,
        &["note: style variable phse is not a variable of the model"],
    );
    let holds = temp.path().join("holds.mmd");
    assert_run(
        &[
            "check",
            LOCK,
            "--scenario",
            "Weak",
            "--property",
            "MutualExclusion",
            "--mermaid",
            holds.to_str().unwrap(),
        ],
        0,
        &["verdict=holds", "no witness"],
    );
    assert!(!holds.exists());
}

#[cfg(unix)]
#[test]
fn replay_preserves_native_bytes_in_model_trace_and_diagram_paths() {
    use std::{ffi::OsStr, os::unix::ffi::OsStrExt};

    use super::support::{command, repo_root};

    let temp = tempfile::tempdir().unwrap();
    let model = temp.path().join(OsStr::from_bytes(b"\xff.model"));
    let trace = temp.path().join(OsStr::from_bytes(b"\xff.trace"));
    let diagram = temp.path().join(OsStr::from_bytes(b"\xff.mmd"));
    fs::copy(repo_root().join(LOCK), &model).unwrap();
    let checked = command()
        .arg("check")
        .arg(&model)
        .args(["--scenario", "Weak", "--property", "BothWaiting", "--trace"])
        .arg(&trace)
        .output()
        .unwrap();
    assert!(checked.status.success(), "{checked:?}");
    let replayed = command()
        .arg("replay")
        .arg(&model)
        .arg(&trace)
        .arg("--mermaid")
        .arg(&diagram)
        .output()
        .unwrap();
    assert!(replayed.status.success(), "{replayed:?}");
    assert!(String::from_utf8_lossy(&replayed.stdout).contains("verdict=valid-replay"));
    assert!(
        fs::read_to_string(diagram)
            .unwrap()
            .contains("sequenceDiagram")
    );
}
