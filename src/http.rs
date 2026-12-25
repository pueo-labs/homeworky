//! Minimal, zero-dependency HTTP/1.1 client strictly restricted to loopback hosts.
//!
//! Used by the guaranteed local OpenAI-compatible route (`llama-server`, Ollama, vLLM,
//! LM Studio, `mistral.rs`, and similar). Enforces loopback-only hostnames (`127.0.0.1`,
//! `::1`, `localhost`), strict timeouts, and a response size cap so untrusted servers
//! cannot exhaust memory or exfiltrate data off-machine.

use std::fmt;
use std::io::{self, Read, Write};
use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
use std::time::{Duration, Instant};

/// Maximum response body size accepted from a loopback HTTP endpoint (16 MiB).
pub const MAX_RESPONSE_BYTES: usize = 16 * 1024 * 1024;

/// Parsed loopback HTTP endpoint (`http://<host>:<port><base_path>`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LoopbackEndpoint {
    /// Original host string (`127.0.0.1`, `localhost`, or `[::1]`).
    pub host: String,
    /// TCP port.
    pub port: u16,
    /// Optional base path without trailing slash (for example `""` or `"/api"`).
    pub base_path: String,
}

impl LoopbackEndpoint {
    /// Parses and validates an `http://` loopback URL.
    ///
    /// Rejects non-HTTP schemes, credentials in the URL, and any non-loopback host.
    ///
    /// # Errors
    ///
    /// Returns [`HttpError::NonLoopback`] or [`HttpError::InvalidUrl`] on invalid URLs.
    pub fn parse(raw: &str) -> Result<Self, HttpError> {
        let trimmed = raw.trim();
        let Some(without_scheme) = trimmed.strip_prefix("http://") else {
            let safe = redact_url_for_error(trimmed);
            return Err(HttpError::InvalidUrl(format!(
                "loopback endpoint must start with http:// (got '{safe}')"
            )));
        };

        let (authority, path_raw) = match without_scheme.find('/') {
            Some(idx) => (&without_scheme[..idx], &without_scheme[idx..]),
            None => (without_scheme, ""),
        };

        if authority.contains('@') {
            return Err(HttpError::InvalidUrl(
                "credentials in URL authority are not allowed".into(),
            ));
        }

        let (host, port) = parse_host_port(authority)?;
        if !is_loopback_host(&host) {
            return Err(HttpError::NonLoopback(host));
        }

        validate_base_path(path_raw)?;
        let base_path = path_raw.trim_end_matches('/').to_owned();
        Ok(Self {
            host,
            port,
            base_path,
        })
    }

    /// Formats the canonical `host:port` identifier recorded in receipts.
    #[must_use]
    pub fn host_label(&self) -> String {
        if self.host.contains(':') && !self.host.starts_with('[') {
            format!("[{}]:{}", self.host, self.port)
        } else {
            format!("{}:{}", self.host, self.port)
        }
    }

    /// Formats the canonical loopback base URL (`http://<host>:<port><base_path>`).
    #[must_use]
    pub fn base_url(&self) -> String {
        format!("http://{}{}", self.host_label(), self.base_path)
    }

    /// Builds the full request target path for a relative API path like `"/v1/models"`.
    #[must_use]
    pub fn request_path(&self, suffix: &str) -> String {
        if self.base_path.is_empty() {
            suffix.to_owned()
        } else {
            format!("{}{}", self.base_path, suffix)
        }
    }

    fn resolve_loopback_addr(&self) -> Result<SocketAddr, HttpError> {
        let lookup_host = self.host.trim_start_matches('[').trim_end_matches(']');
        let addrs: Vec<SocketAddr> = (lookup_host, self.port)
            .to_socket_addrs()
            .map_err(HttpError::Io)?
            .collect();
        for addr in addrs {
            if addr.ip().is_loopback() {
                return Ok(addr);
            }
        }
        Err(HttpError::NonLoopback(self.host.clone()))
    }
}

