//! Controlled admission and behavior variants of the original public model.

use super::Workload;
use model_workbench::Outcome;

const SOURCE: &str = include_str!("../../../../examples/role-enrollment/role_enrollment.model");
const FLAGS: &str = "  enum Flag { F0, F1, F2, F3, F4, F5, F6, F7 }\n  const extra: Set<Flag>\n";
const ROLE_DOMAIN: &str = "enum Role { Guest, Editor, Reviewer, Admin }";
const WIDE_DOMAIN: &str =
    "enum Role { Guest, Editor, Reviewer, Admin, Temp0, Temp1, Temp2, Temp3 }";
const PIN: &str = "
  predicate MeasuredSetting = openRoles == {Editor, Reviewer} and extra == {}
  find instance MeasuredSetting in ApprovedVisitor
";
const FULL_ADMISSION: &str = "
  predicate MeasureAdmission = false
  find instance MeasureAdmission in ApprovedVisitor
";
const EARLY_LATE: &str = "
  scenario Early extends WeakVisitor {
    bind openRoles = {Editor, Reviewer, Temp0, Temp1, Temp2, Temp3}
    bind requireAll = false
  }
  scenario Late extends Early { bind requireAll = true }
  check VisitorSafe in Early
  check VisitorSafe in Late
";

fn append(source: &str, declarations: &str) -> String {
    let mut source = source
        .trim_end()
        .strip_suffix('}')
        .expect("model closing brace")
        .to_owned();
    source.push_str(declarations);
    source.push_str("}\n");
    source
}

pub(super) fn configure(item: &mut Workload, id: &str) -> Result<(), String> {
    item.source = SOURCE.into();
    item.scenario = "ApprovedVisitor";
    item.property = "VisitorSafe";
    item.expected = vec![Outcome::Holds];
    item.instances = Some(4);
    item.complete_counts = Some((9, 6));

    match id {
        "roles-baseline" => {}
        "roles-sparse-admission"
        | "roles-dense-admission"
        | "roles-dense-admission-only"
        | "roles-pinned"
        | "roles-admission-only" => {
            let sparse = matches!(id, "roles-sparse-admission" | "roles-admission-only");
            let extra = if sparse {
                format!("{FLAGS}  fact EmptyExtra = extra == {{}}\n")
            } else {
                FLAGS.to_owned()
            };
            item.source = SOURCE.replace("  const trusted:", &format!("{extra}  const trusted:"));
            item.source = append(&item.source, FULL_ADMISSION);
            if !sparse {
                item.source = append(&item.source, PIN);
            }
            match id {
                "roles-dense-admission" => {
                    item.instances = Some(1024);
                    item.complete_counts = Some((2304, 1536));
                }
                "roles-pinned" => {
                    item.pin_property = Some("MeasuredSetting");
                    item.instances = Some(1);
                    item.complete_counts = Some((4, 4));
                }
                "roles-admission-only" | "roles-dense-admission-only" => {
                    item.property = "MeasureAdmission";
                    item.expected = vec![Outcome::InstanceNotFound];
                    item.complete_counts = Some((0, 0));
                    if !sparse {
                        // Generic checks count all settings. Projected checks
                        // count only settings that differ on used axes.
                        item.instances = None;
                    }
                }
                _ => {}
            }
        }
        "roles-joinable" => {
            item.source = SOURCE.replace(ROLE_DOMAIN, WIDE_DOMAIN);
            item.instances = Some(64);
            item.complete_counts = Some((729, 1458));
        }
        "roles-early" | "roles-late" => {
            let wide = SOURCE
                .replace(ROLE_DOMAIN, WIDE_DOMAIN)
                .replace("  const trusted:", "  const requireAll: Bool\n  const trusted:")
                .replace(
                    "and (rule == EditorOnly or (rule == ApprovedOnly and trusted))",
                    "and (rule == EditorOnly or (rule == ApprovedOnly and trusted))\n    and (not requireAll or (all r in Role: (r in openRoles) implies (r in members)))",
                );
            item.source = append(&wide, EARLY_LATE);
            item.scenario = if id == "roles-early" { "Early" } else { "Late" };
            item.expected = vec![Outcome::Violation];
            item.instances = Some(1);
            item.complete_counts = None;
        }
        _ => return Err(format!("unknown workload {id}; use list")),
    }
    Ok(())
}

pub(super) fn shortest(id: &str) -> Option<usize> {
    match id {
        "roles-early" => Some(2),
        "roles-late" => Some(7),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use model_workbench::{Coverage, GenerationMode, check_with_options, prepare};

    #[test]
    fn dense_admission_projects_the_unused_flag_axis() {
        let mut item = Workload::load("roles-dense-admission-only", None).unwrap();
        let document = prepare(&item.source).unwrap();
        for (mode, coverage, instances) in [
            (GenerationMode::Generic, Coverage::Labeled, 1024),
            (GenerationMode::Projected, Coverage::Projected, 4),
        ] {
            item.options.generation = mode;
            let report =
                check_with_options(&document, item.scenario, item.property, &item.options).unwrap();
            item.validate(&report).unwrap();
            assert_eq!(report.coverage, coverage);
            assert_eq!(report.stats.admissible_instances, instances);
        }
    }
}
