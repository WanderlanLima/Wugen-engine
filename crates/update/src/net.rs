//! HTTP: the release JSON, `SHA256SUMS` and the archive download (ureq,
//! rustls). Every call has timeouts; downloads stream to a file with a
//! progress callback and stop at [`crate::MAX_DOWNLOAD`].

use std::io::{Read, Write};
use std::path::Path;
use std::time::Duration;

use anyhow::Context;

use crate::Release;

fn agent(global: Duration) -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_connect(Some(Duration::from_secs(20)))
        .timeout_global(Some(global))
        .http_status_as_error(false)
        .user_agent(concat!("rugen/", env!("CARGO_PKG_VERSION")))
        .build()
        .into()
}

/// Why a call got no answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trouble {
    /// The name was not found: no internet, or something blocks it.
    Name,
    Timeout,
    /// The secure connection was refused: a wrong clock, or a network that
    /// puts itself in between.
    Secure,
    /// The connection was refused or cut.
    Cut,
    Other,
}

/// What went wrong in a call that ended without an answer.
pub fn trouble(e: &anyhow::Error) -> Trouble {
    let said = format!("{e:#}").to_lowercase();
    if said.contains("certificate") {
        return Trouble::Secure;
    }
    let of_io = |e: &std::io::Error| match e.kind() {
        std::io::ErrorKind::TimedOut => Trouble::Timeout,
        _ if said.contains("lookup address") => Trouble::Name,
        _ => Trouble::Cut,
    };
    let known = e.chain().find_map(|c| c.downcast_ref::<ureq::Error>());
    match known {
        Some(ureq::Error::HostNotFound) => Trouble::Name,
        Some(ureq::Error::Timeout(_)) => Trouble::Timeout,
        Some(ureq::Error::Tls(_) | ureq::Error::Rustls(_)) => Trouble::Secure,
        Some(ureq::Error::ConnectionFailed) => Trouble::Cut,
        Some(ureq::Error::Io(io)) => of_io(io),
        _ => Trouble::Other,
    }
}

/// `GET url` as text (the release JSON, `SHA256SUMS`); at most `limit` bytes.
pub fn fetch_text(url: &str, limit: u64) -> anyhow::Result<String> {
    let mut resp = agent(Duration::from_secs(30))
        .get(url)
        .header(
            "Accept",
            "application/vnd.github+json, application/json, text/plain",
        )
        .call()
        .with_context(|| format!("GET {url}"))?;
    let status = resp.status().as_u16();
    anyhow::ensure!(status == 200, "GET {url}: http {status}");
    resp.body_mut()
        .with_config()
        .limit(limit)
        .read_to_string()
        .with_context(|| format!("GET {url}: body"))
}

/// The latest release from `url` (GitHub's `releases/latest` JSON).
pub fn fetch_latest(url: &str) -> anyhow::Result<Release> {
    let text = fetch_text(url, 4 * 1024 * 1024)?;
    let v: serde_json::Value = serde_json::from_str(&text).context("release json")?;
    Release::from_github(&v)
}

/// Stream `url` into `dest`, calling `progress(received, total)` as bytes
/// arrive. Fails past `max` bytes (and removes the partial file). Returns
/// the SHA-256 of what was written.
pub fn download(
    url: &str,
    dest: &Path,
    max: u64,
    progress: &mut dyn FnMut(u64, Option<u64>),
) -> anyhow::Result<String> {
    use sha2::Digest;
    let mut resp = agent(Duration::from_secs(20 * 60))
        .get(url)
        .call()
        .with_context(|| format!("GET {url}"))?;
    let status = resp.status().as_u16();
    anyhow::ensure!(status == 200, "GET {url}: http {status}");
    let total = resp
        .headers()
        .get("content-length")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.parse::<u64>().ok());
    if let Some(t) = total {
        anyhow::ensure!(t <= max, "{url}: {t} bytes, more than the {max} byte limit");
    }
    let result = (|| -> anyhow::Result<String> {
        let mut file =
            std::fs::File::create(dest).with_context(|| format!("create {}", dest.display()))?;
        let mut reader = resp.body_mut().with_config().limit(max).reader();
        let mut hash = sha2::Sha256::new();
        let mut buf = vec![0u8; 64 * 1024];
        let mut got = 0u64;
        progress(0, total);
        loop {
            let n = reader.read(&mut buf).context("read body")?;
            if n == 0 {
                break;
            }
            got += n as u64;
            anyhow::ensure!(got <= max, "{url}: more than the {max} byte limit");
            file.write_all(&buf[..n])
                .with_context(|| format!("write {}", dest.display()))?;
            hash.update(&buf[..n]);
            progress(got, total);
        }
        if let Some(t) = total {
            anyhow::ensure!(got == t, "{url}: got {got} of {t} bytes");
        }
        file.flush()?;
        Ok(hash.finalize().iter().map(|b| format!("{b:02x}")).collect())
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(dest);
    }
    result
}

/// An answer of GitHub's API.
pub struct Reply {
    pub status: u16,
    pub text: String,
    /// Seconds GitHub asks to wait before the next call, when it does.
    pub wait: Option<u64>,
}