fn parse_host_port(authority: &str) -> Result<(String, u16), HttpError> {
    if authority.is_empty() {
        return Err(HttpError::InvalidUrl("empty host".into()));
    }
    if let Some(rest) = authority.strip_prefix('[') {
        let Some(end) = rest.find(']') else {
            return Err(HttpError::InvalidUrl("unclosed IPv6 bracket".into()));
        };
        let host = &rest[..end];
        if host != "::1" {
            return Err(HttpError::NonLoopback(format!("[{host}]")));
        }
        let after = &rest[end + 1..];
        let port = if after.is_empty() {
            80
        } else if let Some(p_str) = after.strip_prefix(':') {
            p_str
                .parse::<u16>()
                .map_err(|_| HttpError::InvalidUrl(format!("invalid port '{p_str}'")))?
        } else {
            return Err(HttpError::InvalidUrl(format!(
                "unexpected characters after IPv6 host: '{after}'"
            )));
        };
        return Ok((format!("[{host}]"), port));
    }

    if let Some((host, p_str)) = authority.rsplit_once(':') {
        let port = p_str
            .parse::<u16>()
            .map_err(|_| HttpError::InvalidUrl(format!("invalid port '{p_str}'")))?;
        Ok((host.to_owned(), port))
    } else {
        Ok((authority.to_owned(), 80))
    }
}

fn is_loopback_host(host: &str) -> bool {
    let bare = host.trim_start_matches('[').trim_end_matches(']');
    bare.eq_ignore_ascii_case("localhost") || bare == "127.0.0.1" || bare == "::1"
}

/// Redacts any embedded `userinfo@` credentials before formatting a URL in error messages.
#[must_use]
pub fn redact_url_for_error(raw: &str) -> String {
    let redacted = if let Some((scheme, rest)) = raw.split_once("://") {
        let (authority, tail) = match rest.find('/') {
            Some(idx) => (&rest[..idx], &rest[idx..]),
            None => (rest, ""),
        };
        if let Some((_, host_port)) = authority.rsplit_once('@') {
            format!("{scheme}://<redacted>@{host_port}{tail}")
        } else {
            raw.to_owned()
        }
    } else {
        raw.to_owned()
    };
    redacted
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(160)
        .collect()
}

fn validate_base_path(path_raw: &str) -> Result<(), HttpError> {
    if path_raw.is_empty() {
        return Ok(());
    }
    if !path_raw.starts_with('/') {
        return Err(HttpError::InvalidUrl(
            "loopback URL path must start with '/'".into(),
        ));
    }
    if path_raw.contains('?') || path_raw.contains('#') || path_raw.contains('\\') {
        return Err(HttpError::InvalidUrl(
            "loopback URL base path cannot contain query, fragment, or backslash".into(),
        ));
    }
    if path_raw
        .bytes()
        .any(|b| b <= 0x20 || b == 0x7F || !is_allowed_path_byte(b))
    {
        return Err(HttpError::InvalidUrl(
            "loopback URL base path contains forbidden or control characters".into(),
        ));
    }
    if path_raw.split('/').any(|seg| seg == "..") {
        return Err(HttpError::InvalidUrl(
            "loopback URL base path cannot contain '..' segments".into(),
        ));
    }
    Ok(())
}

fn is_allowed_path_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric()
        || matches!(
            b,
            b'/' | b'-'
                | b'.'
                | b'_'
                | b'~'
                | b':'
                | b'!'
                | b'$'
                | b'&'
                | b'+'
                | b','
                | b';'
                | b'='
                | b'%'
        )
}

fn has_header_unsafe_bytes(s: &str) -> bool {
    s.bytes().any(|b| b <= 0x20 || b == 0x7F)
}

/// Decoded HTTP/1.1 response from a loopback server.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HttpResponse {
    /// Numeric HTTP status code (for example `200`, `404`, `429`).
    pub status: u16,
    /// UTF-8 response body.
    pub body: String,
}

/// Performs an HTTP/1.1 `GET` request against a validated loopback endpoint.
///
/// # Errors
///
/// Returns [`HttpError`] on connection, timeout, protocol, or size-limit failures.
pub fn get_json(
    endpoint: &LoopbackEndpoint,
    path: &str,
    timeout: Duration,
) -> Result<HttpResponse, HttpError> {
    send_request(endpoint, "GET", path, None, timeout)
}

/// Performs an HTTP/1.1 `POST` request with a JSON body against a validated loopback endpoint.
///
/// # Errors
///
/// Returns [`HttpError`] on connection, timeout, protocol, or size-limit failures.
pub fn post_json(
    endpoint: &LoopbackEndpoint,
    path: &str,
    json_body: &str,
    timeout: Duration,
) -> Result<HttpResponse, HttpError> {
    send_request(endpoint, "POST", path, Some(json_body), timeout)
}

