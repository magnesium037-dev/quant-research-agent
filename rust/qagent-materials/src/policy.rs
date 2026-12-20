//! URL validation, public-IP policy, DNS resolution, and local-file authorization.
//!
//! None of the local-path helpers touch the filesystem or the network: authorization is
//! decided on string keys before `canonicalize`/`metadata`/`open` are called.

use crate::model::{MaterialError, ERR_BLOCKED_DNS, ERR_NOT_AUTHORIZED, ERR_ONLY_PUBLIC};
use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, ToSocketAddrs};
use std::path::PathBuf;
use url::{Host, Url};

/// Public-address policy. `allow_loopback` exists only for offline tests/fixtures;
/// production code uses [`IpPolicy::public_only`] via [`crate::Options::default`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IpPolicy {
    allow_loopback: bool,
}

impl IpPolicy {
    pub const fn public_only() -> Self {
        Self {
            allow_loopback: false,
        }
    }

    /// Test/offline-fixture policy: admits only loopback in addition to public addresses.
    /// Private, link-local, CGNAT, documentation, multicast and other reserved ranges stay blocked.
    pub const fn allow_loopback_for_tests() -> Self {
        Self {
            allow_loopback: true,
        }
    }

    pub fn allows(&self, ip: IpAddr) -> bool {
        if self.allow_loopback && is_loopback_like(ip) {
            return true;
        }
        self.is_public(ip)
    }

    /// Python 3.12.10 `ipaddress.ip_address(...).is_global`, tightened per ADR/research:
    /// additionally rejects multicast (`224.0.0.0/4`, `ff00::/8`), `192.88.99.0/24`,
    /// well-known NAT64 `64:ff9b::/96`, deprecated IPv4-compatible `::/96`, and site-local
    /// `fec0::/10`. See `PORT-NOTES.md` for the exact diff against Python.
    pub fn is_public(&self, ip: IpAddr) -> bool {
        match ip {
            IpAddr::V4(v4) => is_public_v4(v4),
            IpAddr::V6(v6) => is_public_v6(v6),
        }
    }
}

impl Default for IpPolicy {
    fn default() -> Self {
        Self::public_only()
    }
}

fn is_loopback_like(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => v4.is_loopback(),
        IpAddr::V6(v6) => {
            v6 == Ipv6Addr::LOCALHOST || v6.to_ipv4_mapped().is_some_and(|v4| v4.is_loopback())
        }
    }
}

fn in_v4(ip: Ipv4Addr, net: u32, prefix: u8) -> bool {
    let mask = if prefix == 0 {
        0
    } else {
        u32::MAX << (32 - u32::from(prefix))
    };
    u32::from(ip) & mask == net & mask
}

fn in_v6(ip: Ipv6Addr, net: u128, prefix: u8) -> bool {
    let mask = if prefix == 0 {
        0
    } else {
        u128::MAX << (128 - u32::from(prefix))
    };
    u128::from(ip) & mask == net & mask
}

// IPv4: Python 3.12.10 `is_global == not is_private and not in 100.64.0.0/10`,
// with 192.0.0.9 and 192.0.0.10 carved out of 192.0.0.0/24. Additions: 192.88.99.0/24
// and 224.0.0.0/4 (multicast), which Python 3.12.10 considered global.
const V4_BLOCKED: &[(u32, u8)] = &[
    (0x0000_0000, 8),  // 0.0.0.0/8
    (0x0a00_0000, 8),  // 10.0.0.0/8
    (0x6440_0000, 10), // 100.64.0.0/10 CGNAT
    (0x7f00_0000, 8),  // 127.0.0.0/8
    (0xa9fe_0000, 16), // 169.254.0.0/16
    (0xac10_0000, 12), // 172.16.0.0/12
    (0xc000_0000, 24), // 192.0.0.0/24 except .9/.10
    (0xc000_0200, 24), // 192.0.2.0/24
    (0xc058_6300, 24), // 192.88.99.0/24 (tightened)
    (0xc0a8_0000, 16), // 192.168.0.0/16
    (0xc612_0000, 15), // 198.18.0.0/15
    (0xc633_6400, 24), // 198.51.100.0/24
    (0xcb00_7100, 24), // 203.0.113.0/24
    (0xe000_0000, 4),  // 224.0.0.0/4 multicast (tightened)
    (0xf000_0000, 4),  // 240.0.0.0/4
];