/// The call ended without an answer: the network, not what was asked.
pub fn no_answer(e: &anyhow::Error) -> bool {
    e.chain().any(|c| c.is::<ureq::Error>())
}

/// One call of GitHub's API with the owner's key. `accept`: what to ask for
/// (an asset's bytes: `application/octet-stream`; the key does not follow
/// the redirect to the storage host).
pub fn api(
    method: &str,
    url: &str,
    key: &str,
    accept: &str,
    body: Option<&str>,
) -> anyhow::Result<Reply> {
    let req = ureq::http::Request::builder()
        .method(method)
        .uri(url)
        .header("Accept", accept)
        .header("X-GitHub-Api-Version", "2022-11-28")
        .header("Authorization", format!("Bearer {key}"));
    let agent = agent(Duration::from_secs(60));
    let resp = match body {
        Some(b) => agent.run(
            req.header("Content-Type", "application/json")
                .body(b.to_string())?,
        ),
        None => agent.run(req.body(())?),
    };
    reply(resp.with_context(|| format!("{method} {url}"))?)
}

fn reply(mut resp: ureq::http::Response<ureq::Body>) -> anyhow::Result<Reply> {
    let number = |k: &str| {
        let v = resp.headers().get(k)?.to_str().ok()?;
        v.trim().parse::<u64>().ok()
    };
    let status = resp.status().as_u16();
    // the hourly limit says when it ends, the others how long they last
    let spent = [403, 429].contains(&status) && number("x-ratelimit-remaining") == Some(0);
    let ends = number("x-ratelimit-reset").filter(|_| spent);
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let wait = number("retry-after").or(ends.map(|t| t.saturating_sub(now) + 1));
    Ok(Reply {
        status,
        wait,
        text: resp
            .body_mut()
            .with_config()
            .limit(32 << 20)
            .read_to_string()?,
    })
}

struct Counted<'a> {
    file: std::fs::File,
    sent: u64,
    hash: sha2::Sha256,
    progress: &'a mut dyn FnMut(u64) -> bool,
}

impl Read for Counted<'_> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let n = self.file.read(buf)?;
        self.sent += n as u64;
        sha2::Digest::update(&mut self.hash, &buf[..n]);
        if !(self.progress)(self.sent) {
            return Err(std::io::Error::other("stopped"));
        }
        Ok(n)
    }
}

fn hex(hash: sha2::Sha256) -> String {
    let hash = sha2::Digest::finalize(hash);
    hash.iter().map(|b| format!("{b:02x}")).collect()
}

/// The SHA-256 of a file, as GitHub keeps it for a release asset.
pub fn digest(path: &Path) -> std::io::Result<String> {
    let mut file = std::fs::File::open(path)?;
    let mut hash = <sha2::Sha256 as sha2::Digest>::new();
    let mut buf = vec![0u8; 256 * 1024];
    loop {
        match file.read(&mut buf)? {
            0 => return Ok(hex(hash)),
            n => sha2::Digest::update(&mut hash, &buf[..n]),
        }
    }
}

/// `POST` a whole file (a release asset), telling `progress` the bytes sent
/// (`false` from it stops). Also the SHA-256 of what went.
pub fn upload(
    url: &str,
    key: &str,
    path: &Path,
    progress: &mut dyn FnMut(u64) -> bool,
) -> anyhow::Result<(Reply, String)> {
    let file = std::fs::File::open(path).with_context(|| format!("open {}", path.display()))?;
    let size = file.metadata()?.len();
    let mut body = Counted {
        file,
        sent: 0,
        hash: <sha2::Sha256 as sha2::Digest>::new(),
        progress,
    };
    let resp = agent(Duration::from_secs(3 * 3600))
        .post(url)
        .header("Accept", "application/vnd.github+json")
        .header("Authorization", format!("Bearer {key}"))
        .header("Content-Type", "application/octet-stream")
        .header("Content-Length", size.to_string())
        .send(ureq::SendBody::from_reader(&mut body))
        .with_context(|| format!("POST {url}"))?;
    Ok((reply(resp)?, hex(body.hash)))
}

#[cfg(test)]
mod tests {
    #[test]
    fn trouble_has_a_name() {
        use super::{Trouble, trouble};
        let e = |e: ureq::Error| anyhow::Error::from(e).context("GET x");
        let io = |k: std::io::ErrorKind, m: &str| e(std::io::Error::new(k, m.to_string()).into());
        use std::io::ErrorKind::{ConnectionReset, InvalidData, Other, TimedOut};
        assert_eq!(trouble(&e(ureq::Error::HostNotFound)), Trouble::Name);
        assert_eq!(
            trouble(&io(Other, "failed to lookup address")),
            Trouble::Name
        );
        assert_eq!(trouble(&io(TimedOut, "slow")), Trouble::Timeout);
        assert_eq!(trouble(&io(ConnectionReset, "reset")), Trouble::Cut);
        let clock = "invalid peer certificate: NotValidYet";
        assert_eq!(trouble(&io(InvalidData, clock)), Trouble::Secure);
    }
}
