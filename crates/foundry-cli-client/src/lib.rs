//! Safe HTTPS transport, FoundryKit M11 PKCE S256 & RFC 8628 device authorization,
//! and compatibility discovery with bounded per-profile TTL caching.

pub mod compat;
pub mod pkce_loopback;
pub mod tailscale;

use std::time::{Duration, Instant};

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use foundry_cli_core::{CliError, ClientMetadata, validate_backend_url};
use foundry_cli_secrets::SecretString;
use reqwest::Method;
use reqwest::header::{AUTHORIZATION, CONTENT_TYPE, HeaderMap, RETRY_AFTER};
use reqwest::redirect::Policy;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub use compat::{
    CliCompatibility, CompatibilityCache, CompatibilityResponse, CompatibilityStatus,
    evaluate_compatibility,
};
pub use pkce_loopback::{LoopbackCallbackListener, PkceCallbackResult};
pub use tailscale::{TailscaleSelfInfo, discover_tailscale_self, parse_tailscale_self_json};

const DEFAULT_MAX_BODY_BYTES: usize = 8 * 1024 * 1024;
const DEFAULT_MAX_RETRIES: u32 = 2;

/// Structured API error returned by FoundryKit M11 servers.
#[derive(Debug, Clone, Deserialize)]
pub struct ApiErrorEnvelope {
    pub error: ApiErrorBody,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ApiErrorBody {
    pub code: String,
    pub message: String,
    pub request_id: Option<String>,
    pub details: Option<serde_json::Value>,
}

/// Response metadata captured alongside every HTTP response.
#[derive(Debug, Clone)]
pub struct HttpResponse {
    pub status: u16,
    pub request_id: Option<String>,
    pub server_timing: Option<String>,
    pub elapsed_ms: f64,
    pub body: String,
}

/// Safe HTTPS client for a single pinned backend origin.
/// Never follows redirects automatically so credentials cannot leak cross-origin.
#[derive(Clone)]
pub struct HttpClient {
    base_url: String,
    http: reqwest::Client,
    max_body_bytes: usize,
    max_retries: u32,
}

impl HttpClient {
    /// Builds a hardened client pinned to `base_url`.
    ///
    /// # Errors
    /// Returns [`CliError::Config`] on invalid/insecure URL or TLS init failure.
    pub fn new(base_url: &str, allow_insecure_loopback: bool) -> Result<Self, CliError> {
        let normalized = validate_backend_url(base_url, allow_insecure_loopback)?;
        let http = reqwest::Client::builder()
            .redirect(Policy::none())
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(30))
            .build()
            .map_err(|e| CliError::Config(format!("HTTP client init: {e}")))?;
        Ok(Self {
            base_url: normalized,
            http,
            max_body_bytes: DEFAULT_MAX_BODY_BYTES,
            max_retries: DEFAULT_MAX_RETRIES,
        })
    }

    #[must_use]
    pub fn base_url(&self) -> &str {
        &self.base_url
    }

    /// Parses an HTTP `Server-Timing` `app;dur=<ms>` value into milliseconds when present.
    #[must_use]
    pub fn parse_app_server_timing_ms(header_value: &str) -> Option<f64> {
        header_value.split(',').find_map(|part| {
            let trimmed = part.trim();
            if let Some(rest) = trimmed.strip_prefix("app;") {
                rest.split(';').find_map(|kv| {
                    kv.trim()
                        .strip_prefix("dur=")
                        .and_then(|v| v.parse::<f64>().ok())
                })
            } else {
                None
            }
        })
    }

    #[must_use]
    pub fn with_max_body_bytes(mut self, max_bytes: usize) -> Self {
        self.max_body_bytes = max_bytes;
        self
    }

    #[must_use]
    pub fn with_max_retries(mut self, max_retries: u32) -> Self {
        self.max_retries = max_retries;
        self
    }

