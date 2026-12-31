//! Portable fields of the fairness comparison report.
pub mod relaxation;

pub mod v1 {
    mod report;
    pub use report::*;

    use std::borrow::Cow;

    use serde::{Deserialize, Deserializer, Serialize, de};

    use crate::{WorkUnits, check::v2::DiagnosticReport};

    /// The producer always emits nullable fields, including the pin digest.
    #[cfg(feature = "report-schema")]
    pub fn inspection_schema() -> schemars::Schema {
        schemars::generate::SchemaSettings::draft2020_12()
            .for_serialize()
            .into_generator()
            .into_root_schema_for::<Inspection<'static>>()
    }

    /// One configuration's grounded directives. Inspection does not run a check.
    #[derive(Debug, Serialize, Deserialize)]
    #[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
    #[serde(tag = "kind", deny_unknown_fields)]
    pub enum Inspection<'a> {
        #[serde(rename = "fairness_assumptions_v1")]
        Assumptions {
            source_sha256: Cow<'a, str>,
            // Missing identity is ambiguous. An unpinned inspection emits null.
            #[serde(deserialize_with = "Deserialize::deserialize")]
            pin_sha256: Option<String>,
            scenario: Cow<'a, str>,
            property: Cow<'a, str>,
            work_limit: WorkUnits,
            assumptions: crate::contrast::v1::Assumptions<'a>,
        },
    }

    /// The row's replay assessment, separate from the check verdict and the
    /// result of writing a trace. It describes a claim made by the producer.
    #[derive(Debug, Serialize, Deserialize)]
    #[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
    #[serde(tag = "status", rename_all = "snake_case", deny_unknown_fields)]
    pub enum ReplayEvidence<'a> {
        Unstarted {
            verified_work: (),
        },
        Diagnostic {
            verified_work: (),
            diagnostic: DiagnosticReport<'a>,
        },
        Verified {
            verified_work: WorkUnits,
            trace: TracePublication<'a>,
        },
    }

    /// Whether the verified trace was requested and written successfully.
    #[derive(Debug, Serialize, Deserialize)]
    #[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
    #[serde(tag = "status", rename_all = "snake_case", deny_unknown_fields)]
    pub enum TracePublication<'a> {
        NotRequested {},
        Saved {
            name: Cow<'a, str>,
            #[serde(deserialize_with = "decode_digest")]
            #[cfg_attr(feature = "report-schema", schemars(regex(pattern = "^[a-f0-9]{64}$")))]
            sha256: Cow<'a, str>,
        },
        Failed {
            diagnostic: DiagnosticReport<'a>,
        },
    }

    fn decode_digest<'de, D: Deserializer<'de>>(input: D) -> Result<Cow<'static, str>, D::Error> {
        let digest = String::deserialize(input)?;
        if digest.len() != 64
            || !digest
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
        {
            return Err(de::Error::custom(
                "expected a lowercase SHA-256 trace digest",
            ));
        }
        Ok(Cow::Owned(digest))
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::v1::ReplayEvidence;

    #[test]
    fn fairness_v1_replay_and_trace_evidence_keep_their_wire_shapes() {
        let diagnostic = json!({
            "kind": "input", "message": "example", "span": {"start": "1", "end": "7"}
        });
        let checks = [
            json!({"status": "unstarted", "verified_work": null}),
            json!({"status": "diagnostic", "verified_work": null, "diagnostic": diagnostic}),
            json!({"status": "verified", "verified_work": "18446744073709551615",
                   "trace": {"status": "not_requested"}}),
            json!({"status": "verified", "verified_work": "9007199254740993",
                   "trace": {"status": "saved", "name": "01-Weak.trace.json", "sha256": "a".repeat(64)}}),
            json!({"status": "verified", "verified_work": "12",
                   "trace": {"status": "failed", "diagnostic": diagnostic}}),
        ];
        for check in checks {
            let parsed: ReplayEvidence<'static> = serde_json::from_value(check.clone()).unwrap();
            assert_eq!(serde_json::to_value(parsed).unwrap(), check);
        }
    }

    #[test]
    fn invalid_replay_shapes_cannot_look_verified() {
        let good = json!({"status": "verified", "verified_work": "12",
                          "trace": {"status": "not_requested"}});
        for (field, invalid) in [
            ("status", json!("complete")),
            ("verified_work", json!(12)),
            ("verified_work", json!(null)),
            ("verified_work", json!("18446744073709551616")),
            ("trace", json!({"status": "failed"})),
            ("trace", json!({"status": "saved", "name": "trace.json"})),
            (
                "trace",
                json!({"status": "saved", "name": "trace.json", "sha256": null}),
            ),
            (
                "trace",
                json!({"status": "saved", "name": "trace.json", "sha256": "A".repeat(64)}),
            ),
        ] {
            let mut changed = good.clone();
            changed[field] = invalid;
            assert!(serde_json::from_value::<ReplayEvidence<'static>>(changed).is_err());
        }
        let false_verification: Value = json!({
            "status": "unstarted", "verified_work": "12", "trace": {"status": "not_requested"}
        });
        assert!(serde_json::from_value::<ReplayEvidence<'static>>(false_verification).is_err());
    }
}