fn inspect_response_headers(raw: &[u8], pos: usize) -> Result<(Option<usize>, bool), HttpError> {
    let mut content_len: Option<usize> = None;
    let mut saw_transfer_encoding = false;
    let mut is_chunked = false;
    if let Ok(head) = std::str::from_utf8(&raw[..pos]) {
        for line in head.lines().skip(1) {
            if let Some((k, v)) = line.split_once(':') {
                if k.trim().eq_ignore_ascii_case("content-length") {
                    let len = v
                        .trim()
                        .parse::<usize>()
                        .map_err(|_| HttpError::Protocol("invalid Content-Length header".into()))?;
                    if len > MAX_RESPONSE_BYTES {
                        return Err(HttpError::ResponseTooLarge(MAX_RESPONSE_BYTES));
                    }
                    if let Some(prev) = content_len
                        && prev != len
                    {
                        return Err(HttpError::Protocol(
                            "conflicting duplicate Content-Length headers".into(),
                        ));
                    }
                    content_len = Some(len);
                } else if k.trim().eq_ignore_ascii_case("transfer-encoding") {
                    saw_transfer_encoding = true;
                    if v.to_ascii_lowercase().contains("chunked") {
                        is_chunked = true;
                    }
                }
            }
        }
    }
    if content_len.is_some() && saw_transfer_encoding {
        return Err(HttpError::Protocol(
            "response cannot set both Content-Length and Transfer-Encoding".into(),
        ));
    }
    let expected_total = if let Some(len) = content_len {
        let total = pos
            .checked_add(4)
            .and_then(|v| v.checked_add(len))
            .ok_or(HttpError::ResponseTooLarge(MAX_RESPONSE_BYTES))?;
        if total > MAX_RESPONSE_BYTES {
            return Err(HttpError::ResponseTooLarge(MAX_RESPONSE_BYTES));
        }
        Some(total)
    } else {
        None
    };
    Ok((expected_total, is_chunked))
}

fn send_request(
    endpoint: &LoopbackEndpoint,
    method: &str,
    path: &str,
    body: Option<&str>,
    timeout: Duration,
) -> Result<HttpResponse, HttpError> {
    if has_header_unsafe_bytes(path) || path.contains('?') || path.contains('#') {
        return Err(HttpError::InvalidUrl(
            "request path contains forbidden control or delimiter characters".into(),
        ));
    }

    let target = endpoint.request_path(path);
    let host_header = endpoint.host_label();
    if has_header_unsafe_bytes(&target) || has_header_unsafe_bytes(&host_header) {
        return Err(HttpError::InvalidUrl(
            "computed HTTP request target or Host header contains unsafe characters".into(),
        ));
    }

    let deadline = Instant::now() + timeout;
    let addr = endpoint.resolve_loopback_addr()?;
    let mut stream = TcpStream::connect_timeout(&addr, timeout)?;
    stream.set_read_timeout(Some(timeout))?;
    stream.set_write_timeout(Some(timeout))?;

    let payload = body.unwrap_or("");
    let request = if body.is_some() {
        format!(
            "{method} {target} HTTP/1.1\r\nHost: {host_header}\r\nAccept: application/json\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{payload}",
            payload.len()
        )
    } else {
        format!(
            "{method} {target} HTTP/1.1\r\nHost: {host_header}\r\nAccept: application/json\r\nConnection: close\r\n\r\n"
        )
    };

    stream.write_all(request.as_bytes())?;
    stream.flush()?;

    let mut raw = Vec::new();
    let mut buf = [0_u8; 8192];
    let mut header_end: Option<usize> = None;
    let mut expected_total: Option<usize> = None;
    let mut is_chunked = false;

    loop {
        let now = Instant::now();
        if now >= deadline {
            return Err(HttpError::Io(io::Error::new(
                io::ErrorKind::TimedOut,
                "loopback HTTP request exceeded overall timeout deadline",
            )));
        }
        let _ = stream.set_read_timeout(Some(deadline.saturating_duration_since(now)));

        match stream.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                if raw.len().saturating_add(n) > MAX_RESPONSE_BYTES {
                    return Err(HttpError::ResponseTooLarge(MAX_RESPONSE_BYTES));
                }
                raw.extend_from_slice(&buf[..n]);
                if header_end.is_none()
                    && let Some(pos) = raw.windows(4).position(|w| w == b"\r\n\r\n")
                {
                    header_end = Some(pos);
                    let (total, chunked) = inspect_response_headers(&raw, pos)?;
                    expected_total = total;
                    is_chunked = chunked;
                }
                if expected_total.is_some_and(|total| raw.len() >= total) {
                    break;
                }
                if is_chunked
                    && let Some(pos) = header_end
                    && chunked_stream_complete(&raw[pos + 4..])?
                {
                    break;
                }
            }
            Err(err) if err.kind() == io::ErrorKind::Interrupted => {}
            Err(err)
                if err.kind() == io::ErrorKind::ConnectionReset
                    && header_end.is_some()
                    && expected_total.is_none_or(|t| raw.len() >= t) =>
            {
                break;
            }
            Err(err) => return Err(HttpError::Io(err)),
        }
    }

    parse_http_response(&raw)
}

