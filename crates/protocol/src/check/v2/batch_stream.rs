//! Shared JSON framing for typed streaming batch reports.

use serde::Serialize;
use std::io::{self, Write};

pub(crate) struct RowStream<W> {
    out: W,
    rows: RowState,
}

#[derive(Clone, Copy)]
enum RowState {
    Empty,
    Written,
    Failed,
}

impl<W: Write> RowStream<W> {
    /// Write the batch header and open the row array.
    pub(crate) fn begin(mut out: W, header: &impl Serialize) -> io::Result<Self> {
        let bytes = serde_json::to_vec(header)?;
        let prefix = bytes
            .strip_suffix(b"}")
            .expect("a batch header serializes to a JSON object");
        out.write_all(prefix)?;
        out.write_all(b",\"rows\":[")?;
        Ok(Self {
            out,
            rows: RowState::Empty,
        })
    }

    /// Write one complete row. If writing fails, the stream cannot be resumed.
    pub(crate) fn write_row(&mut self, row: &impl Serialize) -> io::Result<()> {
        let state = std::mem::replace(&mut self.rows, RowState::Failed);
        match state {
            RowState::Empty => {}
            RowState::Written => self.out.write_all(b",")?,
            RowState::Failed => return Err(failed_stream()),
        }
        serde_json::to_writer(&mut self.out, row)?;
        self.rows = RowState::Written;
        Ok(())
    }

    /// Deliver buffered bytes without closing the report. A flush failure
    /// leaves an incomplete stream.
    pub(crate) fn flush(&mut self) -> io::Result<()> {
        if matches!(self.rows, RowState::Failed) {
            return Err(failed_stream());
        }
        self.out
            .flush()
            .inspect_err(|_| self.rows = RowState::Failed)
    }

    /// Close the report and return the writer. The caller owns flushing it.
    pub(crate) fn finish(mut self, totals: &impl Serialize) -> io::Result<W> {
        if matches!(self.rows, RowState::Failed) {
            return Err(failed_stream());
        }
        self.out.write_all(b"],\"totals\":")?;
        serde_json::to_writer(&mut self.out, totals)?;
        self.out.write_all(b"}")?;
        Ok(self.out)
    }
}

fn failed_stream() -> io::Error {
    io::Error::other("the batch stream previously failed")
}
