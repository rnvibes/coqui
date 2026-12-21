//! The one way Coqui reaches the internet. Nothing else in the app opens a socket to a server, and a script, a chat or an
//! MCP client cannot call this: a feed is fetched only by a command that names a note of the user's own, and the address is
//! that note's field; models are searched for and downloaded only when the setup asks, and only at huggingface.co and where it
//! redirects to (`model_setup::Hub`); and a DOI the user drops on the window is looked up at doi.org and where it redirects
//! to (`citation::doi`).
//!
//! It is made hard to turn against the machine it runs on, or the network that machine is in:
//!
//! - only `https`, on port 443, with no user name or password in the address, and the certificate always checked;
//! - the name is resolved by `GuardResolver`, which refuses an address that is not on the public internet (this machine, a
//!   private network, link-local and cloud metadata addresses, multicast, and the rest of what `public` leaves out), and the
//!   connection is made to the address that was checked, so a name that answers differently a second time gains nothing;
//! - a redirect is followed by hand, at most three, and each hop is checked in full as the first request was;
//! - a time limit on resolving, on connecting, on each read, and on the whole call, and a limit on the size of the answer
//!   *after* it is decompressed, so an answer cannot be made to grow;
//! - nothing about the user is sent: no cookies, no referrer, no credentials, no proxy picked up from the environment, and
//!   one fixed name for itself.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::time::Duration;

use ureq::config::Config;
use ureq::unversioned::resolver::{DefaultResolver, ResolvedSocketAddrs, Resolver};
use ureq::unversioned::transport::DefaultConnector;
use ureq::Agent;

/// The most of an answer that is read, after it is decompressed.
pub const MAX_BODY: u64 = 2 * 1024 * 1024;
/// How many redirects are followed.
const MAX_REDIRECTS: usize = 3;
const WHOLE_CALL: Duration = Duration::from_secs(20);
const USER_AGENT: &str = "Coqui feed reader";

/// What the server said, when it said something worth keeping.
#[derive(Debug, PartialEq)]
pub enum Answer {
    /// The page, as bytes, with the validators to ask for it again conditionally.
    Page { body: Vec<u8>, etag: Option<String>, last_modified: Option<String>, final_url: String },
    /// `304`: what was asked about has not changed.
    NotModified,
}

/// Whether an address is one a public server has. Everything else is somewhere in the user's own machine or network, or is
/// not an address for a host at all, and is never connected to.
pub fn public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(a) => public_v4(a),
        IpAddr::V6(a) => public_v6(a),
    }
}

fn public_v4(a: Ipv4Addr) -> bool {
    let [o0, o1, o2, _] = a.octets();
    !(a.is_unspecified()
        || a.is_loopback()
        || a.is_private()
        || a.is_link_local()
        || a.is_broadcast()
        || a.is_multicast()
        || a.is_documentation()
        || o0 == 0 // "this network"
        || (o0 == 100 && (64..=127).contains(&o1)) // carrier-grade NAT
        || (o0 == 192 && o1 == 0 && o2 == 0) // IETF protocol assignments
        || (o0 == 198 && (o1 == 18 || o1 == 19)) // benchmarking
        || o0 >= 240) // reserved
}

fn public_v6(a: Ipv6Addr) -> bool {
    // an IPv4 address written in IPv6 is judged as the IPv4 address it is
    if let Some(v4) = a.to_ipv4_mapped() {
        return public_v4(v4);
    }
    let s = a.segments();
    // NAT64 (64:ff9b::/96) and 6to4 (2002::/16) carry an IPv4 address inside them
    if s[0] == 0x0064 && s[1] == 0xff9b && s[2..6] == [0, 0, 0, 0] {
        let [b0, b1] = s[6].to_be_bytes();
        let [b2, b3] = s[7].to_be_bytes();
        return public_v4(Ipv4Addr::new(b0, b1, b2, b3));
    }
    if s[0] == 0x2002 {
        let [b0, b1] = s[1].to_be_bytes();
        let [b2, b3] = s[2].to_be_bytes();
        return public_v4(Ipv4Addr::new(b0, b1, b2, b3));
    }
    !(a.is_unspecified()
        || a.is_loopback()
        || a.is_multicast()
        || (s[0] & 0xfe00) == 0xfc00 // unique local
        || (s[0] & 0xffc0) == 0xfe80 // link-local
        || (s[0] & 0xffc0) == 0xfec0 // site-local, retired but never public
        || (s[0] == 0x2001 && s[1] == 0x0db8) // documentation
        || (s[0] == 0x0100 && s[1..4] == [0, 0, 0])) // discard-only
}

