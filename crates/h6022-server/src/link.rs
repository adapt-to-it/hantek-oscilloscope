//! Endpoint WebSocket `/link` (protocollo in `link_proto`).

use axum::Extension;
use axum::extract::{State, WebSocketUpgrade};
use axum::response::Response;
use h6022_core::Frame;
use tokio_util::sync::CancellationToken;

use crate::AppState;

/// Frame per il link: `[meta_len u32 LE][FrameMeta JSON][encode_frame_u8]`.
pub fn encode_link_frame(frame: &Frame) -> Vec<u8> {
    todo!()
}

/// Inverso di `encode_link_frame`; accetta campioni `H6022WS2` e `H6022WS1`.
pub fn decode_link_frame(bytes: &[u8]) -> Result<Frame, String> {
    todo!()
}

/// Handler di `/link`.
pub async fn upgrade(
    State(state): State<AppState>,
    Extension(stop): Extension<CancellationToken>,
    ws: WebSocketUpgrade,
) -> Response {
    todo!()
}
