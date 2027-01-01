use std::{
    collections::BTreeSet,
    error::Error,
    fs,
    io::{self, Write},
    path::Path,
    path::PathBuf,
};

use clap::{Parser, Subcommand, ValueEnum};
use model_workbench_protocol::schema_catalog::{ENTRIES, Entry, ReferenceGroup};

#[path = "schema_export/fairness_report.rs"]
mod fairness_report;
#[path = "schema_export/fairness_selection.rs"]
mod fairness_selection;

#[derive(Parser)]
#[command(about = "Export Model Workbench protocol JSON Schema")]
struct Cli {
    #[command(subcommand)]
    command: Operation,
}

#[derive(Subcommand)]
enum Operation {
    /// List schema roots and export metadata as JSON.
    List {
        /// List only the roots used by the selected Markdown reference.
        #[arg(long, num_args = 0..=1, default_missing_value = "check")]
        reference: Option<ReferenceFilter>,
        /// Print only root names, one per line.
        #[arg(long)]
        names: bool,
    },
    /// Write one root to a fresh file.
    Write { root: String, output: PathBuf },
    /// Generate every protocol root and an inventory in a fresh directory.
    Generate { output: PathBuf },
    /// Export the host-only fairness selection fixture.
    FairnessFixture { output: PathBuf },
    /// Export the concrete study safety batch used by the browser bindings pilot.
    StudyBatchFixture { output: PathBuf },
    /// Export the portable request and reply roots for engine operations.
    WireOperations { output: PathBuf },
    /// Check one raw fairness fixture per line from stdin.
    CheckFairnessFixture,
    /// Classify one raw relaxation report per line from stdin.
    CheckFairnessReports,
    /// Check the retained schemas and optionally a complete generated directory.
    Check {
        retained: PathBuf,
        #[arg(long)]
        generated: Option<PathBuf>,
    },
}

#[derive(Clone, Copy, ValueEnum)]
enum ReferenceFilter {
    Check,
    Review,
}

fn inventory(reference: Option<ReferenceFilter>) -> impl Iterator<Item = &'static Entry> {
    let group = reference.map(|filter| match filter {
        ReferenceFilter::Check => ReferenceGroup::Check,
        ReferenceFilter::Review => ReferenceGroup::Review,
    });
    ENTRIES
        .iter()
        .filter(move |entry| group.is_none_or(|value| entry.reference == Some(value)))
}