/// Looks a name up as the system does, and keeps only the public addresses. The connection is then made to one of these,
/// so what was checked is what is connected to.
#[derive(Debug, Default)]
struct GuardResolver;

impl Resolver for GuardResolver {
    fn resolve(&self, uri: &ureq::http::Uri, config: &Config, timeout: ureq::unversioned::transport::NextTimeout) -> Result<ResolvedSocketAddrs, ureq::Error> {
        let all = DefaultResolver::default().resolve(uri, config, timeout)?;
        let mut kept = self.empty();
        for addr in all.iter().filter(|a| public(a.ip())) {
            kept.push(*addr);
        }
        if kept.is_empty() {
            return Err(ureq::Error::Io(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                format!("{} is not on the public internet, so it is not fetched", uri.host().unwrap_or("that address")),
            )));
        }
        Ok(kept)
    }
}

/// Why an address is not fetched, or the address with what is wrong with it fixed: only `https`, port 443, a host, and no
/// user name or password.
fn checked(url: &url::Url) -> Result<(), String> {
    if url.scheme() != "https" {
        return Err(format!("only https addresses are fetched, not {}", url.scheme()));
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err("an address with a user name or password in it is not fetched".into());
    }
    if url.host_str().is_none_or(str::is_empty) {
        return Err("the address has no host".into());
    }
    if url.port_or_known_default() != Some(443) {
        return Err("only port 443 is fetched".into());
    }
    Ok(())
}

fn agent() -> Agent {
    let config = Agent::config_builder()
        .https_only(true)
        .max_redirects(0)
        .max_redirects_will_error(false)
        .http_status_as_error(false)
        .proxy(None)
        .user_agent(USER_AGENT)
        .accept("application/rss+xml, application/atom+xml, application/xml;q=0.9, text/xml;q=0.8, */*;q=0.1")
        .max_response_header_size(16 * 1024)
        .max_idle_connections(0)
        .timeout_resolve(Some(Duration::from_secs(5)))
        .timeout_connect(Some(Duration::from_secs(8)))
        .timeout_per_read(Some(Duration::from_secs(10)))
        .timeout_global(Some(WHOLE_CALL))
        .build();
    Agent::with_parts(config, DefaultConnector::default(), GuardResolver)
}

/// As `agent`, for a file that takes as long as it takes: what is limited is the wait for each piece.
fn file_agent() -> Agent {
    let config = Agent::config_builder()
        .https_only(true)
        .max_redirects(0)
        .max_redirects_will_error(false)
        .http_status_as_error(false)
        .proxy(None)
        .user_agent("Coqui")
        .accept("*/*")
        .max_response_header_size(16 * 1024)
        .max_idle_connections(0)
        .timeout_resolve(Some(Duration::from_secs(10)))
        .timeout_connect(Some(Duration::from_secs(15)))
        .timeout_per_read(Some(Duration::from_secs(60)))
        .build();
    Agent::with_parts(config, DefaultConnector::default(), GuardResolver)
}

/// The bytes of the file at `address` from the offset `from`, and whether the server began there. Each hop of a redirect is
/// checked as a feed's is. How much is read is for the caller, who knows the size of the file, to limit.
pub fn open_file(address: &str, from: u64) -> Result<(bool, Box<dyn std::io::Read>), String> {
    let agent = file_agent();
    let mut url = url::Url::parse(address).map_err(|e| format!("not an address: {e}"))?;
    for _ in 0..=MAX_REDIRECTS {
        checked(&url)?;
        // as it is, not compressed: an offset is one into the file
        let mut request = agent.get(url.as_str()).header("Accept-Encoding", "identity");
        if from > 0 {
            request = request.header("Range", format!("bytes={from}-"));
        }
        let response = request.call().map_err(|e| describe(&e))?;
        let header = |name: &str| response.headers().get(name).and_then(|v| v.to_str().ok()).unwrap_or("").to_string();
        match response.status().as_u16() {
            301 | 302 | 303 | 307 | 308 => {
                url = url.join(&header("location")).map_err(|e| format!("redirected to something that is not an address: {e}"))?;
            }
            200 => return Ok((from == 0, Box::new(response.into_body().into_reader()))),
            206 if header("content-range").starts_with(&format!("bytes {from}-")) => return Ok((true, Box::new(response.into_body().into_reader()))),
            other => return Err(format!("the server answered {other}")),
        }
    }
    Err(format!("redirected more than {MAX_REDIRECTS} times"))
}