fn parse_http_response(raw: &[u8]) -> Result<HttpResponse, HttpError> {
    let header_end = raw
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .ok_or_else(|| HttpError::Protocol("missing HTTP header terminator".into()))?;
    let head_str = std::str::from_utf8(&raw[..header_end])
        .map_err(|_| HttpError::Protocol("non-UTF-8 HTTP response headers".into()))?;
    let body_bytes = &raw[header_end + 4..];

    let mut lines = head_str.lines();
    let status_line = lines
        .next()
        .ok_or_else(|| HttpError::Protocol("empty HTTP status line".into()))?;
    let status = status_line
        .split_whitespace()
        .nth(1)
        .and_then(|code| code.parse::<u16>().ok())
        .ok_or_else(|| HttpError::Protocol(format!("malformed status line '{status_line}'")))?;

    let mut is_chunked = false;
    let mut saw_transfer_encoding = false;
    let mut content_len: Option<usize> = None;
    for line in lines {
        if let Some((name, val)) = line.split_once(':') {
            if name.trim().eq_ignore_ascii_case("transfer-encoding") {
                saw_transfer_encoding = true;
                if val.to_ascii_lowercase().contains("chunked") {
                    is_chunked = true;
                }
            } else if name.trim().eq_ignore_ascii_case("content-length") {
                let len = val
                    .trim()
                    .parse::<usize>()
                    .map_err(|_| HttpError::Protocol("invalid Content-Length header".into()))?;
                if len > MAX_RESPONSE_BYTES {
                    return Err(HttpError::ResponseTooLarge(MAX_RESPONSE_BYTES));
                }
                if let Some(prev) = content_len
                    && prev != len
                {
                    return Err(HttpError::Protocol(
                        "conflicting duplicate Content-Length headers".into(),
                    ));
                }
                content_len = Some(len);
            }
        }
    }
    if content_len.is_some() && saw_transfer_encoding {
        return Err(HttpError::Protocol(
            "response cannot set both Content-Length and Transfer-Encoding".into(),
        ));
    }

    let decoded = if is_chunked {
        decode_chunked_body(body_bytes)?
    } else if let Some(len) = content_len {
        if body_bytes.len() < len {
            return Err(HttpError::Protocol("truncated HTTP response body".into()));
        }
        body_bytes[..len].to_vec()
    } else {
        body_bytes.to_vec()
    };

    let body = String::from_utf8(decoded)
        .map_err(|_| HttpError::Protocol("non-UTF-8 HTTP response body".into()))?;
    Ok(HttpResponse { status, body })
}

fn chunked_stream_complete(mut input: &[u8]) -> Result<bool, HttpError> {
    let mut total: usize = 0;
    loop {
        let Some(crlf) = input.windows(2).position(|w| w == b"\r\n") else {
            return Ok(false);
        };
        let size_line = std::str::from_utf8(&input[..crlf])
            .map_err(|_| HttpError::Protocol("non-UTF-8 chunk size".into()))?;
        let hex_part = size_line.split(';').next().unwrap_or("").trim();
        let size = usize::from_str_radix(hex_part, 16)
            .map_err(|_| HttpError::Protocol(format!("invalid chunk size '{hex_part}'")))?;
        if size > MAX_RESPONSE_BYTES || total.saturating_add(size) > MAX_RESPONSE_BYTES {
            return Err(HttpError::ResponseTooLarge(MAX_RESPONSE_BYTES));
        }
        input = &input[crlf + 2..];
        if size == 0 {
            return Ok(input.starts_with(b"\r\n") || input.windows(4).any(|w| w == b"\r\n\r\n"));
        }
        let need = size
            .checked_add(2)
            .ok_or(HttpError::ResponseTooLarge(MAX_RESPONSE_BYTES))?;
        if input.len() < need {
            return Ok(false);
        }
        if &input[size..need] != b"\r\n" {
            return Err(HttpError::Protocol("missing CRLF after chunk".into()));
        }
        total = total.saturating_add(size);
        input = &input[need..];
    }
}

