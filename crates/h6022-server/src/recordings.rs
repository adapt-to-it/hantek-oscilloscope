//! Rotte HTTP dei file nella cartella delle registrazioni: elenco, scaricamento, cancellazione.

use std::io::SeekFrom;
use std::path::{Component, Path, PathBuf};
use std::time::UNIX_EPOCH;

use axum::Json;
use axum::body::Body;
use axum::extract::Path as UrlPath;
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use tokio::io::{AsyncReadExt, AsyncSeekExt};
use tokio_util::io::ReaderStream;

use crate::access;
use crate::link_proto::RemoteRecording;

/// `GET /recordings`: `Vec<RemoteRecording>` in JSON.
pub async fn list() -> Response {
    match h6022_record::recordings_dir() {
        Ok(dir) => match list_in(&dir) {
            Ok(items) => Json(items).into_response(),
            Err(e) => io_error(e),
        },
        Err(e) => io_error(e),
    }
}

/// `GET /recordings/{name}`, con `Range: bytes=N-` per riprendere.
pub async fn download(UrlPath(name): UrlPath<String>, headers: HeaderMap) -> Response {
    match h6022_record::recordings_dir() {
        Ok(dir) => download_in(&dir, &name, &headers).await,
        Err(e) => io_error(e),
    }
}

/// `DELETE /recordings/{name}`.
pub async fn delete(UrlPath(name): UrlPath<String>) -> Response {
    match h6022_record::recordings_dir() {
        Ok(dir) => delete_in(&dir, &name).await,
        Err(e) => io_error(e),
    }
}

/// File regolari di primo livello in `dir`, dal più recente. Cartelle e link sono esclusi;
/// i nomi non UTF-8 anche, perché non si possono richiedere con una rotta.
pub fn list_in(dir: &Path) -> std::io::Result<Vec<RemoteRecording>> {
    let mut items = Vec::new();
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let meta = entry.metadata()?;
        if !meta.is_file() {
            continue;
        }
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        let modified = meta
            .modified()?
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        items.push(RemoteRecording {
            name,
            bytes: meta.len(),
            modified,
        });
    }
    items.sort_by(|a, b| {
        b.modified
            .cmp(&a.modified)
            .then_with(|| a.name.cmp(&b.name))
    });
    Ok(items)
}

/// Scaricamento di `name` da `dir`: intero, oppure dal byte `N` con `Range: bytes=N-`.
pub async fn download_in(dir: &Path, name: &str, headers: &HeaderMap) -> Response {
    let Some(path) = file_in(dir, name) else {
        return bad_name();
    };
    // Come l'elenco: solo file regolari, un collegamento simbolico non porta fuori dalla cartella.
    match tokio::fs::symlink_metadata(&path).await {
        Ok(meta) if meta.is_file() => {}
        Ok(_) => return not_found(),
        Err(err) => return io_error(err),
    }
    let mut file = match tokio::fs::File::open(&path).await {
        Ok(file) => file,
        Err(e) => return io_error(e),
    };
    let len = match file.metadata().await {
        Ok(meta) if meta.is_file() => meta.len(),
        Ok(_) => return not_found(),
        Err(e) => return io_error(e),
    };
    let (status, start, content_range) = match resume_from(headers) {
        Some(n) if n >= len => return unsatisfiable(len),
        Some(n) => (
            StatusCode::PARTIAL_CONTENT,
            n,
            Some(format!("bytes {n}-{}/{len}", len - 1)),
        ),
        None => (StatusCode::OK, 0, None),
    };
    if let Err(e) = file.seek(SeekFrom::Start(start)).await {
        return io_error(e);
    }
    // Solo i byte annunciati in Content-Length: se il file cresce durante il download non si sfora.
    let body = Body::from_stream(ReaderStream::new(file.take(len - start)));
    let mut res = Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, "application/octet-stream")
        .header(header::CONTENT_LENGTH, (len - start).to_string());
    if let Some(range) = content_range {
        res = res.header(header::CONTENT_RANGE, range);
    }
    res.body(body)
        .unwrap_or_else(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()).into_response())
}