/// What doi.org says of `doi`, in the form `accept` names, of at most `max` bytes. Each hop of a redirect is checked.
pub fn doi_record(doi: &str, accept: &str, max: u64) -> Result<String, String> {
    let agent = agent();
    let mut url = url::Url::parse("https://doi.org/").map_err(|e| e.to_string())?;
    url.set_path(doi);
    for _ in 0..=MAX_REDIRECTS {
        checked(&url)?;
        let mut response = agent.get(url.as_str()).header("Accept", accept).call().map_err(|e| describe(&e))?;
        match response.status().as_u16() {
            301 | 302 | 303 | 307 | 308 => {
                let to = response.headers().get("location").and_then(|v| v.to_str().ok()).ok_or("redirected with nowhere to go")?;
                url = url.join(to).map_err(|e| format!("redirected to something that is not an address: {e}"))?;
            }
            200 => return response.body_mut().with_config().limit(max).read_to_string().map_err(|e| describe(&e)),
            404 => return Err(format!("doi.org does not know {doi}")),
            other => return Err(format!("the server answered {other}")),
        }
    }
    Err(format!("redirected more than {MAX_REDIRECTS} times"))
}

/// The text at `address`, of at most `max` bytes.
pub fn read_text(address: &str, max: u64) -> Result<String, String> {
    let (_, mut body) = open_file(address, 0)?;
    let until = std::time::Instant::now() + WHOLE_CALL;
    let (mut all, mut buf) = (Vec::new(), [0u8; 16 * 1024]);
    loop {
        let n = body.read(&mut buf).map_err(|e| format!("the answer broke off: {e}"))?;
        if n == 0 {
            return String::from_utf8(all).map_err(|_| "the answer is not text".into());
        }
        all.extend_from_slice(&buf[..n]);
        if all.len() as u64 > max {
            return Err("the answer is too long".into());
        }
        if std::time::Instant::now() > until {
            return Err("the answer took too long".into());
        }
    }
}

/// Whether a content type is one a feed has: some kind of XML, or plain text.
fn feed_like(content_type: &str) -> bool {
    let t = content_type.split(';').next().unwrap_or("").trim().to_ascii_lowercase();
    t.contains("xml") || t.contains("rss") || t.contains("atom") || t.starts_with("text/")
}

/// Fetch `address` with a GET. `etag` and `modified` are what the last answer said, to ask whether it has changed.
pub fn get(address: &str, etag: Option<&str>, modified: Option<&str>) -> Result<Answer, String> {
    fetch(&agent(), address, etag, modified)
}

fn fetch(agent: &Agent, address: &str, etag: Option<&str>, modified: Option<&str>) -> Result<Answer, String> {
    let mut url = url::Url::parse(address.trim()).map_err(|e| format!("not an address: {e}"))?;
    for hop in 0..=MAX_REDIRECTS {
        checked(&url)?;
        let mut request = agent.get(url.as_str());
        // only the first request carries the validators: a redirect is a different address
        if hop == 0 {
            if let Some(e) = etag.filter(|e| !e.contains(['\r', '\n'])) {
                request = request.header("If-None-Match", e);
            }
            if let Some(m) = modified.filter(|m| !m.contains(['\r', '\n'])) {
                request = request.header("If-Modified-Since", m);
            }
        }
        let mut response = request.call().map_err(|e| describe(&e))?;
        let status = response.status().as_u16();
        match status {
            304 => return Ok(Answer::NotModified),
            301 | 302 | 303 | 307 | 308 => {
                let to = response
                    .headers()
                    .get("location")
                    .and_then(|v| v.to_str().ok())
                    .ok_or_else(|| format!("redirected ({status}) with nowhere to go"))?;
                url = url.join(to).map_err(|e| format!("redirected to something that is not an address: {e}"))?;
                continue;
            }
            200 => {}
            other => return Err(format!("the server answered {other}")),
        }
        let content_type = response.headers().get("content-type").and_then(|v| v.to_str().ok()).unwrap_or("").to_string();
        if !feed_like(&content_type) {
            return Err(format!("that is not a feed: the server sent {}", if content_type.is_empty() { "no content type" } else { &content_type }));
        }
        let header = |name: &str| response.headers().get(name).and_then(|v| v.to_str().ok()).map(|v| v.chars().take(256).collect::<String>());
        let (etag, last_modified) = (header("etag"), header("last-modified"));
        let body = response.body_mut().with_config().limit(MAX_BODY).read_to_vec().map_err(|e| match e {
            ureq::Error::BodyExceedsLimit(n) => format!("the answer is bigger than the {} KB a feed may be", n / 1024),
            other => describe(&other),
        })?;
        return Ok(Answer::Page { body, etag, last_modified, final_url: url.to_string() });
    }
    Err(format!("redirected more than {MAX_REDIRECTS} times"))
}

