//! Execute the modeling skill's printed commands with the tested CLI.
#[path = "modeling_skill/export.rs"]
mod export;

use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};

const ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");
const MODELS: &[&str] = &[
    "examples/rollback/rollback.model",
    "crates/cli/tests/fixtures/weather_events.model",
    "examples/outcome-inventory/garden.model",
    "examples/outcome-inventory/service_desk.model",
];

fn read_commands(path: &Path) -> Vec<String> {
    let mut commands = Vec::new();
    let mut shell = false;
    let source = fs::read_to_string(path).unwrap();
    for line in source.lines() {
        let line = line.trim();
        match line {
            "```sh" => {
                assert!(!shell, "nested shell block in {}", path.display());
                shell = true;
            }
            "```" => shell = false,
            "" => {}
            _ if shell => {
                assert!(line.starts_with("model-workbench "), "{line:?}");
                commands.push(line.to_owned());
            }
            _ => assert!(
                !line.starts_with("model-workbench "),
                "put executable commands in a sh block in {}",
                path.display()
            ),
        }
    }
    assert!(!shell, "unterminated shell block in {}", path.display());
    commands
}

fn documents() -> Vec<PathBuf> {
    let skill = Path::new(ROOT).join("skills/model-checking");
    let mut docs = vec![skill.join("SKILL.md")];
    docs.extend(
        fs::read_dir(skill.join("references"))
            .unwrap()
            .map(|entry| entry.unwrap().path()),
    );
    docs.sort();
    docs
}

fn assert_evidence(output: Output, code: i32, markers: &[&str], command: &str) {
    assert_eq!(output.status.code(), Some(code), "{command}: {output:?}");
    let text = String::from_utf8(output.stdout).unwrap();
    for marker in markers {
        assert!(
            text.contains(marker),
            "{command}: missing {marker:?} in {text}"
        );
    }
}

#[test]
fn printed_commands_return_the_documented_evidence() {
    let workspace = tempfile::tempdir().unwrap();
    for model in MODELS {
        let destination = workspace.path().join(model);
        fs::create_dir_all(destination.parent().unwrap()).unwrap();
        fs::copy(Path::new(ROOT).join(model), destination).unwrap();
    }

    let commands: Vec<_> = documents()
        .iter()
        .flat_map(|path| read_commands(path))
        .collect();
    let expectations: &[(i32, &[&str])] = &[
        (
            1,
            &[
                "ConvergedWhenQuiescent in reorderable verdict=violation",
                "quality    check ConvergedWhenQuiescent",
            ],
        ),
        (0, &["verdict=found"]),
        (1, &["verdict=violation"]),
        (0, &["verdict=valid-replay"]),
        (
            0,
            &[
                "baseline origin=supplied verdict=violation replay=verified",
                "blocked call=3",
                "alternative verdict=holds",
            ],
        ),
        (
            0,
            &[
                "BedIsWatered in Shed verdict=holds",
                "BedIsWatered in NoShed verdict=violation",
                "BedIsWatered in HailWithShed verdict=violation",
                "BedIsWatered in HailWithoutShed verdict=violation",
                #[cfg(feature = "branch-coverage")]
                "action hailFalls coverage=only_failing",
            ],
        ),
        (
            0,
            &[
                "baseline verdict=violation",
                "closed=true",
                "receiveReplacement()",
                "tryReplacement()",
                "blocker weak_fair(deferRequest())",
                "alternative verdict=holds",
            ],
        ),
        (1, &["Minimal failing set: rain, wind"]),
    ];
    assert_eq!(commands.len(), expectations.len());
    for (command, &(code, markers)) in commands.iter().zip(expectations) {
        let output = Command::new(env!("CARGO_BIN_EXE_model-workbench"))
            .current_dir(workspace.path())
            .args(command.split_ascii_whitespace().skip(1))
            .output()
            .unwrap();
        assert_evidence(output, code, markers, command);
    }
}
