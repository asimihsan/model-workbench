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
    pub(super) presentation_digest: Option<[u8; 32]>,
    prepared: Option<(String, Document)>,
}

impl Session {
    pub fn with_storage(storage: crate::StorageMode) -> Self {
        Self {
            storage,
            ..Default::default()
        }
    }

    /// Digest of the exact serialized response for the latest supported
    /// presentation. This detects transport drift, not a malicious worker.
    pub fn presentation_sha256(&self) -> Option<String> {
        self.presentation_digest
            .as_ref()
            .map(|bytes| crate::lower_hex(bytes))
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
        self.matches_presentation(
            source,
            report,
            &["invariant_coverage_v1", "pending_coverage_v1"],
        )
    }

    /// Match every label and state note from the latest replay diagram.
    pub fn matches_diagram(&self, source: &str, report: &str) -> bool {
        self.matches_presentation(source, report, &["replay_diagram_v1"])
    }

    fn matches_presentation(&self, source: &str, report: &str, kinds: &[&str]) -> bool {
        let Some((cached, document)) = &self.prepared else {
            return false;
        };
        if cached != source || report.len() > super::WIRE_BYTE_LIMIT {
            return false;
        }
        let Ok(crate::strict_json::Strict(actual)) = serde_json::from_str(report) else {
            return false;
        };
        if actual["source_sha256"] != document.source_sha256()
            || !actual["kind"].as_str().is_some_and(|k| kinds.contains(&k))
        {
            return false;
        }
        // Require the complete result from the last call, including ordered
        // action names, exact site spans and observations. A different report
        // may be internally consistent and still omit a disabled safeguard.
        use sha2::{Digest, Sha256};
        let Some(expected) = self.presentation_digest else {
            return false;
        };
        let envelope = serde_json::json!({"ok":true,"report":actual});
        Sha256::digest(envelope.to_string().as_bytes())[..] == expected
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