fn publish(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let parent = path
        .parent()
        .filter(|dir| !dir.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut output = tempfile::NamedTempFile::new_in(parent)?;
    output.write_all(bytes)?;
    output.as_file().sync_all()?;
    output.persist_noclobber(path)?;
    Ok(())
}

fn manifest() -> Result<Vec<u8>, serde_json::Error> {
    let mut bytes = serde_json::to_vec_pretty(ENTRIES)?;
    bytes.push(b'\n');
    Ok(bytes)
}

fn filename(entry: &Entry) -> String {
    format!("{}.json", entry.name)
}

fn check_directory(path: &Path, generated: bool) -> Result<(), Box<dyn Error>> {
    let entries: Vec<_> = ENTRIES
        .iter()
        .filter(|entry| generated || entry.retained)
        .collect();
    let mut expected: BTreeSet<_> = entries
        .iter()
        .map(|entry| filename(entry))
        .map(Into::into)
        .collect();
    if generated {
        expected.insert("manifest.json".into());
    }
    let actual: BTreeSet<_> = fs::read_dir(path)?
        .map(|entry| entry.map(|file| file.file_name()))
        .collect::<io::Result<_>>()?;
    if actual != expected {
        return Err(format!(
            "{path:?}: missing {:?}, unexpected {:?}",
            &expected - &actual,
            &actual - &expected
        )
        .into());
    }
    for entry in entries {
        let file = path.join(filename(entry));
        compare(&file, &entry.bytes()?)?;
    }
    if generated {
        compare(&path.join("manifest.json"), &manifest()?)?;
    }
    Ok(())
}

fn compare(path: &Path, expected: &[u8]) -> Result<(), Box<dyn Error>> {
    if fs::read(path)? != expected {
        return Err(format!("schema export differs at {path:?}").into());
    }
    Ok(())
}

fn execute(operation: Operation) -> Result<(), Box<dyn Error>> {
    match operation {
        Operation::List { reference, names } => {
            let mut out = io::stdout().lock();
            if names {
                for entry in inventory(reference) {
                    writeln!(out, "{}", entry.name)?;
                }
            } else {
                serde_json::to_writer_pretty(&mut out, &inventory(reference).collect::<Vec<_>>())?;
                writeln!(out)?;
            }
        }
        Operation::Write { root, output } => {
            let entry = ENTRIES
                .iter()
                .find(|entry| entry.name == root)
                .ok_or_else(|| format!("unknown protocol schema {root:?}"))?;
            publish(&output, &entry.bytes()?)?;
        }
        Operation::Generate { output } => {
            fs::create_dir(&output)?;
            for entry in ENTRIES {
                publish(&output.join(filename(entry)), &entry.bytes()?)?;
            }
            publish(&output.join("manifest.json"), &manifest()?)?;
        }
        Operation::FairnessFixture { output } => {
            publish(&output, &fairness_selection::bytes()?)?;
        }
        Operation::StudyBatchFixture { output } => {
            let schema = model_workbench_protocol::check::v2::study_batch_schema();
            let mut bytes = serde_json::to_vec_pretty(&schema)?;
            bytes.push(b'\n');
            publish(&output, &bytes)?;
        }
        Operation::WireOperations { output } => {
            let mut bytes =
                serde_json::to_vec_pretty(model_workbench_protocol::wire::WIRE_OPERATION_ROOTS)?;
            bytes.push(b'\n');
            publish(&output, &bytes)?;
        }
        Operation::CheckFairnessFixture => {
            fairness_selection::check_raw(io::stdin().lock(), io::stdout().lock())?;
        }
        Operation::CheckFairnessReports => {
            fairness_report::classify(io::stdin().lock(), io::stdout().lock())?;
        }
        Operation::Check {
            retained,
            generated,
        } => {
            check_directory(&retained, false)?;
            if let Some(directory) = generated {
                check_directory(&directory, true)?;
            }
        }
    }
    Ok(())
}

fn main() -> std::process::ExitCode {
    match execute(Cli::parse().command) {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            std::process::ExitCode::from(2)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn check_and_review_reference_groups_have_the_expected_roots() {
        for (argument, expected) in [
            ("--reference", &["check-v2", "check-all-v2"][..]),
            (
                "--reference=review",
                &[
                    "operation-mapping-v1",
                    "operation-recording-check-v1",
                    "review-inventory-v1",
                    "review-inventory-v2",
                    "review-inventory-v3",
                    "review-inventory-v4",
                    "review-verification-v1",
                ][..],
            ),
        ] {
            let arguments =
                Cli::try_parse_from(["schema_export", "list", argument, "--names"]).unwrap();
            let Operation::List { reference, names } = arguments.command else {
                panic!("expected the list command");
            };
            assert!(names);
            assert_eq!(
                inventory(reference)
                    .map(|entry| entry.name)
                    .collect::<Vec<_>>(),
                expected
            );
        }
        assert!(
            Cli::try_parse_from(["schema_export", "list", "--reference=unknown", "--names"])
                .is_err()
        );
    }

    #[test]
    fn export_never_replaces_an_existing_destination() {
        let directory = tempfile::tempdir().unwrap();
        let output = directory.path().join("already.json");
        fs::write(&output, "existing").unwrap();
        let error = execute(Operation::Write {
            root: "check-v2".into(),
            output: output.clone(),
        })
        .unwrap_err();
        assert_eq!(
            error.downcast_ref::<io::Error>().unwrap().kind(),
            io::ErrorKind::AlreadyExists
        );
        assert_eq!(fs::read_to_string(output).unwrap(), "existing");
        assert_eq!(directory.path().read_dir().unwrap().count(), 1);
    }

    #[test]
    fn unknown_root_does_not_create_output() {
        let directory = tempfile::tempdir().unwrap();
        let output = directory.path().join("missing.json");
        let error = execute(Operation::Write {
            root: "unknown".into(),
            output: output.clone(),
        })
        .unwrap_err();
        assert!(error.to_string().contains("unknown protocol schema"));
        assert!(!output.exists());
    }

    #[test]
    fn manifest_and_files_must_agree_with_the_catalog() {
        let directory = tempfile::tempdir().unwrap();
        let output = directory.path().join("generated");
        execute(Operation::Generate {
            output: output.clone(),
        })
        .unwrap();
        check_directory(&output, true).unwrap();
        assert!(
            execute(Operation::Generate {
                output: output.clone()
            })
            .is_err()
        );
        let file = output.join("check-v2.json");
        let original = fs::read(&file).unwrap();
        fs::remove_file(&file).unwrap();
        assert!(
            check_directory(&output, true)
                .unwrap_err()
                .to_string()
                .contains("missing {\"check-v2.json\"}")
        );
        fs::write(&file, &original).unwrap();
        fs::write(output.join("extra.json"), "{}").unwrap();
        assert!(
            check_directory(&output, true)
                .unwrap_err()
                .to_string()
                .contains("unexpected {\"extra.json\"}")
        );
        fs::remove_file(output.join("extra.json")).unwrap();
        fs::write(&file, "{}").unwrap();
        assert!(
            check_directory(&output, true)
                .unwrap_err()
                .to_string()
                .contains("schema export differs")
        );
        fs::write(&file, &original).unwrap();
        fs::write(output.join("manifest.json"), "[]").unwrap();
        assert!(
            check_directory(&output, true)
                .unwrap_err()
                .to_string()
                .contains("manifest.json")
        );
    }
}
