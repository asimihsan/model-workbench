//! Prepare typed parameter settings and preserve their original sweep order.

use std::collections::BTreeSet;

use crate::{Diagnostic, Document};

use super::{
    Changes, DerivedRuleSetting, MAX_ENVIRONMENTS, MAX_PROPERTIES, RuleSensitivityOptions,
    RuleSensitivityReport, RuleSettingIdentity, derive_setting, invalid,
    matrix::{MAX_CELLS, validate_activations},
    parameter_values, recreate_rule_setting, unique_sorted,
    workers::{RuleSensitivityExecution, run_rows},
};

const MAX_SWEEP_VALUES: usize = 16;

/// Compare one typed parameter across scenarios. Each scenario is checked at
/// its baseline first, then at the other requested values in caller order.
pub fn sweep_rule_parameter(
    document: &Document,
    scenarios: &[&str],
    properties: &[&str],
    activations: &[&str],
    constant: &str,
    labels: &[&str],
    options: RuleSensitivityOptions,
) -> Result<RuleSensitivityReport, Diagnostic> {
    sweep_rule_parameter_with_jobs(
        document,
        scenarios,
        properties,
        activations,
        constant,
        labels,
        options.into(),
    )
}

/// Compare parameter settings using the shared sensitivity worker budget.
pub fn sweep_rule_parameter_with_jobs(
    document: &Document,
    scenarios: &[&str],
    properties: &[&str],
    activations: &[&str],
    constant: &str,
    labels: &[&str],
    execution: RuleSensitivityExecution,
) -> Result<RuleSensitivityReport, Diagnostic> {
    execution.validate()?;
    let plan = plan_sweep(
        document,
        scenarios,
        properties,
        activations,
        constant,
        labels,
        execution.limits,
    )?;
    let settings = plan.into_iter().map(|row| row.open(document));
    run_rows(
        settings,
        properties.len() + activations.len(),
        activations,
        execution,
    )
}

// Keep a small sweep's already validated documents for this call only. These
// limits bound retained rows and source bytes, not total heap consumption.
// Larger plans still use the original lazy reconstruction path.
const RETAINED_ROWS: usize = 4;
const RETAINED_SOURCE_BYTES: usize = 16 * 1024;

enum ValidatedRow {
    Prepared(Box<DerivedRuleSetting>),
    Recipe(Box<RuleSettingIdentity>),
}

impl ValidatedRow {
    fn identity(&self) -> &RuleSettingIdentity {
        match self {
            Self::Prepared(setting) => &setting.identity,
            Self::Recipe(identity) => identity,
        }
    }

    fn open(self, document: &Document) -> Result<DerivedRuleSetting, Diagnostic> {
        match self {
            Self::Prepared(setting) => Ok(*setting),
            Self::Recipe(identity) => recreate_rule_setting(document, &identity),
        }
    }
}