    /// Executes a request with bounded safe retries on idempotent `GET`/`HEAD` only.
    ///
    /// # Errors
    /// Returns [`CliError::Network`], [`CliError::Auth`], [`CliError::Forbidden`], etc.
    pub async fn send(
        &self,
        method: Method,
        path: &str,
        bearer: Option<&SecretString>,
        json_body: Option<&serde_json::Value>,
    ) -> Result<HttpResponse, CliError> {
        let url = format!("{}{path}", self.base_url);
        let idempotent = matches!(method, Method::GET | Method::HEAD);
        let mut attempt = 0u32;

        loop {
            let started = Instant::now();
            let mut req = self.http.request(method.clone(), &url);
            if let Some(tok) = bearer {
                req = req.header(AUTHORIZATION, format!("Bearer {}", tok.expose()));
            }
            if let Some(body) = json_body {
                req = req
                    .header(CONTENT_TYPE, "application/json")
                    .body(body.to_string());
            }
            let resp = req
                .send()
                .await
                .map_err(|e| CliError::Network(format!("request failed: {e}")))?;
            let elapsed_ms = started.elapsed().as_secs_f64() * 1000.0;
            let status = resp.status().as_u16();
            let headers = resp.headers().clone();

            // Refuse redirects explicitly to prevent cross-origin credential forwarding.
            if (300..400).contains(&status) {
                return Err(CliError::Network(format!(
                    "refusing unexpected redirect (HTTP {status}) from backend"
                )));
            }

            if idempotent && (status == 429 || status == 503) && attempt < self.max_retries {
                let delay = retry_after_delay(&headers)
                    .unwrap_or_else(|| Duration::from_millis(200 * u64::from(attempt + 1)));
                attempt += 1;
                tokio::time::sleep(delay.min(Duration::from_secs(5))).await;
                continue;
            }

            let bytes = resp
                .bytes()
                .await
                .map_err(|e| CliError::Network(format!("read response: {e}")))?;
            if bytes.len() > self.max_body_bytes {
                return Err(CliError::Network(format!(
                    "response exceeded maximum size ({} > {} bytes)",
                    bytes.len(),
                    self.max_body_bytes
                )));
            }
            let body = String::from_utf8(bytes.to_vec())
                .map_err(|_| CliError::Network("response was not valid UTF-8".into()))?;
            let request_id = header_str(&headers, "x-request-id");
            let server_timing = header_str(&headers, "server-timing");
            return Ok(HttpResponse {
                status,
                request_id,
                server_timing,
                elapsed_ms,
                body,
            });
        }
    }

    /// Maps non-2xx HTTP responses into semantic [`CliError`] variants using FoundryKit's
    /// structured error envelope when available.
    #[must_use]
    pub fn map_error(resp: &HttpResponse) -> CliError {
        let parsed = serde_json::from_str::<ApiErrorEnvelope>(&resp.body)
            .ok()
            .map(|e| e.error);
        let msg = parsed.as_ref().map_or_else(
            || format!("HTTP {}", resp.status),
            |e| format!("{}: {}", e.code, e.message),
        );
        match resp.status {
            401 => CliError::Auth(msg),
            403 => CliError::Forbidden(msg),
            404 => CliError::NotFound(msg),
            409 => CliError::Conflict(msg),
            _ => CliError::Network(msg),
        }
    }

    /// Starts RFC 8628 device authorization with locked `ClientMetadata`.
    ///
    /// # Errors
    /// Returns [`CliError`] on HTTP or JSON failure.
    pub async fn start_device_auth(
        &self,
        device_label: &str,
        scopes: &[String],
        metadata: Option<&ClientMetadata>,
    ) -> Result<DeviceStartResponse, CliError> {
        let body = serde_json::json!({
            "device_label": device_label,
            "scopes": scopes,
            "metadata": metadata,
        });
        let resp = self
            .send(Method::POST, "/api/v1/auth/device/start", None, Some(&body))
            .await?;
        if !(200..300).contains(&resp.status) {
            return Err(Self::map_error(&resp));
        }
        serde_json::from_str(&resp.body)
            .map_err(|e| CliError::Network(format!("invalid device start JSON: {e}")))
    }

    /// Polls RFC 8628 device authorization once.
    ///
    /// # Errors
    /// Returns [`CliError`] on HTTP or JSON failure.
    pub async fn poll_device_auth(&self, device_code: &str) -> Result<DevicePollOutcome, CliError> {
        let body = serde_json::json!({ "device_code": device_code });
        let resp = self
            .send(Method::POST, "/api/v1/auth/device/poll", None, Some(&body))
            .await?;
        if resp.status == 429 {
            return Ok(DevicePollOutcome::SlowDown);
        }
        if !(200..300).contains(&resp.status) {
            return Err(Self::map_error(&resp));
        }
        serde_json::from_str(&resp.body)
            .map_err(|e| CliError::Network(format!("invalid device poll JSON: {e}")))
    }

