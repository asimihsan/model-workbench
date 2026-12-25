use model_workbench::{CheckOptions, check_with_options, prepare, prepare_ad_hoc};
use proptest::prelude::*;

proptest! {
    #![proptest_config(ProptestConfig::with_cases(32))]

    #[test]
    fn authored_and_ad_hoc_queries_have_the_same_results_under_exact_budgets(
        enabled in any::<bool>(),
        initial in any::<bool>(),
        indentation in 0usize..6,
        crlf in any::<bool>(),
        comment in any::<bool>(),
    ) {
        let newline = if crlf { "\r\n" } else { "\n" };
        let indent = " ".repeat(indentation);
        let trivia = if comment { "// λ }" } else { "" };
        let invariant = if initial { "x" } else { "not x" };
        let prefix = format!(
            "model M {{
            const enabled: Bool
            var x: Bool
            init {{ {invariant} }}
            action flip() when enabled {{ x := not x }}
            invariant Stable = {invariant}
            temporal Progress = always(true implies eventually(x))
            scenario Parent {{ bind enabled = {enabled} }}
            scenario Child extends Parent {{}}
            {trivia}
{indent}",
        ).replace('\n', newline);
        let suffix = format!("}} // tail λ }}{newline}");
        let baseline = format!("{prefix}{suffix}");

        for property in ["Stable", "Progress"] {
            let authored = prepare(&format!(
                "{prefix}check {property} in Child{newline}{suffix}"
            )).unwrap();
            let (_, ad_hoc) = prepare_ad_hoc(&baseline, "Child", property).unwrap();
            let complete = check_with_options(
                &authored, "Child", property, &CheckOptions::default(),
            ).unwrap();
            let work = complete.stats.work;
            for cap in [0, work / 2, work.saturating_sub(1), work, work + 1] {
                let options = CheckOptions { work_limit: Some(cap), ..Default::default() };
                let authored = check_with_options(&authored, "Child", property, &options).unwrap();
                let ad_hoc = check_with_options(&ad_hoc, "Child", property, &options).unwrap();
                prop_assert_eq!(ad_hoc.outcome, authored.outcome);
                prop_assert_eq!(ad_hoc.stats, authored.stats);
                prop_assert_eq!(ad_hoc.selection, authored.selection);
                prop_assert_eq!(ad_hoc.witness, authored.witness);
                prop_assert_eq!(ad_hoc.lasso, authored.lasso);
            }
        }
    }
}
