//! One-click unsubscribe (RFC 8058): a single POST of
//! `List-Unsubscribe=One-Click` to the https URL of the `List-Unsubscribe`
//! header, when the mail also has `List-Unsubscribe-Post`. No browser, no
//! page to read: the server is expected to unsubscribe the address at once.
//!
//! The request is deliberately plain: no cookie, no credential, the same
//! anonymous user agent for everyone, a time limit, only https (RFC 8058
//! requires it), and only public hosts (an untrusted mail header must not
//! trigger a POST against localhost or a private network, directly or
//! through a redirect). Only `307`/`308` redirects that preserve the POST
//! method and body are followed; `301`/`302`/`303` would turn the POST into
//! a GET without the one-click body and are reported as a status error so
//! the caller can fall back to the browser.

use std::net::{IpAddr, ToSocketAddrs};
use std::time::{Duration, Instant};

use ureq::http::Uri;

/// Why a one-click unsubscribe failed. In English like the rest of `nm-proto`.
#[derive(Debug, thiserror::Error)]
pub enum UnsubscribeError {
    #[error("the unsubscribe server answered HTTP {0}")]
    Status(u16),
    #[error("unsubscribe request failed: {0}")]
    Http(String),
}

/// How long the whole request may take, redirections included.
const TIMEOUT: Duration = Duration::from_secs(15);
const MAX_REDIRECTS: usize = 5;

/// Sends the one-click unsubscribe request to `url`. Only HTTPS URLs on
/// globally routable hosts are accepted. Blocking: call it off the async
/// runtime.
///
/// Rust note: `Result<(), E>` returns nothing on success (`()`, the "unit"
/// type), only an error on failure.
pub fn one_click(url: &str) -> Result<(), UnsubscribeError> {
    one_click_inner(url, true, true)
}

fn one_click_inner(url: &str, https_only: bool, public_only: bool) -> Result<(), UnsubscribeError> {
    let deadline = Instant::now() + TIMEOUT;
    let mut current = url.to_string();
    for hop in 0..=MAX_REDIRECTS {
        let uri = validate_target(&current, https_only, public_only)?;
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err(UnsubscribeError::Http("timed out".into()));
        }
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .timeout_global(Some(remaining))
            .https_only(https_only)
            .max_redirects(0)
            .user_agent("NiceMailer")
            // A 4xx or 5xx answer is a result to report, not a transport error.
            .http_status_as_error(false)
            .build()
            .into();
        let response = agent
            .post(&current)
            .header("Content-Type", "application/x-www-form-urlencoded")
            .send("List-Unsubscribe=One-Click")
            .map_err(|e| UnsubscribeError::Http(e.to_string()))?;
        let status = response.status().as_u16();
        // 2xx: done (200, 202 Accepted, 204 No Content).
        if (200..300).contains(&status) {
            return Ok(());
        }
        // Only 307/308 preserve POST and the `List-Unsubscribe=One-Click`
        // body; 301/302/303 turn POST into GET and would silently return
        // 200 on a landing page without unsubscribing.
        if matches!(status, 307 | 308) {
            if hop == MAX_REDIRECTS {
                return Err(UnsubscribeError::Http("too many redirects".into()));
            }
            let Some(loc) = response.headers().get("location").and_then(|v| v.to_str().ok()) else {
                return Err(UnsubscribeError::Status(status));
            };
            current = resolve_redirect(&uri, loc)?;
            continue;
        }
        return Err(UnsubscribeError::Status(status));
    }
    Err(UnsubscribeError::Http("too many redirects".into()))
}

