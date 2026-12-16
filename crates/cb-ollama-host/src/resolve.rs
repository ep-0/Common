//! Host resolution: where Ollama is, and where a spawn of ours would bind (§7.1 "Host resolution first").

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

/// Ollama's default port.
const DEFAULT_PORT: u16 = 11434;

/// Where Ollama is. Precedence: `settings.models.ollama_url` (Some) > the user-level `OLLAMA_HOST` environment variable
/// (parsed like Ollama's envconfig.Host: default scheme http; "host" alone gets port 11434; "0.0.0.0" or "::" binds all
/// interfaces, so we connect through 127.0.0.1 or ::1) > `http://127.0.0.1:11434`. Probing and spawning use the SAME
/// result, so the app never starts a second server beside a tray server on another port.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedHost {
    /// What clients connect to.
    pub base_url: String,
    /// `"127.0.0.1:<port>"` for the `OLLAMA_HOST` of a spawn; always loopback, so a user-level 0.0.0.0 never exposes
    /// our server on the LAN. `None` for a non-loopback host: never spawn (probe-only).
    pub bind: Option<String>,
    /// Only a `Default` host may fall back to a private port (§7.1).
    pub source: HostSource,
}

/// Which input [`resolve_host`] took the host from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HostSource {
    Settings,
    Env,
    Default,
}

/// Resolves the Ollama host from the settings override and the user-level `OLLAMA_HOST`. Pure, table-tested (§12):
/// unset, `host`, `host:port`, `0.0.0.0`, `[::]:11500`, `https://..`, a LAN address (probe-only), and the settings
/// override winning over the environment.
///
/// Parsing follows Ollama's `envconfig.Host`: surrounding spaces and quotes are trimmed; without a scheme the scheme is
/// `http` and the default port 11434 (`ollama.com` alone means `https://ollama.com:443`); an explicit `http://` defaults
/// to port 80 and `https://` to 443; an invalid port falls back to the default; a path after the host is kept.
/// A blank value counts as unset.
///
/// Clients connect to the address the server listens on, except that the wildcard addresses (`0.0.0.0`, `::`) are
/// reached through loopback (`127.0.0.1`, `::1`) and `localhost` is pinned to `127.0.0.1`. Only a plain-`http`
/// loopback host gets a `bind` (a spawn of ours serves plain HTTP on loopback only); every other host is probe-only.
pub fn resolve_host(setting: Option<&str>, env_ollama_host: Option<&str>) -> ResolvedHost {
    fn pick(value: Option<&str>) -> Option<&str> {
        value.map(clean).filter(|v| !v.is_empty())
    }
    if let Some(value) = pick(setting) {
        parse(value, HostSource::Settings)
    } else if let Some(value) = pick(env_ollama_host) {
        parse(value, HostSource::Env)
    } else {
        parse("", HostSource::Default)
    }
}

/// `strings.Trim(strings.TrimSpace(s), "\"'")`, then spaces again (a quoted value may hold them).
fn clean(value: &str) -> &str {
    value.trim().trim_matches(['"', '\'']).trim()
}

fn parse(value: &str, source: HostSource) -> ResolvedHost {
    let (scheme, rest, default_port) = match value.split_once("://") {
        None if value.eq_ignore_ascii_case("ollama.com") => {
            ("https".to_owned(), "ollama.com:443", 443)
        }
        None => ("http".to_owned(), value, DEFAULT_PORT),
        Some((scheme, rest)) => {
            let scheme = scheme.to_ascii_lowercase();
            let default_port = match scheme.as_str() {
                "http" => 80,
                "https" => 443,
                _ => DEFAULT_PORT,
            };
            (scheme, rest, default_port)
        }
    };
    let (hostport, path) = rest.split_once('/').unwrap_or((rest, ""));
    let (host, port) = match split_host_port(hostport) {
        Some((host, port)) => (host.to_owned(), parse_port(port).unwrap_or(default_port)),
        None => {
            let bare = hostport.trim_matches(['[', ']']);
            let host = match bare.parse::<IpAddr>() {
                Ok(ip) => ip.to_string(),
                Err(_) if !hostport.is_empty() => hostport.to_owned(),
                Err(_) => Ipv4Addr::LOCALHOST.to_string(),
            };
            (host, default_port)
        }
    };

    let (connect, loopback) = connect_host(&host);
    let authority = format!("{}:{port}", bracket(&connect));
    let path = path.trim_end_matches('/');
    let base_url = if path.is_empty() {
        format!("{scheme}://{authority}")
    } else {
        format!("{scheme}://{authority}/{path}")
    };
    let bind = (loopback && scheme == "http").then_some(authority);
    ResolvedHost {
        base_url,
        bind,
        source,
    }
}