    /// Starts PKCE S256 browser authorization with locked `ClientMetadata`.
    ///
    /// # Errors
    /// Returns [`CliError`] on HTTP or JSON failure.
    pub async fn start_pkce(
        &self,
        code_challenge: &str,
        device_label: &str,
        scopes: &[String],
        metadata: Option<&ClientMetadata>,
    ) -> Result<String, CliError> {
        let body = serde_json::json!({
            "code_challenge": code_challenge,
            "device_label": device_label,
            "scopes": scopes,
            "metadata": metadata,
        });
        let resp = self
            .send(Method::POST, "/api/v1/auth/pkce/start", None, Some(&body))
            .await?;
        if !(200..300).contains(&resp.status) {
            return Err(Self::map_error(&resp));
        }
        let val: serde_json::Value = serde_json::from_str(&resp.body)
            .map_err(|e| CliError::Network(format!("invalid pkce start JSON: {e}")))?;
        val["code"]
            .as_str()
            .map(str::to_owned)
            .ok_or_else(|| CliError::Network("missing pkce code in response".into()))
    }

    /// Starts PKCE S256 browser authorization with locked `ClientMetadata` and loopback redirect URI.
    ///
    /// # Errors
    /// Returns [`CliError`] on HTTP or JSON failure.
    pub async fn start_pkce_browser(
        &self,
        code_challenge: &str,
        device_label: &str,
        scopes: &[String],
        redirect_uri: &str,
        state: &str,
        metadata: Option<&ClientMetadata>,
    ) -> Result<PkceBrowserStartResponse, CliError> {
        let body = serde_json::json!({
            "code_challenge": code_challenge,
            "device_label": device_label,
            "scopes": scopes,
            "redirect_uri": redirect_uri,
            "state": state,
            "metadata": metadata,
        });
        let resp = self
            .send(Method::POST, "/api/v1/auth/pkce/start", None, Some(&body))
            .await?;
        if !(200..300).contains(&resp.status) {
            return Err(Self::map_error(&resp));
        }
        serde_json::from_str(&resp.body)
            .map_err(|e| CliError::Network(format!("invalid pkce browser start JSON: {e}")))
    }

    /// Exchanges a PKCE authorization code with its S256 verifier.
    ///
    /// # Errors
    /// Returns [`CliError`] on HTTP or JSON failure.
    pub async fn exchange_pkce(
        &self,
        code: &str,
        code_verifier: &str,
    ) -> Result<IssuedCliToken, CliError> {
        let body = serde_json::json!({
            "code": code,
            "code_verifier": code_verifier,
        });
        let resp = self
            .send(
                Method::POST,
                "/api/v1/auth/pkce/exchange",
                None,
                Some(&body),
            )
            .await?;
        if !(200..300).contains(&resp.status) {
            return Err(Self::map_error(&resp));
        }
        serde_json::from_str(&resp.body)
            .map_err(|e| CliError::Network(format!("invalid pkce exchange JSON: {e}")))
    }

    /// Inspects current authenticated identity (`GET /api/v1/auth/whoami`).
    ///
    /// # Errors
    /// Returns [`CliError`] on HTTP or JSON failure.
    pub async fn whoami(&self, bearer: &SecretString) -> Result<WhoamiResponse, CliError> {
        let resp = self
            .send(Method::GET, "/api/v1/auth/whoami", Some(bearer), None)
            .await?;
        if !(200..300).contains(&resp.status) {
            return Err(Self::map_error(&resp));
        }
        serde_json::from_str(&resp.body)
            .map_err(|e| CliError::Network(format!("invalid whoami JSON: {e}")))
    }

