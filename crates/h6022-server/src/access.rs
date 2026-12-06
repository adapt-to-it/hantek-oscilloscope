//! Chi può usare il server: controllo di `Host`, `Origin` e token su ogni richiesta, e
//! confinamento dei file scritti dai client remoti.
//!
//! Senza modalità LAN il server ascolta solo su 127.0.0.1 e accetta soltanto nomi di loopback
//! in `Host`: un sito aperto nel browser non può raggiungerlo con il DNS rebinding.
//! In modalità LAN accetta anche gli indirizzi IP e i nomi elencati, chiede il token ai client
//! che non sono sulla stessa macchina e limita i loro file alla cartella delle registrazioni.

use std::net::{IpAddr, SocketAddr};
use std::path::{Component, Path};

use axum::extract::{ConnectInfo, Request, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};

use crate::AppState;

/// Quota predefinita della cartella delle registrazioni in modalità LAN.
pub const DEFAULT_QUOTA_BYTES: u64 = 2 << 30;

/// Regole della modalità LAN.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteAccess {
    /// Segreto richiesto come `Authorization: Bearer <token>` ai client non locali.
    /// `None` lascia il server aperto a chiunque sia nella rete.
    pub token: Option<String>,
    /// Byte massimi della cartella delle registrazioni, file dei client locali compresi.
    pub quota_bytes: u64,
    /// Nomi accettati in `Host` oltre a loopback e indirizzi IP, per esempio `pi.local`.
    pub extra_hosts: Vec<String>,
}

impl RemoteAccess {
    pub fn new(token: Option<String>) -> Self {
        RemoteAccess {
            token,
            quota_bytes: DEFAULT_QUOTA_BYTES,
            extra_hosts: Vec::new(),
        }
    }
}

/// Middleware di axum: rifiuta le richieste che non rispettano le regole del server.
pub async fn guard(State(state): State<AppState>, request: Request, next: Next) -> Response {
    // Senza ConnectInfo (router usato direttamente nei test) il client conta come remoto.
    let peer = request
        .extensions()
        .get::<ConnectInfo<SocketAddr>>()
        .map(|info| info.0.ip());
    match check(state.remote.as_deref(), request.headers(), peer) {
        Ok(()) => next.run(request).await,
        Err((status, message)) => (status, message).into_response(),
    }
}

/// Le regole, separate dal middleware per poterle provare senza rete.
pub(crate) fn check(
    remote: Option<&RemoteAccess>,
    headers: &HeaderMap,
    peer: Option<IpAddr>,
) -> Result<(), (StatusCode, &'static str)> {
    let forbidden = |message| Err((StatusCode::FORBIDDEN, message));
    let Some(host) = header_str(headers, header::HOST).map(host_name) else {
        return forbidden("intestazione Host mancante");
    };
    if !host_allowed(host, remote) {
        return forbidden("Host non ammesso");
    }
    if let Some(origin) = header_str(headers, header::ORIGIN) {
        // Solo pagine servite dalla stessa macchina o dallo stesso indirizzo del server.
        let allowed = origin_host(origin).is_some_and(|o| {
            is_loopback_name(o) || (remote.is_some() && o.eq_ignore_ascii_case(host))
        });
        if !allowed {
            return forbidden("Origin non ammessa");
        }
    }
    let token = remote.and_then(|r| r.token.as_deref());
    let local = peer.is_some_and(|ip| ip.is_loopback());
    if let Some(token) = token
        && !local
    {
        let given = header_str(headers, header::AUTHORIZATION)
            .and_then(|v| v.strip_prefix("Bearer "))
            .unwrap_or("");
        if !constant_time_eq(given.as_bytes(), token.as_bytes()) {
            return Err((StatusCode::UNAUTHORIZED, "token mancante o errato"));
        }
    }
    Ok(())
}

fn header_str(headers: &HeaderMap, name: header::HeaderName) -> Option<&str> {
    headers.get(name).and_then(|v| v.to_str().ok())
}

