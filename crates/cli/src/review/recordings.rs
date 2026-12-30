use std::io::Write;
use std::{ffi::OsString, path::PathBuf};

use model_workbench::{
    Diagnostic, DiagnosticKind, Document, OBSERVATION_MAPPING_BYTE_LIMIT, RECORDING_BYTE_LIMIT,
    check_operation_recording, check_recording,
};
use model_workbench_protocol::{
    recording::{SavedRecordingCheck, operations::OperationRecordingOutcome},
    review::conformance::{ConformanceOutcome, MappingKind, RecordingEvidence},
};
use sha2::{Digest, Sha256};

use crate::{args, files};

pub(super) struct Request {
    kind: MappingKind,
    scenario: String,
    mapping: PathBuf,
    recording: PathBuf,
}

pub(super) struct Capture {
    kind: MappingKind,
    scenario: String,
    mapping: Vec<u8>,
    recording: Vec<u8>,
    mapping_sha256: String,
    recording_sha256: String,
}

impl Request {
    pub(super) fn parse(
        kind: MappingKind,
        arguments: &mut impl Iterator<Item = OsString>,
    ) -> Result<Self, Diagnostic> {
        Ok(Self {
            kind,
            scenario: args::text(arguments, "SCENARIO")?,
            mapping: args::required(arguments, "MAPPING")?.into(),
            recording: args::required(arguments, "RECORDING")?.into(),
        })
    }

    pub(super) fn load(self) -> Result<Capture, Diagnostic> {
        let mapping = files::read(
            &self.mapping,
            OBSERVATION_MAPPING_BYTE_LIMIT,
            DiagnosticKind::Input,
        )?;
        let recording = files::read(&self.recording, RECORDING_BYTE_LIMIT, DiagnosticKind::Input)?;
        Ok(Capture {
            kind: self.kind,
            scenario: self.scenario,
            mapping_sha256: super::hex(Sha256::digest(&mapping)),
            recording_sha256: super::hex(Sha256::digest(&recording)),
            mapping,
            recording,
        })
    }
}

impl Capture {
    pub(super) fn matches(&self, saved: &RecordingEvidence) -> bool {
        saved.mapping_kind == self.kind
            && saved.scenario == self.scenario
            && saved.mapping_sha256 == self.mapping_sha256
            && saved.recording_sha256 == self.recording_sha256
    }

    pub(super) fn reproduce(
        &self,
        document: &Document,
        id: usize,
        limit: u64,
    ) -> Result<RecordingEvidence, Diagnostic> {
        let mut bytes = super::Bounded(Vec::new());
        match self.kind {
            MappingKind::Observation => super::write_json(
                &mut bytes,
                &check_recording(
                    document,
                    &self.scenario,
                    &self.mapping,
                    &self.recording,
                    limit,
                )?,
            )?,
            MappingKind::Operation => super::write_json(
                &mut bytes,
                &check_operation_recording(
                    document,
                    &self.scenario,
                    &self.mapping,
                    &self.recording,
                    limit,
                )?,
            )?,
        }
        bytes.write_all(b"\n").map_err(super::cutoff)?;
        let report_sha256 = super::hex(Sha256::digest(&bytes.0));
        let report = SavedRecordingCheck::decode(&bytes.0).map_err(|error| {
            args::input(format!("invalid reproduced recording report: {error}"))
        })?;
        let outcome = match report.result {
            OperationRecordingOutcome::Matched { command_ends, .. } => {
                ConformanceOutcome::Matched {
                    commands: command_ends.len(),
                }
            }
            OperationRecordingOutcome::Mismatch { step, .. } => {
                ConformanceOutcome::Mismatch { step }
            }
            OperationRecordingOutcome::Unresolved { step, reason } => {
                ConformanceOutcome::Unresolved { step, reason }
            }
        };
        Ok(RecordingEvidence {
            id,
            scenario: report.scenario,
            property: report.property,
            instance: report.instance,
            implementation_revision: report.implementation_revision,
            mapping_revision: report.mapping_revision,
            mapping_kind: self.kind,
            mapping_sha256: report.mapping_sha256,
            recording_sha256: report.recording_sha256,
            completion: report.completion,
            work: report.work,
            report_sha256,
            outcome,
        })
    }
}