fn is_public_v4(ip: Ipv4Addr) -> bool {
    // Python 3.12.10 private_networks exceptions.
    if ip == Ipv4Addr::new(192, 0, 0, 9) || ip == Ipv4Addr::new(192, 0, 0, 10) {
        return true;
    }
    !V4_BLOCKED
        .iter()
        .any(|&(net, prefix)| in_v4(ip, net, prefix))
}

// IPv6 non-mapped blocked ranges (Python private networks) + tightened ranges.
const V6_BLOCKED: &[(u128, u8)] = &[
    (0, 96),                                         // ::/96 (tightened; includes :: and ::1)
    (0x0064_ff9b_0000_0000_0000_0000_0000_0000, 96), // 64:ff9b::/96 NAT64 (tightened)
    (0x0064_ff9b_0001_0000_0000_0000_0000_0000, 48), // 64:ff9b:1::/48
    (0x0100_0000_0000_0000_0000_0000_0000_0000, 64), // 100::/64
    (0x2001_0000_0000_0000_0000_0000_0000_0000, 23), // 2001::/23
    (0x2001_0db8_0000_0000_0000_0000_0000_0000, 32), // 2001:db8::/32
    (0x2002_0000_0000_0000_0000_0000_0000_0000, 16), // 2002::/16
    (0x3fff_0000_0000_0000_0000_0000_0000_0000, 20), // 3fff::/20
    (0xfc00_0000_0000_0000_0000_0000_0000_0000, 7),  // fc00::/7
    (0xfe80_0000_0000_0000_0000_0000_0000_0000, 10), // fe80::/10
    (0xfec0_0000_0000_0000_0000_0000_0000_0000, 10), // fec0::/10 site-local (tightened)
    (0xff00_0000_0000_0000_0000_0000_0000_0000, 8),  // ff00::/8 multicast (tightened)
];

const V6_ALLOWED_EXCEPTIONS: &[(u128, u8)] = &[
    (0x2001_0001_0000_0000_0000_0000_0000_0001, 128), // 2001:1::1/128
    (0x2001_0001_0000_0000_0000_0000_0000_0002, 128), // 2001:1::2/128
    (0x2001_0003_0000_0000_0000_0000_0000_0000, 32),  // 2001:3::/32
    (0x2001_0004_0112_0000_0000_0000_0000_0000, 48),  // 2001:4:112::/48
    (0x2001_0020_0000_0000_0000_0000_0000_0000, 28),  // 2001:20::/28
    (0x2001_0030_0000_0000_0000_0000_0000_0000, 28),  // 2001:30::/28
];

fn is_public_v6(ip: Ipv6Addr) -> bool {
    if let Some(v4) = ip.to_ipv4_mapped() {
        return is_public_v4(v4);
    }
    if V6_ALLOWED_EXCEPTIONS
        .iter()
        .any(|&(net, prefix)| in_v6(ip, net, prefix))
    {
        return true;
    }
    if V6_BLOCKED
        .iter()
        .any(|&(net, prefix)| in_v6(ip, net, prefix))
    {
        return false;
    }
    true
}

/// URL structure validation shared by initial and redirect hops.
pub(crate) fn validate_http_url(raw: &str) -> Result<Url, MaterialError> {
    if raw.chars().any(|c| (c as u32) < 0x20) {
        return Err(MaterialError::value(ERR_ONLY_PUBLIC));
    }
    // Mirror `urlsplit`'s authority view before WHATWG parsing: require `scheme://` with a
    // non-empty authority and no backslash inside it. This catches cases like
    // `http:///nohost` (which `url` would rewrite to host `nohost`) and
    // `https://example.com\@127.0.0.1/` (which Python treats as credentials/127.0.0.1;
    // `url` would treat the backslash as a path separator and connect to example.com).
    let Some(colon) = raw.find(':') else {
        return Err(MaterialError::value(ERR_ONLY_PUBLIC));
    };
    if !raw[..colon].eq_ignore_ascii_case("http") && !raw[..colon].eq_ignore_ascii_case("https") {
        return Err(MaterialError::value(ERR_ONLY_PUBLIC));
    }
    let Some(after_scheme) = raw[colon + 1..].strip_prefix("//") else {
        return Err(MaterialError::value(ERR_ONLY_PUBLIC));
    };
    let authority_end = after_scheme
        .find(['/', '?', '#'])
        .unwrap_or(after_scheme.len());
    let authority = &after_scheme[..authority_end];
    if authority.is_empty() || authority.contains('\\') {
        return Err(MaterialError::value(ERR_ONLY_PUBLIC));
    }
    let url = Url::parse(raw).map_err(|_| MaterialError::value(ERR_ONLY_PUBLIC))?;
    if !matches!(url.scheme(), "http" | "https")
        || url.host().is_none()
        || !url.username().is_empty()
        || url.password().is_some_and(|p| !p.is_empty())
    {
        return Err(MaterialError::value(ERR_ONLY_PUBLIC));
    }
    Ok(url)
}

