#![cfg_attr(
    test,
    allow(
        clippy::disallowed_types,
        clippy::disallowed_methods,
        reason = "Process fixtures run subprocesses and test the production runner independently"
    )
)]
//! Shared desktop studios, guarded file access and owned preview/export work.
//!
//! Hosts own window lifecycle, browser navigation and document selection. Sessions
//! retain their history, audition state and accepted operation completions.
pub use clip_ui::{hex_to_c32, hex_to_c32_alpha, icons, ui_appearance, ui_tabs};
use little_clip_core::ipc::{IpcRequest, IpcResponse};
pub use model3d_view::Model3dViewerState;
use std::time::Duration;
pub use ui_ext::*;

pub mod ansi;
pub mod arrangement;
pub mod audio_preview;
pub mod barcode_worker;
pub mod binary_diff_view;
pub mod conversion_decode_worker;
pub mod desktop_ipc;
pub mod diff_view;
pub use little_clip_core::file_source;
mod download_batch;
pub mod geography;
mod geography_downloader;
pub mod gl_mesh;
pub mod harness;
pub mod image_preview;
pub mod midi_view;
pub mod model3d_view;
pub use clip_inference::onnx_runtime;
pub mod page_view;
pub mod pdf_view;
mod session;
pub use session::StudioSession;
pub mod shell;
pub mod splat_view;
pub mod spreadsheet_view;
pub mod subtitle_view;
pub mod text_editor;
mod text_editor_drawing;
mod text_editor_wireviz;
pub mod text_preview;
pub mod ui_ext;
pub mod worker_cli;

fn studio_python() -> std::path::PathBuf {
    std::env::var_os("HOME")
        .map(|home| {
            std::path::PathBuf::from(home)
                .join(".local/share/little-screen-clip/nobg-venv/bin/python")
        })
        .filter(|path| path.is_file())
        .unwrap_or_else(|| "python3".into())
}

pub fn send_ipc_request(req: &IpcRequest) -> Result<IpcResponse, Box<dyn std::error::Error>> {
    send_ipc_request_with_timeout(req, None)
}

pub fn send_ipc_request_with_timeout(
    req: &IpcRequest,
    timeout: Option<Duration>,
) -> Result<IpcResponse, Box<dyn std::error::Error>> {
    desktop_ipc::request(
        req,
        timeout,
        crate::desktop_ipc::MAX_REPLY_BYTES,
        little_clip_core::ipc::MAX_IPC_REQUEST_BYTES,
    )
}

pub use clip_diagrams::diagram::retained;
pub mod diagram_preview;
