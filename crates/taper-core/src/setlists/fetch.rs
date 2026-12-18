//! Fetching for the setlist sources: API calls and web pages, read
//! politely (`robots.txt` first), and the Wayback Machine for sites that
//! are gone.
//!
//! Some sites are for people only, and TaperBench never reads them:
//! - a site whose `robots.txt` asks programs to stay away from a page or an
//!   API is refused ([`check_robots`], for API calls too);
//! - a site that answers with a bot check (a Cloudflare or AWS challenge
//!   page) is refused, never retried or worked around ([`bot_check`]);
//! - the etree tracker and database are refused outright
//!   ([`BROWSER_ONLY`]), whatever the user's sources file says.
//!
//! Those sites are offered in the user's browser instead (Show info ›
//! Setlist › Search in your browser).

use crate::error::{Error, Result};
use crate::online::{net_err, percent_encode, USER_AGENT_PRODUCT};

/// The host of an `http(s)://` link, lower case, without a port (or the
/// brackets around an IPv6 address).
pub fn host(url: &str) -> Option<String> {
    authority(url).map(|(h, _)| h)
}

/// The host and port of an `http(s)://` link: the port as written, or
/// `None` when the link gives none.
fn authority(url: &str) -> Option<(String, Option<u16>)> {
    let rest = url.strip_prefix("https://").or_else(|| url.strip_prefix("http://"))?;
    let a = rest.split(['/', '?', '#']).next()?;
    let a = a.rsplit('@').next()?;
    let (h, port) = match a.strip_prefix('[') {
        // [::1]:8080
        Some(v6) => {
            let (h, after) = v6.split_once(']')?;
            (h, after.strip_prefix(':'))
        }
        None => match a.split_once(':') {
            Some((h, p)) => (h, Some(p)),
            None => (a, None),
        },
    };
    let port = match port {
        Some(p) => Some(p.parse::<u16>().ok()?),
        None => None,
    };
    (!h.is_empty()).then(|| (h.to_ascii_lowercase(), port))
}

/// `scheme://host[:port]` of a link, where its `robots.txt` is: RFC 9309
/// applies a `robots.txt` to the scheme, host and port it was read from.
/// The scheme's own port (80, 443) is left out.
fn origin(url: &str) -> Option<String> {
    let (h, port) = authority(url)?;
    let https = url.starts_with("https://");
    let scheme = if https { "https" } else { "http" };
    let h = if h.contains(':') { format!("[{h}]") } else { h };
    Some(match port {
        Some(p) if p != if https { 443 } else { 80 } => format!("{scheme}://{h}:{p}"),
        _ => format!("{scheme}://{h}"),
    })
}

/// Whether an address is this computer or a private network's rather than
/// the internet's: loopback, private (10/8, 172.16/12, 192.168/16, IPv6
/// fc00::/7), link-local (169.254/16, where cloud servers answer metadata
/// requests, and fe80::/10), shared (100.64/10), IETF protocol assignments
/// (192.0.0/24), benchmarking (198.18/15), multicast (224/4, ff00::/8),
/// reserved (240/4), unspecified or broadcast. An IPv4 address carried
/// inside an IPv6 one (`::ffff:a.b.c.d`, `::a.b.c.d`, NAT64 `64:ff9b::/96`,
/// 6to4 `2002::/16`) is judged by the IPv4 address.
fn local_ip(ip: std::net::IpAddr) -> bool {
    use std::net::{IpAddr, Ipv4Addr};
    match ip {
        IpAddr::V4(v4) => {
            let [a, b, c, _] = v4.octets();
            v4.is_loopback()
                || v4.is_private()
                || v4.is_link_local()
                || v4.is_unspecified()
                || v4.is_broadcast()
                || v4.is_multicast()
                || (a == 100 && (64..128).contains(&b))
                || (a == 192 && b == 0 && c == 0)
                || (a == 198 && (b == 18 || b == 19))
                || a == 0
                || a >= 240
        }
        IpAddr::V6(v6) => {
            if let Some(v4) = v6.to_ipv4_mapped() {
                return local_ip(IpAddr::V4(v4));
            }
            let s = v6.segments();
            let v4 = |hi: u16, lo: u16| IpAddr::V4(Ipv4Addr::from((u32::from(hi) << 16) | u32::from(lo)));
            // IPv4-compatible ::a.b.c.d (not :: or ::1, judged below).
            if s[..6] == [0; 6] && !v6.is_loopback() && !v6.is_unspecified() {
                return local_ip(v4(s[6], s[7]));
            }
            // NAT64 64:ff9b::a.b.c.d.
            if s[..6] == [0x64, 0xff9b, 0, 0, 0, 0] {
                return local_ip(v4(s[6], s[7]));
            }
            // 6to4 2002:aabb:ccdd::/48.
            if s[0] == 0x2002 {
                return local_ip(v4(s[1], s[2]));
            }
            v6.is_loopback()
                || v6.is_unspecified()
                || v6.is_multicast()
                || (s[0] & 0xfe00) == 0xfc00
                || (s[0] & 0xffc0) == 0xfe80
        }
    }
}

