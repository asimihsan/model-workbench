//! Source-bound transport for a structural UNSAT proof. Decoding checks
//! identity and integrity. The proof still requires independent replay.

mod decode;

use std::io::{self, Write};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::{CLAUSE_LIMIT, LITERAL_LIMIT, StructuralFormula};
use crate::{Diagnostic, DiagnosticKind, lower_hex};

pub const STRUCTURAL_PROOF_BYTE_LIMIT: usize = 4 * 1024 * 1024;
const CHECKER: &str = "constraint-solver/rup/v1";
const VERSION: u32 = 1;
const WIDTH_LIMIT: usize = 512;

/// Formula phase to which a proof applies.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum StructuralProofPhase {
    Target,
    Facts,
}

/// Identity-checked proof data awaiting independent clause replay.
#[derive(Debug, PartialEq, Eq)]
pub struct StructuralProof {
    pub phase: StructuralProofPhase,
    pub clauses: Vec<Vec<i32>>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Envelope<'a> {
    version: u32,
    sha256: String,
    #[serde(deserialize_with = "decode::object")]
    payload: Payload<'a>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Payload<'a> {
    checker: String,
    source_sha256: String,
    scenario: String,
    property: String,
    formula_sha256: String,
    phase: StructuralProofPhase,
    #[serde(
        default,
        deserialize_with = "decode::present_object",
        skip_serializing_if = "Option::is_none"
    )]
    run: Option<ProofRun>,
    #[serde(deserialize_with = "decode::clauses")]
    clauses: decode::DecodedClauses<'a>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ProofRun {
    pub(super) solver_source: String,
    pub(super) search_work_limit: String,
    pub(super) search_work_used: String,
    pub(super) checker_work_limit: String,
    pub(super) checker_work_used: String,
}

pub(super) fn solver_source() -> Result<&'static str, Diagnostic> {
    const LOCK: &str = include_str!("../../../../Cargo.lock");
    const PACKAGE: &str = "name = \"constraint-solver-conflict-graph-backend\"";
    LOCK.split("[[package]]")
        .find(|entry| entry.lines().any(|line| line == PACKAGE))
        .and_then(|entry| {
            entry
                .lines()
                .find_map(|line| line.strip_prefix("source = \"")?.strip_suffix('"'))
        })
        .ok_or_else(|| {
            Diagnostic::new(
                DiagnosticKind::Evaluation,
                "missing locked proof solver source",
            )
        })
}

impl ProofRun {
    fn validate(&self) -> Result<(), Diagnostic> {
        if self.solver_source != solver_source()? {
            return Err(bad(
                "structural proof solver source does not match the locked checker",
            ));
        }
        for (limit, used) in [
            (&self.search_work_limit, &self.search_work_used),
            (&self.checker_work_limit, &self.checker_work_used),
        ] {
            let parse = |value: &String| {
                value
                    .parse::<u64>()
                    .ok()
                    .filter(|parsed| parsed.to_string() == *value)
            };
            if !matches!((parse(limit), parse(used)), (Some(limit), Some(used)) if used > 0 && used <= limit)
            {
                return Err(bad("invalid structural proof run work receipt"));
            }
        }
        Ok(())
    }
}

impl StructuralFormula {
    /// Bind an unchecked proof transcript to this exact compiled selection.
    /// Successful encoding does not establish unsatisfiability.
    pub fn encode_proof(&self, proof: &StructuralProof) -> Result<Vec<u8>, Diagnostic> {
        self.encode_proof_with_run(proof, None)
    }

    pub(super) fn encode_proof_with_run(
        &self,
        proof: &StructuralProof,
        run: Option<ProofRun>,
    ) -> Result<Vec<u8>, Diagnostic> {
        check_shape(proof.clauses.as_slice())?;
        if let Some(run) = &run {
            run.validate()?;
        }
        let payload = Payload {
            checker: CHECKER.to_owned(),
            source_sha256: self.source_sha256.clone(),
            scenario: self.scenario.clone(),
            property: self.property.clone(),
            formula_sha256: self.formula_digest(proof.phase),
            phase: proof.phase,
            run,
            clauses: Some((&proof.clauses[..]).into()),
        };
        let sha256 = lower_hex(&Sha256::digest(bounded_json(&payload)?));
        bounded_json(&Envelope {
            version: VERSION,
            sha256,
            payload,
        })
    }

    /// Decode, checking provenance, digest and requested phase before replay.
    pub fn decode_proof(
        &self,
        bytes: &[u8],
        phase: StructuralProofPhase,
    ) -> Result<StructuralProof, Diagnostic> {
        self.decode_proof_with_work(bytes, phase)
            .map(|(proof, _)| proof)
    }

