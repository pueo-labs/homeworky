//! Minimal, zero-dependency HTTP/1.1 client strictly restricted to loopback hosts.
//!
//! Used by the guaranteed local OpenAI-compatible route (`llama-server`, Ollama, vLLM,
//! LM Studio, `mistral.rs`, and similar). Enforces loopback-only hostnames (`127.0.0.1`,
//! `::1`, `localhost`), strict timeouts, and a response size cap so untrusted servers
//! cannot exhaust memory or exfiltrate data off-machine.

use std::fmt;
use std::io::{self, Read, Write};
use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
use std::time::Duration;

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
            return Err(HttpError::InvalidUrl(format!(
                "loopback endpoint must start with http:// (got '{trimmed}')"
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

fn send_request(
    endpoint: &LoopbackEndpoint,
    method: &str,
    path: &str,
    body: Option<&str>,
    timeout: Duration,
) -> Result<HttpResponse, HttpError> {
    if path.contains('\r') || path.contains('\n') {
        return Err(HttpError::InvalidUrl(
            "request path contains CR/LF characters".into(),
        ));
    }

    let addr = endpoint.resolve_loopback_addr()?;
    let mut stream = TcpStream::connect_timeout(&addr, timeout)?;
    stream.set_read_timeout(Some(timeout))?;
    stream.set_write_timeout(Some(timeout))?;

    let target = endpoint.request_path(path);
    let host_header = endpoint.host_label();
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
                    if let Ok(head) = std::str::from_utf8(&raw[..pos]) {
                        for line in head.lines().skip(1) {
                            if let Some((k, v)) = line.split_once(':') {
                                if k.trim().eq_ignore_ascii_case("content-length")
                                    && let Ok(len) = v.trim().parse::<usize>()
                                {
                                    expected_total = Some(pos + 4 + len);
                                } else if k.trim().eq_ignore_ascii_case("transfer-encoding")
                                    && v.to_ascii_lowercase().contains("chunked")
                                {
                                    is_chunked = true;
                                }
                            }
                        }
                    }
                }
                if let Some(total) = expected_total
                    && raw.len() >= total
                {
                    break;
                }
                if is_chunked
                    && let Some(pos) = header_end
                    && raw[pos + 4..].ends_with(b"0\r\n\r\n")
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
    for line in lines {
        if let Some((name, val)) = line.split_once(':')
            && name.trim().eq_ignore_ascii_case("transfer-encoding")
            && val.to_ascii_lowercase().contains("chunked")
        {
            is_chunked = true;
        }
    }

    let decoded = if is_chunked {
        decode_chunked_body(body_bytes)?
    } else {
        body_bytes.to_vec()
    };

    let body = String::from_utf8(decoded)
        .map_err(|_| HttpError::Protocol("non-UTF-8 HTTP response body".into()))?;
    Ok(HttpResponse { status, body })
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
        input = &input[crlf + 2..];
        if size == 0 {
            break;
        }
        if input.len() < size + 2 {
            return Err(HttpError::Protocol("truncated chunk data".into()));
        }
        if out.len().saturating_add(size) > MAX_RESPONSE_BYTES {
            return Err(HttpError::ResponseTooLarge(MAX_RESPONSE_BYTES));
        }
        out.extend_from_slice(&input[..size]);
        if &input[size..size + 2] != b"\r\n" {
            return Err(HttpError::Protocol("missing CRLF after chunk".into()));
        }
        input = &input[size + 2..];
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
