//! Single edits to labelled scheduling assumptions. Decoding checks consistency,
//! never the truth of a verdict or whether a trace actually replays.
use crate::{
    Instance, WorkUnits, check::v2::DiagnosticReport, contrast::v1::Strength,
    fairness::v1::Completion, quality::v3::TriggerCoverage, strict_json::Strict,
};
use serde::{Deserialize, Serialize, de::Error};
use std::collections::BTreeSet;

mod ordinal;
pub use ordinal::{EvidenceOrdinal, supplied_evidence_ordinal};

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
pub enum Schema {
    #[serde(rename = "model-workbench/fairness-relaxation/v1")]
    V1,
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Rule {
    pub label: String,
    pub strength: Strength,
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(tag = "operation", rename_all = "snake_case", deny_unknown_fields)]
pub enum Edit {
    Baseline {},
    Weaken {
        label: String,
        unchanged_grounded_obligations: bool,
    },
    Drop {
        label: String,
        unchanged_grounded_obligations: bool,
    },
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(tag = "status", rename_all = "snake_case", deny_unknown_fields)]
pub enum Replay {
    Unstarted {},
    Failed {
        diagnostic: DiagnosticReport<'static>,
    },
    Verified {
        verified_work: WorkUnits,
        trace_sha256: String,
    },
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(tag = "verdict", rename_all = "snake_case", deny_unknown_fields)]
pub enum Verdict {
    Holds {},
    Cutoff {},
    Violation { replay: Replay },
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(tag = "status", rename_all = "snake_case", deny_unknown_fields)]
pub enum ResultRow {
    Unstarted {},
    Failed {
        diagnostic: DiagnosticReport<'static>,
    },
    Checked {
        source_sha256: String,
        trigger_coverage: TriggerCoverage,
        result: Verdict,
    },
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Row {
    pub ordinal: usize,
    pub edit: Edit,
    pub work: WorkUnits,
    pub assessment: ResultRow,
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Report {
    pub schema: Schema,
    pub source_sha256: String,
    #[serde(deserialize_with = "Deserialize::deserialize")]
    pub pin_sha256: Option<String>,
    pub scenario: String,
    pub property: String,
    pub instance: Instance,
    pub inspection_work: WorkUnits,
    pub inspection_limit: WorkUnits,
    pub rules: Vec<Rule>,
    pub unlabeled_untested: usize,
    pub combinations_tested: bool,
    pub rows: Vec<Row>,
    pub comparison: Completion,
    pub evidence: Completion,
    pub work_limit: WorkUnits,
    pub check_work: WorkUnits,
    pub verified_replay_work: WorkUnits,
    pub remaining: WorkUnits,
}

fn digest(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

// Each temporal property lowers to one response. Only a holding check
// completes its scan. A violation needs at least one pending binding.
fn consistent_scan(coverage: &TriggerCoverage, verdict: &Verdict, work: u64) -> bool {
    let cutoff = matches!(verdict, Verdict::Cutoff {});
    let TriggerCoverage::Observed {
        exhaustive,
        admissible_instances,
        initialized_instances,
        responses,
    } = coverage
    else {
        return cutoff && matches!(coverage, TriggerCoverage::NotStarted {});
    };
    let [scan] = responses.as_slice() else {
        return false;
    };
    // At least one charge per binding and per pending state. Widen
    // before summing so malformed counts cannot overflow the bound.
    let minimum_work = [
        scan.no_trigger,
        scan.immediate,
        scan.pending,
        scan.pending_seeds,
    ]
    .into_iter()
    .map(|n| u128::from(n.0))
    .sum::<u128>();
    minimum_work <= u128::from(work)
        && *exhaustive == matches!(verdict, Verdict::Holds {})
        && admissible_instances.0 <= 1
        && initialized_instances.0 <= admissible_instances.0
        && (cutoff || (work > 0 && initialized_instances.0 == 1))
        && (initialized_instances.0 == 1
            || (scan.no_trigger.0 == 0 && scan.immediate.0 == 0 && scan.pending.0 == 0))
        && scan.pending_seeds.0 >= scan.pending.0
        && (scan.pending_seeds.0 == 0) == (scan.pending.0 == 0)
        && (!matches!(verdict, Verdict::Violation { .. }) || scan.pending.0 > 0)
}

/// Which stage rejected a relaxation report. Successful consistency checks
/// do not establish source identity or replay evidence.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum VerificationIssue {
    Wire,
    InspectionBudget,
    Consistency,
}

impl VerificationIssue {
    pub fn rule_id(self) -> &'static str {
        match self {
            Self::Wire => "fairness.report.wire",
            Self::InspectionBudget => "fairness.inspection.budget",
            Self::Consistency => "fairness.report.consistency",
        }
    }
}

const INVALID_SCOPE: &str = "invalid relaxation identity, scope or inspection";

/// Classify a report supplied as original JSON bytes without accepting evidence.
pub fn verification_issue(bytes: &[u8]) -> Option<VerificationIssue> {
    let Ok(report) = Report::decode_wire(bytes) else {
        return Some(VerificationIssue::Wire);
    };
    report.validate_domain().err().map(|(issue, _)| issue)
}

impl Report {
    pub fn decode(bytes: &[u8]) -> Result<Self, serde_json::Error> {
        let report = Self::decode_wire(bytes)?;
        report.validate().map_err(serde_json::Error::custom)?;
        Ok(report)
    }

