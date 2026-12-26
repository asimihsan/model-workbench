//! Derive only missing contrast checks while preserving source-bound evidence.

use model_workbench::{Diagnostic, Document, describe, prepare, prepare_ad_hoc};

use super::Request;
use crate::{files, result_json};

pub(super) fn document(
    request: &Request,
    source_sha256: &mut Option<String>,
    original_sha256: &mut Option<String>,
) -> Result<Document, Diagnostic> {
    if !request.ad_hoc {
        return result_json::source(&request.model, request.json.then_some(source_sha256));
    }

    let bytes = files::source_bytes(&request.model)?;
    let original = files::source_text(&request.model, &bytes)?;
    let mut document = prepare(original)?;
    *original_sha256 = Some(document.source_sha256().to_owned());
    let mut source = original.to_owned();
    for scenario in [&request.baseline, &request.alternative] {
        let description = describe(&document)?;
        let declared = description
            .queries
            .iter()
            .any(|query| query.scenario == *scenario && query.property == request.property);
        if !declared {
            (source, document) = prepare_ad_hoc(&source, scenario, &request.property)?;
        }
    }
    *source_sha256 = Some(document.source_sha256().to_owned());
    if let Some(path) = &request.derived_model {
        files::publish(path, source.as_bytes())?;
    }
    Ok(document)
}
