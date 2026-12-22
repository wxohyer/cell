//! Unified standard Model Context Protocol (MCP 2026-07-28) stateless stdio server for `cell_editor_cli`.
//!
//! Supports all three CLI targets through one protocol transport (`cell_editor_protocol::mcp`):
//! - `--instance ID` (or default auto-select single running GUI Editor)
//! - `--session ID` (running windowless `session serve` Host)
//! - `--project PATH [--source author|saved] [--write]` (direct local v3 document project, no GUI)
//!
//! Tool lists and resources dynamically reflect the active Host, session, source, and authorization.

mod connected;
mod local_project;
mod recipes;
#[cfg(test)]
mod tests;

pub use connected::ConnectedMcpBackend;
pub use local_project::LocalProjectMcpBackend;

use crate::args::CliArgs;
use cell_editor_host::automation::{BridgeError, HostKind};
use cell_editor_protocol::mcp::{McpServerInfo, McpToolCallError, serve_stdio};
use std::io::{BufRead, Write};

/// Run the standard MCP 2026-07-28 stdio loop for the parsed CLI target.
/// stdout is strictly reserved for newline-delimited JSON-RPC 2.0 frames.
pub fn run_stdio(
    args: &CliArgs,
    reader: &mut impl BufRead,
    writer: &mut impl Write,
) -> Result<(), BridgeError> {
    if let Some(path) = args.project.clone() {
        let mut backend = LocalProjectMcpBackend::new(path, args.source, args.write);
        return serve_stdio(&mut backend, reader, writer)
            .map_err(|err| BridgeError::new("transport", err.to_string()));
    }
    let (selected, expected_kind) = match (&args.instance, &args.session) {
        (Some(id), None) => (Some(id.clone()), Some(HostKind::Gui)),
        (None, Some(id)) => (Some(id.clone()), Some(HostKind::HeadlessSession)),
        _ => (None, None),
    };
    let mut backend = ConnectedMcpBackend::new(selected, expected_kind);
    serve_stdio(&mut backend, reader, writer)
        .map_err(|err| BridgeError::new("transport", err.to_string()))
}

pub(super) fn bridge_to_mcp_error(error: BridgeError) -> McpToolCallError {
    let mut out = McpToolCallError::new(error.code, error.message);
    if let Some(operation) = error.operation {
        out = out.with_operation(operation);
    }
    out
}

pub(super) fn mcp_server_info(mode: &str) -> McpServerInfo {
    McpServerInfo {
        name: format!("cell-editor-cli-{mode}"),
        version: env!("CARGO_PKG_VERSION").into(),
        description: Some(format!("Cell Editor MCP 2026-07-28 stdio server ({mode})")),
    }
}
