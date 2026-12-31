// SPDX-License-Identifier: MPL-2.0
//! Preserve the original full check and trace-only transports. A caller
//! requesting the selected configuration gets its original encoded bytes.
use super::{CheckOptions, Diagnostic, Json, checked};
use serde_json::json;
use sha2::{Digest, Sha256};

pub(super) fn present(
    report: crate::CheckReport,
    options: &CheckOptions,
    trace: bool,
    instance: bool,
) -> Result<Json, Diagnostic> {
    if !trace && !instance {
        return checked(report);
    }
    let identity = report.source_sha256.clone();
    let mut response = checked(report)?;
    let fields = response.as_object_mut().expect("check report");
    for key in ["instance", "witness", "lasso"] {
        fields.remove(key);
    }
    // Keep exactly one copy of each requested artifact, with a digest
    // over the encoded string before it crosses either worker boundary.
    for (requested, key, digest_key) in [
        (trace, "trace", "trace_sha256"),
        (instance, "instance_artifact", "instance_sha256"),
    ] {
        if requested {
            let digest = fields[key]
                .as_str()
                .map(|bytes| crate::lower_hex(&Sha256::digest(bytes.as_bytes())));
            fields.insert(digest_key.to_owned(), json!(digest));
        } else {
            fields.remove(key);
        }
    }
    response["kind"] = json!(if instance {
        "check_artifacts_v1"
    } else {
        "check_trace_v1"
    });
    response["source_sha256"] = json!(identity);
    response["generation"] = json!(options.generation);
    response["work_limit"] = json!(options.work_limit.map(|n| n.to_string()));
    Ok(response)
}
