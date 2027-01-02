// SPDX-License-Identifier: MPL-2.0

//! Private HTTP entry point used by the utility host's tunnel client.

use std::{
    env, fs, io,
    num::NonZeroUsize,
    path::{Path, PathBuf},
};

use mcp_server_kit::{ServerError, unix_http};
use tokio::signal::unix::{SignalKind, signal};

use crate::Workbench;

const MAX_HTTP_INPUT: NonZeroUsize = NonZeroUsize::new(4 * 1024 * 1024).unwrap();

pub async fn serve(server: Workbench, path: &Path) -> Result<(), ServerError> {
    let credential_file = env::var_os("MODEL_WORKBENCH_MCP_TOKEN_FILE")
        .map(PathBuf::from)
        .or_else(|| {
            env::var_os("CREDENTIALS_DIRECTORY")
                .map(|directory| PathBuf::from(directory).join("mcp-local-token"))
        })
        .ok_or_else(|| io::Error::other("missing local forwarding token credential file"))?;
    let token = fs::read_to_string(credential_file)?;
    let listener = unix_http::bind_private_socket(path)?;
    let shutdown = unix_http::CancellationToken::new();
    let mut terminate = signal(SignalKind::terminate())?;
    let mut interrupt = signal(SignalKind::interrupt())?;
    let signal_shutdown = shutdown.clone();
    let signal_task = tokio::spawn(async move {
        tokio::select! {
            _ = terminate.recv() => {}
            _ = interrupt.recv() => {}
        }
        signal_shutdown.cancel();
    });
    let result = unix_http::serve(
        listener,
        move || Ok(server.clone()),
        token.trim_end_matches(['\r', '\n']).to_owned(),
        MAX_HTTP_INPUT,
        shutdown,
    )
    .await;
    signal_task.abort();
    result.map_err(Into::into)
}