/// Whether a link points at this computer or the local network, by its
/// name (`localhost`, `*.local`) or address, or by what its name looks up
/// to. Setlists are on public websites; a link that points inward (pasted
/// from a planted info file, say, or a redirect) could make TaperBench ask
/// a router, a local service or a cloud server's metadata service
/// something, so it is refused. A name that doesn't look up here is left to
/// the request itself (which fails, or goes through a proxy).
fn local_link(url: &str) -> bool {
    #[cfg(test)]
    if origin(url).is_some_and(|o| tests::LOCAL_OK.with(|ok| ok.borrow().contains(&o))) {
        return false;
    }
    use std::net::ToSocketAddrs;
    let Some((h, port)) = authority(url) else { return false };
    let name = h.trim_end_matches('.');
    if name == "localhost" || name.ends_with(".localhost") || name.ends_with(".local") {
        return true;
    }
    if let Ok(ip) = name.parse::<std::net::IpAddr>() {
        return local_ip(ip);
    }
    let port = port.unwrap_or(if url.starts_with("https://") { 443 } else { 80 });
    (name, port).to_socket_addrs().is_ok_and(|mut addrs| addrs.any(|a| local_ip(a.ip())))
}

/// Why a link to this computer or the local network isn't read.
fn local_err(host: &str) -> Error {
    Error::msg(format!("{host} {LOCAL_MARK}, not a public website, so TaperBench doesn't read it"))
}

/// The name lookup for setlist requests: [`local_link`] checks a link
/// before it is asked, but the request looks the name up again, and a
/// hostile name server can answer the second lookup with a local address
/// (DNS rebinding). This lookup is the one the connection uses, so it
/// refuses any answer with a local address in it. The user's own proxy
/// (from `HTTPS_PROXY` and the like), which may well be on the local
/// network, is looked up as usual: the proxy then looks up the site.
#[derive(Debug, Default)]
struct PublicOnly(ureq::unversioned::resolver::DefaultResolver);

impl ureq::unversioned::resolver::Resolver for PublicOnly {
    fn resolve(
        &self,
        uri: &ureq::http::Uri,
        config: &ureq::config::Config,
        timeout: ureq::unversioned::transport::NextTimeout,
    ) -> std::result::Result<ureq::unversioned::resolver::ResolvedSocketAddrs, ureq::Error> {
        let addrs = self.0.resolve(uri, config, timeout)?;
        let host = uri.host().unwrap_or_default();
        let port = uri.port_u16();
        if let Some(p) = config.proxy() {
            if p.host().eq_ignore_ascii_case(host) && port.is_none_or(|port| port == p.port()) {
                return Ok(addrs);
            }
        }
        #[cfg(test)]
        if tests::LOCAL_OK.with(|ok| ok.borrow().iter().any(|o| origin(&uri.to_string()).as_ref() == Some(o))) {
            return Ok(addrs);
        }
        if addrs.iter().any(|a| local_ip(a.ip())) {
            let host = host.trim_start_matches('[').trim_end_matches(']');
            return Err(ureq::Error::Io(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                local_err(host).to_string(),
            )));
        }
        Ok(addrs)
    }
}

/// An agent whose lookups refuse local addresses ([`PublicOnly`]).
fn public_agent() -> ureq::Agent {
    ureq::Agent::with_parts(
        crate::online::agent().config().clone(),
        ureq::unversioned::transport::DefaultConnector::default(),
        PublicOnly::default(),
    )
}

/// The path and query of a link (`/setlists/x.html?y`).
fn path_of(url: &str) -> String {
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    match rest.find('/') {
        Some(i) => rest[i..].split('#').next().unwrap_or("/").to_string(),
        None => "/".into(),
    }
}

/// Sites TaperBench never reads, even when a user's source says to ignore
/// `robots.txt`: the etree BitTorrent tracker (its `robots.txt` disallows
/// every program from the whole site, and it sits behind a Cloudflare bot
/// check) and the etree database (behind the same kind of check). They are
/// opened in the user's browser instead ([`super::btetree`]).
pub const BROWSER_ONLY: &[&str] = &["bt.etree.org", "etreedb.org", "db.etree.org"];

/// Whether a host is one of [`BROWSER_ONLY`] (or a name under one).
pub fn browser_only(host: &str) -> bool {
    let h = host.trim_end_matches('.').to_ascii_lowercase();
    BROWSER_ONLY.iter().any(|b| h == *b || h.ends_with(&format!(".{b}")))
}

/// Whether an error is a site keeping programs out (browser-only, or a bot
/// check), or a link TaperBench doesn't follow (to this computer or the
/// local network), rather than the site being down.
pub fn refused(e: &Error) -> bool {
    let m = e.to_string();
    m.contains(BROWSER_ONLY_MARK) || m.contains(BOT_CHECK_MARK) || m.contains(LOCAL_MARK)
}