/// Checks the URL scheme, host name, and (when `public_only`) that it does
/// not point at loopback or a private network.
fn validate_target(url: &str, https_only: bool, public_only: bool) -> Result<Uri, UnsubscribeError> {
    let uri: Uri = url.parse().map_err(|e| UnsubscribeError::Http(format!("invalid URL: {e}")))?;
    let scheme = uri.scheme_str().ok_or_else(|| UnsubscribeError::Http("missing URL scheme".into()))?;
    if https_only {
        if !scheme.eq_ignore_ascii_case("https") {
            return Err(UnsubscribeError::Http(format!("refusing non-HTTPS scheme: {scheme}")));
        }
    } else if !scheme.eq_ignore_ascii_case("https") && !scheme.eq_ignore_ascii_case("http") {
        return Err(UnsubscribeError::Http(format!("unsupported scheme: {scheme}")));
    }
    let host = uri.host().ok_or_else(|| UnsubscribeError::Http("missing host".into()))?;
    let port = uri.port_u16().unwrap_or(if scheme.eq_ignore_ascii_case("https") { 443 } else { 80 });
    if public_only {
        check_public_host(host, port)?;
    }
    Ok(uri)
}

fn check_public_host(host: &str, port: u16) -> Result<(), UnsubscribeError> {
    let bare = host.trim_matches(['[', ']']);
    if is_local_hostname(bare) {
        return Err(UnsubscribeError::Http(format!("refusing local host: {host}")));
    }
    if let Ok(ip) = bare.parse::<IpAddr>() {
        if !is_public_ip(ip) {
            return Err(UnsubscribeError::Http(format!("refusing non-public address: {ip}")));
        }
        return Ok(());
    }
    let addrs = (bare, port).to_socket_addrs().map_err(|e| UnsubscribeError::Http(format!("cannot resolve {host}: {e}")))?;
    let mut saw_any = false;
    for addr in addrs {
        saw_any = true;
        if !is_public_ip(addr.ip()) {
            return Err(UnsubscribeError::Http(format!("refusing non-public address for {host}: {}", addr.ip())));
        }
    }
    if !saw_any {
        return Err(UnsubscribeError::Http(format!("no address found for {host}")));
    }
    Ok(())
}

fn is_local_hostname(host: &str) -> bool {
    let h = host.trim_end_matches('.').to_ascii_lowercase();
    h == "localhost" || h.ends_with(".localhost") || h.ends_with(".local") || h.ends_with(".internal")
}

fn is_public_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            let [a, b, _, _] = v4.octets();
            !v4.is_private()
                && !v4.is_loopback()
                && !v4.is_link_local()
                && !v4.is_broadcast()
                && !v4.is_documentation()
                && !v4.is_unspecified()
                && !v4.is_multicast()
                // Shared address space / CGNAT (RFC 6598, 100.64.0.0/10)
                && !(a == 100 && (64..=127).contains(&b))
                // Benchmarking (RFC 2544, 198.18.0.0/15) & reserved (240.0.0.0/4)
                && !(a == 198 && (18..=19).contains(&b))
                && a < 240
        }
        IpAddr::V6(v6) => {
            if let Some(v4) = v6.to_ipv4_mapped() {
                return is_public_ip(IpAddr::V4(v4));
            }
            let seg0 = v6.segments()[0];
            !v6.is_loopback()
                && !v6.is_unspecified()
                && !v6.is_multicast()
                // Unique local (fc00::/7) and link-local unicast (fe80::/10)
                && (seg0 & 0xfe00) != 0xfc00
                && (seg0 & 0xffc0) != 0xfe80
        }
    }
}

