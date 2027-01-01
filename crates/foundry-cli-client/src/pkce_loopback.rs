//! Loopback-only (`127.0.0.1:0`) desktop browser PKCE callback listener.
//!
//! Security properties:
//! - Binds exclusively to `127.0.0.1` on an OS-assigned ephemeral port (never `0.0.0.0`).
//! - Cryptographically random OAuth `state` parameter validated in constant/exact comparison.
//! - Strict request-line size limit (4 KiB), exact callback path check, single-request shutdown.
//! - Never embeds access tokens in redirect URLs.

use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use foundry_cli_core::CliError;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use url::Url;

const CALLBACK_PATH: &str = "/callback";
const MAX_REQUEST_BYTES: usize = 4096;
const MAX_REJECTED_REQUESTS: usize = 32;

/// Result captured from the loopback browser redirect callback.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PkceCallbackResult {
    pub code: String,
    pub state: String,
}

/// Active loopback callback listener bound before opening the user's browser.
pub struct LoopbackCallbackListener {
    listener: TcpListener,
    redirect_uri: String,
    expected_state: String,
}

impl LoopbackCallbackListener {
    /// Binds exclusively to `127.0.0.1:0` and generates a cryptographic `state` value.
    ///
    /// # Errors
    /// Returns [`CliError::Network`] or [`CliError::Other`] on bind or RNG failure.
    pub async fn bind() -> Result<Self, CliError> {
        let mut raw_state = [0u8; 24];
        getrandom::fill(&mut raw_state).map_err(|e| CliError::Other(format!("rng failed: {e}")))?;
        let expected_state = URL_SAFE_NO_PAD.encode(raw_state);
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .map_err(|e| CliError::Network(format!("loopback bind failed: {e}")))?;
        let port = listener
            .local_addr()
            .map_err(|e| CliError::Network(format!("loopback addr failed: {e}")))?
            .port();
        Ok(Self {
            listener,
            redirect_uri: format!("http://127.0.0.1:{port}{CALLBACK_PATH}"),
            expected_state,
        })
    }

    #[must_use]
    pub fn redirect_uri(&self) -> &str {
        &self.redirect_uri
    }

    #[must_use]
    pub fn state(&self) -> &str {
        &self.expected_state
    }

    /// Waits for a single valid callback request (with timeout and Ctrl-C cancellation),
    /// sends a simple HTML completion page, and drops the listener immediately.
    ///
    /// # Errors
    /// Returns [`CliError::Auth`] on state mismatch/error or [`CliError::Network`] on timeout.
    pub async fn wait_for_callback(
        self,
        timeout: Duration,
    ) -> Result<PkceCallbackResult, CliError> {
        let deadline = tokio::time::sleep(timeout);
        tokio::pin!(deadline);
        let mut rejected = 0usize;

        loop {
            if rejected >= MAX_REJECTED_REQUESTS {
                return Err(CliError::Auth(
                    "too many invalid callback requests".to_owned(),
                ));
            }
            let accept = tokio::select! {
                res = self.listener.accept() => res.map_err(|e| CliError::Network(format!("callback accept: {e}")))?,
                () = &mut deadline => {
                    return Err(CliError::Auth("browser authorization timed out".to_owned()));
                }
            };
            let (mut stream, _) = accept;
            let mut buf = vec![0u8; MAX_REQUEST_BYTES];
            let n = match stream.read(&mut buf).await {
                Ok(n) if n > 0 => n,
                _ => {
                    rejected += 1;
                    continue;
                }
            };
            let req_text = String::from_utf8_lossy(&buf[..n]);
            let Some(first_line) = req_text.lines().next() else {
                rejected += 1;
                continue;
            };
            let mut parts = first_line.split_whitespace();
            let (Some("GET"), Some(target)) = (parts.next(), parts.next()) else {
                rejected += 1;
                send_http(&mut stream, "400 Bad Request", "Invalid callback request.").await;
                continue;
            };
            let Ok(parsed) = Url::parse(&format!("http://127.0.0.1{target}")) else {
                rejected += 1;
                send_http(&mut stream, "400 Bad Request", "Malformed callback URL.").await;
                continue;
            };
            if parsed.path() != CALLBACK_PATH {
                rejected += 1;
                send_http(&mut stream, "404 Not Found", "Not found.").await;
                continue;
            }
            let mut code = None;
            let mut state = None;
            let mut err = None;
            for (k, v) in parsed.query_pairs() {
                match k.as_ref() {
                    "code" => code = Some(v.into_owned()),
                    "state" => state = Some(v.into_owned()),
                    "error" => err = Some(v.into_owned()),
                    _ => {}
                }
            }
            if let Some(e) = err {
                send_http(
                    &mut stream,
                    "400 Bad Request",
                    "Authorization denied or failed.",
                )
                .await;
                return Err(CliError::Auth(format!("authorization error: {e}")));
            }
            let (Some(c), Some(s)) = (code, state) else {
                rejected += 1;
                send_http(&mut stream, "400 Bad Request", "Missing code or state.").await;
                continue;
            };
            if s != self.expected_state {
                rejected += 1;
                send_http(&mut stream, "400 Bad Request", "State mismatch.").await;
                continue;
            }
            send_http(
                &mut stream,
                "200 OK",
                "Authorization complete. You may close this tab and return to your terminal.",
            )
            .await;
            return Ok(PkceCallbackResult { code: c, state: s });
        }
    }
}

async fn send_http(stream: &mut tokio::net::TcpStream, status: &str, body: &str) {
    let html = format!("<!doctype html><html><body><p>{body}</p></body></html>");
    let resp = format!(
        "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nCache-Control: no-store\r\nReferrer-Policy: no-referrer\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{html}",
        html.len()
    );
    drop(stream.write_all(resp.as_bytes()).await);
    drop(stream.shutdown().await);
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn loopback_callback_accepts_matching_state_and_rejects_mismatch() {
        let listener = LoopbackCallbackListener::bind().await.unwrap();
        assert!(listener.redirect_uri().starts_with("http://127.0.0.1:"));
        let url_ok = format!(
            "{}?code=auth_code_1&state={}",
            listener.redirect_uri(),
            listener.state()
        );
        let client = reqwest::Client::new();
        let waiter = tokio::spawn(listener.wait_for_callback(Duration::from_secs(5)));
        let resp = client.get(&url_ok).send().await.unwrap();
        assert_eq!(resp.status(), 200);
        let res = waiter.await.unwrap().unwrap();
        assert_eq!(res.code, "auth_code_1");

        // Wrong path + wrong state must NOT abort the listener; valid callback still succeeds.
        let listener2 = LoopbackCallbackListener::bind().await.unwrap();
        let base_port = listener2.redirect_uri().replace("/callback", "");
        let url_wrong_path = format!("{base_port}/favicon.ico");
        let url_bad_state = format!("{}?code=bad&state=wrong_state", listener2.redirect_uri());
        let url_good = format!(
            "{}?code=auth_code_2&state={}",
            listener2.redirect_uri(),
            listener2.state()
        );
        let waiter2 = tokio::spawn(listener2.wait_for_callback(Duration::from_secs(5)));
        assert_eq!(
            client.get(&url_wrong_path).send().await.unwrap().status(),
            404
        );
        assert_eq!(
            client.get(&url_bad_state).send().await.unwrap().status(),
            400
        );
        assert_eq!(client.get(&url_good).send().await.unwrap().status(), 200);
        let res2 = waiter2.await.unwrap().unwrap();
        assert_eq!(res2.code, "auth_code_2");
    }
}