    fn decode_wire(bytes: &[u8]) -> Result<Self, serde_json::Error> {
        if bytes.len() > 64 * 1024 * 1024 {
            return Err(serde_json::Error::custom("oversize relaxation report"));
        }
        let Strict(raw) = serde_json::from_slice(bytes)?;
        // Serde can also read positional arrays as structs. Require the
        // versioned object shape, including nested diagnostics and bindings.
        let report = Self::deserialize(&raw)?;
        if serde_json::to_value(&report)? != raw {
            return Err(serde_json::Error::custom(
                "unexpected relaxation report shape",
            ));
        }
        Ok(report)
    }

    /// Validate the inventory, ordered single edits, and interleaved work charges.
    pub fn validate(&self) -> Result<(), &'static str> {
        self.validate_domain().map_err(|(_, message)| message)
    }

    fn validate_domain(&self) -> Result<(), (VerificationIssue, &'static str)> {
        if self.inspection_work.0 > self.inspection_limit.0 {
            return Err((VerificationIssue::InspectionBudget, INVALID_SCOPE));
        }
        self.validate_consistency()
            .map_err(|message| (VerificationIssue::Consistency, message))
    }

    fn validate_consistency(&self) -> Result<(), &'static str> {
        if self.combinations_tested
            || !digest(&self.source_sha256)
            || self.pin_sha256.as_deref().is_some_and(|s| !digest(s))
            || self.rows.len() > 64
            || self.rules.len() >= 64
            || self.scenario.is_empty()
            || self.property.is_empty()
        {
            return Err(INVALID_SCOPE);
        }
        self.validate_edits()?;
        self.validate_identities()?;
        let mut remaining = self.work_limit.0;
        let mut checked = 0;
        let mut verified = 0;
        let mut comparison = Completion::Complete;
        let mut evidence = Completion::Complete;
        for (ordinal, row) in self.rows.iter().enumerate() {
            if row.ordinal != ordinal {
                return Err("incorrect relaxation ordinal");
            }
            if remaining == 0 || comparison == Completion::Partial {
                if row.work.0 != 0 || !matches!(row.assessment, ResultRow::Unstarted {}) {
                    return Err("started after comparison stopped");
                }
                comparison = Completion::Partial;
                continue;
            }
            remaining = remaining
                .checked_sub(row.work.0)
                .ok_or("check exceeds allowance")?;
            checked += row.work.0;
            match &row.assessment {
                ResultRow::Unstarted {} => return Err("unexpected unstarted row"),
                ResultRow::Failed { .. } => comparison = Completion::Partial,
                ResultRow::Checked { result, .. } => match result {
                    Verdict::Holds {} => {}
                    Verdict::Cutoff {} => comparison = Completion::Partial,
                    Verdict::Violation { replay } => match replay {
                        Replay::Unstarted {} if remaining == 0 => evidence = Completion::Partial,
                        Replay::Failed { .. } if remaining > 0 => {
                            remaining = 0;
                            evidence = Completion::Partial
                        }
                        Replay::Verified { verified_work, .. }
                            if remaining > 0 && verified_work.0 > 0 =>
                        {
                            remaining = remaining
                                .checked_sub(verified_work.0)
                                .ok_or("replay exceeds allowance")?;
                            verified += verified_work.0;
                        }
                        _ => return Err("inconsistent violation replay"),
                    },
                },
            }
        }
        if (checked, verified, remaining, comparison, evidence)
            != (
                self.check_work.0,
                self.verified_replay_work.0,
                self.remaining.0,
                self.comparison,
                self.evidence,
            )
        {
            return Err("incorrect relaxation totals or completion");
        }
        Ok(())
    }