/// Resolves a `Location` header (absolute or path-relative) against `base`.
fn resolve_redirect(base: &Uri, location: &str) -> Result<String, UnsubscribeError> {
    let loc = location.trim();
    if loc.contains("://") {
        return Ok(loc.to_string());
    }
    let scheme = base.scheme_str().ok_or_else(|| UnsubscribeError::Http("missing scheme".into()))?;
    let authority = base.authority().ok_or_else(|| UnsubscribeError::Http("missing authority".into()))?;
    if let Some(rest) = loc.strip_prefix("//") {
        return Ok(format!("{scheme}://{rest}"));
    }
    if loc.starts_with('/') {
        return Ok(format!("{scheme}://{authority}{loc}"));
    }
    let base_path = base.path();
    let dir = match base_path.rfind('/') {
        Some(i) => &base_path[..=i],
        None => "/",
    };
    Ok(format!("{scheme}://{authority}{dir}{loc}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::TcpListener;
    use std::sync::mpsc;

    /// A one-request HTTP server on localhost answering `status` and optional
    /// extra headers; sends back the request line, headers and body received.
    fn server_with(status: u16, extra_headers: &str) -> (String, mpsc::Receiver<(String, String)>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/u?id=7", listener.local_addr().unwrap());
        let extra = extra_headers.to_string();
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut head = String::new();
            let mut length = 0;
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    length = v.trim().parse().unwrap();
                }
                if line == "\r\n" || line.is_empty() {
                    break;
                }
                head.push_str(&line);
            }
            let mut body = vec![0; length];
            reader.read_exact(&mut body).unwrap();
            let mut stream = stream;
            write!(stream, "HTTP/1.1 {status} X\r\n{extra}Content-Length: 0\r\nConnection: close\r\n\r\n").unwrap();
            tx.send((head, String::from_utf8(body).unwrap())).unwrap();
        });
        (url, rx)
    }

    fn server(status: u16) -> (String, mpsc::Receiver<(String, String)>) {
        server_with(status, "")
    }

    #[test]
    fn posts_the_one_click_body_without_credentials() {
        let (url, rx) = server(200);
        one_click_inner(&url, false, false).unwrap();
        let (head, body) = rx.recv().unwrap();
        assert!(head.starts_with("POST /u?id=7 HTTP/1.1"), "{head}");
        let lower = head.to_ascii_lowercase();
        assert!(lower.contains("content-type: application/x-www-form-urlencoded"));
        assert!(lower.contains("user-agent: nicemailer"));
        assert!(!lower.contains("cookie") && !lower.contains("authorization"));
        assert_eq!(body, "List-Unsubscribe=One-Click");
    }

    #[test]
    fn an_error_status_is_reported() {
        let (url, _rx) = server(404);
        assert!(matches!(one_click_inner(&url, false, false), Err(UnsubscribeError::Status(404))));
        let (url, _rx) = server(202);
        assert!(one_click_inner(&url, false, false).is_ok());
    }

    #[test]
    fn redirects_follow_only_307_and_308_with_post() {
        let (dst_url, dst_rx) = server(200);
        let (src_url, _src_rx) = server_with(307, &format!("Location: {dst_url}\r\n"));
        one_click_inner(&src_url, false, false).unwrap();
        let (head, body) = dst_rx.recv().unwrap();
        assert!(head.starts_with("POST /u?id=7 HTTP/1.1"), "{head}");
        assert_eq!(body, "List-Unsubscribe=One-Click");

        // 302 would drop POST + body: refused as a status error so the
        // caller opens the URL in the browser instead.
        let (src_url, _src_rx) = server_with(302, "Location: https://example.com/done\r\n");
        assert!(matches!(one_click_inner(&src_url, false, false), Err(UnsubscribeError::Status(302))));
    }

    #[test]
    fn plain_http_and_private_targets_are_refused() {
        // Refused before any connection is made.
        assert!(matches!(one_click("http://93.184.216.34/u"), Err(UnsubscribeError::Http(_))));
        assert!(matches!(one_click("not a url"), Err(UnsubscribeError::Http(_))));
        for private in [
            "https://localhost/u",
            "https://sub.localhost/u",
            "https://printer.local/u",
            "https://127.0.0.1/u",
            "https://[::1]/u",
            "https://10.0.0.1/u",
            "https://192.168.1.1/u",
            "https://172.16.0.1/u",
            "https://169.254.169.254/latest/meta-data",
            "https://100.64.0.1/u",
            "https://[fc00::1]/u",
            "https://[fe80::1]/u",
            "https://[::ffff:127.0.0.1]/u",
        ] {
            assert!(matches!(one_click(private), Err(UnsubscribeError::Http(_))), "{private}");
        }
        assert!(is_public_ip("93.184.216.34".parse().unwrap()));
        assert!(is_public_ip("2606:2800:220:1:248:1893:25c8:1946".parse().unwrap()));
    }
}
