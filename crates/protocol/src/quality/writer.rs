use std::io::{self, Write};

use serde::Serialize;

use super::report::{ProbeReport, ReportCompletion, ReportEngine, ReportSchema};
use crate::row_stream::RowStream;

#[derive(Serialize)]
struct Header<'a> {
    schema: ReportSchema,
    engine: &'a ReportEngine,
    source_sha256: &'a str,
}

/// Stream a versioned quality report one probe at a time.
///
/// This writer does not verify the report's evidence or the consistency of
/// its totals. Use the model checker to establish the evidence and
/// [`crate::quality::v3::QualityReport::decode`] to check the finished contract.
pub struct QualityWriter<W>(RowStream<W>);

impl<W: Write> QualityWriter<W> {
    /// Write the header and open the probe array.
    pub fn begin(
        out: W,
        schema: ReportSchema,
        engine: &ReportEngine,
        source_sha256: &str,
    ) -> io::Result<Self> {
        let header = Header {
            schema,
            engine,
            source_sha256,
        };
        RowStream::begin(out, &header, "probes").map(Self)
    }

    /// Write one probe. If writing fails, the report cannot be completed.
    pub fn write_probe(&mut self, probe: &ProbeReport) -> io::Result<()> {
        self.0.write_row(probe)
    }

    /// Deliver buffered bytes without closing the report.
    pub fn flush(&mut self) -> io::Result<()> {
        self.0.flush()
    }

    /// Close the report with its flattened completion fields and return the writer.
    pub fn finish(self, completion: &ReportCompletion) -> io::Result<W> {
        let mut out = self.0.end_rows()?;
        let bytes = serde_json::to_vec(completion)?;
        let suffix = bytes
            .strip_prefix(b"{")
            .expect("quality completion serializes to a JSON object");
        out.write_all(b",")?;
        out.write_all(suffix)?;
        Ok(out)
    }
}
