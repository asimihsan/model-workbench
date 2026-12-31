//! Host fixture for the fields shared by the fairness selection adapters.

use model_workbench_protocol::{
    WorkUnits,
    fairness::relaxation::{EvidenceOrdinal, supplied_evidence_ordinal},
    strict_json::Strict,
};
use schemars::{JsonSchema, generate::SchemaSettings};
use serde::{Deserialize, Serialize};
use std::io::{self, Read, Write};

#[derive(Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct FairnessSelection {
    #[serde(
        default,
        deserialize_with = "supplied_evidence_ordinal",
        skip_serializing_if = "Option::is_none"
    )]
    #[schemars(with = "EvidenceOrdinal")]
    evidence_row: Option<EvidenceOrdinal>,
    work_limit: WorkUnits,
}

pub(super) fn bytes() -> Result<Vec<u8>, serde_json::Error> {
    let schema = SchemaSettings::draft2020_12()
        .for_deserialize()
        .into_generator()
        .into_root_schema_for::<FairnessSelection>();
    let mut bytes = serde_json::to_vec_pretty(&schema)?;
    bytes.push(b'\n');
    Ok(bytes)
}

pub(super) fn check_raw(mut input: impl Read, mut output: impl Write) -> io::Result<()> {
    const CORPUS_MAX_BYTES: u64 = 64 * 1024;
    let mut corpus = String::new();
    input
        .by_ref()
        .take(CORPUS_MAX_BYTES + 1)
        .read_to_string(&mut corpus)?;
    if corpus.len() as u64 > CORPUS_MAX_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "fairness fixture corpus exceeds 64 KiB",
        ));
    }
    for line in corpus.lines() {
        let accepted = serde_json::from_str::<Strict>(line).is_ok_and(|Strict(value)| {
            value.is_object() && FairnessSelection::deserialize(&value).is_ok()
        });
        writeln!(output, "{accepted}")?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mapped_ordinal_may_be_absent_but_not_null() {
        let raw: serde_json::Value = serde_json::from_slice(&bytes().unwrap()).unwrap();
        assert_eq!(raw["required"], serde_json::json!(["work_limit"]));
        assert_eq!(raw["properties"]["evidence_row"]["type"], "integer");
        assert_eq!(raw["properties"]["evidence_row"]["minimum"], 0);
        assert_eq!(raw["properties"]["evidence_row"]["maximum"], 63);
        let cases = concat!(
            "[1,\"0\"]\n",
            "{\"work_limit\":\"0\"}\n",
            "{\"work_limit\":\"0\",\"evidence_row\":null}\n",
            "{\"work_limit\":\"0\",\"evidence_row\":63}\n",
            "{\"work_limit\":\"0\",\"evidence_row\":64}\n",
            "{\"work_limit\":\"0\",\"evidence_row\":1.0}\n",
            "{\"work_limit\":\"0\",\"evidence_row\":1,\"evidence_row\":2}\n",
        );
        let mut decisions = Vec::new();
        check_raw(cases.as_bytes(), &mut decisions).unwrap();
        assert_eq!(
            &decisions,
            b"false\ntrue\nfalse\ntrue\nfalse\nfalse\nfalse\n"
        );
    }
}
