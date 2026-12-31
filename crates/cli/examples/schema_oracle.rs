//! Independent Draft 2020-12 reader for the contract projection development task.
use model_workbench_protocol::review::verification::Verification;
use model_workbench_protocol::{check::v2::study_batch_schema, schema_catalog::ENTRIES};
use serde::Deserialize;
use std::{
    collections::BTreeMap,
    error::Error,
    io::{self, Read},
};

#[derive(Deserialize)]
struct Case<'a> {
    root: &'a str,
    text: String,
    verification_accepted: Option<bool>,
}

fn main() -> Result<(), Box<dyn Error>> {
    const MAX_CORPUS_BYTES: u64 = 8 * 1024 * 1024;
    let mut corpus = String::new();
    io::stdin()
        .take(MAX_CORPUS_BYTES + 1)
        .read_to_string(&mut corpus)?;
    if corpus.len() as u64 > MAX_CORPUS_BYTES {
        return Err("schema projection corpus exceeds 8 MiB".into());
    }
    let mut validators = BTreeMap::new();
    for line in corpus.lines() {
        let case: Case<'_> = serde_json::from_str(line)?;
        if let Some(expected) = case.verification_accepted
            && (case.root != "review-verification-v1"
                || Verification::decode(case.text.as_bytes()).is_ok() != expected)
        {
            return Err(format!("review verification disagreed for {}", case.text).into());
        }
        let validator = match validators.entry(case.root) {
            std::collections::btree_map::Entry::Occupied(existing) => existing.into_mut(),
            std::collections::btree_map::Entry::Vacant(slot) => {
                let schema = if case.root == "study-safety-batch-v1" {
                    serde_json::to_value(study_batch_schema())?
                } else {
                    let entry = ENTRIES
                        .iter()
                        .find(|entry| entry.retained && entry.name == case.root)
                        .ok_or_else(|| format!("unknown retained schema {}", case.root))?;
                    serde_json::from_slice(&entry.bytes()?)?
                };
                slot.insert(jsonschema::draft202012::new(&schema)?)
            }
        };
        println!("{}", validator.is_valid(&serde_json::from_str(&case.text)?));
    }
    Ok(())
}