/// Go's `net.SplitHostPort`: `"[v6]:port"` or `"host:port"` (exactly one colon). `None` when the port is missing or
/// the host has unbracketed colons.
fn split_host_port(hostport: &str) -> Option<(&str, &str)> {
    if let Some(after_bracket) = hostport.strip_prefix('[') {
        let (host, after) = after_bracket.split_once(']')?;
        let port = after.strip_prefix(':')?;
        return Some((host, port));
    }
    let (host, port) = hostport.split_once(':')?;
    if port.contains(':') {
        return None;
    }
    Some((host, port))
}

/// A port in 1..=65535 (Go also accepts 0, which is useless to a client).
fn parse_port(port: &str) -> Option<u16> {
    port.parse::<u16>().ok().filter(|p| *p != 0)
}

/// The host clients should connect to, and whether it is this machine.
fn connect_host(host: &str) -> (String, bool) {
    match host.parse::<IpAddr>() {
        Ok(IpAddr::V4(v4)) if v4.is_unspecified() => (Ipv4Addr::LOCALHOST.to_string(), true),
        Ok(IpAddr::V6(v6)) if v6.is_unspecified() => (Ipv6Addr::LOCALHOST.to_string(), true),
        Ok(ip) => (ip.to_string(), ip.is_loopback()),
        Err(_) if host.eq_ignore_ascii_case("localhost") => (Ipv4Addr::LOCALHOST.to_string(), true),
        Err(_) => (host.to_owned(), false),
    }
}

/// Brackets an IPv6 literal for use in a URL or `host:port`.
fn bracket(host: &str) -> String {
    if host.contains(':') {
        format!("[{host}]")
    } else {
        host.to_owned()
    }
}

/// The `host:port` part of a base URL (`http://127.0.0.1:11434/x` -> `127.0.0.1:11434`), for messages.
pub(crate) fn authority(base_url: &str) -> &str {
    let rest = base_url
        .split_once("://")
        .map_or(base_url, |(_, rest)| rest);
    rest.split_once('/')
        .map_or(rest, |(authority, _)| authority)
}

