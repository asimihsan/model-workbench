//! Derive only missing contrast checks while preserving source-bound evidence.

use model_workbench::{Diagnostic, Document, prepare_ad_hoc_contrast};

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
    *original_sha256 = Some(result_json::sha256(&bytes));
    let original = files::source_text(&request.model, &bytes)?;
    let alternatives: Vec<_> = request.alternatives().collect();
    let (source, document) = prepare_ad_hoc_contrast(
        original,
        &request.baseline,
        &alternatives,
        &request.property,
    )?;
    *source_sha256 = Some(document.source_sha256().to_owned());
    if let Some(path) = &request.derived_model {
        files::publish(path, source.as_bytes())?;
    }
    Ok(document)
}