/// Nome dell'host senza porta: `[::1]:6022` → `::1`, `192.168.1.5:6022` → `192.168.1.5`.
fn host_name(authority: &str) -> &str {
    let authority = authority.trim();
    if let Some(rest) = authority.strip_prefix('[') {
        return rest.split(']').next().unwrap_or("");
    }
    match authority.rsplit_once(':') {
        // Più di un ':' senza parentesi: un IPv6 nudo, senza porta.
        Some((name, _)) if !name.contains(':') => name,
        _ => authority,
    }
}

/// Host dell'Origin `schema://host[:porta]`; `null` e forme senza schema non valgono.
fn origin_host(origin: &str) -> Option<&str> {
    let (_, rest) = origin.split_once("://")?;
    let name = host_name(rest.split('/').next()?);
    (!name.is_empty()).then_some(name)
}

fn is_loopback_name(name: &str) -> bool {
    name.eq_ignore_ascii_case("localhost")
        || name.parse::<IpAddr>().is_ok_and(|ip| ip.is_loopback())
}

/// In LAN valgono anche gli indirizzi IP: il DNS rebinding passa per un nome, mai per un IP.
fn host_allowed(name: &str, remote: Option<&RemoteAccess>) -> bool {
    if is_loopback_name(name) {
        return true;
    }
    let Some(remote) = remote else {
        return false;
    };
    name.parse::<IpAddr>().is_ok()
        || remote
            .extra_hosts
            .iter()
            .any(|h| h.eq_ignore_ascii_case(name))
}

/// Confronto che non si ferma al primo byte diverso: il tempo non rivela il prefisso giusto.
fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// In modalità LAN un file dei client resta nella cartella delle registrazioni: il percorso
/// deve essere relativo e senza `..`. `:` e `\` sono rifiutati su ogni sistema, così un
/// percorso Windows (`C:/...`, `..\x`) ha la stessa risposta anche da un server Unix.
pub fn relative_only(raw: &Path) -> Result<(), &'static str> {
    let text = raw.to_string_lossy();
    if text.contains([':', '\\'])
        || raw
            .components()
            .any(|c| !matches!(c, Component::Normal(_) | Component::CurDir))
    {
        return Err(
            "in modalità LAN il percorso deve essere relativo alla cartella delle registrazioni, senza ..",
        );
    }
    Ok(())
}