const BROWSER_ONLY_MARK: &str = "is for your browser only";
const BOT_CHECK_MARK: &str = "answered with a bot check";
const LOCAL_MARK: &str = "is on this computer or your local network";

/// Why a browser-only site isn't read.
fn browser_only_err(host: &str) -> Error {
    Error::msg(format!(
        "{host} is for your browser only: it asks programs not to read it, so TaperBench never does. Open it in \
         your browser (Search in your browser), copy the show's description and paste it into the songs box"
    ))
}

/// Whether an answer is a bot check rather than the page: Cloudflare marks
/// its challenges with `cf-mitigated: challenge` (and titles them "Just a
/// moment..."), AWS WAF with `x-amzn-waf-action: challenge` or `captcha`.
pub fn bot_check(status: u16, cf_mitigated: Option<&str>, waf_action: Option<&str>, body: &str) -> bool {
    cf_mitigated.is_some_and(|v| v.eq_ignore_ascii_case("challenge"))
        || waf_action.is_some_and(|v| v.eq_ignore_ascii_case("challenge") || v.eq_ignore_ascii_case("captcha"))
        || (matches!(status, 403 | 429 | 503)
            && (body.contains("<title>Just a moment") || body.contains("/cdn-cgi/challenge-platform/")))
}

/// What came back from a GET.
pub struct Answer {
    /// HTTP status.
    pub status: u16,
    /// The body as text (Latin-1 when it isn't UTF-8).
    pub text: String,
}

/// GET a link with extra headers; any status comes back as an [`Answer`].
///
/// With headers (an API key), redirects aren't followed: the answer is the
/// redirect itself. ureq carries extra headers to wherever a redirect
/// points, even another site or plain `http://`, and the key must only
/// ever go to the site it is for.
///
/// Without headers, up to 10 redirects are followed here, one at a time, so
/// that a redirect to a [browser-only](BROWSER_ONLY) site is never asked
/// either. A bot check comes back as an error saying to use the browser.
///
/// A link (or a redirect) to this computer or the local network is
/// refused before anything is sent ([`local_link`]).
pub fn get(url: &str, headers: &[(&str, &str)]) -> Result<Answer> {
    let mut url = url.to_string();
    for _ in 0..=10 {
        let site = host(&url).unwrap_or_default();
        if browser_only(&site) {
            return Err(browser_only_err(&site));
        }
        if local_link(&url) {
            return Err(local_err(&site));
        }
        let mut req = public_agent().get(&url);
        for (k, v) in headers {
            req = req.header(*k, *v);
        }
        let mut resp =
            req.config().http_status_as_error(false).max_redirects(0).build().call().map_err(|e| net_err(&site, e))?;
        let status = resp.status().as_u16();
        let header = |k: &str| resp.headers().get(k).and_then(|v| v.to_str().ok()).map(str::to_string);
        let (cf, waf, location) = (header("cf-mitigated"), header("x-amzn-waf-action"), header("location"));
        if headers.is_empty() && matches!(status, 301 | 302 | 303 | 307 | 308) {
            if let Some(next) = location.as_deref().and_then(|l| join(&url, l)) {
                url = next;
                continue;
            }
        }
        let bytes = resp.body_mut().with_config().limit(8 << 20).read_to_vec().map_err(|e| net_err(&site, e))?;
        let text = match String::from_utf8(bytes) {
            Ok(s) => s,
            // Older fan sites are often Latin-1.
            Err(e) => e.into_bytes().iter().map(|&b| b as char).collect(),
        };
        if bot_check(status, cf.as_deref(), waf.as_deref(), &text) {
            return Err(Error::msg(format!(
                "{site} answered with a bot check that only a person in a browser can pass; open it in your \
                 browser (Search in your browser) and copy the setlist"
            )));
        }
        return Ok(Answer { status, text });
    }
    Err(Error::msg(format!("{}: too many redirects", host(&url).unwrap_or_default())))
}

/// Where a redirect's `Location` points, from the page that sent it.
fn join(base: &str, location: &str) -> Option<String> {
    let location = location.trim();
    if location.starts_with("http://") || location.starts_with("https://") {
        return Some(location.to_string());
    }
    let (scheme, rest) = base.split_once("://")?;
    if let Some(l) = location.strip_prefix("//") {
        return Some(format!("{scheme}://{l}"));
    }
    let authority = rest.split(['/', '?', '#']).next()?;
    if location.starts_with('/') {
        return Some(format!("{scheme}://{authority}{location}"));
    }
    let path = path_of(base);
    let dir = path.split('?').next().unwrap_or("/").rsplit_once('/').map_or("", |(d, _)| d);
    Some(format!("{scheme}://{authority}{dir}/{location}"))
}

