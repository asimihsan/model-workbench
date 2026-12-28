//! Identity for bounded reconstruction of an owned enumeration prefix.

use model_workbench_protocol::owned_enumeration::Cursor;
use sha2::{Digest, Sha256};

use crate::{Diagnostic, DiagnosticKind, satisfiability::StructuralFormula};

pub(super) const POSITION_LIMIT: usize = 4096;
// Change this whenever lowering, source projection, or the decision order
// changes the order of decoded configurations for the same formula.
const ORDER_VERSION: u32 = 1;

pub(super) fn new(formula: &StructuralFormula, position: usize, artifact: &[u8]) -> Cursor {
    Cursor {
        order_version: ORDER_VERSION,
        source_sha256: formula.source_sha256.clone(),
        scenario: formula.scenario.clone(),
        property: formula.property.clone(),
        formula_sha256: formula_digest(formula),
        position,
        anchor_sha256: artifact_digest(artifact),
    }
}

pub(super) fn validate(cursor: &Cursor, formula: &StructuralFormula) -> Result<(), Diagnostic> {
    if cursor.order_version != ORDER_VERSION
        || cursor.source_sha256 != formula.source_sha256
        || cursor.scenario != formula.scenario
        || cursor.property != formula.property
        || !(1..=POSITION_LIMIT).contains(&cursor.position)
        || cursor.anchor_sha256.len() != 64
        || !cursor
            .anchor_sha256
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
        || cursor.formula_sha256 != formula_digest(formula)
    {
        return Err(invalid(
            "owned enumeration cursor does not match this query",
        ));
    }
    Ok(())
}

pub(super) fn invalid(message: &str) -> Diagnostic {
    Diagnostic::new(DiagnosticKind::Input, message)
}

pub(super) fn artifact_digest(artifact: &[u8]) -> String {
    crate::lower_hex(&Sha256::digest(artifact))
}

fn formula_digest(formula: &StructuralFormula) -> String {
    let mut digest = Sha256::new();
    digest.update(formula.variables.to_le_bytes());
    digest.update(formula.target.to_le_bytes());
    digest.update((formula.clauses.len() as u64).to_le_bytes());
    for clause in &formula.clauses {
        digest.update((clause.len() as u64).to_le_bytes());
        for literal in clause {
            digest.update(literal.to_le_bytes());
        }
    }
    crate::lower_hex(&digest.finalize())
}