fn describe(e: &ureq::Error) -> String {
    match e {
        ureq::Error::Timeout(_) => "the server took too long".into(),
        ureq::Error::Io(io) if io.kind() == std::io::ErrorKind::PermissionDenied => io.to_string(),
        ureq::Error::HostNotFound => "no such host".into(),
        other => format!("could not fetch: {other}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    fn ip(s: &str) -> IpAddr {
        s.parse().unwrap()
    }

    #[test]
    fn only_public_addresses_are_connected_to() {
        for ok in ["8.8.8.8", "1.1.1.1", "93.184.216.34", "2606:4700:4700::1111", "2001:4860:4860::8888"] {
            assert!(public(ip(ok)), "{ok}");
        }
        for bad in [
            "127.0.0.1", "127.1.2.3", "0.0.0.0", "10.0.0.1", "172.16.0.1", "172.31.255.255", "192.168.1.1", "169.254.169.254", "100.64.0.1",
            "224.0.0.1", "255.255.255.255", "192.0.2.1", "198.51.100.1", "203.0.113.1", "198.18.0.1", "240.0.0.1", "192.0.0.1",
            "::1", "::", "fe80::1", "fc00::1", "fd12:3456::1", "ff02::1", "fec0::1", "2001:db8::1",
            // IPv4 hidden inside IPv6
            "::ffff:127.0.0.1", "::ffff:10.0.0.1", "::ffff:169.254.169.254", "64:ff9b::7f00:1", "64:ff9b::a9fe:a9fe", "2002:7f00:1::1", "2002:a9fe:a9fe::",
        ] {
            assert!(!public(ip(bad)), "{bad}");
        }
        // an address that only looks close to a private one
        assert!(public(ip("172.32.0.1")) && public(ip("100.128.0.1")) && public(ip("::ffff:8.8.8.8")));
    }

    #[test]
    fn only_a_plain_https_address_is_fetched() {
        let ok = |s: &str| checked(&url::Url::parse(s).unwrap());
        assert!(ok("https://example.org/feed.xml").is_ok());
        assert!(ok("https://example.org:443/feed.xml").is_ok());
        for bad in ["http://example.org/feed", "ftp://example.org/f", "file:///etc/passwd", "https://u:p@example.org/", "https://u@example.org/", "https://example.org:8443/", "https://example.org:80/"] {
            assert!(ok(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_name_that_resolves_to_this_machine_is_never_connected_to() {
        // `localhost` resolves to the loopback address: the guard leaves nothing, so nothing is dialled, and the reason is said
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let err = fetch(&agent(), "https://localhost/feed.xml", None, None).unwrap_err();
        assert!(err.contains("not on the public internet"), "{err}");
        // and an address given as the address is the same
        let err = fetch(&agent(), "https://127.0.0.1/feed.xml", None, None).unwrap_err();
        assert!(err.contains("not on the public internet"), "{err}");
        let err = fetch(&agent(), "https://169.254.169.254/latest/meta-data", None, None).unwrap_err();
        assert!(err.contains("not on the public internet"), "{err}");
        let err = fetch(&agent(), "https://[::1]/feed.xml", None, None).unwrap_err();
        assert!(err.contains("not on the public internet"), "{err}");
        assert!(listener.accept().is_err(), "nothing connected to the local listener");
    }

    #[test]
    fn what_is_not_an_address_or_not_https_is_refused_before_any_request() {
        assert!(fetch(&agent(), "not an address", None, None).is_err());
        assert!(fetch(&agent(), "http://example.org/feed", None, None).unwrap_err().contains("only https"));
        assert!(fetch(&agent(), "file:///etc/passwd", None, None).unwrap_err().contains("only https"));
    }

    #[test]
    fn a_feed_has_a_content_type_of_xml_or_text() {
        for ok in ["application/rss+xml", "application/atom+xml; charset=utf-8", "text/xml", "application/xml", "text/plain", "TEXT/HTML"] {
            assert!(feed_like(ok), "{ok}");
        }
        for bad in ["application/octet-stream", "image/png", "application/json", ""] {
            assert!(!feed_like(bad), "{bad}");
        }
    }
}