/// GET an API link and return its body, or an error naming the site. The
/// API's `robots.txt` is honored like a page's: several fan sites ask
/// programs not to use theirs (`Disallow: /api/`).
pub fn api(url: &str, headers: &[(&str, &str)], site: &str) -> Result<String> {
    api_robots(url, headers, site, true)
}

/// [`api`], with `robots.txt` honored only when `robots` is set: the user
/// can turn it off for a Songfish source of their own, and is then
/// responsible for following the site's terms.
pub fn api_robots(url: &str, headers: &[(&str, &str)], site: &str, robots: bool) -> Result<String> {
    if robots {
        check_robots(url).map_err(|_| {
            Error::msg(format!(
                "{site} asks programs not to use its API (robots.txt); open it in your browser (Search in your \
                 browser) and copy the setlist"
            ))
        })?;
    }
    let a = get(url, headers)?;
    match a.status {
        200 => Ok(a.text),
        401 | 403 => Err(Error::msg(format!("{site} refused the request (check your API key)"))),
        404 => Ok(String::new()),
        429 => Err(Error::msg(format!("{site} asks us to slow down; try again in a minute"))),
        s => Err(Error::msg(format!("{site} answered HTTP {s}"))),
    }
}

/// Whether `robots.txt` lets TaperBench read `path`. Rules for our own name
/// win over the `*` rules; the longest matching rule decides, as in RFC 9309.
pub fn robots_allows(robots: &str, path: &str) -> bool {
    let ours = USER_AGENT_PRODUCT.to_ascii_lowercase();
    // Groups of (agents, rules); a rule is (allow, path pattern).
    type Rules = Vec<(bool, String)>;
    let mut groups: Vec<(Vec<String>, Rules)> = Vec::new();
    let mut in_agents = false;
    for line in robots.lines() {
        let line = line.split('#').next().unwrap_or("").trim();
        let Some((k, v)) = line.split_once(':') else { continue };
        let (k, v) = (k.trim().to_ascii_lowercase(), v.trim().to_string());
        match k.as_str() {
            "user-agent" => {
                if !in_agents {
                    groups.push((Vec::new(), Vec::new()));
                }
                in_agents = true;
                groups.last_mut().unwrap().0.push(v.to_ascii_lowercase());
            }
            "allow" | "disallow" => {
                in_agents = false;
                if let Some(g) = groups.last_mut() {
                    if !v.is_empty() {
                        g.1.push((k == "allow", v));
                    }
                }
            }
            _ => {}
        }
    }
    let pick = |want: &dyn Fn(&str) -> bool| -> Option<Rules> {
        let rules: Vec<_> =
            groups.iter().filter(|(a, _)| a.iter().any(|x| want(x))).flat_map(|(_, r)| r.clone()).collect();
        groups.iter().any(|(a, _)| a.iter().any(|x| want(x))).then_some(rules)
    };
    // A group is ours when its product token (the name before any `/`
    // version) is ours, case-insensitively (RFC 9309 2.2.1): not when it is
    // only part of our name, as `taper` or `bench` would be.
    let token = |a: &str| a.split(['/', ' ']).next().unwrap_or("").to_string();
    let rules = pick(&|a| token(a) == ours).or_else(|| pick(&|a| a == "*")).unwrap_or_default();
    let matches = |pat: &str| -> bool {
        // `*` matches anything, `$` anchors the end. Each piece between
        // `*`s is taken at its first match, which leaves the most room for
        // the rest; with `$`, the last piece must end the path instead.
        let (pat, anchored) = pat.strip_suffix('$').map_or((pat, false), |p| (p, true));
        let parts: Vec<&str> = pat.split('*').collect();
        let (first, rest) = parts.split_first().expect("split gives at least one piece");
        if !path.starts_with(first) {
            return false;
        }
        let mut at = first.len();
        let Some((last, middle)) = rest.split_last() else {
            // No `*`: a prefix, or the whole path when anchored.
            return !anchored || at == path.len();
        };
        for p in middle {
            match path[at..].find(p) {
                Some(j) => at += j + p.len(),
                None => return false,
            }
        }
        if anchored {
            path.len() >= at + last.len() && path.ends_with(last)
        } else {
            path[at..].contains(last)
        }
    };
    rules.iter().filter(|(_, p)| matches(p)).max_by_key(|(allow, p)| (p.len(), *allow)).is_none_or(|(allow, _)| *allow)
}

/// A web page read for the generic reader.
pub struct Page {
    /// The HTML.
    pub text: String,
    /// The Wayback Machine copy used when the site itself didn't answer.
    pub wayback: Option<String>,
}