    /// Fetches compatibility metadata from `/api/compatibility` (falling back to `/api/v1/compatibility`).
    ///
    /// # Errors
    /// Returns [`CliError`] if both endpoints fail.
    pub async fn fetch_compatibility(&self) -> Result<CompatibilityResponse, CliError> {
        let r = self
            .send(Method::GET, "/api/compatibility", None, None)
            .await?;
        let resp = if r.status == 404 {
            self.send(Method::GET, "/api/v1/compatibility", None, None)
                .await?
        } else {
            r
        };
        if !(200..300).contains(&resp.status) {
            return Err(Self::map_error(&resp));
        }
        serde_json::from_str(&resp.body)
            .map_err(|e| CliError::Network(format!("invalid compatibility JSON: {e}")))
    }
}

/// Generated PKCE S256 `(verifier, challenge)` pair.
#[derive(Debug, Clone)]
pub struct PkcePair {
    pub verifier: String,
    pub challenge: String,
}

/// Generates a high-entropy PKCE S256 verifier and challenge.
///
/// # Errors
/// Returns [`CliError::Other`] if OS randomness fails.
pub fn generate_pkce_pair() -> Result<PkcePair, CliError> {
    let mut raw = [0u8; 32];
    getrandom::fill(&mut raw).map_err(|e| CliError::Other(format!("rng failed: {e}")))?;
    let verifier = URL_SAFE_NO_PAD.encode(raw);
    let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
    Ok(PkcePair {
        verifier,
        challenge,
    })
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeviceStartResponse {
    pub device_code: String,
    pub user_code: String,
    pub expires_in_secs: u64,
    pub interval_secs: u64,
    #[serde(default)]
    pub verification_uri: Option<String>,
    #[serde(default)]
    pub verification_uri_complete: Option<String>,
}

impl DeviceStartResponse {
    /// Returns the safest server-provided verification URL that matches `trusted_base_url`
    /// (exact scheme, host, and effective port; zero embedded credentials).
    /// Prefers `verification_uri_complete`, falling back to `verification_uri`.
    /// Returns `None` if neither is present or if the URL is invalid / cross-origin.
    #[must_use]
    pub fn validated_verification_url(&self, trusted_base_url: &str) -> Option<String> {
        let trusted = url::Url::parse(trusted_base_url.trim()).ok()?;
        let trusted_origin = (
            trusted.scheme(),
            trusted.host_str()?,
            trusted.port_or_known_default(),
        );
        for candidate in [
            self.verification_uri_complete.as_deref(),
            self.verification_uri.as_deref(),
        ]
        .into_iter()
        .flatten()
        {
            let Ok(parsed) = url::Url::parse(candidate.trim()) else {
                continue;
            };
            if !parsed.username().is_empty() || parsed.password().is_some() {
                continue;
            }
            if !matches!(parsed.scheme(), "http" | "https") {
                continue;
            }
            let Some(host) = parsed.host_str() else {
                continue;
            };
            if (parsed.scheme(), host, parsed.port_or_known_default()) == trusted_origin {
                return Some(parsed.as_str().to_owned());
            }
        }
        None
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum DevicePollOutcome {
    AuthorizationPending,
    SlowDown,
    AccessDenied,
    ExpiredToken,
    Approved {
        cli_id: String,
        token: String,
        scopes: Vec<String>,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PkceBrowserStartResponse {
    pub code: String,
    #[serde(default)]
    pub authorization_uri: Option<String>,
}

/// Selected interactive CLI authentication protocol.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuthProtocol {
    BrowserPkce,
    DeviceFlow,
}

/// Selects the authentication protocol before starting login.
///
/// Advertises `BrowserPkce` only when not headless and the server advertises
/// `auth.pkce_browser`. Never silently downgrades an explicit `--pkce` request.
///
/// # Errors
/// Returns [`CliError::Config`] if conflicting flags are set or `--pkce` is
/// explicitly requested against a backend that does not advertise `auth.pkce_browser`.
pub fn select_auth_protocol(
    compat: Option<&CompatibilityResponse>,
    explicit_pkce: bool,
    explicit_device: bool,
    headless: bool,
) -> Result<AuthProtocol, CliError> {
    if explicit_pkce && explicit_device {
        return Err(CliError::Config(
            "cannot combine --pkce and --device flags".into(),
        ));
    }
    if explicit_pkce && headless {
        return Err(CliError::Config(
            "cannot combine --pkce and --headless flags".into(),
        ));
    }
    if explicit_device || headless {
        return Ok(AuthProtocol::DeviceFlow);
    }
    let supports_browser_pkce = compat.is_some_and(|c| c.has_capability("auth.pkce_browser"));
    if explicit_pkce {
        if supports_browser_pkce {
            return Ok(AuthProtocol::BrowserPkce);
        }
        return Err(CliError::Config(
            "backend does not advertise auth.pkce_browser capability; use device authorization instead".into(),
        ));
    }
    if supports_browser_pkce {
        Ok(AuthProtocol::BrowserPkce)
    } else {
        Ok(AuthProtocol::DeviceFlow)
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct IssuedCliToken {
    pub cli_id: String,
    pub token: String,
    pub scopes: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WhoamiResponse {
    pub actor_kind: String,
    pub credential_id: Option<String>,
    pub label: Option<String>,
    pub owner: bool,
    pub scopes: Vec<String>,
}

fn header_str(headers: &HeaderMap, name: &str) -> Option<String> {
    headers
        .get(name)
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned)
}

fn retry_after_delay(headers: &HeaderMap) -> Option<Duration> {
    headers
        .get(RETRY_AFTER)
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.trim().parse::<u64>().ok())
        .map(Duration::from_secs)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    #[tokio::test]
    async fn refuses_redirects_and_handles_slow_down() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/redirect"))
            .respond_with(
                ResponseTemplate::new(302).insert_header("location", "https://evil.example/steal"),
            )
            .mount(&server)
            .await;

        let client = HttpClient::new(&server.uri(), true).unwrap();
        let tok = SecretString::new("fc_secret");
        let err = client
            .send(Method::GET, "/redirect", Some(&tok), None)
            .await
            .unwrap_err();
        assert!(err.to_string().contains("redirect"));

        Mock::given(method("POST"))
            .and(path("/api/v1/auth/device/poll"))
            .respond_with(ResponseTemplate::new(429))
            .mount(&server)
            .await;
        let poll = client.poll_device_auth("dc_1").await.unwrap();
        assert!(matches!(poll, DevicePollOutcome::SlowDown));
    }

    #[test]
    fn validates_device_verification_uris_against_trusted_origin() {
        let base = "https://planner.example.com";
        let full = DeviceStartResponse {
            device_code: "dc".into(),
            user_code: "ABCD-EFGH".into(),
            expires_in_secs: 600,
            interval_secs: 5,
            verification_uri: Some("https://planner.example.com/auth/device".into()),
            verification_uri_complete: Some(
                "https://planner.example.com/auth/device?user_code=ABCD-EFGH".into(),
            ),
        };
        assert_eq!(
            full.validated_verification_url(base).as_deref(),
            Some("https://planner.example.com/auth/device?user_code=ABCD-EFGH")
        );

        let evil = DeviceStartResponse {
            verification_uri_complete: Some("https://evil.example/phish".into()),
            verification_uri: Some("https://planner.example.com/auth/device".into()),
            ..full.clone()
        };
        assert_eq!(
            evil.validated_verification_url(base).as_deref(),
            Some("https://planner.example.com/auth/device")
        );

        let legacy = DeviceStartResponse {
            verification_uri: None,
            verification_uri_complete: None,
            ..full
        };
        assert!(legacy.validated_verification_url(base).is_none());
    }

    #[test]
    fn pkce_pair_is_valid_s256() {
        let pair = generate_pkce_pair().unwrap();
        let expected = URL_SAFE_NO_PAD.encode(Sha256::digest(pair.verifier.as_bytes()));
        assert_eq!(pair.challenge, expected);
        assert!(pair.verifier.len() >= 43);
    }

    #[tokio::test]
    async fn retries_idempotent_get_only_and_bounds_body_and_maps_errors() {
        let server = MockServer::start().await;

        // Unsafe POST 429 must NOT be retried automatically.
        Mock::given(method("POST"))
            .and(path("/mutate"))
            .respond_with(ResponseTemplate::new(429).insert_header("retry-after", "0"))
            .expect(1)
            .mount(&server)
            .await;

        let client = HttpClient::new(&server.uri(), true)
            .unwrap()
            .with_max_body_bytes(32);
        let resp = client
            .send(Method::POST, "/mutate", None, Some(&serde_json::json!({})))
            .await
            .unwrap();
        assert_eq!(resp.status, 429);

        // Oversized body rejected cleanly.
        Mock::given(method("GET"))
            .and(path("/huge"))
            .respond_with(ResponseTemplate::new(200).set_body_string("x".repeat(128)))
            .mount(&server)
            .await;
        assert!(client.send(Method::GET, "/huge", None, None).await.is_err());

        // Structured error mapping.
        let e403 = HttpResponse {
            status: 403,
            request_id: Some("req_1".into()),
            server_timing: Some("app;dur=1.25".into()),
            elapsed_ms: 2.0,
            body: r#"{"error":{"code":"insufficient_scope","message":"missing tasks:write"}}"#
                .into(),
        };
        assert!(matches!(
            HttpClient::map_error(&e403),
            CliError::Forbidden(_)
        ));
        assert_eq!(
            HttpClient::parse_app_server_timing_ms("app;dur=1.25"),
            Some(1.25)
        );
    }

    fn compat_with(caps: &[&str]) -> CompatibilityResponse {
        CompatibilityResponse {
            schema_version: 1,
            application: "dayplan".into(),
            server_version: "0.2.0".into(),
            supported_api_versions: vec!["v1".into()],
            preferred_api_version: "v1".into(),
            cli: CliCompatibility {
                minimum_version: None,
                recommended_version: None,
            },
            clients: std::collections::BTreeMap::new(),
            capabilities: caps.iter().map(|s| (*s).to_owned()).collect(),
            foundrykit_version: "0.1.0".into(),
            openapi_sha256: "abc".into(),
            release_url: None,
            upgrade_instructions: None,
        }
    }

    #[test]
    fn selects_auth_protocol_strictly_without_insecure_downgrade() {
        let with_pkce = compat_with(&["auth.pkce_browser"]);
        let legacy = compat_with(&[]);

        // Auto-select picks BrowserPkce only when server advertises capability and not headless.
        assert_eq!(
            select_auth_protocol(Some(&with_pkce), false, false, false).unwrap(),
            AuthProtocol::BrowserPkce
        );
        assert_eq!(
            select_auth_protocol(Some(&legacy), false, false, false).unwrap(),
            AuthProtocol::DeviceFlow
        );
        assert_eq!(
            select_auth_protocol(None, false, false, false).unwrap(),
            AuthProtocol::DeviceFlow
        );
        assert_eq!(
            select_auth_protocol(Some(&with_pkce), false, false, true).unwrap(),
            AuthProtocol::DeviceFlow
        );
        assert_eq!(
            select_auth_protocol(Some(&with_pkce), false, true, false).unwrap(),
            AuthProtocol::DeviceFlow
        );

        // Explicit --pkce fails cleanly when unsupported (never silently downgrades).
        assert!(select_auth_protocol(Some(&legacy), true, false, false).is_err());
        assert!(select_auth_protocol(None, true, false, false).is_err());
        assert_eq!(
            select_auth_protocol(Some(&with_pkce), true, false, false).unwrap(),
            AuthProtocol::BrowserPkce
        );

        // Conflicting flags are rejected.
        assert!(select_auth_protocol(Some(&with_pkce), true, true, false).is_err());
        assert!(select_auth_protocol(Some(&with_pkce), true, false, true).is_err());
    }

    #[tokio::test]
    async fn start_pkce_browser_sends_redirect_and_state() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/api/v1/auth/pkce/start"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "code": "pkce_code_1",
                "authorization_uri": "https://planner.example.com/auth/authorize?code=pkce_code_1"
            })))
            .mount(&server)
            .await;

        let client = HttpClient::new(&server.uri(), true).unwrap();
        let resp = client
            .start_pkce_browser(
                "challenge_123",
                "Mac CLI",
                &["read".into()],
                "http://127.0.0.1:43210/callback",
                "state_xyz",
                None,
            )
            .await
            .unwrap();
        assert_eq!(resp.code, "pkce_code_1");
        assert_eq!(
            resp.authorization_uri.as_deref(),
            Some("https://planner.example.com/auth/authorize?code=pkce_code_1")
        );
    }
}
