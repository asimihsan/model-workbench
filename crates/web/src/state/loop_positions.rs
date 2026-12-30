//! Navigation hints only. The engine remains responsible for verifying the loop.
use model_workbench_protocol::Lasso;
use serde::Deserialize;
use serde_json::Value;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct LoopPositions {
    pub trigger: usize,
    pub start: usize,
}

impl LoopPositions {
    pub fn read(value: &Value, steps: usize) -> Option<Self> {
        let lasso = Lasso::deserialize(value).ok()?;
        let trigger = lasso.trigger as usize;
        let start = lasso.loop_start as usize;
        (trigger <= start && start < steps).then_some(Self { trigger, start })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn jump_targets_are_real_states_before_the_loop_closes() {
        for steps in 0..=6 {
            for trigger in 0..=7 {
                for start in 0..=7 {
                    let hint = json!({"grounding":[],"trigger":trigger,"loop_start":start});
                    let expected = (0..steps)
                        .find(|&i| i == start && (0..=i).contains(&trigger))
                        .map(|_| LoopPositions { trigger, start });
                    assert_eq!(LoopPositions::read(&hint, steps), expected);
                }
            }
        }
        for bad in [json!(null), json!(-1), json!(4294967296_u64), json!("1")] {
            let hint = json!({"grounding":[],"trigger":0,"loop_start":bad});
            assert_eq!(LoopPositions::read(&hint, 3), None);
        }
    }
}
