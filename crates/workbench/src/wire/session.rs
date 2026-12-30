//! Single-entry exact-source cache. Query results and mutable search state are never cached.
use crate::{Diagnostic, Document};

/// A bounded gateway session for repeated queries against one source document.
///
/// Exact UTF-8 bytes determine reuse, including whitespace and line endings.
/// A source change evicts the previous entry before preparing the replacement;
/// invalid sources therefore cannot retain a second document or stale identity.
#[derive(Default)]
pub struct Session {
    pub(super) storage: crate::StorageMode,
    prepared: Option<(String, Document)>,
}

impl Session {
    pub fn with_storage(storage: crate::StorageMode) -> Self {
        Self {
            storage,
            ..Default::default()
        }
    }

    /// Match an opt-in v2 navigation inventory against this exact prepared
    /// source, including the declaration order and all nested byte spans.
    pub fn matches_action_locations(&self, source: &str, inventory: &str) -> bool {
        let Some((cached, document)) = &self.prepared else {
            return false;
        };
        if cached != source || inventory.len() > super::WIRE_BYTE_LIMIT {
            return false;
        }
        // Typed deserialization also accepts positional arrays and omitted
        // optional fields. Clients read the original JSON by field name.
        let Ok(crate::strict_json::Strict(actual)) = serde_json::from_str(inventory) else {
            return false;
        };
        crate::elaborate::locations(document.tree.root(), document.source_sha256(), source, true)
            .is_ok_and(|expected| serde_json::json!(expected) == actual)
    }

    /// Check live coverage against the prepared document and the named JSON
    /// contract. This checks consistency, not the truth of observations.
    #[cfg(feature = "branch-observation-study")]
    pub fn matches_coverage(&self, source: &str, report: &str) -> bool {
        use model_workbench_protocol::quality::live::{PendingReport, Report};

        let Some((cached, document)) = &self.prepared else {
            return false;
        };
        if cached != source || report.len() > super::WIRE_BYTE_LIMIT {
            return false;
        }
        let Ok(crate::strict_json::Strict(actual)) = serde_json::from_str(report) else {
            return false;
        };
        if actual["source_sha256"] != document.source_sha256() {
            return false;
        }
        // Serde also accepts positional structs. Agents consume named fields.
        match actual["kind"].as_str() {
            Some("invariant_coverage_v1") => <Report as serde::Deserialize>::deserialize(&actual)
                .is_ok_and(|r| r.consistent(source) && serde_json::json!(r) == actual),
            Some("pending_coverage_v1") => {
                <PendingReport as serde::Deserialize>::deserialize(&actual)
                    .is_ok_and(|r| r.consistent() && serde_json::json!(r) == actual)
            }
            _ => false,
        }
    }

    /// Validate the typed inspection before exposing it outside this Worker.
    pub fn matches_inspection(
        &self,
        source: &str,
        scenario: &str,
        property: &str,
        limit: u64,
        report: &str,
    ) -> bool {
        let Some((cached, document)) = &self.prepared else {
            return false;
        };
        cached == source
            && report.len() <= super::WIRE_BYTE_LIMIT
            && serde_json::from_str::<model_workbench_protocol::property_influence::Report>(report)
                .is_ok_and(|r| {
                    r.matches_request(document.source_sha256(), scenario, property, limit)
                })
    }

    pub(super) fn document(&mut self, source: &str) -> Result<&Document, Diagnostic> {
        if !self
            .prepared
            .as_ref()
            .is_some_and(|(text, _)| text == source)
        {
            self.prepared = None;
            let document = crate::prepare(source)?;
            self.prepared = Some((source.to_owned(), document));
        }
        Ok(&self.prepared.as_ref().expect("prepared source present").1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const SOURCE: &str = include_str!("../../../../examples/fair-lock/fair_lock.model");

    #[test]
    fn exact_source_reuse_and_eviction_preserve_stateless_responses() {
        let mut session = Session::default();
        let first = session.document(SOURCE).unwrap() as *const Document;
        assert_eq!(first, session.document(SOURCE).unwrap() as *const Document);
        for source in [SOURCE.to_owned(), SOURCE.replace('\n', "\r\n")] {
            for operation in ["describe", "check"] {
                let request = if operation == "describe" {
                    json!({"operation": operation, "source": source})
                } else {
                    json!({"operation": operation, "source": source,
                        "scenario": "Strong", "property": "MutualExclusion"})
                }
                .to_string();
                assert_eq!(
                    session.execute_json(&request),
                    super::super::execute_json(&request)
                );
            }
            assert_eq!(session.prepared.as_ref().unwrap().0, source);
        }
        assert!(session.document("model invalid {").is_err());
        assert!(session.prepared.is_none());
        assert!(
            session
                .document(&" ".repeat(crate::SOURCE_BYTE_LIMIT + 1))
                .is_err()
        );
        assert!(session.prepared.is_none());
        assert!(session.document(SOURCE).is_ok());
    }
}