/// Refuse a page the site's `robots.txt` asks programs not to read. Each
/// site's `robots.txt` is read once per run, from the page's own scheme,
/// host and port, to which RFC 9309 applies it ([`origin`]).
fn check_robots(url: &str) -> Result<()> {
    use std::collections::HashMap;
    use std::sync::Mutex;
    static ROBOTS: Mutex<Option<HashMap<String, String>>> = Mutex::new(None);
    let h = host(url).ok_or_else(|| Error::msg("that doesn't look like a web link"))?;
    let key = origin(url).ok_or_else(|| Error::msg("that doesn't look like a web link"))?;
    let known = ROBOTS.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashMap::new).get(&key).cloned();
    let rules = match known {
        Some(r) => r,
        None => {
            // A robots.txt we can't read allows everything (RFC 9309 says 4xx
            // means no rules; a site that is down is handled by the Wayback
            // fallback).
            let r = match get(&format!("{key}/robots.txt"), &[]) {
                Ok(r) if r.status == 200 => r.text,
                _ => String::new(),
            };
            ROBOTS.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashMap::new).insert(key, r.clone());
            r
        }
    };
    if robots_allows(&rules, &path_of(url)) {
        Ok(())
    } else {
        Err(Error::msg(format!(
            "{h} asks programs not to read that page (robots.txt); open it in a browser and copy the setlist instead"
        )))
    }
}

/// Read one of a known site's pages while looking a show up: `None` when
/// the page doesn't exist (404/410), so the caller can try the next one.
/// `robots.txt` is honored; there's no Wayback fallback, because a missing
/// page here usually means there's no such show.
pub fn site_page(url: &str, site: &str) -> Result<Option<String>> {
    site_page_robots(url, site, true)
}

/// [`site_page`], with `robots.txt` honored only when `robots` is set: the
/// user can turn it off for a source of their own, and is then
/// responsible for following the site's terms.
pub fn site_page_robots(url: &str, site: &str, robots: bool) -> Result<Option<String>> {
    if robots {
        check_robots(url)?;
    }
    let a = get(url, &[])?;
    match a.status {
        200..=299 => Ok(Some(a.text)),
        404 | 410 => Ok(None),
        403 => Err(Error::msg(format!("{site} refused the request (HTTP 403)"))),
        429 => Err(Error::msg(format!("{site} asks us to slow down; try again in a minute"))),
        s => Err(Error::msg(format!("{site} answered HTTP {s}"))),
    }
}

/// Read a web page: check `robots.txt`, then fetch it; when the site is gone
/// (no answer, or 404/410/5xx) use the Wayback Machine's latest copy.
pub fn page(url: &str) -> Result<Page> {
    page_robots(url, true)
}

/// [`page`], with `robots.txt` honored only when `robots` is set (see
/// [`site_page_robots`]).
pub fn page_robots(url: &str, robots: bool) -> Result<Page> {
    let h = host(url).ok_or_else(|| Error::msg("that doesn't look like a web link"))?;
    if browser_only(&h) {
        return Err(browser_only_err(&h));
    }
    if local_link(url) {
        return Err(local_err(&h));
    }
    if robots {
        check_robots(url)?;
    }
    let gone = match get(url, &[]) {
        Ok(a) if (200..300).contains(&a.status) => return Ok(Page { text: a.text, wayback: None }),
        Ok(a) if matches!(a.status, 404 | 410) || a.status >= 500 => format!("HTTP {}", a.status),
        Ok(a) => return Err(Error::msg(format!("{h} answered HTTP {}", a.status))),
        // A site that is there but keeps programs out isn't gone: its
        // Wayback copy isn't read in its place.
        Err(e) if refused(&e) => return Err(e),
        Err(e) => e.to_string(),
    };
    match wayback(url)? {
        Some(w) => {
            let a = get(&w, &[])?;
            if a.status == 200 {
                Ok(Page { text: a.text, wayback: Some(w) })
            } else {
                Err(Error::msg(format!("{h} is gone ({gone}) and the Wayback Machine copy didn't load")))
            }
        }
        None => Err(Error::msg(format!("{h} didn't answer ({gone}) and the Wayback Machine has no copy"))),
    }
}

/// The Wayback Machine's latest copy of a page, as a link to the page as it
/// was saved (without the archive's toolbar).
pub fn wayback(url: &str) -> Result<Option<String>> {
    let api = format!("https://archive.org/wayback/available?url={}", percent_encode(url));
    let text = api_text(&api)?;
    Ok(parse_wayback(&text))
}

fn api_text(url: &str) -> Result<String> {
    let a = get(url, &[])?;
    if a.status == 200 {
        Ok(a.text)
    } else {
        Err(Error::msg(format!("archive.org answered HTTP {}", a.status)))
    }
}

/// Read the Wayback Machine's `available` answer.
pub fn parse_wayback(json: &str) -> Option<String> {
    let v: serde_json::Value = serde_json::from_str(json).ok()?;
    let c = &v["archived_snapshots"]["closest"];
    if c["available"].as_bool() != Some(true) || c["status"].as_str().is_some_and(|s| s != "200") {
        return None;
    }
    let (u, ts) = (c["url"].as_str()?, c["timestamp"].as_str()?);
    if !ts.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    // `.../web/<ts>/<url>` -> `.../web/<ts>id_/<url>`: the page as saved.
    let u = u.replacen(&format!("/web/{ts}/"), &format!("/web/{ts}id_/"), 1).replacen("http://", "https://", 1);
    (host(&u).as_deref() == Some("web.archive.org")).then_some(u)
}