fn plan_sweep(
    document: &Document,
    scenarios: &[&str],
    properties: &[&str],
    activations: &[&str],
    constant: &str,
    labels: &[&str],
    options: RuleSensitivityOptions,
) -> Result<Vec<ValidatedRow>, Diagnostic> {
    if scenarios.is_empty() || scenarios.len() > MAX_ENVIRONMENTS {
        return Err(invalid(format!("select 1 to {MAX_ENVIRONMENTS} scenarios")));
    }
    if properties.is_empty() || properties.len().saturating_add(activations.len()) > MAX_PROPERTIES
    {
        return Err(invalid(format!(
            "select at least one guarantee and at most {MAX_PROPERTIES} guarantees and activation invariants in total"
        )));
    }
    if options.pairs || labels.is_empty() || labels.len() > MAX_SWEEP_VALUES {
        return Err(invalid(format!(
            "select 1 to {MAX_SWEEP_VALUES} parameter values without rule pairs"
        )));
    }
    let values = parameter_values(document, constant, labels)?;
    if values.iter().collect::<BTreeSet<_>>().len() != values.len() {
        return Err(invalid(format!("duplicate value for parameter {constant}")));
    }
    let scenarios = unique_sorted(scenarios, "scenario")?;
    let properties = [properties, activations].concat();
    let properties = unique_sorted(&properties, "property")?;
    let mut slots = RETAINED_ROWS;
    let mut bytes = RETAINED_SOURCE_BYTES;
    let mut retain = |setting: DerivedRuleSetting| {
        if slots > 0 && setting.source.len() <= bytes {
            slots -= 1;
            bytes -= setting.source.len();
            ValidatedRow::Prepared(Box::new(setting))
        } else {
            ValidatedRow::Recipe(Box::new(setting.identity))
        }
    };
    let mut baselines = Vec::with_capacity(scenarios.len());
    for scenario in scenarios {
        let baseline = derive_setting(
            document,
            scenario,
            &properties,
            Changes::Parameter {
                name: constant,
                value: None,
            },
        )?;
        validate_activations(&baseline, activations)?;
        baselines.push(retain(baseline));
    }
    let cell_count = baselines
        .iter()
        .map(|row| {
            let baseline = &row
                .identity()
                .parameter
                .as_ref()
                .expect("validated parameter")
                .value;
            (values.len() + usize::from(!values.contains(baseline))) * properties.len()
        })
        .sum::<usize>();
    if cell_count > MAX_CELLS {
        return Err(invalid(format!(
            "sensitivity supports at most {MAX_CELLS} cells"
        )));
    }

    // Validate each derived source and its fairness dependencies before starting
    // the metered search, even when no allowance remains.
    let mut rows = Vec::new();
    for baseline in baselines {
        let original = baseline
            .identity()
            .parameter
            .as_ref()
            .expect("validated parameter")
            .value
            .clone();
        let scenario = baseline.identity().scenario.clone();
        rows.push(baseline);
        for value in values.iter().filter(|value| **value != original) {
            rows.push(retain(derive_setting(
                document,
                &scenario,
                &properties,
                Changes::Parameter {
                    name: constant,
                    value: Some(value),
                },
            )?));
        }
    }
    Ok(rows)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::prepare;

    const SOURCE: &str = r"model Delivery {
        enum Retry { Never, Once, Twice, Thrice, Always }
        const retry: Retry
        var done: Bool
        init { not done }
        action deliver() when retry != Never { done := true }
        invariant Idle = not done
        scenario Offline { bind retry = Never }
        check Idle in Offline
    }";

    fn plan(document: &Document, labels: &[&str]) -> Vec<ValidatedRow> {
        plan_sweep(
            document,
            &["Offline"],
            &["Idle"],
            &[],
            "retry",
            labels,
            RuleSensitivityOptions::default(),
        )
        .unwrap()
    }

    #[test]
    fn only_unchanged_baselines_share_the_prepared_source() {
        for source in [
            SOURCE.to_owned(),
            SOURCE.replace("check Idle in Offline", ""),
        ] {
            let doc = prepare(&source).unwrap();
            for row in plan(&doc, &["Never", "Once"]) {
                let setting = row.open(&doc).unwrap();
                let text = setting.document.tree.source();
                assert_eq!(text, setting.source);
                assert_eq!(text.as_ptr() == doc.tree.source().as_ptr(), text == source);
                let fresh = prepare(text).unwrap();
                assert_eq!(setting.document.tree, fresh.tree);
                assert_eq!(
                    setting.identity.derived_source_sha256,
                    fresh.source_sha256()
                );
            }
        }
    }

    #[test]
    fn retention_is_bounded_by_both_source_bytes_and_row_count() {
        for (bytes, ready) in [
            (RETAINED_SOURCE_BYTES, true),
            (RETAINED_SOURCE_BYTES + 1, false),
        ] {
            let source = format!("{SOURCE}{}", " ".repeat(bytes - SOURCE.len()));
            let doc = prepare(&source).unwrap();
            let rows = plan(&doc, &["Never"]);
            assert_eq!(rows.len(), 1);
            assert_eq!(matches!(rows[0], ValidatedRow::Prepared(_)), ready);
        }
        // Every row fits separately. Any two fit together, but three exceed the cap.
        let source = format!("{SOURCE}{}", " ".repeat(RETAINED_SOURCE_BYTES * 2 / 5));
        let doc = prepare(&source).unwrap();
        let rows = plan(&doc, &["Never", "Once", "Twice"]);
        assert!(matches!(
            rows.as_slice(),
            [
                ValidatedRow::Prepared(_),
                ValidatedRow::Prepared(_),
                ValidatedRow::Recipe(_)
            ]
        ));
        let doc = prepare(SOURCE).unwrap();
        let rows = plan(&doc, &["Twice", "Never", "Once", "Always", "Thrice"]);
        assert_eq!(rows.len(), 5);
        for (index, row) in rows.into_iter().enumerate() {
            assert_eq!(
                matches!(row, ValidatedRow::Prepared(_)),
                index < RETAINED_ROWS
            );
            let original = recreate_rule_setting(&doc, row.identity()).unwrap();
            let actual = row.open(&doc).unwrap();
            assert_eq!(original.identity, actual.identity);
            assert_eq!(original.effective, actual.effective);
            assert_eq!(original.source, actual.source);
            assert_eq!(original.document.tree, actual.document.tree);
        }
    }
}