/// Cancellazione di `name` da `dir`: 204, oppure 404 se manca o non è un file.
pub async fn delete_in(dir: &Path, name: &str) -> Response {
    let Some(path) = file_in(dir, name) else {
        return bad_name();
    };
    match tokio::fs::symlink_metadata(&path).await {
        Ok(meta) if meta.is_file() => {}
        Ok(_) => return not_found(),
        Err(e) => return io_error(e),
    }
    match tokio::fs::remove_file(&path).await {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(e) => io_error(e),
    }
}

/// Percorso di `name` dentro `dir`, solo se `name` è un unico componente relativo, senza `..`.
fn file_in(dir: &Path, name: &str) -> Option<PathBuf> {
    let mut parts = Path::new(name).components();
    let single = matches!(
        (parts.next(), parts.next()),
        (Some(Component::Normal(_)), None)
    );
    (single && access::relative_only(Path::new(name)).is_ok()).then(|| dir.join(name))
}

/// Byte di partenza per `Range: bytes=N-`. Ogni altra forma (intervalli, suffissi, più range)
/// vale `None`: si manda il file intero.
fn resume_from(headers: &HeaderMap) -> Option<u64> {
    let text = headers.get(header::RANGE)?.to_str().ok()?;
    let digits = text.strip_prefix("bytes=")?.strip_suffix('-')?;
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    // Un numero più grande di u64 è comunque oltre la fine del file.
    Some(digits.parse().unwrap_or(u64::MAX))
}

fn unsatisfiable(len: u64) -> Response {
    (
        StatusCode::RANGE_NOT_SATISFIABLE,
        [(header::CONTENT_RANGE, format!("bytes */{len}"))],
        "posizione oltre la fine della registrazione",
    )
        .into_response()
}

fn bad_name() -> Response {
    (StatusCode::BAD_REQUEST, "nome di file non valido").into_response()
}

fn not_found() -> Response {
    (StatusCode::NOT_FOUND, "registrazione non trovata").into_response()
}