#[cfg(test)]
mod tests {
    use super::*;

    thread_local! {
        /// Test servers on this computer that [`local_link`] lets through
        /// (on that test's thread only), by [`origin`].
        pub(super) static LOCAL_OK: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
    }

    /// Lets this thread read `server`'s links, for a test server here.
    fn allow_local(server: &std::net::TcpListener) {
        let o = format!("http://{}", server.local_addr().unwrap());
        LOCAL_OK.with(|ok| ok.borrow_mut().push(o));
    }

    #[test]
    fn hosts_and_paths() {
        assert_eq!(host("https://Elgoose.net/setlists/x.html").as_deref(), Some("elgoose.net"));
        assert_eq!(host("http://www.deadandcodb.com:8080/ViewSetlist?show=1").as_deref(), Some("www.deadandcodb.com"));
        assert_eq!(host("ftp://x"), None);
        assert_eq!(host("http://[::1]:8080/x").as_deref(), Some("::1"));
        assert_eq!(authority("http://user@a.org:8080/x"), Some(("a.org".into(), Some(8080))));
        assert_eq!(authority("http://a.org:nope/x"), None);
        assert_eq!(origin("https://A.org:443/x?y").as_deref(), Some("https://a.org"));
        assert_eq!(origin("http://a.org:8080/x").as_deref(), Some("http://a.org:8080"));
        assert_eq!(origin("https://a.org:80/").as_deref(), Some("https://a.org:80"));
        assert_eq!(origin("http://[::1]:81/").as_deref(), Some("http://[::1]:81"));
        assert_eq!(path_of("http://www.deadandcodb.com/ViewSetlist?show=1#top"), "/ViewSetlist?show=1");
        assert_eq!(path_of("https://gdsets.com"), "/");
    }

    #[test]
    fn api_keys_never_follow_a_redirect() {
        use std::io::{Read, Write};
        // Where the redirect points: it must never be asked anything.
        let away = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        allow_local(&away);
        away.set_nonblocking(true).unwrap();
        let away_url = format!("http://{}/steal", away.local_addr().unwrap());
        let api = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        allow_local(&api);
        let url = format!("http://{}/v5/setlists.json", api.local_addr().unwrap());
        let server = std::thread::spawn(move || {
            let (mut c, _) = api.accept().unwrap();
            let mut buf = [0u8; 4096];
            let _ = c.read(&mut buf);
            let r =
                format!("HTTP/1.1 302 Found\r\nlocation: {away_url}\r\ncontent-length: 0\r\nconnection: close\r\n\r\n");
            c.write_all(r.as_bytes()).unwrap();
        });
        let a = get(&url, &[("X-API-KEY", "SECRET")]).unwrap();
        server.join().unwrap();
        assert_eq!(a.status, 302);
        assert!(away.accept().is_err(), "the API key was sent to the redirect's host");
    }

    #[test]
    fn browser_only_sites_are_never_asked() {
        assert!(browser_only("bt.etree.org"));
        assert!(browser_only("BT.etree.org."));
        assert!(browser_only("www.etreedb.org"));
        assert!(!browser_only("wiki.etree.org"));
        assert!(!browser_only("notetreedb.org"));
        // Refused before any connection is made.
        let e = get("https://bt.etree.org/index.php?searchzzzz=94-05-04&cat=5&incldead=1", &[]).err().unwrap();
        assert!(e.to_string().contains("for your browser only"), "{e}");
        assert!(page_robots("https://etreedb.org/shn/1", false).is_err());
    }

    #[test]
    fn redirects_to_browser_only_sites_are_not_followed() {
        use std::io::{Read, Write};
        let api = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        allow_local(&api);
        let url = format!("http://{}/show", api.local_addr().unwrap());
        let server = std::thread::spawn(move || {
            let (mut c, _) = api.accept().unwrap();
            let mut buf = [0u8; 4096];
            let _ = c.read(&mut buf);
            let r = "HTTP/1.1 302 Found\r\nlocation: https://bt.etree.org/details.php?id=1\r\ncontent-length: 0\r\n\
                     connection: close\r\n\r\n";
            c.write_all(r.as_bytes()).unwrap();
        });
        let e = get(&url, &[]).err().unwrap();
        server.join().unwrap();
        assert!(e.to_string().contains("bt.etree.org is for your browser only"), "{e}");
    }