    pub(super) fn decode_proof_with_work(
        &self,
        bytes: &[u8],
        phase: StructuralProofPhase,
    ) -> Result<(StructuralProof, Option<u64>), Diagnostic> {
        if bytes.len() > STRUCTURAL_PROOF_BYTE_LIMIT {
            return Err(too_large());
        }
        let mut decoder = serde_json::Deserializer::from_slice(bytes);
        let malformed = |error| bad(format!("invalid structural proof: {error}"));
        let envelope: Envelope<'_> = decode::object(&mut decoder).map_err(malformed)?;
        decoder.end().map_err(malformed)?;
        let payload = &envelope.payload;
        if envelope.version != VERSION || payload.checker != CHECKER {
            return Err(bad("unsupported structural proof version or checker"));
        }
        if payload.source_sha256 != self.source_sha256
            || payload.scenario != self.scenario
            || payload.property != self.property
            || payload.phase != phase
            || payload.formula_sha256 != self.formula_digest(phase)
        {
            return Err(bad(
                "structural proof does not match the source, selection, formula or phase",
            ));
        }
        if let Some(run) = &payload.run {
            run.validate()?;
        }
        let clauses = payload.clauses.as_deref().ok_or_else(too_large)?;
        if envelope.sha256 != lower_hex(&Sha256::digest(bounded_json(payload)?)) {
            return Err(bad("structural proof payload digest does not match"));
        }
        check_shape(clauses)?;
        let work = payload
            .run
            .as_ref()
            .map(|run| run.checker_work_used.parse::<u64>())
            .transpose()
            .map_err(|_| bad("invalid structural proof checker work"))?;
        Ok((
            StructuralProof {
                phase,
                clauses: envelope.payload.clauses.ok_or_else(too_large)?.into_owned(),
            },
            work,
        ))
    }

    fn formula_digest(&self, phase: StructuralProofPhase) -> String {
        let mut hash = Sha256::new();
        hash.update(b"model-workbench/structural-clauses/v1\0");
        hash.update(self.variables.to_le_bytes());
        hash.update((self.clauses.len() as u64).to_le_bytes());
        for clause in &self.clauses {
            hash.update((clause.len() as u64).to_le_bytes());
            for literal in clause {
                hash.update(literal.to_le_bytes());
            }
        }
        match phase {
            StructuralProofPhase::Target => {
                hash.update(b"target");
                hash.update(self.target.to_le_bytes());
            }
            StructuralProofPhase::Facts => hash.update(b"facts"),
        }
        lower_hex(&hash.finalize())
    }
}

fn check_shape(clauses: &[Vec<i32>]) -> Result<(), Diagnostic> {
    if clauses.len() > CLAUSE_LIMIT
        || clauses.iter().any(|clause| clause.len() > WIDTH_LIMIT)
        || clauses
            .iter()
            .try_fold(0_usize, |sum, clause| sum.checked_add(clause.len()))
            .is_none_or(|sum| sum > LITERAL_LIMIT)
    {
        return Err(too_large());
    }
    if !clauses.last().is_some_and(Vec::is_empty)
        || clauses[..clauses.len() - 1].iter().any(Vec::is_empty)
    {
        return Err(bad("structural proof requires one final empty clause"));
    }
    Ok(())
}

fn bounded_json(value: &impl Serialize) -> Result<Vec<u8>, Diagnostic> {
    let mut output = Capped(Vec::new());
    serde_json::to_writer(&mut output, value).map_err(|error| {
        if error.io_error_kind() == Some(io::ErrorKind::FileTooLarge) {
            too_large()
        } else {
            bad(error.to_string())
        }
    })?;
    Ok(output.0)
}

struct Capped(Vec<u8>);

impl Write for Capped {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if bytes.len() > STRUCTURAL_PROOF_BYTE_LIMIT - self.0.len() {
            return Err(io::ErrorKind::FileTooLarge.into());
        }
        self.0.extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn bad(message: impl Into<String>) -> Diagnostic {
    Diagnostic::new(DiagnosticKind::Input, message)
}

fn too_large() -> Diagnostic {
    Diagnostic::new(
        DiagnosticKind::Cutoff,
        "structural proof exceeds its transport limits",
    )
}

#[cfg(all(test, feature = "owned-structural-solver"))]
mod tests {
    use std::num::NonZeroU64;

    use super::*;

    #[test]
    fn replay_rejects_a_rechecksummed_incorrect_work_receipt() {
        let document = crate::prepare(
            "model Publishing {
                const allowed: Bool fact Legal = allowed
                invariant Valid = allowed scenario S {} check Valid in S
            }",
        )
        .unwrap();
        let formula = crate::satisfiability::compile(&document, "S", "Valid").unwrap();
        let phase = StructuralProofPhase::Target;
        let checked = formula
            .certify_phase(phase, NonZeroU64::new(10_000).unwrap(), 10_000)
            .unwrap()
            .unwrap();
        let mut envelope: Envelope<'_> = serde_json::from_slice(&checked.artifact).unwrap();
        envelope.payload.run.as_mut().unwrap().checker_work_used =
            (checked.checker.used + 1).to_string();
        envelope.sha256 = lower_hex(&Sha256::digest(bounded_json(&envelope.payload).unwrap()));
        let forged = bounded_json(&envelope).unwrap();
        assert!(formula.decode_proof(&forged, phase).is_ok());
        let replay = formula.replay_proof(&forged, phase, 10_000).unwrap_err();
        assert_eq!(replay.kind, DiagnosticKind::InvalidReplay);
        assert!(replay.message.contains("recorded checker work"));
    }
}