/// A single validated hop: the parsed URL, the one address to connect to, and the
/// domain to override in reqwest (so no second DNS lookup can happen).
#[derive(Debug, Clone)]
pub(crate) struct ResolvedHop {
    pub url: Url,
    pub address: SocketAddr,
    pub override_host: Option<String>,
}

/// Resolve one hop: validate structure, resolve system DNS (or injected test resolver),
/// require every returned address to pass the policy, and pin to the first address
/// (matching Python `addresses[0]`).
pub(crate) fn resolve_hop(
    raw: &str,
    policy: &IpPolicy,
    resolver: &dyn Resolver,
) -> Result<ResolvedHop, MaterialError> {
    let url = validate_http_url(raw)?;
    let port = url
        .port_or_known_default()
        .unwrap_or(if url.scheme() == "https" { 443 } else { 80 });
    let (address, override_host) = match url.host() {
        Some(Host::Ipv4(v4)) => {
            let ip = IpAddr::V4(v4);
            if !policy.allows(ip) {
                return Err(MaterialError::value(ERR_BLOCKED_DNS));
            }
            (SocketAddr::new(ip, port), None)
        }
        Some(Host::Ipv6(v6)) => {
            let ip = IpAddr::V6(v6);
            if !policy.allows(ip) {
                return Err(MaterialError::value(ERR_BLOCKED_DNS));
            }
            (SocketAddr::new(ip, port), None)
        }
        Some(Host::Domain(domain)) => {
            let addrs = resolver.resolve(domain, port)?;
            if addrs.is_empty() || addrs.iter().any(|ip| !policy.allows(*ip)) {
                return Err(MaterialError::value(ERR_BLOCKED_DNS));
            }
            // First resolved address, matching Python `addresses[0]`.
            let ip = addrs[0];
            (SocketAddr::new(ip, port), Some(domain.to_owned()))
        }
        None => return Err(MaterialError::value(ERR_ONLY_PUBLIC)),
    };
    Ok(ResolvedHop {
        url,
        address,
        override_host,
    })
}

/// DNS resolution abstraction. The production implementation uses the system resolver
/// (`ToSocketAddrs`, i.e. `getaddrinfo`) so hosts/NSS semantics stay close to Python.
pub trait Resolver: Send + Sync {
    fn resolve(&self, host: &str, port: u16) -> Result<Vec<IpAddr>, MaterialError>;
}

/// System `getaddrinfo`; failures map to `"gaierror"` as the old worker did.
#[derive(Debug, Default)]
pub struct SystemResolver;

impl Resolver for SystemResolver {
    fn resolve(&self, host: &str, port: u16) -> Result<Vec<IpAddr>, MaterialError> {
        let addrs: Vec<SocketAddr> = (host, port)
            .to_socket_addrs()
            .map_err(|_| MaterialError::value("gaierror"))?
            .collect();
        Ok(addrs.into_iter().map(|a| a.ip()).collect())
    }
}

/// Deterministic resolver for offline tests and the differential driver.
/// Missing hosts behave like a DNS failure (`"gaierror"`); an explicit empty list
/// exercises the "no addresses" blocked path.
#[derive(Debug, Clone, Default)]
pub struct StaticResolver {
    map: HashMap<String, Vec<IpAddr>>,
}

impl StaticResolver {
    pub fn new(entries: impl IntoIterator<Item = (String, Vec<IpAddr>)>) -> Self {
        let mut map = HashMap::new();
        for (host, addrs) in entries {
            map.insert(host.to_ascii_lowercase(), addrs);
        }
        Self { map }
    }
}

impl Resolver for StaticResolver {
    fn resolve(&self, host: &str, _port: u16) -> Result<Vec<IpAddr>, MaterialError> {
        match self.map.get(&host.to_ascii_lowercase()) {
            Some(addrs) => Ok(addrs.clone()),
            None => Err(MaterialError::value("gaierror")),
        }
    }
}