/// Byte ancora disponibili nella quota, o errore se è esaurita.
pub fn quota_left(dir: &Path, quota_bytes: u64) -> Result<u64, String> {
    let used = h6022_record::dir_size(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    match quota_bytes.checked_sub(used) {
        Some(left) if left > 0 => Ok(left),
        _ => Err(format!(
            "quota delle registrazioni esaurita: {} MB usati su {} MB in {}",
            used >> 20,
            quota_bytes >> 20,
            dir.display()
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::HeaderValue;

    fn headers(pairs: &[(header::HeaderName, &str)]) -> HeaderMap {
        let mut map = HeaderMap::new();
        for (name, value) in pairs {
            map.insert(name.clone(), HeaderValue::from_str(value).unwrap());
        }
        map
    }

    const LAN_PEER: Option<IpAddr> = Some(IpAddr::V4(std::net::Ipv4Addr::new(192, 168, 1, 31)));
    const LOCAL_PEER: Option<IpAddr> = Some(IpAddr::V4(std::net::Ipv4Addr::LOCALHOST));

    fn lan(token: Option<&str>) -> RemoteAccess {
        RemoteAccess {
            extra_hosts: vec!["pi.local".into()],
            ..RemoteAccess::new(token.map(str::to_string))
        }
    }

    #[test]
    fn locale_accetta_solo_nomi_di_loopback() {
        for host in [
            "127.0.0.1:6022",
            "localhost:6022",
            "[::1]:6022",
            "LOCALHOST",
        ] {
            assert!(
                check(None, &headers(&[(header::HOST, host)]), LOCAL_PEER).is_ok(),
                "{host}"
            );
        }
        for host in ["192.168.1.49:6022", "attacker.example:6022", "pi.local"] {
            assert!(
                check(None, &headers(&[(header::HOST, host)]), LOCAL_PEER).is_err(),
                "{host}"
            );
        }
        assert!(check(None, &HeaderMap::new(), LOCAL_PEER).is_err());
    }

    #[test]
    fn lan_accetta_ip_e_nomi_elencati_ma_non_altri_nomi() {
        let r = lan(None);
        for host in [
            "192.168.1.49:6022",
            "[fe80::1]:6022",
            "pi.local:6022",
            "localhost",
        ] {
            assert!(
                check(Some(&r), &headers(&[(header::HOST, host)]), LAN_PEER).is_ok(),
                "{host}"
            );
        }
        let rebinding = headers(&[(header::HOST, "attacker.example:6022")]);
        assert!(check(Some(&r), &rebinding, LAN_PEER).is_err());
    }

    #[test]
    fn origin_solo_da_loopback_o_dallo_stesso_host() {
        let host = (header::HOST, "192.168.1.49:6022");
        let ok = |origin: &str, remote: Option<&RemoteAccess>| {
            let host = if remote.is_some() {
                host.clone()
            } else {
                (header::HOST, "127.0.0.1:6022")
            };
            check(
                remote,
                &headers(&[host, (header::ORIGIN, origin)]),
                LAN_PEER,
            )
            .is_ok()
        };
        let r = lan(None);
        assert!(ok("http://localhost:6274", None));
        assert!(!ok("https://evil.example", None));
        assert!(!ok("null", None));
        assert!(ok("http://192.168.1.49:6022", Some(&r)));
        assert!(!ok("http://192.168.1.77", Some(&r)));
    }

    #[test]
    fn token_richiesto_solo_ai_client_remoti() {
        let r = lan(Some("s3greto"));
        let host = (header::HOST, "192.168.1.49:6022");
        let without = headers(std::slice::from_ref(&host));
        let wrong = headers(&[host.clone(), (header::AUTHORIZATION, "Bearer altro")]);
        let right = headers(&[host.clone(), (header::AUTHORIZATION, "Bearer s3greto")]);
        assert_eq!(
            check(Some(&r), &without, LAN_PEER).unwrap_err().0,
            StatusCode::UNAUTHORIZED
        );
        assert_eq!(
            check(Some(&r), &wrong, LAN_PEER).unwrap_err().0,
            StatusCode::UNAUTHORIZED
        );
        assert!(check(Some(&r), &right, LAN_PEER).is_ok());
        // Il client sulla stessa macchina (app, CLI) non lo conosce e non serve.
        let local = headers(&[(header::HOST, "127.0.0.1:6022")]);
        assert!(check(Some(&r), &local, LOCAL_PEER).is_ok());
        // Senza indirizzo del client vale come remoto.
        assert!(check(Some(&r), &local, None).is_err());
        // Senza token la LAN è aperta.
        assert!(check(Some(&lan(None)), &without, LAN_PEER).is_ok());
    }

    #[test]
    fn percorsi_solo_relativi_senza_risalite() {
        for good in ["a/b.csv", "./b.csv", "rec"] {
            assert!(relative_only(Path::new(good)).is_ok(), "{good}");
        }
        for bad in [
            "/etc/x.csv",
            "../x.csv",
            "a/../../x.csv",
            "C:/Windows/x.csv",
            "C:x.csv",
            "..\\x.csv",
            "\\\\server\\share\\x.csv",
        ] {
            assert!(relative_only(Path::new(bad)).is_err(), "{bad}");
        }
    }

    #[test]
    fn quota_esaurita_e_residua() {
        let dir = std::env::temp_dir().join(format!("h6022-quota-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.csv"), [0u8; 1000]).unwrap();
        assert_eq!(quota_left(&dir, 1500).unwrap(), 500);
        assert!(quota_left(&dir, 1000).is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