fn io_error(err: std::io::Error) -> Response {
    if err.kind() == std::io::ErrorKind::NotFound {
        return not_found();
    }
    (
        StatusCode::INTERNAL_SERVER_ERROR,
        format!("lettura della registrazione non riuscita: {err}"),
    )
        .into_response()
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

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::to_bytes;
    use axum::http::HeaderValue;
    use std::time::{Duration, SystemTime};

    /// Cartella unica sotto la temporanea, vuota.
    fn scratch(tag: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("h6022-recordings-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// Scrive `name` con `bytes` e data di modifica `secs` (secondi Unix).
    fn put(dir: &Path, name: &str, bytes: &[u8], secs: u64) {
        let path = dir.join(name);
        std::fs::write(&path, bytes).unwrap();
        std::fs::File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(secs))
            .unwrap();
    }

    fn range(value: &'static str) -> HeaderMap {
        let mut headers = HeaderMap::new();
        headers.insert(header::RANGE, HeaderValue::from_static(value));
        headers
    }

    fn header_text(res: &Response, name: header::HeaderName) -> String {
        res.headers()
            .get(name)
            .unwrap()
            .to_str()
            .unwrap()
            .to_string()
    }

    async fn body_of(res: Response) -> Vec<u8> {
        to_bytes(res.into_body(), usize::MAX)
            .await
            .unwrap()
            .to_vec()
    }

    #[test]
    fn list_ordina_dal_piu_recente_e_salta_cartelle() {
        let dir = scratch("list");
        put(&dir, "vecchia.csv", b"abc", 100);
        put(&dir, "nuova.csv", b"hello", 200);
        std::fs::create_dir(dir.join("sub")).unwrap();
        put(&dir.join("sub"), "annidata.csv", b"x", 300);

        let items = list_in(&dir).unwrap();
        assert_eq!(
            items,
            vec![
                RemoteRecording {
                    name: "nuova.csv".into(),
                    bytes: 5,
                    modified: 200,
                },
                RemoteRecording {
                    name: "vecchia.csv".into(),
                    bytes: 3,
                    modified: 100,
                },
            ]
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn non_segue_i_collegamenti_simbolici() {
        let dir = scratch("link");
        let outside = scratch("link-target");
        put(&outside, "secret.bin", b"riservato", 100);
        std::os::unix::fs::symlink(outside.join("secret.bin"), dir.join("l.bin")).unwrap();
        let res = download_in(&dir, "l.bin", &HeaderMap::new()).await;
        assert_eq!(res.status(), StatusCode::NOT_FOUND);
        assert_eq!(
            delete_in(&dir, "l.bin").await.status(),
            StatusCode::NOT_FOUND
        );
        assert!(outside.join("secret.bin").exists());
        std::fs::remove_dir_all(&dir).unwrap();
        std::fs::remove_dir_all(&outside).unwrap();
    }

    #[tokio::test]
    async fn scarica_il_file_intero_senza_range() {
        let dir = scratch("full");
        put(&dir, "a.bin", b"0123456789", 100);

        let res = download_in(&dir, "a.bin", &HeaderMap::new()).await;
        assert_eq!(res.status(), StatusCode::OK);
        assert_eq!(header_text(&res, header::CONTENT_LENGTH), "10");
        assert_eq!(
            header_text(&res, header::CONTENT_TYPE),
            "application/octet-stream"
        );
        assert_eq!(body_of(res).await, b"0123456789");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[tokio::test]
    async fn riprende_da_un_byte_e_ignora_le_altre_forme() {
        let dir = scratch("range");
        put(&dir, "a.bin", b"0123456789", 100);

        let res = download_in(&dir, "a.bin", &range("bytes=4-")).await;
        assert_eq!(res.status(), StatusCode::PARTIAL_CONTENT);
        assert_eq!(header_text(&res, header::CONTENT_RANGE), "bytes 4-9/10");
        assert_eq!(header_text(&res, header::CONTENT_LENGTH), "6");
        assert_eq!(body_of(res).await, b"456789");

        for value in ["bytes=2-5", "bytes=-3", "bytes=0-1,3-4", "items=4-"] {
            let res = download_in(&dir, "a.bin", &range(value)).await;
            assert_eq!(res.status(), StatusCode::OK, "{value}");
            assert_eq!(body_of(res).await, b"0123456789", "{value}");
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[tokio::test]
    async fn range_oltre_la_fine_e_416() {
        let dir = scratch("416");
        put(&dir, "a.bin", b"0123456789", 100);

        let res = download_in(&dir, "a.bin", &range("bytes=10-")).await;
        assert_eq!(res.status(), StatusCode::RANGE_NOT_SATISFIABLE);
        assert_eq!(header_text(&res, header::CONTENT_RANGE), "bytes */10");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[tokio::test]
    async fn nomi_non_validi_sono_400() {
        let dir = scratch("names");
        for name in ["../x", "a/b", "", ".", "/etc/passwd", "C:x"] {
            let res = download_in(&dir, name, &HeaderMap::new()).await;
            assert_eq!(res.status(), StatusCode::BAD_REQUEST, "{name}");
            let res = delete_in(&dir, name).await;
            assert_eq!(res.status(), StatusCode::BAD_REQUEST, "{name}");
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[tokio::test]
    async fn mancanti_e_cartelle_sono_404_e_delete_rimuove() {
        let dir = scratch("delete");
        put(&dir, "a.bin", b"abc", 100);
        std::fs::create_dir(dir.join("sub")).unwrap();

        let res = download_in(&dir, "nope.bin", &HeaderMap::new()).await;
        assert_eq!(res.status(), StatusCode::NOT_FOUND);
        let res = download_in(&dir, "sub", &HeaderMap::new()).await;
        assert_eq!(res.status(), StatusCode::NOT_FOUND);
        assert_eq!(
            delete_in(&dir, "nope.bin").await.status(),
            StatusCode::NOT_FOUND
        );
        assert_eq!(delete_in(&dir, "sub").await.status(), StatusCode::NOT_FOUND);
        assert!(dir.join("sub").is_dir());

        assert_eq!(
            delete_in(&dir, "a.bin").await.status(),
            StatusCode::NO_CONTENT
        );
        assert!(!dir.join("a.bin").exists());
        assert_eq!(
            delete_in(&dir, "a.bin").await.status(),
            StatusCode::NOT_FOUND
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
