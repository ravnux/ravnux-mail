//! The few requests that go over HTTPS. No redirects, no cookies.

use crate::{net, Res};
use std::io::{Read, Write};

/// Fetches a page. Returns the status and the content.
pub fn get(host: &str, path: &str, max: u64) -> Res<(u16, Vec<u8>)> {
    talk(host, path, None, max)
}

/// Sends a filled-in form.
pub fn post(host: &str, path: &str, form: &str, max: u64) -> Res<(u16, Vec<u8>)> {
    talk(host, path, Some(form), max)
}

fn talk(host: &str, path: &str, form: Option<&str>, max: u64) -> Res<(u16, Vec<u8>)> {
    if host.bytes().chain(path.bytes()).any(|b| b <= b' ' || b >= 127) {
        return Err(net::unclear());
    }
    let (mut s, _) = net::secure(host, net::tcp(host, 443)?)?;
    let more = form.map(|f| format!("Content-Type: application/x-www-form-urlencoded\r\nContent-Length: {}\r\n", f.len())).unwrap_or_default();
    s.write_all(format!("{} {path} HTTP/1.1\r\nHost: {host}\r\nUser-Agent: ravnux-mail\r\nAccept: */*\r\nAccept-Encoding: identity\r\n{more}Connection: close\r\n\r\n", if form.is_some() { "POST" } else { "GET" }).as_bytes()).and_then(|_| s.write_all(form.unwrap_or_default().as_bytes())).and_then(|_| s.flush()).map_err(net::net)?;
    let mut raw = Vec::new();
    // Some servers close without a farewell. The length is checked below.
    let r = s.take(max).read_to_end(&mut raw);
    if raw.is_empty() {
        r.map_err(net::net)?;
    }
    split(&raw).ok_or_else(net::unclear)
}

fn split(raw: &[u8]) -> Option<(u16, Vec<u8>)> {
    let cut = raw.windows(4).position(|w| w == b"\r\n\r\n")?;
    let head = String::from_utf8_lossy(&raw[..cut]).to_lowercase();
    let code = head.strip_prefix("http/1.")?.split_whitespace().nth(1)?.parse().ok()?;
    let value = |n: &str| head.lines().find_map(|l| l.strip_prefix(n)?.strip_prefix(':')).map(str::trim);
    let body = &raw[cut + 4..];
    if value("transfer-encoding").is_some_and(|v| v.contains("chunked")) {
        return Some((code, joined(body)?));
    }
    if let Some(n) = value("content-length") {
        return Some((code, body.get(..n.parse().ok()?)?.to_vec()));
    }
    Some((code, body.to_vec()))
}

fn joined(mut b: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    loop {
        let e = b.windows(2).position(|w| w == b"\r\n")?;
        let n = usize::from_str_radix(std::str::from_utf8(&b[..e]).ok()?.split(';').next()?.trim(), 16).ok()?;
        if n == 0 {
            return Some(out);
        }
        b = &b[e + 2..];
        out.extend_from_slice(b.get(..n)?);
        b = b.get(n.checked_add(2)?..)?;
    }
}

#[cfg(test)]
mod tests {
    use super::split;

    #[test]
    fn answers() {
        let s = |x: &str| split(x.as_bytes());
        assert_eq!(s("HTTP/1.1 200 OK\r\nA: b\r\n\r\nabc"), Some((200, b"abc".to_vec())));
        assert_eq!(s("HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nabc"), Some((200, b"ab".to_vec())));
        assert_eq!(s("HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n2\r\nab\r\n1\r\nc\r\n0\r\n\r\n"), Some((200, b"abc".to_vec())));
        for bad in ["", "x", "HTTP/1.1 200 OK\r\nContent-Length: 9\r\n\r\nabc", "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\nffffffffffffffff\r\nx"] {
            assert_eq!(s(bad), None, "{bad}");
        }
    }
}
