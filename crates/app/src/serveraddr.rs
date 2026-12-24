//! Server addresses: what an invite link may name, and the address inside a
//! whole pasted message.
//!
//! Servers hosted on a phone sit behind a tunnel whose address changes at
//! every start, so players receive them in chat messages. A link is always
//! `https`; a tunnel of [`TUNNEL`] too, however it was typed (the account's
//! key travels with every request).

/// Domain of Cloudflare's quick tunnels.
pub const TUNNEL: &str = "trycloudflare.com";

/// Longest host shown whole in the confirmation.
const HOST_MAX: usize = 100;

/// A public DNS name, lower case. No port, no user, no IP address, no
/// single label (`localhost`): a link never points into a private network
/// by such a name.
pub fn link_host(s: &str) -> Option<String> {
    let s = s.to_ascii_lowercase();
    let label = |l: &str| {
        (1..=63).contains(&l.len())
            && l.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
            && !l.starts_with('-')
            && !l.ends_with('-')
    };
    let labels: Vec<&str> = s.split('.').collect();
    let named = labels
        .last()
        .is_some_and(|l| l.len() >= 2 && l.starts_with(|c: char| c.is_ascii_alphabetic()));
    let private = ["local", "localhost", "internal", "lan"].contains(labels.last()?);
    (s.len() <= HOST_MAX
        && labels.len() >= 2
        && labels.iter().all(|l| label(l))
        && named
        && !private)
        .then_some(s)
}

/// `host[:port]` as typed: a name, an IPv4 address or `[v6]`.
fn host_port(s: &str) -> bool {
    if s.starts_with('[') {
        return s.parse::<std::net::SocketAddrV6>().is_ok()
            || s.trim_matches(['[', ']'])
                .parse::<std::net::Ipv6Addr>()
                .is_ok();
    }
    let (host, port) = s.split_once(':').map_or((s, None), |(h, p)| (h, Some(p)));
    !host.is_empty()
        && host
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
        && port.is_none_or(|p| p.parse::<u16>().is_ok_and(|p| p > 0))
}

fn is_tunnel(host: &str) -> bool {
    let h = host.to_ascii_lowercase();
    h.strip_suffix(TUNNEL).is_some_and(|r| r.ends_with('.'))
}

/// One word as a server address: `https://host`, `http://host:port`,
/// `host:port`; the path goes, a tunnel is always `https`.
pub fn tidy(word: &str) -> Option<String> {
    let (scheme, rest) = match word.split_once("://") {
        Some((s, r)) => (s.to_ascii_lowercase(), r),
        None => (String::new(), word),
    };
    if !matches!(scheme.as_str(), "" | "http" | "https") {
        return None;
    }
    let host = rest.split(['/', '?', '#']).next()?;
    if !host_port(host) {
        return None;
    }
    let host = host.to_ascii_lowercase();
    Some(if is_tunnel(&host) {
        format!("https://{host}")
    } else if scheme.is_empty() {
        host
    } else {
        format!("{scheme}://{host}")
    })
}

/// The server address in a text: an invite link, a web address, a tunnel's
/// bare name, `ip:port`, or the whole text when it is one word.
pub fn find(text: &str) -> Option<String> {
    let words: Vec<&str> = text
        .split(|c: char| {
            c.is_whitespace()
                || !c.is_ascii()
                || matches!(
                    c,
                    '<' | '>' | '"' | '\'' | '(' | ')' | '*' | '`' | ',' | ';' | '|'
                )
        })
        .map(|w| w.trim_end_matches(['.', '!', '?', ':', '_', '~']))
        .filter(|w| !w.is_empty())
        .collect();
    let at = |w: &str, scheme: &str| {
        let i = w.to_ascii_lowercase().find(scheme)?;
        Some(w[i..].to_string())
    };
    let link = words.iter().find_map(|w| {
        let w = at(w, "rugen://server/")?;
        match crate::link::parse(&w) {
            Ok(crate::link::Link::Server { host, .. }) => Some(format!("https://{host}")),
            _ => None,
        }
    });
    let web = |scheme: &str| words.iter().find_map(|w| tidy(&at(w, scheme)?));
    let bare = || {
        words.iter().find_map(|w| {
            let host = w.split('/').next()?;
            let ip = host.parse::<std::net::SocketAddrV4>().is_ok();
            (ip || is_tunnel(host)).then(|| tidy(w)).flatten()
        })
    };
    let one = || match words[..] {
        [w] if w.contains(['.', ':']) || w.eq_ignore_ascii_case("localhost") => tidy(w),
        _ => None,
    };
    link.or_else(|| web("https://"))
        .or_else(|| web("http://"))
        .or_else(bare)
        .or_else(one)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_name_public_hosts_only() {
        for ok in ["blue-cat.trycloudflare.com", "Play.Example.COM", "a.io"] {
            assert_eq!(link_host(ok), Some(ok.to_lowercase()), "{ok}");
        }
        for bad in [
            "",
            "localhost",
            "192.168.0.4",
            "10.0.0.1:7777",
            "host.example:443",
            "user@example.com",
            "-a.example.com",
            "a..example.com",
            "example.com.",
            "router.lan",
            "printer.local",
            "exämple.com",
            "[::1]",
            "a b.com",
        ] {
            assert_eq!(link_host(bad), None, "{bad}");
        }
        assert_eq!(link_host(&format!("{}.com", "a.".repeat(80))), None);
    }

    #[test]
    fn the_address_comes_out_of_a_whole_message() {
        let t = "https://blue-cat-red-sun.trycloudflare.com";
        for msg in [
            "https://blue-cat-red-sun.trycloudflare.com",
            "  HTTPS://Blue-Cat-Red-Sun.TryCloudflare.com/  ",
            "Entre no meu servidor do Wugen: https://blue-cat-red-sun.trycloudflare.com. Sala K7MQX!",
            "servidor:https://blue-cat-red-sun.trycloudflare.com/health?x=1\nbora",
            "abre o Wugen (blue-cat-red-sun.trycloudflare.com) e cola",
            "http://blue-cat-red-sun.trycloudflare.com",
            "rugen://server/blue-cat-red-sun.trycloudflare.com/room/K7MQX",
            "👉https://blue-cat-red-sun.trycloudflare.com👈",
        ] {
            assert_eq!(find(msg).as_deref(), Some(t), "{msg}");
        }
        assert_eq!(
            find("192.168.0.4:7777").as_deref(),
            Some("192.168.0.4:7777")
        );
        assert_eq!(
            find("joga em 192.168.0.4:7777 hoje").as_deref(),
            Some("192.168.0.4:7777")
        );
        assert_eq!(
            find("play.example.com").as_deref(),
            Some("play.example.com")
        );
        assert_eq!(
            find("http://play.example.com:7777/").as_deref(),
            Some("http://play.example.com:7777")
        );
        for none in [
            "",
            "oi",
            "baixe o wugen.apk aqui",
            "ftp://example.com",
            "https://",
        ] {
            assert_eq!(find(none), None, "{none}");
        }
        // a look-alike is not the tunnel's domain
        assert_eq!(find("veja eviltrycloudflare.com ok"), None);
        // user@host would hide the real host
        assert_eq!(find("https://play.example.com@evil.example"), None);
    }
}
