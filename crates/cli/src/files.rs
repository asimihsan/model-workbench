use std::{
    fs::File,
    io::{Read, Write},
    path::Path,
};

use model_workbench::{self as workbench, Diagnostic, DiagnosticKind, Document};

pub(crate) fn source(path: &Path) -> Result<Document, Diagnostic> {
    prepare_source(path, &source_bytes(path)?)
}

pub(crate) fn source_bytes(path: &Path) -> Result<Vec<u8>, Diagnostic> {
    read(path, workbench::SOURCE_BYTE_LIMIT, DiagnosticKind::Cutoff)
}

pub(crate) fn prepare_source(path: &Path, bytes: &[u8]) -> Result<Document, Diagnostic> {
    workbench::prepare(source_text(path, bytes)?)
}

pub(crate) fn source_text<'a>(path: &Path, bytes: &'a [u8]) -> Result<&'a str, Diagnostic> {
    std::str::from_utf8(bytes).map_err(|error| Diagnostic {
        kind: DiagnosticKind::Input,
        message: format!("{} is not UTF-8", path.display()),
        span: Some(error.valid_up_to()..error.valid_up_to() + error.error_len().unwrap_or(1)),
    })
}

pub(crate) fn trace(path: &Path) -> Result<Vec<u8>, Diagnostic> {
    read(
        path,
        workbench::TRACE_BYTE_LIMIT,
        DiagnosticKind::InvalidReplay,
    )
}

pub(crate) fn diagram_style(path: &Path) -> Result<Vec<u8>, Diagnostic> {
    read(
        path,
        workbench::DIAGRAM_STYLE_BYTE_LIMIT,
        DiagnosticKind::Input,
    )
}

pub(crate) fn instance(path: &Path) -> Result<Vec<u8>, Diagnostic> {
    read(path, workbench::INSTANCE_BYTE_LIMIT, DiagnosticKind::Cutoff)
}

pub(crate) fn read(
    path: &Path,
    limit: usize,
    oversize: DiagnosticKind,
) -> Result<Vec<u8>, Diagnostic> {
    let mut bytes = Vec::new();
    File::open(path)
        .and_then(|file| file.take(limit as u64 + 1).read_to_end(&mut bytes))
        .map_err(|error| crate::args::input(format!("{}: {error}", path.display())))?;
    if bytes.len() > limit {
        return Err(Diagnostic {
            kind: oversize,
            message: format!("{} exceeds {limit} bytes", path.display()),
            span: None,
        });
    }
    Ok(bytes)
}

/// Prepare a writable directory without reserving or replacing evidence files.
pub(crate) fn prepare_trace_directory(path: &Path) -> Result<(), Diagnostic> {
    if path.as_os_str().is_empty() {
        return Err(crate::args::input(
            "--trace-dir requires a nonempty directory path",
        ));
    }
    std::fs::create_dir_all(path)
        .and_then(|()| tempfile::NamedTempFile::new_in(path)?.close())
        .map_err(|error| {
            crate::args::input(format!(
                "cannot prepare trace directory {}: {error}",
                path.display()
            ))
        })
}

pub(crate) fn publish(path: &Path, bytes: &[u8]) -> Result<(), Diagnostic> {
    write_atomically(path, bytes, false)
}

/// Write `bytes` to `path` atomically, replacing any file already there.
pub(crate) fn replace(path: &Path, bytes: &[u8]) -> Result<(), Diagnostic> {
    write_atomically(path, bytes, true)
}

fn write_atomically(path: &Path, bytes: &[u8], replace: bool) -> Result<(), Diagnostic> {
    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let write = || -> std::io::Result<()> {
        let mut file = tempfile::NamedTempFile::new_in(parent)?;
        file.write_all(bytes)?;
        file.as_file().sync_all()?;
        if replace {
            file.persist(path)?;
        } else {
            file.persist_noclobber(path)?;
        }
        Ok(())
    };
    write()
        .map_err(|error| crate::args::input(format!("cannot publish {}: {error}", path.display())))
}

/// Render a witness as Mermaid and publish it, warning about actions no step took.
pub(crate) fn draw(
    diagram: &crate::args::Diagram,
    input: workbench::WitnessDiagramInput<'_>,
) -> Result<(), workbench::Diagnostic> {
    let options = workbench::MermaidOptions {
        lanes: diagram.lanes.clone(),
        style: diagram.style.clone(),
        caption: diagram.caption.clone(),
        detail: diagram.detail,
    };
    let drawn = workbench::witness_mermaid(input, &options);
    for action in &drawn.unused_actions {
        crate::note(&format!(
            "style or lane action {action} matched no step of this witness"
        ));
    }
    for variable in &drawn.unknown_variables {
        crate::note(&format!(
            "style variable {variable} is not a variable of the model"
        ));
    }
    publish(&diagram.path, drawn.text.as_bytes())
}