    #[test]
    fn links_to_this_computer_or_the_local_network_are_refused() {
        for url in [
            "http://127.0.0.1:1/x",
            "http://localhost/",
            "http://LOCALHOST.:8080/",
            "http://nas.local/setlists",
            "http://169.254.169.254/latest/meta-data/",
            "http://10.0.0.1/",
            "http://172.16.5.4/",
            "http://192.168.1.1/",
            "http://100.64.0.1/",
            "http://0.0.0.0/",
            "http://[::1]/",
            "http://[fe80::1]/",
            "http://[fd00::1]/",
            "http://[::ffff:127.0.0.1]/",
            // IPv4 inside IPv6: IPv4-compatible, NAT64 and 6to4.
            "http://[::7f00:1]/",
            "http://[64:ff9b::7f00:1]/",
            "http://[64:ff9b::a00:1]/",
            "http://[2002:7f00:1::]/",
            "http://[2002:c0a8:101::]/",
            // Multicast, reserved, IETF and benchmarking ranges.
            "http://224.0.0.1/",
            "http://240.0.0.1/",
            "http://192.0.0.8/",
            "http://198.18.0.1/",
            "http://[ff02::1]/",
        ] {
            assert!(local_link(url), "{url}");
            // Refused before anything is sent, and not looked for on the
            // Wayback Machine instead.
            let e = get(url, &[]).err().unwrap();
            assert!(e.to_string().contains(LOCAL_MARK) && refused(&e), "{url}: {e}");
            assert!(refused(&page_robots(url, true).err().unwrap()), "{url}");
        }
        for url in [
            "https://elgoose.net/x",
            "http://8.8.8.8/",
            "http://172.32.0.1/",
            "http://[2001:db8::1]/",
            "http://[2001:4860:4860::8888]/",
            "http://[64:ff9b::808:808]/",
            "http://[2002:808:808::]/",
            "http://198.20.0.1/",
            "http://192.0.2.1/",
        ] {
            assert!(!local_link(url), "{url}");
        }
    }

    /// The lookup the connection itself uses refuses local answers, so a
    /// name that looks up to a public address for [`local_link`] and a
    /// local one for the request (DNS rebinding) is still refused.
    #[test]
    fn the_connections_own_lookup_refuses_local_addresses() {
        use ureq::unversioned::resolver::Resolver;
        let config = crate::online::agent().config().clone();
        let resolve = |url: &str, config: &ureq::config::Config| {
            PublicOnly::default().resolve(&url.parse().unwrap(), config, Default::default())
        };
        for url in ["http://127.0.0.1:1/", "http://[64:ff9b::a00:1]/", "http://localhost:1/", "http://10.1.2.3/"] {
            let e = resolve(url, &config).err().unwrap_or_else(|| panic!("{url} was let through"));
            assert!(e.to_string().contains(LOCAL_MARK), "{url}: {e}");
        }
        assert!(resolve("http://8.8.8.8/", &config).is_ok());
        // The user's own proxy may be on the local network.
        let proxy = ureq::Proxy::new("http://10.0.0.2:3128").unwrap();
        let with_proxy = ureq::Agent::config_builder().proxy(Some(proxy)).build();
        assert!(resolve("http://10.0.0.2:3128", &with_proxy).is_ok());
        assert!(resolve("http://10.0.0.3:3128", &with_proxy).is_err());
        // And the agent [`get`] uses is built with it.
        let e = public_agent().get("http://127.0.0.1:1/").call().err().unwrap();
        assert!(e.to_string().contains(LOCAL_MARK), "{e}");
    }

    #[test]
    fn redirects_to_the_local_network_are_not_followed() {
        use std::io::{Read, Write};
        // The test's own server is let through; where it points is not.
        let api = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        allow_local(&api);
        let url = format!("http://{}/show", api.local_addr().unwrap());
        let server = std::thread::spawn(move || {
            let (mut c, _) = api.accept().unwrap();
            let mut buf = [0u8; 4096];
            let _ = c.read(&mut buf);
            let r = "HTTP/1.1 302 Found\r\nlocation: http://169.254.169.254/latest/meta-data/\r\n\
                     content-length: 0\r\nconnection: close\r\n\r\n";
            c.write_all(r.as_bytes()).unwrap();
        });
        let e = get(&url, &[]).err().unwrap();
        server.join().unwrap();
        assert!(e.to_string().contains("169.254.169.254 is on this computer or your local network"), "{e}");
    }

    #[test]
    fn redirect_targets() {
        assert_eq!(join("https://a.org/x/y.html", "/z").as_deref(), Some("https://a.org/z"));
        assert_eq!(join("https://a.org/x/y.html", "z.html").as_deref(), Some("https://a.org/x/z.html"));
        assert_eq!(join("https://a.org/x", "//b.org/q").as_deref(), Some("https://b.org/q"));
        assert_eq!(join("http://a.org/", "https://c.org/").as_deref(), Some("https://c.org/"));
    }

