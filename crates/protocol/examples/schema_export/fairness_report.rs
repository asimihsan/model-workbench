use model_workbench_protocol::fairness::relaxation::verification_issue;
use serde::Deserialize;
use std::io::{self, Read, Write};

#[derive(Deserialize)]
#[serde(untagged)]
enum Case {
    Json { text: String },
    InvalidUtf8 { bytes: Vec<u8> },
}

pub(super) fn classify(input: impl Read, mut output: impl Write) -> io::Result<()> {
    const MAX_CORPUS_BYTES: u64 = 2 * 1024 * 1024;
    let mut corpus = String::new();
    input
        .take(MAX_CORPUS_BYTES + 1)
        .read_to_string(&mut corpus)?;
    if corpus.len() as u64 > MAX_CORPUS_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "fairness report corpus exceeds 2 MiB",
        ));
    }
    for line in corpus.lines() {
        let case: Case = serde_json::from_str(line)?;
        let bytes = match &case {
            Case::Json { text } => text.as_bytes(),
            Case::InvalidUtf8 { bytes } => bytes.as_slice(),
        };
        serde_json::to_writer(
            &mut output,
            &verification_issue(bytes).map(|issue| issue.rule_id()),
        )?;
        writeln!(output)?;
    }
    Ok(())
}
