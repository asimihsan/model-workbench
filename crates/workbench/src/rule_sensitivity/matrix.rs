use crate::{
    CheckOptions, DEFAULT_WORK_LIMIT, Diagnostic, DiagnosticKind, Document, ObservedCheck,
    check_with_trigger_coverage, encode_trace, replay,
};

use super::{MAX_REMOVALS, RuleSettingIdentity, derive_rule_setting, invalid, unique_sorted};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RuleSensitivityOptions {
    pub total_work_limit: u64,
    pub cell_work_limit: u64,
}

impl Default for RuleSensitivityOptions {
    fn default() -> Self {
        Self {
            total_work_limit: DEFAULT_WORK_LIMIT,
            cell_work_limit: DEFAULT_WORK_LIMIT,
        }
    }
}

#[derive(Debug)]
pub struct RuleSensitivityReport {
    pub rows: Vec<RuleSensitivityRow>,
    /// Search work, verified replay work and allowances reserved by failed replays.
    pub charged_work: u64,
}

#[derive(Debug)]
pub struct RuleSensitivityRow {
    pub identity: RuleSettingIdentity,
    pub cells: Vec<RuleSensitivityCell>,
}

#[derive(Debug)]
pub struct RuleSensitivityCell {
    pub property: String,
    /// An absent check means the shared or per-cell budget left it unstarted.
    pub check: Option<ObservedCheck>,
    pub evidence: RuleSensitivityEvidence,
}

#[derive(Debug)]
pub enum RuleSensitivityEvidence {
    NotApplicable,
    Verified {
        trace: Vec<u8>,
        work: u64,
    },
    Incomplete {
        diagnostic: Diagnostic,
        /// Failed replay does not return an exact charge. Conservatively debit
        /// the remaining allowance so it cannot be spent on another cell.
        reserved_work: u64,
    },
}

/// Check the baseline and every single removal in lexical rule and property
/// order. Each attempted cell shares its allowance between search and replay.
pub fn check_rule_sensitivity(
    document: &Document,
    scenario: &str,
    properties: &[&str],
    rules: &[&str],
    options: RuleSensitivityOptions,
) -> Result<RuleSensitivityReport, Diagnostic> {
    if rules.is_empty() || rules.len() > MAX_REMOVALS {
        return Err(invalid(format!("select 1 to {MAX_REMOVALS} rules")));
    }
    let rules = unique_sorted(rules, "rule")?;
    // Validate all requested names and fairness dependencies before doing any search.
    derive_rule_setting(document, scenario, properties, &rules)?;
    let mut charged_work = 0;
    let mut rows = Vec::with_capacity(rules.len() + 1);
    let removals = std::iter::once(&[][..]).chain(rules.chunks_exact(1));
    for removed in removals {
        let setting = derive_rule_setting(document, scenario, properties, removed)?;
        let mut cells = Vec::with_capacity(properties.len());
        for property in &setting.identity.properties {
            let allowance = options
                .cell_work_limit
                .min(options.total_work_limit - charged_work);
            let mut cell = RuleSensitivityCell {
                property: property.clone(),
                check: None,
                evidence: RuleSensitivityEvidence::NotApplicable,
            };
            if allowance != 0 {
                let observed = check_with_trigger_coverage(
                    &setting.document,
                    &setting.identity.derived_scenario,
                    property,
                    None,
                    &CheckOptions {
                        work_limit: Some(allowance),
                        ..Default::default()
                    },
                );
                charged_work += observed.work;
                if let Ok(result) = &observed.result
                    && result.witness.is_some()
                {
                    let trace = encode_trace(result)?;
                    let remaining = allowance - observed.work;
                    cell.evidence = match replay(&setting.document, &trace, Some(remaining)) {
                        Ok(verified) => {
                            charged_work += verified.work;
                            RuleSensitivityEvidence::Verified {
                                trace,
                                work: verified.work,
                            }
                        }
                        Err(diagnostic) if diagnostic.kind == DiagnosticKind::Cutoff => {
                            charged_work += remaining;
                            RuleSensitivityEvidence::Incomplete {
                                diagnostic,
                                reserved_work: remaining,
                            }
                        }
                        Err(diagnostic) => return Err(diagnostic),
                    };
                }
                cell.check = Some(observed);
            }
            cells.push(cell);
        }
        rows.push(RuleSensitivityRow {
            identity: setting.identity,
            cells,
        });
    }
    Ok(RuleSensitivityReport { rows, charged_work })
}