/// Minimal Python `urllib.parse.urlsplit` equivalent for `_parse` metadata:
/// title, suffix and hostname are derived from the *string* the old parser saw,
/// not from WHATWG-normalized `Url` fields.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SplitUrl {
    pub scheme: String,
    pub host: String,
    pub path: String,
}

pub(crate) fn split_url(input: &str) -> SplitUrl {
    let bytes = input.as_bytes();
    let mut scheme_end = None;
    if !bytes.is_empty() && bytes[0].is_ascii_alphabetic() {
        let mut i = 1;
        while i < bytes.len() {
            let b = bytes[i];
            if b == b':' {
                scheme_end = Some(i);
                break;
            }
            if b.is_ascii_alphanumeric() || b == b'+' || b == b'-' || b == b'.' {
                i += 1;
            } else {
                break;
            }
        }
    }
    let (scheme, mut rest) = match scheme_end {
        Some(i) => (input[..i].to_ascii_lowercase(), &input[i + 1..]),
        None => (String::new(), input),
    };
    let mut netloc = "";
    if let Some(stripped) = rest.strip_prefix("//") {
        let end = stripped.find(['/', '?', '#']).unwrap_or(stripped.len());
        netloc = &stripped[..end];
        rest = &stripped[end..];
    }
    let path_end = rest.find(['?', '#']).unwrap_or(rest.len());
    let path = &rest[..path_end];
    let host = {
        let hostport = match netloc.rfind('@') {
            Some(i) => &netloc[i + 1..],
            None => netloc,
        };
        if let Some(bracketed) = hostport.strip_prefix('[') {
            bracketed
                .split(']')
                .next()
                .unwrap_or("")
                .to_ascii_lowercase()
        } else {
            hostport
                .split(':')
                .next()
                .unwrap_or("")
                .to_ascii_lowercase()
        }
    };
    SplitUrl {
        scheme,
        host,
        path: path.to_owned(),
    }
}

/// Python `Path(path).name` and `.suffix.lower()` for a URL path / local path string.
pub(crate) fn path_name_and_suffix(path: &str) -> (String, String) {
    #[cfg(windows)]
    let is_sep = |c: char| c == '/' || c == '\\';
    #[cfg(not(windows))]
    let is_sep = |c: char| c == '/';

    let trimmed = path.trim_end_matches(is_sep);
    if trimmed.is_empty() {
        return (String::new(), String::new());
    }
    let name = trimmed.rsplit(is_sep).next().unwrap_or("").to_owned();
    if name == "." {
        return (String::new(), String::new());
    }
    let suffix = match name.rfind('.') {
        Some(i) if i > 0 && i + 1 < name.len() => name[i..].to_lowercase(),
        _ => String::new(),
    };
    (name, suffix)
}

/// `ntpath.expanduser` / `posixpath.expanduser` subset: only `~` and `~user` are expanded;
/// environment variables are never expanded.
pub(crate) fn expand_user(path: &str) -> String {
    if !path.starts_with('~') {
        return path.to_owned();
    }
    #[cfg(windows)]
    {
        let bytes = path.as_bytes();
        let mut i = 1;
        while i < bytes.len() && bytes[i] != b'/' && bytes[i] != b'\\' {
            i += 1;
        }
        let Some(userhome_os) = std::env::var_os("USERPROFILE") else {
            if std::env::var_os("HOMEPATH").is_none() {
                return path.to_owned();
            }
            let homepath = std::env::var_os("HOMEPATH").unwrap_or_default();
            let drive = std::env::var_os("HOMEDRIVE").unwrap_or_default();
            let mut joined = drive.to_string_lossy().into_owned();
            joined.push_str(&homepath.to_string_lossy());
            return expand_with_home(path, i, &joined);
        };
        let userhome = userhome_os.to_string_lossy().into_owned();
        expand_with_home(path, i, &userhome)
    }
    #[cfg(not(windows))]
    {
        if path == "~" || path.starts_with("~/") {
            if let Some(home) = std::env::var_os("HOME") {
                let mut out = home.to_string_lossy().into_owned();
                out.push_str(&path[1..]);
                return out;
            }
        }
        path.to_owned()
    }
}

