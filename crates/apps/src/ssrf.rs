use auto_core::app_contract::AppError;
use reqwest::dns::{Addrs, Name, Resolve, Resolving};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::Arc;
use url::Url;

/// Checks whether an IP address falls into loopback, private, link-local,
/// cloud metadata, multicast, or unspecified ranges.
pub fn is_blocked_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => is_blocked_v4(v4),
        IpAddr::V6(v6) => {
            if let Some(v4) = v6.to_ipv4_mapped() {
                return is_blocked_v4(v4);
            }
            v6.to_ipv4().is_some()
                || v6.segments()[..2] == [0x64, 0xff9b]
                || v6.segments()[0] == 0x2002
                || v6.is_loopback()
                || v6.is_unspecified()
                || v6.is_multicast()
                || is_ula_v6(v6)
                || is_link_local_v6(v6)
        }
    }
}

fn is_blocked_v4(v4: Ipv4Addr) -> bool {
    let oct = v4.octets();
    v4.is_loopback()
        || oct[0] == 0 || oct[0] >= 240 || oct[..3] == [192,0,0]
        || v4.is_private()
        || v4.is_link_local()
        || v4.is_unspecified()
        || v4.is_broadcast()
        || v4.is_multicast()
        // 100.64.0.0/10 CGNAT / Tailscale
        || (oct[0] == 100 && (oct[1] & 0b1100_0000) == 64)
        // 192.0.0.0/24, 198.18.0.0/15
        || (oct[0] == 198 && (oct[1] == 18 || oct[1] == 19))
}

fn is_ula_v6(v6: Ipv6Addr) -> bool {
    (v6.segments()[0] & 0xfe00) == 0xfc00
}

fn is_link_local_v6(v6: Ipv6Addr) -> bool {
    (v6.segments()[0] & 0xffc0) == 0xfe80
}

pub fn is_allowlisted(host: &str, ip: Option<IpAddr>, allowlist: &[String]) -> bool {
    let h_lower = host.to_ascii_lowercase();
    for entry in allowlist {
        let e = entry.trim().to_ascii_lowercase();
        if e.is_empty() {
            continue;
        }
        if e == "*" {
            return true;
        }
        if h_lower == e {
            return true;
        }
        if let Some(ip_addr) = ip {
            if ip_addr.to_string() == e || cidr_contains(&e, ip_addr) {
                return true;
            }
        }
    }
    false
}

fn cidr_contains(entry: &str, ip: IpAddr) -> bool {
    let Some((net, bits)) = entry.split_once('/') else {
        return false;
    };
    let Ok(bits) = bits.parse::<u32>() else {
        return false;
    };
    match (net.parse::<IpAddr>(), ip) {
        (Ok(IpAddr::V4(net)), IpAddr::V4(addr)) => {
            (u32::from(net) ^ u32::from(addr)).leading_zeros() >= bits
        }
        (Ok(IpAddr::V6(net)), IpAddr::V6(addr)) => {
            (u128::from(net) ^ u128::from(addr)).leading_zeros() >= bits
        }
        _ => false,
    }
}

// reqwest's DNS callback receives only the hostname. Scope port-specific
// exceptions to this origin before constructing its resolver.
fn scoped(allowlist: &[String], url: &Url) -> Vec<String> {
    allowlist
        .iter()
        .filter_map(|entry| {
            let e = entry.trim();
            if e.parse::<IpAddr>().is_err() && !e.contains('/') {
                if let Some((host, port)) = e.rsplit_once(':') {
                    return (port.parse::<u16>().ok() == url.port_or_known_default())
                        .then(|| host.to_owned());
                }
            }
            Some(e.to_owned())
        })
        .collect()
}

/// Validate URL scheme, reject embedded userinfo credentials, and reject blocked literal IPs.
pub fn validate_url_static(raw_url: &str, allowlist: &[String]) -> Result<Url, AppError> {
    let url = Url::parse(raw_url).map_err(|_| AppError::Validation("invalid URL".into()))?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err(AppError::Validation(format!(
            "disallowed URL scheme '{}' (only http and https are allowed)",
            url.scheme()
        )));
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err(AppError::Validation(
            "URL credentials (user:pass@host) are disallowed; use Vault secrets in headers".into(),
        ));
    }
    let host = url
        .host_str()
        .ok_or_else(|| AppError::Validation("URL missing host".into()))?;
    if let Ok(ip) = host.trim_matches(['[', ']']).parse::<IpAddr>() {
        if is_blocked_ip(ip) && !is_allowlisted(host, Some(ip), &scoped(allowlist, &url)) {
            return Err(AppError::Validation(format!(
                "SSRF guard blocked private/loopback IP '{ip}'"
            )));
        }
    }
    Ok(url)
}