    fn validate_identities(&self) -> Result<(), &'static str> {
        let mut sources = BTreeSet::new();
        let mut traces = BTreeSet::new();
        let mut baseline = None;
        let mut violated_weaken = None;
        for row in &self.rows {
            let ResultRow::Checked {
                source_sha256,
                result,
                trigger_coverage,
            } = &row.assessment
            else {
                continue;
            };
            if !consistent_scan(trigger_coverage, result, row.work.0) {
                return Err("inconsistent pinned response scan");
            }
            if !digest(source_sha256)
                || !sources.insert(source_sha256)
                || (row.ordinal == 0) != (source_sha256 == &self.source_sha256)
            {
                return Err("inconsistent edited source");
            }
            if let Verdict::Violation {
                replay: Replay::Verified { trace_sha256, .. },
            } = result
                && (!digest(trace_sha256) || !traces.insert(trace_sha256))
            {
                return Err("invalid or repeated trace for distinct sources");
            }
            if matches!(result, Verdict::Cutoff {}) {
                continue;
            }
            let holds = matches!(result, Verdict::Holds {});
            // Relaxation admits every loop that was fair before the edit.
            // Independent labels must never inherit each other's verdicts.
            if holds
                && (baseline == Some(false)
                    || matches!(&row.edit, Edit::Drop {label,..} if Some(label)==violated_weaken))
            {
                return Err("relaxation cannot remove a fair counterexample");
            }
            if !holds && let Edit::Weaken { label, .. } = &row.edit {
                violated_weaken = Some(label);
            }
            match &row.edit {
                Edit::Baseline {} => baseline = Some(holds),
                Edit::Drop {
                    unchanged_grounded_obligations,
                    ..
                }
                | Edit::Weaken {
                    unchanged_grounded_obligations,
                    ..
                } => {
                    if *unchanged_grounded_obligations && baseline != Some(holds) {
                        return Err("unchanged obligations cannot change a definitive verdict");
                    }
                }
            }
        }
        Ok(())
    }

    fn validate_edits(&self) -> Result<(), &'static str> {
        let mut edits = self.rows.iter().map(|r| &r.edit);
        if !matches!(edits.next(), Some(Edit::Baseline {})) {
            return Err("missing baseline");
        }
        let mut seen = BTreeSet::new();
        for rule in &self.rules {
            if rule.label.is_empty() || !seen.insert(&rule.label) {
                return Err("invalid relaxation label");
            }
            let mut same_after_weaken = false;
            if rule.strength == Strength::Strong {
                let Some(Edit::Weaken {
                    label,
                    unchanged_grounded_obligations,
                }) = edits.next()
                else {
                    return Err("missing weakening");
                };
                if label != &rule.label {
                    return Err("reordered weakening");
                }
                same_after_weaken = *unchanged_grounded_obligations;
            }
            let Some(Edit::Drop {
                label,
                unchanged_grounded_obligations,
            }) = edits.next()
            else {
                return Err("missing drop");
            };
            if label != &rule.label {
                return Err("reordered drop");
            }
            if same_after_weaken && !unchanged_grounded_obligations {
                return Err("unchanged weakening requires a redundant strong rule");
            }
        }
        if edits.next().is_some() {
            return Err("unexpected extra edit");
        }
        Ok(())
    }
}

#[cfg(feature = "report-schema")]
pub fn schema() -> schemars::Schema {
    schemars::generate::SchemaSettings::draft2020_12()
        .for_serialize()
        .into_generator()
        .into_root_schema_for::<Report>()
}

/// Optional companion to a single-edit report. A pair is a claim until its
/// digests match the selected row and the trace replays on this source.
#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct SelectedEvidence {
    pub ordinal: EvidenceOrdinal,
    pub artifact: Artifact,
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(tag = "status", rename_all = "snake_case", deny_unknown_fields)]
pub enum Artifact {
    Pair { source: String, trace: String },
    MissingRow {},
    Unresolved {},
    NoViolation {},
    ReplayUnavailable {},
    SizeLimit {},
}

pub const PAIR_BYTES: usize = 2 * 1024 * 1024;

impl SelectedEvidence {
    /// Check the standalone object. The caller must still bind it to the
    /// requested row, verify both digests and replay the trace.
    pub fn decode(bytes: &[u8]) -> Result<Self, serde_json::Error> {
        // Even Unicode-escaped control characters fit in six bytes per byte.
        if bytes.len() > 6 * PAIR_BYTES + 1024 {
            return Err(serde_json::Error::custom("oversize selected evidence"));
        }
        let Strict(raw) = serde_json::from_slice(bytes)?;
        if !raw.is_object() {
            return Err(serde_json::Error::custom(
                "expected selected evidence object",
            ));
        }
        let selected = Self::deserialize(&raw)?;
        if serde_json::to_value(&selected)? != raw {
            return Err(serde_json::Error::custom(
                "unexpected selected evidence shape",
            ));
        }
        if let Artifact::Pair { source, trace } = &selected.artifact
            && (source.is_empty() || trace.is_empty() || source.len() + trace.len() > PAIR_BYTES)
        {
            return Err(serde_json::Error::custom("empty or oversize replay pair"));
        }
        Ok(selected)
    }
}

#[cfg(test)]
mod evidence_tests {
    use super::*;
    #[test]
    fn selected_evidence_requires_a_bounded_object_and_unique_fields() {
        for invalid in [
            r#"[0,{"status":"missing_row"}]"#,
            r#"{"ordinal":0,"ordinal":0,"artifact":{"status":"missing_row"}}"#,
            r#"{"ordinal":64,"artifact":{"status":"missing_row"}}"#,
            r#"{"ordinal":0,"artifact":{"status":"pair","source":"","trace":"x"}}"#,
        ] {
            assert!(SelectedEvidence::decode(invalid.as_bytes()).is_err());
        }
        let mut pair = serde_json::json!({"ordinal":63,"artifact":{"status":"pair","source":"é".repeat(PAIR_BYTES/2-1),"trace":"xx"}});
        SelectedEvidence::decode(&serde_json::to_vec(&pair).unwrap()).unwrap();
        pair["artifact"]["trace"] = "xxx".into();
        assert!(SelectedEvidence::decode(&serde_json::to_vec(&pair).unwrap()).is_err());
    }
}