#[cfg(windows)]
fn expand_with_home(path: &str, tilde_end: usize, userhome: &str) -> String {
    if tilde_end == 1 {
        let mut out = userhome.to_owned();
        out.push_str(&path[1..]);
        return out;
    }
    let target_user = &path[1..tilde_end];
    let current_user = std::env::var("USERNAME").unwrap_or_default();
    let mut home = userhome.to_owned();
    if target_user != current_user {
        let base = nt_basename(&home);
        if current_user != base {
            return path.to_owned();
        }
        let dir = nt_dirname(&home);
        home = dir.to_owned();
        if !home.is_empty() && !home.ends_with('\\') && !home.ends_with('/') {
            home.push('\\');
        }
        home.push_str(target_user);
    }
    let mut out = home;
    out.push_str(&path[tilde_end..]);
    out
}

#[cfg(windows)]
fn nt_dirname(path: &str) -> &str {
    let trimmed = path.trim_end_matches(['/', '\\']);
    match trimmed.rfind(['/', '\\']) {
        Some(0) => &trimmed[..1],
        Some(i) => &trimmed[..i],
        None => "",
    }
}

#[cfg(windows)]
fn nt_basename(path: &str) -> &str {
    let trimmed = path.trim_end_matches(['/', '\\']);
    trimmed.rsplit(['/', '\\']).next().unwrap_or("")
}

/// Platform path key implementing `PureWindowsPath`/`PurePosixPath` equality
/// (case-insensitive on Windows, `.`/separator normalization, `..` preserved).
pub(crate) fn path_key(path: &str) -> String {
    #[cfg(windows)]
    {
        let p = path.replace('/', "\\");
        let (drv, mut root, rel) = split_root_windows(&p);
        if root.is_empty() && drv.starts_with('\\') && !drv.ends_with('\\') {
            let parts: Vec<&str> = drv.split('\\').collect();
            if (parts.len() == 4 && !matches!(parts[2], "?" | ".")) || parts.len() == 6 {
                root = "\\".to_owned();
            }
        }
        let parsed: Vec<&str> = rel
            .split('\\')
            .filter(|part| !part.is_empty() && *part != ".")
            .collect();
        let mut out = String::new();
        out.push_str(&drv);
        out.push_str(&root);
        out.push_str(&parsed.join("\\"));
        if out.is_empty() {
            out.push('.');
        }
        out.to_lowercase()
    }
    #[cfg(not(windows))]
    {
        let parsed: Vec<&str> = path
            .split('/')
            .filter(|part| !part.is_empty() && *part != ".")
            .collect();
        let mut out = if path.starts_with('/') {
            "/".to_owned()
        } else {
            String::new()
        };
        out.push_str(&parsed.join("/"));
        if out.is_empty() {
            out.push('.');
        }
        out
    }
}

#[cfg(windows)]
fn split_root_windows(p: &str) -> (String, String, String) {
    if let Some(after_sep) = p.strip_prefix('\\') {
        if p.starts_with("\\\\") {
            let start = if p.len() >= 8 && p[..8].eq_ignore_ascii_case("\\\\?\\UNC\\") {
                8
            } else {
                2
            };
            let Some(index) = p[start..].find('\\').map(|i| i + start) else {
                return (p.to_owned(), String::new(), String::new());
            };
            let Some(index2) = p[index + 1..].find('\\').map(|i| i + index + 1) else {
                return (p.to_owned(), String::new(), String::new());
            };
            return (
                p[..index2].to_owned(),
                p[index2..index2 + 1].to_owned(),
                p[index2 + 1..].to_owned(),
            );
        }
        return (String::new(), "\\".to_owned(), after_sep.to_owned());
    }
    if p.len() >= 2 && p.as_bytes()[1] == b':' {
        if p.len() >= 3 && p.as_bytes()[2] == b'\\' {
            return (p[..2].to_owned(), "\\".to_owned(), p[3..].to_owned());
        }
        return (p[..2].to_owned(), String::new(), p[2..].to_owned());
    }
    (String::new(), String::new(), p.to_owned())
}

