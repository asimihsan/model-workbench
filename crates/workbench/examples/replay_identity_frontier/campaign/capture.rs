//! Run one bounded, fresh SQLite receiver capture.
use std::error::Error;
use std::io::Write;
use std::process::{Command, Stdio};

use serde_json::Value as Json;

#[derive(Debug)]
pub(crate) struct UnresolvedCampaign(pub(super) &'static str);

impl std::fmt::Display for UnresolvedCampaign {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            formatter,
            "Replay Identity campaign unresolved ({})",
            self.0
        )
    }
}

impl Error for UnresolvedCampaign {}

pub(super) fn capture(schedule: &Json, variant: &str) -> Result<Json, Box<dyn Error>> {
    let input = serde_json::to_vec(schedule)?;
    Ok(serde_json::from_slice(&capture_bytes(&input, variant)?)?)
}

fn capture_bytes(input: &[u8], variant: &str) -> Result<Vec<u8>, Box<dyn Error>> {
    let wrapper = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../scripts/run_conformance_process.py",
    );
    let driver = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../examples/replay-identity/conformance/campaign.py",
    );
    let mut process = Command::new("python3")
        .args(["-B", wrapper, "120", "--capture-stdout", driver, variant])
        .env_remove("GITHUB_TOKEN")
        .env_remove("FORGEJO_TOKEN")
        .env_remove("GITEA_TOKEN")
        .env_remove("CARGO_GIT_READ_TOKEN")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    let sent = process
        .stdin
        .take()
        .ok_or("missing campaign input pipe")?
        .write_all(input);
    // The supervisor owns process cleanup, including when a child closes
    // its input early. Reap it before interpreting the write error.
    let output = process.wait_with_output()?;
    if output.status.code() == Some(3) {
        return Err(UnresolvedCampaign("process_limit").into());
    }
    sent?;
    if !output.status.success() {
        return Err(format!("Replay Identity receiver exited with {}", output.status).into());
    }
    Ok(output.stdout)
}