    #[test]
    fn bot_checks() {
        assert!(bot_check(403, Some("challenge"), None, ""));
        assert!(bot_check(202, None, Some("challenge"), ""));
        assert!(bot_check(503, None, None, "<html><head><title>Just a moment...</title>"));
        assert!(!bot_check(200, None, None, "<script src=\"/cdn-cgi/challenge-platform/scripts/x.js\">"));
        assert!(!bot_check(404, None, None, "Not found"));
    }

    #[test]
    fn robots_rules() {
        let r =
            "User-agent: *\nDisallow: /search\nDisallow: /api/\nAllow: /api/docs\n\nUser-agent: BadBot\nDisallow: /\n";
        assert!(robots_allows(r, "/setlists/1997.html"));
        assert!(!robots_allows(r, "/search?q=x"));
        assert!(!robots_allows(r, "/api/v2/x.json"));
        assert!(robots_allows(r, "/api/docs"));
        let ours = format!("User-agent: *\nDisallow: /\n\nUser-agent: {}\nAllow: /\n", USER_AGENT_PRODUCT);
        assert!(robots_allows(&ours, "/anything"));
        assert!(robots_allows("User-agent: *\nDisallow: /\n\nUser-agent: taperbench/1.0\nAllow: /\n", "/x"));
        // A group for part of our name isn't ours.
        assert!(robots_allows("User-agent: taper\nDisallow: /\n\nUser-agent: bench\nDisallow: /\n", "/x"));
        assert!(!robots_allows("User-agent: *\nDisallow: /*.php$\n", "/concerts/1985-12-05.php"));
        assert!(robots_allows("User-agent: *\nDisallow: /*.php$\n", "/concerts/1985-12-05.php?x=1"));
        // With `$`, the last piece ends the path, wherever it first appears.
        let d = |pat: &str, path: &str| !robots_allows(&format!("User-agent: *\nDisallow: {pat}\n"), path);
        for path in ["/axbxb", "/ab", "/axb"] {
            assert!(d("/a*b$", path), "{path}");
        }
        assert!(!d("/a*b$", "/axbx"));
        assert!(d("/*.php$", "/x.php") && d("/*.php$", "/a.php/b.php") && !d("/*.php$", "/x.php?y"));
        assert!(d("/x*$", "/x") && d("/x*$", "/xyz"));
        assert!(d("/a*b*c$", "/a1b2c3c") && !d("/a*b*c$", "/a1c2b"));
        assert!(d("/exact$", "/exact") && !d("/exact$", "/exact/more"));
        assert!(d("/setlists/*?print$", "/setlists/1?print=1?print") && !d("/setlists/*?print$", "/setlists/1?printx"));
        assert!(robots_allows("User-agent: *\nDisallow:\n", "/x"));
        assert!(robots_allows("", "/x"));
    }

    /// The matcher agrees with a plain backtracking one on every short
    /// pattern and path over a small alphabet.
    #[test]
    fn robots_patterns_match_like_backtracking() {
        fn naive(pat: &[u8], path: &[u8], anchored: bool) -> bool {
            match pat.split_first() {
                None => !anchored || path.is_empty(),
                Some((b'*', rest)) => (0..=path.len()).any(|i| naive(rest, &path[i..], anchored)),
                Some((c, rest)) => path.first() == Some(c) && naive(rest, &path[1..], anchored),
            }
        }
        let alpha = *b"ab/*";
        let words = |max: usize| {
            let mut all = vec![Vec::new()];
            let mut level = vec![Vec::new()];
            for _ in 0..max {
                level = level
                    .iter()
                    .flat_map(|w: &Vec<u8>| {
                        alpha.iter().map(move |c| {
                            let mut w = w.clone();
                            w.push(*c);
                            w
                        })
                    })
                    .collect();
                all.extend(level.clone());
            }
            all
        };
        let paths: Vec<String> = words(5)
            .into_iter()
            .filter(|w| !w.contains(&b'*'))
            .map(|w| format!("/{}", String::from_utf8(w).unwrap()))
            .collect();
        for pat in words(4) {
            let pat = format!("/{}", String::from_utf8(pat).unwrap());
            for anchored in [false, true] {
                let rule = if anchored { format!("{pat}$") } else { pat.clone() };
                let robots = format!("User-agent: *\nDisallow: {rule}\n");
                for path in &paths {
                    let want = naive(pat.as_bytes(), path.as_bytes(), anchored);
                    assert_eq!(!robots_allows(&robots, path), want, "{rule} on {path}");
                }
            }
        }
    }

    #[test]
    fn wayback_answer() {
        let j = r#"{"url":"setlists.net","archived_snapshots":{"closest":{"status":"200","available":true,
            "url":"http://web.archive.org/web/20200101000000/https://www.setlists.net/","timestamp":"20200101000000"}}}"#;
        assert_eq!(
            parse_wayback(j).as_deref(),
            Some("https://web.archive.org/web/20200101000000id_/https://www.setlists.net/")
        );
        assert_eq!(parse_wayback(r#"{"archived_snapshots":{}}"#), None);
        assert_eq!(parse_wayback("not json"), None);
    }
}
