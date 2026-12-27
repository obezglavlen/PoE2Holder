//! Sync HTTP facade over a lazily-initialized `reqwest::blocking::Client`
//! (the Rust stand-in for Swift `URLSession`).
//!
//! Mapping from `URLSessionConfiguration.default` in `TradeClient`:
//! - No cookie storage: the `cookies` feature is off, so reqwest never stores or
//!   replays cookies. Callers pass `Cookie` headers explicitly per request.
//! - `timeoutIntervalForRequest = 30` -> client timeout 30s.
//! - `User-Agent` / `Content-Type` / `Accept` are passed per request by the caller.
//! - Redirects: reqwest default (max 10), close enough to URLSession's 20.

use std::sync::OnceLock;
use std::time::Duration;

use reqwest::blocking::Client;
use reqwest::Method;

use crate::trade::TradeError;

#[derive(Debug)]
pub struct HttpResponse {
    pub status: u16,
    pub retry_after: Option<String>,
    pub body: Vec<u8>,
}

fn client() -> &'static Client {
    static CLIENT: OnceLock<Client> = OnceLock::new();
    CLIENT.get_or_init(|| {
        Client::builder()
            .timeout(Duration::from_secs(30))
            .build()
            .unwrap_or_else(|_| Client::new())
    })
}

/// Sends one request and returns the raw status, `Retry-After` header and body.
/// Transport failures map to `TradeError::NetworkError`.
///
/// `reqwest::blocking` panics inside a tokio runtime, so when called from one (Tauri's
/// async commands) the request runs on a dedicated thread and is joined.
pub(crate) fn send(
    method: Method,
    url: &str,
    headers: &[(&str, &str)],
    body: Option<&[u8]>,
) -> Result<HttpResponse, TradeError> {
    if tokio::runtime::Handle::try_current().is_ok() {
        let method = method.clone();
        let url = url.to_string();
        let headers: Vec<(String, String)> = headers
            .iter()
            .map(|(name, value)| (name.to_string(), value.to_string()))
            .collect();
        let body = body.map(<[u8]>::to_vec);
        return std::thread::Builder::new()
            .name("poe2holder-http".to_string())
            .spawn(move || {
                let headers: Vec<(&str, &str)> = headers
                    .iter()
                    .map(|(name, value)| (name.as_str(), value.as_str()))
                    .collect();
                send_blocking(method, &url, &headers, body.as_deref())
            })
            .map_err(|error| TradeError::NetworkError(error.to_string()))?
            .join()
            .map_err(|_| TradeError::NetworkError("HTTP thread panicked".to_string()))?;
    }
    send_blocking(method, url, headers, body)
}

fn send_blocking(
    method: Method,
    url: &str,
    headers: &[(&str, &str)],
    body: Option<&[u8]>,
) -> Result<HttpResponse, TradeError> {
    let parsed =
        reqwest::Url::parse(url).map_err(|_| TradeError::NetworkError("Invalid URL".to_string()))?;
    let mut request = client().request(method, parsed);
    for (name, value) in headers {
        request = request.header(*name, *value);
    }
    if let Some(body) = body {
        request = request.body(body.to_vec());
    }
    let response = request
        .send()
        .map_err(|e| TradeError::NetworkError(e.to_string()))?;
    let status = response.status().as_u16();
    let retry_after = response
        .headers()
        .get("retry-after")
        .and_then(|value| value.to_str().ok())
        .map(str::to_string);
    let bytes = response
        .bytes()
        .map_err(|e| TradeError::NetworkError(e.to_string()))?;
    Ok(HttpResponse {
        status,
        retry_after,
        body: bytes.to_vec(),
    })
}

/// Public GET facade: returns the body on 2xx, `HttpError` otherwise.
pub fn http_get(url: &str, headers: &[(&str, &str)]) -> Result<String, TradeError> {
    let response = send(Method::GET, url, headers, None)?;
    body_string(response)
}

/// Public JSON POST facade: returns the body on 2xx, `HttpError` otherwise.
pub fn http_post_json(
    url: &str,
    headers: &[(&str, &str)],
    body: &[u8],
) -> Result<String, TradeError> {
    let mut all: Vec<(&str, &str)> = Vec::with_capacity(headers.len() + 1);
    all.push(("Content-Type", "application/json"));
    all.extend_from_slice(headers);
    let response = send(Method::POST, url, &all, Some(body))?;
    body_string(response)
}

fn body_string(response: HttpResponse) -> Result<String, TradeError> {
    if !(200..=299).contains(&response.status) {
        return Err(TradeError::HttpError(
            response.status,
            String::from_utf8_lossy(&response.body).into_owned(),
        ));
    }
    String::from_utf8(response.body)
        .map_err(|_| TradeError::NetworkError("Invalid UTF-8 response".to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;

    #[tokio::test]
    async fn send_from_inside_tokio_runtime_does_not_panic_or_hang() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = Vec::new();
            let mut buf = [0u8; 1024];
            loop {
                let n = stream.read(&mut buf).unwrap();
                if n == 0 {
                    break;
                }
                request.extend_from_slice(&buf[..n]);
                if request.windows(4).any(|w| w == b"\r\n\r\n") {
                    break;
                }
            }
            stream
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok")
                .unwrap();
            stream.flush().unwrap();
        });

        let url = format!("http://{addr}/test");
        let response = send(Method::GET, &url, &[], None).unwrap();
        assert_eq!(response.status, 200);
        assert_eq!(response.body, b"ok");
        server.join().unwrap();
    }
}
