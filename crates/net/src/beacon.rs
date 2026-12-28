//! Where a server is now, by its key.
//!
//! A server hosted on a phone gets another address at every start. Wugen
//! Server publishes the current one as a Pkarr packet
//! (<https://github.com/pubky/pkarr>): a DNS TXT record signed with the
//! server's own key, kept in the BitTorrent DHT and read here over HTTP
//! relays. The relays are not trusted: only the key's owner can write a
//! record that verifies.

use ring::signature::{ED25519, UnparsedPublicKey};
use std::time::Duration;

/// Public relays; `WUGEN_RELAYS` (comma separated) replaces them.
const RELAYS: &str = "https://pkarr.pubky.app,https://pkarr.pubky.org";
/// Signature, time, and the 1000 bytes a record may have.
const PACKET_MAX: u64 = 64 + 8 + 1000;

/// z-base-32 of a key: its name in the DHT.
fn z32(key: &[u8; 32]) -> String {
    const ALPHABET: &[u8; 32] = b"ybndrfg8ejkmcpqxot1uwisza345h769";
    let bit = |i: usize| key.get(i / 8).is_some_and(|b| b >> (7 - i % 8) & 1 == 1);
    (0..52)
        .map(|c| (0..5).fold(0, |v, i| v << 1 | usize::from(bit(c * 5 + i))))
        .map(|v| ALPHABET[v] as char)
        .collect()
}

/// When (microseconds) and which address a packet of `key` says; `None` when
/// the signature is not the key's or the record is not ours.
fn read(key: &[u8; 32], packet: &[u8]) -> Option<(u64, String)> {
    let (sig, rest) = packet.split_at_checked(64)?;
    let (seq, v) = rest.split_at_checked(8)?;
    let seq = u64::from_be_bytes(seq.try_into().ok()?);
    let mut message = format!("3:seqi{seq}e1:v{}:", v.len()).into_bytes();
    message.extend(v);
    UnparsedPublicKey::new(&ED25519, key)
        .verify(&message, sig)
        .ok()?;
    // exactly what Wugen Server writes: one TXT answer `_wugen.<key>`
    let mut head = vec![0, 0, 0x84, 0, 0, 0, 0, 1, 0, 0, 0, 0];
    for label in ["_wugen", &z32(key)] {
        head.push(label.len() as u8);
        head.extend(label.as_bytes());
    }
    head.extend([0, 0, 16, 0, 1]);
    // TTL (4), length of the data (2), length of the text (1)
    let text = v.strip_prefix(&head[..])?.get(7..)?;
    let url = std::str::from_utf8(text).ok()?.strip_prefix("u=")?;
    // a server without a tunnel says its own address: `http://ip:port`
    let fine = match url.strip_prefix("http://") {
        Some(at) => at.parse::<std::net::SocketAddrV4>().is_ok(),
        None => url.starts_with("https://"),
    };
    fine.then(|| (seq, url.to_string()))
}

fn parse_key(hex: &str) -> Option<[u8; 32]> {
    rugen_proto::from_hex(hex)?.try_into().ok()
}

/// The address the server with this key (hex) last published. Blocks; asks
/// every relay, because one may still hold an older record.
pub fn find(key_hex: &str) -> Option<String> {
    let key = parse_key(key_hex)?;
    let name = z32(&key);
    let relays = std::env::var("WUGEN_RELAYS").unwrap_or_else(|_| RELAYS.into());
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(10)))
        .user_agent("wugen")
        .build()
        .into();
    let ask = |relay: &str| {
        let mut r = agent.get(format!("{relay}/{name}")).call().ok()?;
        let body = r.body_mut().with_config().limit(PACKET_MAX).read_to_vec();
        read(&key, &body.ok()?)
    };
    let ask = &ask;
    std::thread::scope(|s| {
        let asked: Vec<_> = relays
            .split(',')
            .map(str::trim)
            .filter(|r| !r.is_empty())
            .map(|r| s.spawn(move || ask(r)))
            .collect();
        asked
            .into_iter()
            .filter_map(|a| a.join().ok().flatten())
            .max_by_key(|(seq, _)| *seq)
            .map(|(_, url)| url)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    // written by `rugen-server` (its test `the_packet_is_the_one_the_game_reads`)
    const KEY: &str = "ea4a6c63e29c520abef5507b132ec5f9954776aebebe7b92421eea691446d22c";
    const NAME: &str = "7jfgaa9nutjyixzikb7tgmsf9gkwq7iqz498zr1nd5ig1fng4esy";
    const PACKET: &str = "f50de69d75c97343bf0399ac9b50066401de22e50d0f907ce50e0ebd2b49d8cb173b0053c4aa1055695e837f9c5d755d8a4dc9e0b386d52929c40d5d9c1af701000000000019f0a0000084000000000100000000065f777567656e34376a66676161396e75746a7969787a696b623774676d736639676b77713769717a3439387a72316e6435696731666e673465737900001000010000001e002524753d68747470733a2f2f626c75652d6361742e747279636c6f7564666c6172652e636f6d";

    #[test]
    fn reads_what_wugen_server_publishes() {
        let key = parse_key(KEY).unwrap();
        let packet = rugen_proto::from_hex(PACKET).unwrap();
        assert_eq!(z32(&key), NAME);
        let said = read(&key, &packet);
        let url = "https://blue-cat.trycloudflare.com".to_string();
        assert_eq!(said, Some((1_700_000, url)));
    }

    #[test]
    fn a_server_without_a_tunnel_says_its_own_address() {
        use ring::signature::{Ed25519KeyPair, KeyPair};
        let pair = Ed25519KeyPair::from_seed_unchecked(&[7; 32]).unwrap();
        let key: [u8; 32] = pair.public_key().as_ref().try_into().unwrap();
        let said = |url: &str| {
            let mut v = vec![0, 0, 0x84, 0, 0, 0, 0, 1, 0, 0, 0, 0];
            for label in ["_wugen", &z32(&key)] {
                v.push(label.len() as u8);
                v.extend(label.as_bytes());
            }
            let n = url.len() as u8 + 2;
            v.extend([0, 0, 16, 0, 1, 0, 0, 0, 30, 0, n + 1, n]);
            v.extend(format!("u={url}").as_bytes());
            let mut m = format!("3:seqi5e1:v{}:", v.len()).into_bytes();
            m.extend(&v);
            let mut p = pair.sign(&m).as_ref().to_vec();
            p.extend(5u64.to_be_bytes());
            p.extend(v);
            read(&key, &p).map(|(_, url)| url)
        };
        for fine in ["http://203.0.113.7:7777", "https://a.example"] {
            assert_eq!(said(fine).as_deref(), Some(fine));
        }
        for bad in ["http://a.example", "http://203.0.113.7:7777/x", "ftp://a"] {
            assert_eq!(said(bad), None, "{bad}");
        }
    }

    #[test]
    fn nobody_else_can_say_where_the_server_is() {
        let key = parse_key(KEY).unwrap();
        let packet = rugen_proto::from_hex(PACKET).unwrap();
        // any byte changed: address, time or signature
        for i in 0..packet.len() {
            let mut p = packet.clone();
            p[i] ^= 1;
            assert_eq!(read(&key, &p), None, "byte {i}");
        }
        for n in 0..packet.len() {
            assert_eq!(read(&key, &packet[..n]), None, "cut at {n}");
        }
        assert_eq!(read(&[9; 32], &packet), None);
        assert!(parse_key("aa").is_none() && parse_key("").is_none());
    }
}