/// Custom `reqwest::dns::Resolve` implementation that resolves DNS once,
/// rejects any blocked private/loopback/metadata IPs (unless explicitly allowlisted),
/// and returns the validated `SocketAddr`s directly to `reqwest` so a second DNS
/// resolution (DNS rebinding) can never occur!
pub struct SsrfSafeResolver {
    allowlist: Arc<Vec<String>>,
}

impl SsrfSafeResolver {
    pub fn new(allowlist: Vec<String>) -> Self {
        Self {
            allowlist: Arc::new(allowlist),
        }
    }
}

impl Resolve for SsrfSafeResolver {
    fn resolve(&self, name: Name) -> Resolving {
        let allowlist = self.allowlist.clone();
        let host = name.as_str().to_string();
        Box::pin(async move {
            let addrs = tokio::net::lookup_host((host.as_str(), 0)).await?;
            checked_addresses(&host, &allowlist, addrs)
        })
    }
}

// Validate the entire answer before exposing even the first candidate to TCP.
fn checked_addresses(
    host: &str,
    allowlist: &[String],
    addrs: impl IntoIterator<Item = SocketAddr>,
) -> Result<Addrs, Box<dyn std::error::Error + Send + Sync>> {
    let mut safe: Vec<SocketAddr> = Vec::new();
    for addr in addrs {
        let ip = addr.ip();
        if is_blocked_ip(ip) && !is_allowlisted(host, Some(ip), allowlist) {
            return Err(Box::new(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                format!("SSRF guard blocked resolved IP {ip} for host '{host}'"),
            )) as Box<dyn std::error::Error + Send + Sync>);
        }
        safe.push(addr);
    }
    if safe.is_empty() {
        return Err(Box::new(std::io::Error::new(
            std::io::ErrorKind::NotFound,
            format!("DNS returned no addresses for '{host}'"),
        )) as Box<dyn std::error::Error + Send + Sync>);
    }
    let iter: Addrs = Box::new(safe.into_iter());
    Ok(iter)
}

pub fn build_ssrf_safe_client(
    allowlist: &[String],
    connect_timeout_ms: u64,
    total_timeout_ms: u64,
    max_redirects: usize,
) -> Result<reqwest::Client, AppError> {
    let allow_copy = allowlist.to_vec();
    let policy = reqwest::redirect::Policy::custom(move |attempt| {
        if attempt.previous().len() > max_redirects {
            return attempt.error("exceeded max redirect hops");
        }
        if attempt
            .previous()
            .iter()
            .any(|u| u.origin() != attempt.url().origin())
        {
            return attempt.error("cross-origin redirect refused");
        }
        if let Err(e) = validate_url_static(attempt.url().as_str(), &allow_copy) {
            return attempt.error(e.to_string());
        }
        attempt.follow()
    });

    reqwest::Client::builder()
        .no_proxy()
        .retry(reqwest::retry::never())
        .referer(false)
        .dns_resolver(Arc::new(SsrfSafeResolver::new(allowlist.to_vec())))
        .connect_timeout(std::time::Duration::from_millis(connect_timeout_ms))
        .timeout(std::time::Duration::from_millis(total_timeout_ms))
        .redirect(policy)
        .user_agent("AUTO-Engine/0.1")
        .build()
        .map_err(|e| AppError::Permanent {
            code: "http_client_init".into(),
            message: e.to_string(),
        })
}

pub(crate) fn client_for(
    url: &Url,
    allowlist: &[String],
    connect: u64,
    total: u64,
    hops: usize,
) -> Result<reqwest::Client, AppError> {
    build_ssrf_safe_client(&scoped(allowlist, url), connect, total, hops)
}

pub(crate) fn retry_after(headers: &reqwest::header::HeaderMap) -> Option<u64> {
    let raw = headers.get(reqwest::header::RETRY_AFTER)?.to_str().ok()?;
    if let Ok(s) = raw.parse::<u64>() {
        return Some(s.min(60) * 1000);
    }
    let date = chrono::DateTime::parse_from_rfc2822(raw).ok()?;
    Some((date.timestamp_millis() - chrono::Utc::now().timestamp_millis()).clamp(0, 60000) as u64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dns_pins_first_answer_and_rejects_mixed_or_rebound_answers() {
        let host = "provider.test";
        let public = "93.184.216.34:0".parse().unwrap();
        let pinned = checked_addresses(host, &[], [public]).unwrap();
        for ip in [
            "127.0.0.1:0",
            "169.254.169.254:0",
            "[::ffff:10.0.0.1]:0",
            "[fe80::1]:0",
        ] {
            let private = ip.parse().unwrap();
            assert!(checked_addresses(host, &[], [public, private]).is_err());
            assert!(checked_addresses(host, &[], [private]).is_err());
        }
        assert_eq!(pinned.collect::<Vec<_>>(), [public]);
    }
}
