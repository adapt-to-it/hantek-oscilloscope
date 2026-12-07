//! Server a cui si collegano `tool`, `mcp-proxy` e i comandi classici: locale o remoto.

use std::net::{SocketAddr, ToSocketAddrs};

use anyhow::{Context, Result, bail};

pub struct Target {
    pub addr: SocketAddr,
    pub token: Option<String>,
    /// Indirizzo non locale: niente avvio automatico e niente file locali.
    pub remote: bool,
}

impl Target {
    /// `host` e `token` vengono dall'opzione o, in mancanza, da H6022_HOST e H6022_TOKEN.
    pub fn resolve(host: Option<String>, port: u16, token: Option<String>) -> Result<Target> {
        let host = host.or_else(|| env_nonempty("H6022_HOST"));
        let token = token.or_else(|| env_nonempty("H6022_TOKEN"));
        let Some(host) = host else {
            return Ok(Target::local(port));
        };
        let addrs: Vec<SocketAddr> = (host.as_str(), port)
            .to_socket_addrs()
            .with_context(|| format!("indirizzo del server non risolvibile: {host}"))?
            .collect();
        let Some(addr) = preferred(&addrs) else {
            bail!("nessun indirizzo per {host}");
        };
        Ok(Target {
            addr,
            token,
            remote: !addr.ip().is_loopback(),
        })
    }

    /// Dal solo ambiente, per i comandi classici che non hanno opzioni di collegamento.
    pub fn from_env(port: u16) -> Result<Target> {
        Target::resolve(None, port, None)
    }

    /// Il server su questo computer, senza leggere l'ambiente.
    pub fn local(port: u16) -> Target {
        Target {
            addr: SocketAddr::from(([127, 0, 0, 1], port)),
            token: None,
            remote: false,
        }
    }
}

/// Il primo indirizzo IPv4, altrimenti il primo in assoluto. `serve --lan` ascolta solo su
/// IPv4, e nomi come `localhost` o `rock.local` possono risolversi prima in IPv6.
fn preferred(addrs: &[SocketAddr]) -> Option<SocketAddr> {
    addrs
        .iter()
        .find(|a| a.is_ipv4())
        .or_else(|| addrs.first())
        .copied()
}

fn env_nonempty(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|v| !v.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn senza_host_resta_locale() {
        let t = Target::resolve(None, 6022, Some("x".into())).unwrap();
        assert_eq!(t.addr, SocketAddr::from(([127, 0, 0, 1], 6022)));
        assert!(!t.remote);
    }

    #[test]
    fn host_non_locale_e_remoto_con_token() {
        let t = Target::resolve(Some("192.168.1.7".into()), 7000, Some("s".into())).unwrap();
        assert_eq!(t.addr, SocketAddr::from(([192, 168, 1, 7], 7000)));
        assert_eq!(t.token.as_deref(), Some("s"));
        assert!(t.remote);
    }

    #[test]
    fn preferisce_ipv4() {
        let v6 = SocketAddr::from(([0, 0, 0, 0, 0, 0, 0, 1], 6022));
        let v4 = SocketAddr::from(([192, 168, 1, 7], 6022));
        assert_eq!(preferred(&[v6, v4]), Some(v4));
        assert_eq!(preferred(&[v6]), Some(v6));
        assert_eq!(preferred(&[]), None);
    }

    #[test]
    fn localhost_va_su_ipv4() {
        let t = Target::resolve(Some("localhost".into()), 6022, None).unwrap();
        assert_eq!(t.addr, SocketAddr::from(([127, 0, 0, 1], 6022)));
        assert!(!t.remote);
    }

    #[test]
    fn host_loopback_non_e_remoto() {
        let t = Target::resolve(Some("127.0.0.1".into()), 6022, None).unwrap();
        assert!(!t.remote);
    }
}
