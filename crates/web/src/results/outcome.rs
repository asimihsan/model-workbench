use serde::Deserialize;
use serde_json::Value;

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum CheckOutcome {
    Holds,
    Violation,
    Found,
    Unreachable,
    InstanceFound,
    InstanceNotFound,
    Cutoff,
}

impl CheckOutcome {
    pub(crate) fn read(report: &Value) -> Option<Self> {
        let selection = &report["selection"];
        if report["kind"] != "check"
            || !selection["scope"].is_object()
            || !["model", "scenario", "property"]
                .iter()
                .all(|key| selection[*key].is_string())
        {
            return None;
        }
        let outcome = report["outcome"].as_str()?;
        Self::deserialize(
            serde::de::value::StrDeserializer::<serde::de::value::Error>::new(outcome),
        )
        .ok()
    }

    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Holds => "Holds in this finite scope",
            Self::Violation => "Violation found",
            Self::Found => "Reachable state found",
            Self::Unreachable => "State is unreachable",
            Self::InstanceFound => "Configuration found",
            Self::InstanceNotFound => "No matching configuration",
            Self::Cutoff => "Cutoff — exploration incomplete",
        }
    }
}
