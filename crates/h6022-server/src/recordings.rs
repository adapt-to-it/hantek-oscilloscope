//! Rotte HTTP dei file nella cartella delle registrazioni: elenco, scaricamento, cancellazione.

use std::path::Path;

use axum::extract::Path as UrlPath;
use axum::http::HeaderMap;
use axum::response::Response;

/// `GET /recordings`: `Vec<RemoteRecording>` in JSON.
pub async fn list() -> Response {
    todo!()
}

/// `GET /recordings/{name}`, con `Range: bytes=N-` per riprendere.
pub async fn download(UrlPath(name): UrlPath<String>, headers: HeaderMap) -> Response {
    todo!()
}

/// `DELETE /recordings/{name}`.
pub async fn delete(UrlPath(name): UrlPath<String>) -> Response {
    todo!()
}

/// SHA-256 esadecimale minuscolo del file.
pub fn file_sha256(path: &Path) -> std::io::Result<String> {
    use sha2::{Digest, Sha256};
    let mut file = std::fs::File::open(path)?;
    let mut hasher = Sha256::new();
    std::io::copy(&mut file, &mut hasher)?;
    Ok(hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect())
}