fn decode_chunked_body(mut input: &[u8]) -> Result<Vec<u8>, HttpError> {
    let mut out = Vec::new();
    loop {
        let Some(crlf) = input.windows(2).position(|w| w == b"\r\n") else {
            return Err(HttpError::Protocol("truncated chunk header".into()));
        };
        let size_line = std::str::from_utf8(&input[..crlf])
            .map_err(|_| HttpError::Protocol("non-UTF-8 chunk size".into()))?;
        let hex_part = size_line.split(';').next().unwrap_or("").trim();
        let size = usize::from_str_radix(hex_part, 16)
            .map_err(|_| HttpError::Protocol(format!("invalid chunk size '{hex_part}'")))?;
        if size > MAX_RESPONSE_BYTES || out.len().saturating_add(size) > MAX_RESPONSE_BYTES {
            return Err(HttpError::ResponseTooLarge(MAX_RESPONSE_BYTES));
        }
        input = &input[crlf + 2..];
        if size == 0 {
            break;
        }
        let need = size
            .checked_add(2)
            .ok_or(HttpError::ResponseTooLarge(MAX_RESPONSE_BYTES))?;
        if input.len() < need {
            return Err(HttpError::Protocol("truncated chunk data".into()));
        }
        out.extend_from_slice(&input[..size]);
        if &input[size..need] != b"\r\n" {
            return Err(HttpError::Protocol("missing CRLF after chunk".into()));
        }
        input = &input[need..];
    }
    Ok(out)
}

/// Errors produced by loopback HTTP requests.
#[derive(Debug)]
pub enum HttpError {
    /// URL could not be parsed or contained forbidden components.
    InvalidUrl(String),
    /// Hostname is not a loopback address (`127.0.0.1`, `::1`, or `localhost`).
    NonLoopback(String),
    /// Response exceeded [`MAX_RESPONSE_BYTES`].
    ResponseTooLarge(usize),
    /// Malformed HTTP/1.1 response.
    Protocol(String),
    /// Underlying socket I/O error.
    Io(io::Error),
}

impl fmt::Display for HttpError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidUrl(msg) => write!(f, "invalid loopback URL: {msg}"),
            Self::NonLoopback(host) => {
                write!(
                    f,
                    "refusing non-loopback host '{host}' in local-only HTTP client"
                )
            }
            Self::ResponseTooLarge(max) => {
                write!(f, "loopback HTTP response exceeded {max} bytes")
            }
            Self::Protocol(msg) => write!(f, "HTTP protocol error: {msg}"),
            Self::Io(err) => write!(f, "loopback socket error: {err}"),
        }
    }
}

impl std::error::Error for HttpError {}

impl From<io::Error> for HttpError {
    fn from(value: io::Error) -> Self {
        Self::Io(value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;
    use std::thread;

    #[test]
    fn parses_loopback_and_rejects_remote_hosts() {
        let ep = LoopbackEndpoint::parse("http://127.0.0.1:11434").expect("ipv4 loopback");
        assert_eq!(ep.host, "127.0.0.1");
        assert_eq!(ep.port, 11434);
        assert_eq!(ep.host_label(), "127.0.0.1:11434");

        let v6 = LoopbackEndpoint::parse("http://[::1]:8080/api/").expect("ipv6 loopback");
        assert_eq!(v6.base_path, "/api");
        assert_eq!(v6.request_path("/v1/models"), "/api/v1/models");

        assert!(LoopbackEndpoint::parse("http://localhost:1234").is_ok());
        assert!(matches!(
            LoopbackEndpoint::parse("http://example.com:80"),
            Err(HttpError::NonLoopback(_))
        ));
        assert!(matches!(
            LoopbackEndpoint::parse("https://127.0.0.1:11434"),
            Err(HttpError::InvalidUrl(_))
        ));
        assert!(matches!(
            LoopbackEndpoint::parse("http://user:pass@127.0.0.1:11434"),
            Err(HttpError::InvalidUrl(_))
        ));
    }

    #[test]
    fn decodes_chunked_and_plain_loopback_responses() {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
        let port = listener.local_addr().expect("addr").port();
        let handle = thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("accept");
            let mut req_buf = [0_u8; 1024];
            let _ = stream.read(&mut req_buf);
            let resp = "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n7\r\n{\"ok\": \r\n5\r\ntrue}\r\n0\r\n\r\n";
            stream.write_all(resp.as_bytes()).expect("write");
        });

        let ep = LoopbackEndpoint::parse(&format!("http://127.0.0.1:{port}")).expect("ep");
        let resp = get_json(&ep, "/v1/models", Duration::from_secs(2)).expect("get");
        assert_eq!(resp.status, 200);
        assert_eq!(resp.body, "{\"ok\": true}");
        handle.join().expect("server thread");
    }
}