/// Check `location` against the caller's `allowed_files` *before* any filesystem access,
/// mirroring Python's `Path(location).expanduser() in {Path(p).expanduser() ...}`.
/// Returns the expanded path string (still unresolved).
pub(crate) fn authorize_local(
    location: &str,
    allowed_files: &[PathBuf],
) -> Result<String, MaterialError> {
    let expanded = expand_user(location);
    let key = path_key(&expanded);
    for allowed in allowed_files {
        let raw = allowed.to_string_lossy();
        let allowed_expanded = expand_user(&raw);
        if path_key(&allowed_expanded) == key {
            return Ok(expanded);
        }
    }
    Err(MaterialError::value(ERR_NOT_AUTHORIZED))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::str::FromStr;

    fn ip(s: &str) -> IpAddr {
        IpAddr::from_str(s).unwrap()
    }

    #[test]
    fn python_ip_table_vectors() {
        let policy = IpPolicy::public_only();
        for addr in [
            "0.0.0.0",
            "10.0.0.1",
            "100.64.0.1",
            "127.0.0.1",
            "169.254.169.254",
            "172.16.0.1",
            "192.0.2.1",
            "192.168.1.1",
            "198.18.0.1",
            "198.51.100.1",
            "203.0.113.1",
            "240.0.0.1",
            "255.255.255.255",
            "::",
            "::1",
            "fc00::1",
            "fe80::1",
            "2001:db8::1",
            "2001::1",
            "2002::1",
            "64:ff9b:1::1",
            "3fff::1",
            "::ffff:127.0.0.1",
            "::ffff:10.0.0.1",
        ] {
            assert!(!policy.is_public(ip(addr)), "{addr} should be blocked");
        }
        for addr in [
            "8.8.8.8",
            "192.0.0.9",
            "192.0.0.10",
            "::ffff:8.8.8.8",
            "2001:20::1",
            "2001:4860:4860::8888",
            "2606:4700:4700::1111",
        ] {
            assert!(policy.is_public(ip(addr)), "{addr} should be public");
        }
        // Deliberate tightening relative to Python 3.12.10:
        for addr in [
            "224.0.0.1",
            "239.255.255.255",
            "192.88.99.1",
            "ff02::1",
            "fec0::1",
            "::7f00:1",
            "64:ff9b::1",
            "64:ff9b::10.0.0.1",
        ] {
            assert!(
                !policy.is_public(ip(addr)),
                "{addr} should be tightened to blocked"
            );
        }
    }

    #[test]
    fn loopback_test_policy_only_admits_loopback() {
        let policy = IpPolicy::allow_loopback_for_tests();
        assert!(policy.allows(ip("127.0.0.1")));
        assert!(policy.allows(ip("127.0.0.2")));
        assert!(policy.allows(ip("::1")));
        assert!(policy.allows(ip("::ffff:127.0.0.1")));
        assert!(policy.allows(ip("8.8.8.8")));
        assert!(!policy.allows(ip("10.0.0.1")));
        assert!(!policy.allows(ip("169.254.169.254")));
        assert!(!policy.allows(ip("224.0.0.1")));
    }

    #[test]
    fn url_structure_rules() {
        let only = Err(MaterialError::value(ERR_ONLY_PUBLIC));
        for bad in [
            "file:///etc/passwd",
            "https://user:password@example.com",
            "https://user@example.com/",
            "http://example.com/\nattack",
            "http://example.com/\x00",
            "ftp://example.com/x",
            "http:///nohost",
        ] {
            assert_eq!(validate_http_url(bad), only, "{bad}");
        }
        assert!(validate_http_url("https://example.com/document").is_ok());
        assert!(validate_http_url("http://example.com:8080/x?q=1").is_ok());
    }

    #[test]
    fn split_url_matches_python_metadata() {
        let s = split_url("https://xueqiu.com/a");
        assert_eq!(
            (s.scheme.as_str(), s.host.as_str(), s.path.as_str()),
            ("https", "xueqiu.com", "/a")
        );
        let s = split_url("https://example.com");
        assert_eq!((s.host.as_str(), s.path.as_str()), ("example.com", ""));
        let s = split_url(r"C:\Research\report.pdf");
        assert_eq!(
            (s.scheme.as_str(), s.host.as_str(), s.path.as_str()),
            ("c", "", r"\Research\report.pdf")
        );
        let s = split_url("//xueqiu.com/a.md");
        assert_eq!((s.host.as_str(), s.path.as_str()), ("xueqiu.com", "/a.md"));
        let s = split_url("https://[::1]:8443/a");
        assert_eq!((s.host.as_str(), s.path.as_str()), ("::1", "/a"));
    }

    #[test]
    fn path_keys_match_pure_windows_path_equality() {
        assert_eq!(path_key(r"C:/A/sample.md"), path_key(r"c:\a\SAMPLE.md"));
        assert_eq!(path_key(r"C:/A/./sample.md"), path_key(r"C:/A/sample.md"));
        assert_eq!(path_key(r"C:/A//sample.md/"), path_key(r"C:/A/sample.md"));
        assert_ne!(path_key(r"C:/A/../sample.md"), path_key(r"C:/sample.md"));
        assert_eq!(
            path_key(r"\\server\share\x.md"),
            path_key("//SERVER/Share/X.MD")
        );
        assert_eq!(path_key(r"\\?\C:\A\x.md"), path_key(r"\\?\c:\a\X.md"));
        assert_ne!(path_key(r"\\?\C:\A\x.md"), path_key(r"C:\A\x.md"));
        assert_eq!(path_key(r"C:/Ä/X.md"), path_key(r"c:/ä/x.md"));
        assert_eq!(path_key("a.md"), path_key("A.MD"));
        assert_ne!(path_key("a.md"), path_key("b.md"));
    }

    #[test]
    fn name_and_suffix() {
        assert_eq!(
            path_name_and_suffix("/a/b.md"),
            ("b.md".into(), ".md".into())
        );
        assert_eq!(path_name_and_suffix("/a/b/"), ("b".into(), "".into()));
        assert_eq!(
            path_name_and_suffix("/a/b.MD"),
            ("b.MD".into(), ".md".into())
        );
        assert_eq!(path_name_and_suffix("/a/.md"), (".md".into(), "".into()));
        assert_eq!(path_name_and_suffix("/a/b."), ("b.".into(), "".into()));
        assert_eq!(path_name_and_suffix("/"), ("".into(), "".into()));
    }

    #[test]
    fn authorization_never_touches_filesystem() {
        let err = authorize_local(r"\\untrusted-host\share\report.pdf", &[]).unwrap_err();
        assert_eq!(err.message(), ERR_NOT_AUTHORIZED);
        let allowed = vec![PathBuf::from(r"C:\Research\report.pdf")];
        assert!(authorize_local(r"c:/research/REPORT.PDF", &allowed).is_ok());
        assert!(authorize_local(r"C:\Research\other.pdf", &allowed).is_err());
    }

    #[test]
    fn static_resolver_is_deterministic() {
        let r = StaticResolver::new([("example.test".to_owned(), vec![ip("8.8.8.8")])]);
        assert_eq!(r.resolve("EXAMPLE.TEST", 80).unwrap(), vec![ip("8.8.8.8")]);
        assert_eq!(
            r.resolve("missing.test", 80).unwrap_err().message(),
            "gaierror"
        );
    }

    #[test]
    fn resolve_hop_blocks_mixed_dns_and_ip_literals() {
        let policy = IpPolicy::public_only();
        let resolver = StaticResolver::new([
            (
                "mixed.test".to_owned(),
                vec![ip("8.8.8.8"), ip("127.0.0.1")],
            ),
            ("ok.test".to_owned(), vec![ip("8.8.8.8")]),
            ("empty.test".to_owned(), vec![]),
        ]);
        assert_eq!(
            resolve_hop("https://mixed.test/x", &policy, &resolver)
                .unwrap_err()
                .message(),
            ERR_BLOCKED_DNS
        );
        assert_eq!(
            resolve_hop("https://empty.test/x", &policy, &resolver)
                .unwrap_err()
                .message(),
            ERR_BLOCKED_DNS
        );
        let hop = resolve_hop("https://ok.test/x", &policy, &resolver).unwrap();
        assert_eq!(hop.address, "8.8.8.8:443".parse().unwrap());
        assert_eq!(hop.override_host.as_deref(), Some("ok.test"));
        for literal in [
            "http://127.0.0.1/x",
            "http://10.1.2.3/x",
            "http://169.254.169.254/x",
            "http://[::1]/x",
            "http://[::ffff:127.0.0.1]/x",
        ] {
            assert_eq!(
                resolve_hop(literal, &policy, &resolver)
                    .unwrap_err()
                    .message(),
                ERR_BLOCKED_DNS,
                "{literal}"
            );
        }
        let test_policy = IpPolicy::allow_loopback_for_tests();
        let hop = resolve_hop("http://127.0.0.1:8080/x", &test_policy, &resolver).unwrap();
        assert_eq!(hop.address, "127.0.0.1:8080".parse().unwrap());
    }
}