/// The port of a `host:port` bind (`None` if it has none).
pub(crate) fn bind_port(bind: &str) -> Option<u16> {
    bind.rsplit_once(':')
        .and_then(|(_, port)| port.parse().ok())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn host(base_url: &str, bind: Option<&str>, source: HostSource) -> ResolvedHost {
        ResolvedHost {
            base_url: base_url.to_owned(),
            bind: bind.map(str::to_owned),
            source,
        }
    }

    #[test]
    fn resolve_table() {
        use HostSource::{Default, Env, Settings};
        let cases: &[(Option<&str>, Option<&str>, ResolvedHost)] = &[
            // unset
            (
                None,
                None,
                host("http://127.0.0.1:11434", Some("127.0.0.1:11434"), Default),
            ),
            (
                Some("  "),
                Some(""),
                host("http://127.0.0.1:11434", Some("127.0.0.1:11434"), Default),
            ),
            // "host" alone gets port 11434; a LAN name or address is probe-only
            (
                None,
                Some("myserver"),
                host("http://myserver:11434", None, Env),
            ),
            (
                None,
                Some("localhost"),
                host("http://127.0.0.1:11434", Some("127.0.0.1:11434"), Env),
            ),
            (
                None,
                Some("192.168.1.20"),
                host("http://192.168.1.20:11434", None, Env),
            ),
            (
                None,
                Some("192.168.1.20:11500"),
                host("http://192.168.1.20:11500", None, Env),
            ),
            // host:port
            (
                None,
                Some("127.0.0.1:11500"),
                host("http://127.0.0.1:11500", Some("127.0.0.1:11500"), Env),
            ),
            (
                None,
                Some("127.0.0.2:11500"),
                host("http://127.0.0.2:11500", Some("127.0.0.2:11500"), Env),
            ),
            // wildcards bind all interfaces: connect (and spawn) through loopback only
            (
                None,
                Some("0.0.0.0"),
                host("http://127.0.0.1:11434", Some("127.0.0.1:11434"), Env),
            ),
            (
                None,
                Some("0.0.0.0:11500"),
                host("http://127.0.0.1:11500", Some("127.0.0.1:11500"), Env),
            ),
            (
                None,
                Some("[::]:11500"),
                host("http://[::1]:11500", Some("[::1]:11500"), Env),
            ),
            (
                None,
                Some("::"),
                host("http://[::1]:11434", Some("[::1]:11434"), Env),
            ),
            (
                None,
                Some("[::1]"),
                host("http://[::1]:11434", Some("[::1]:11434"), Env),
            ),
            // explicit schemes and their default ports
            (
                None,
                Some("http://localhost"),
                host("http://127.0.0.1:80", Some("127.0.0.1:80"), Env),
            ),
            (
                None,
                Some("https://ollama.example.org"),
                host("https://ollama.example.org:443", None, Env),
            ),
            (
                None,
                Some("https://127.0.0.1:11434"),
                host("https://127.0.0.1:11434", None, Env),
            ),
            (
                None,
                Some("ollama.com"),
                host("https://ollama.com:443", None, Env),
            ),
            (
                None,
                Some("http://10.0.0.5:11434/ollama/"),
                host("http://10.0.0.5:11434/ollama", None, Env),
            ),
            (
                None,
                Some("http://127.0.0.1:11434/"),
                host("http://127.0.0.1:11434", Some("127.0.0.1:11434"), Env),
            ),
            // quotes and spaces are trimmed; an invalid port falls back to the default
            (
                None,
                Some(" \"0.0.0.0:11500\" "),
                host("http://127.0.0.1:11500", Some("127.0.0.1:11500"), Env),
            ),
            (
                None,
                Some("127.0.0.1:99999"),
                host("http://127.0.0.1:11434", Some("127.0.0.1:11434"), Env),
            ),
            (
                None,
                Some("127.0.0.1:"),
                host("http://127.0.0.1:11434", Some("127.0.0.1:11434"), Env),
            ),
            // the settings override wins over the environment; a blank setting does not
            (
                Some("http://127.0.0.1:12000"),
                Some("0.0.0.0:11500"),
                host("http://127.0.0.1:12000", Some("127.0.0.1:12000"), Settings),
            ),
            (
                Some("192.168.1.20:11434"),
                Some("0.0.0.0"),
                host("http://192.168.1.20:11434", None, Settings),
            ),
            (
                Some(""),
                Some("0.0.0.0:11500"),
                host("http://127.0.0.1:11500", Some("127.0.0.1:11500"), Env),
            ),
        ];
        for (setting, env, expected) in cases {
            assert_eq!(
                &resolve_host(*setting, *env),
                expected,
                "setting {setting:?}, env {env:?}"
            );
        }
    }

    #[test]
    fn authority_and_port_helpers() {
        assert_eq!(authority("http://127.0.0.1:11434"), "127.0.0.1:11434");
        assert_eq!(authority("http://[::1]:11500/x"), "[::1]:11500");
        assert_eq!(bind_port("127.0.0.1:11434"), Some(11434));
        assert_eq!(bind_port("[::1]:11500"), Some(11500));
        assert_eq!(bind_port("nonsense"), None);
    }
}
