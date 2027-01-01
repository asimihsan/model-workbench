use model_workbench_protocol::worker::WorkerResponse;
use serde::Deserialize;

#[derive(Debug, Deserialize)]
pub(crate) struct MalformedMessage {
    pub id: String,
    revision: Option<serde_json::Value>,
}

impl MalformedMessage {
    pub fn could_match(&self, id: &str, revision: &str) -> bool {
        self.id == id
            && self
                .revision
                .as_ref()
                .and_then(serde_json::Value::as_str)
                .is_none_or(|value| value == revision)
    }
}

pub(crate) fn decode(text: &str) -> Result<WorkerResponse, Option<MalformedMessage>> {
    serde_json::from_str(text).map_err(|_| serde_json::from_str(text).ok())
}

pub(crate) struct Presentation {
    pub raw: String,
    pub digest: Option<String>,
}

impl Presentation {
    pub fn matches(&self) -> bool {
        self.digest
            .as_ref()
            .is_some_and(|digest| *digest == crate::artifact_digest::sha256(self.raw.as_bytes()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presentation_digest_must_match_the_exact_raw_response() {
        let raw = r#"{"ok":true}"#.to_owned();
        let digest = crate::artifact_digest::sha256(raw.as_bytes());
        assert!(
            Presentation {
                raw: raw.clone(),
                digest: Some(digest.clone())
            }
            .matches()
        );
        assert!(
            !Presentation {
                raw: format!("{raw} "),
                digest: Some(digest)
            }
            .matches()
        );
        assert!(!Presentation { raw, digest: None }.matches());
    }

    #[test]
    fn malformed_result_retains_the_identity_needed_to_discard_late_messages() {
        let malformed = r#"{"type":"result","id":"old","revision":"9"}"#;
        let identity = decode(malformed).unwrap_err().unwrap();
        assert_eq!(identity.id, "old");
        assert!(identity.could_match("old", "9"));
        assert!(!identity.could_match("old", "10"));
        let numeric = r#"{"type":"result","id":"old","revision":9}"#;
        let identity = decode(numeric).unwrap_err().unwrap();
        assert!(!identity.could_match("current", "10"));
        assert!(identity.could_match("old", "9"));
        assert!(decode("not JSON").unwrap_err().is_none());
        assert!(decode(r#"{"type":"unknown"}"#).unwrap_err().is_none());
    }
}
