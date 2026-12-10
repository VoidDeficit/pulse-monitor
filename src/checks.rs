use std::sync::{Arc, LazyLock};
use std::time::{Duration, Instant};

use anyhow::{Context, bail};
use chrono::{DateTime, Utc};
use encoding_rs::{Encoding, UTF_8};
use reqwest::redirect::Policy;
use reqwest::{Client, Method};
use serde_json::Value;
use tokio::net::TcpStream;
use tokio::time::timeout;
use tokio_native_tls::TlsConnector as NativeTlsConnector;
use tokio_rustls::TlsConnector;
use tokio_rustls::rustls::pki_types::ServerName;
use tokio_rustls::rustls::{ClientConfig, RootCertStore};
use url::Url;

use crate::models::Monitor;
use crate::util::{iso, truncate};

#[derive(Debug, Clone)]
pub struct CheckResult {
    pub status: String,
    pub response_ms: Option<f64>,
    pub status_code: Option<i64>,
    pub message: String,
    pub ssl_expiry: Option<String>,
}

impl CheckResult {
    pub fn up(response_ms: f64, status_code: Option<i64>, message: impl Into<String>) -> Self {
        Self {
            status: "up".to_string(),
            response_ms: Some(round_ms(response_ms)),
            status_code,
            message: message.into(),
            ssl_expiry: None,
        }
    }

    pub fn down(response_ms: Option<f64>, message: impl Into<String>) -> Self {
        Self {
            status: "down".to_string(),
            response_ms,
            status_code: None,
            message: message.into(),
            ssl_expiry: None,
        }
    }
}

fn round_ms(value: f64) -> f64 {
    (value * 10.0).round() / 10.0
}

pub async fn run_check(monitor: &Monitor, fetch_certificate: bool) -> CheckResult {
    match monitor.monitor_type.as_str() {
        "http" | "keyword" => check_http(monitor, fetch_certificate).await,
        "tcp" => check_tcp(monitor).await,
        "udp" => check_udp(monitor).await,
        "ping" => check_ping(monitor).await,
        "dns" => check_dns(monitor).await,
        "gamedig" => check_gamedig(monitor).await,
        "push" => CheckResult::down(None, "Push monitors wait for an incoming heartbeat."),
        "manual" => CheckResult::up(0.0, None, "Manual component"),
        other => CheckResult::down(None, format!("Unsupported monitor type: {other}")),
    }
}

static CLIENT_VERIFIED_FOLLOW: LazyLock<Client> = LazyLock::new(|| build_http_client(false, true));
static CLIENT_VERIFIED_NO_FOLLOW: LazyLock<Client> =
    LazyLock::new(|| build_http_client(false, false));
static CLIENT_INSECURE_FOLLOW: LazyLock<Client> = LazyLock::new(|| build_http_client(true, true));
static CLIENT_INSECURE_NO_FOLLOW: LazyLock<Client> =
    LazyLock::new(|| build_http_client(true, false));

fn build_http_client(ignore_tls: bool, follow_redirects: bool) -> Client {
    Client::builder()
        .redirect(if follow_redirects {
            Policy::limited(5)
        } else {
            Policy::none()
        })
        .danger_accept_invalid_certs(ignore_tls)
        .user_agent("Pulse/1.0 (uptime monitor)")
        .pool_idle_timeout(Duration::from_secs(90))
        .build()
        .unwrap_or_else(|_| Client::new())
}

fn http_client(ignore_tls: bool, follow_redirects: bool) -> &'static Client {
    match (ignore_tls, follow_redirects) {
        (false, true) => &CLIENT_VERIFIED_FOLLOW,
        (false, false) => &CLIENT_VERIFIED_NO_FOLLOW,
        (true, true) => &CLIENT_INSECURE_FOLLOW,
        (true, false) => &CLIENT_INSECURE_NO_FOLLOW,
    }
}

async fn check_http(monitor: &Monitor, fetch_certificate: bool) -> CheckResult {
    let Some(url_text) = monitor.url.as_deref() else {
        return CheckResult::down(None, "No URL configured.");
    };
    let url = match Url::parse(url_text) {
        Ok(url) => url,
        Err(error) => return CheckResult::down(None, format!("Invalid URL: {error}")),
    };
    let method = match Method::from_bytes(monitor.method.as_bytes()) {
        Ok(method) => method,
        Err(_) => return CheckResult::down(None, "Invalid HTTP method."),
    };
    let client = http_client(monitor.ignore_tls, monitor.follow_redirects);
    let mut request = client
        .request(method.clone(), url.clone())
        .timeout(Duration::from_secs_f64(monitor.timeout_seconds));
    if let Some(headers) = monitor
        .headers_json
        .as_deref()
        .and_then(|text| serde_json::from_str::<Value>(text).ok())
        .and_then(|value| value.as_object().cloned())
    {
        for (key, value) in headers {
            if let Some(value) = value.as_str() {
                if let (Ok(name), Ok(value)) = (
                    reqwest::header::HeaderName::from_bytes(key.as_bytes()),
                    reqwest::header::HeaderValue::from_str(value),
                ) {
                    request = request.header(name, value);
                }
            }
        }
    }
    if let Some(body) = &monitor.body {
        if !body.is_empty() {
            request = request.body(body.clone());
        }
    }
    let started = Instant::now();
    let response = match request.send().await {
        Ok(response) => response,
        Err(error) => {
            let elapsed = started.elapsed().as_secs_f64() * 1000.0;
            return CheckResult::down(Some(round_ms(elapsed)), friendly_reqwest_error(&error));
        }
    };
    let code = response.status().as_u16();
    let final_url = response.url().clone();
    let content_type = response
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .unwrap_or("")
        .to_string();
    let body = match read_body_limited(response, MAX_BODY_BYTES).await {
        Ok(body) => body,
        Err(error) => {
            let elapsed = started.elapsed().as_secs_f64() * 1000.0;
            return CheckResult {
                status: "down".to_string(),
                response_ms: Some(round_ms(elapsed)),
                status_code: Some(code as i64),
                message: format!("Could not read response body: {error}"),
                ssl_expiry: None,
            };
        }
    };
    let elapsed = started.elapsed().as_secs_f64() * 1000.0;
    let accepted = status_accepted(code, &monitor.accepted_status_codes);
    let mut ssl_expiry = None;
    if fetch_certificate && final_url.scheme() == "https" {
        if let Some(host) = final_url.host_str() {
            let port = final_url.port_or_known_default().unwrap_or(443);
            ssl_expiry =
                fetch_ssl_expiry(host, port, monitor.timeout_seconds, monitor.ignore_tls).await;
        }
    }
    if !accepted {
        return CheckResult {
            status: "down".to_string(),
            response_ms: Some(round_ms(elapsed)),
            status_code: Some(code as i64),
            message: format!("Unexpected HTTP status {code}."),
            ssl_expiry,
        };
    }
    let truncated_note = if body.truncated {
        " Response body was larger than 10 MB and was truncated."
    } else {
        ""
    };
    if monitor.monitor_type == "keyword" {
        if body.truncated {
            return CheckResult {
                status: "down".to_string(),
                response_ms: Some(round_ms(elapsed)),
                status_code: Some(code as i64),
                message: format!(
                    "HTTP {code}, but the response body exceeded 10 MB and the keyword could not be evaluated."
                ),
                ssl_expiry,
            };
        }
        let decoded = decode_body(&body.bytes, &content_type);
        let keyword = monitor.keyword.as_deref().unwrap_or("");
        let haystack = if monitor.keyword_case_sensitive {
            decoded
        } else {
            decoded.to_lowercase()
        };
        let needle = if monitor.keyword_case_sensitive {
            keyword.to_string()
        } else {
            keyword.to_lowercase()
        };
        let found = haystack.contains(&needle);
        let passed = if monitor.keyword_type == "not_contains" {
            !found
        } else {
            found
        };
        if !passed {
            return CheckResult {
                status: "down".to_string(),
                response_ms: Some(round_ms(elapsed)),
                status_code: Some(code as i64),
                message: if monitor.keyword_type == "not_contains" {
                    format!("HTTP {code}, but forbidden keyword was found.")
                } else {
                    format!("HTTP {code}, but keyword was not found.")
                },
                ssl_expiry,
            };
        }
        return CheckResult {
            status: "up".to_string(),
            response_ms: Some(round_ms(elapsed)),
            status_code: Some(code as i64),
            message: if monitor.keyword_type == "not_contains" {
                format!("HTTP {code}, forbidden keyword was not found.{truncated_note}")
            } else {
                format!("HTTP {code}, keyword matched.{truncated_note}")
            },
            ssl_expiry,
        };
    }
    CheckResult {
        status: "up".to_string(),
        response_ms: Some(round_ms(elapsed)),
        status_code: Some(code as i64),
        message: format!("HTTP {code} in {} ms.{truncated_note}", round_ms(elapsed)),
        ssl_expiry,
    }
}

const MAX_BODY_BYTES: usize = 10 * 1024 * 1024;

struct BodyRead {
    bytes: Vec<u8>,
    truncated: bool,
}

fn decode_body(bytes: &[u8], content_type: &str) -> String {
    let charset = content_type
        .split(';')
        .map(str::trim)
        .find_map(|part| part.strip_prefix("charset="))
        .map(|value| value.trim_matches('"'))
        .unwrap_or("utf-8");
    let encoding = Encoding::for_label(charset.as_bytes()).unwrap_or(UTF_8);
    let (text, _, _) = encoding.decode(bytes);
    text.into_owned()
}

async fn read_body_limited(
    mut response: reqwest::Response,
    limit: usize,
) -> Result<BodyRead, reqwest::Error> {
    let mut bytes = Vec::new();
    let mut truncated = false;
    while let Some(chunk) = response.chunk().await? {
        let remaining = limit.saturating_sub(bytes.len());
        if remaining == 0 {
            truncated = true;
            break;
        }
        if chunk.len() > remaining {
            bytes.extend_from_slice(&chunk[..remaining]);
            truncated = true;
            break;
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(BodyRead { bytes, truncated })
}

fn friendly_reqwest_error(error: &reqwest::Error) -> String {
    if error.is_timeout() {
        "Request timed out.".to_string()
    } else if error.is_connect() {
        format!("Connection failed: {error}")
    } else if error.is_redirect() {
        "Too many redirects.".to_string()
    } else {
        format!("Request failed: {error}")
    }
}

async fn check_tcp(monitor: &Monitor) -> CheckResult {
    let Some(host) = monitor.hostname.as_deref() else {
        return CheckResult::down(None, "No hostname configured.");
    };
    let Some(port) = monitor.port else {
        return CheckResult::down(None, "No port configured.");
    };
    let started = Instant::now();
    match timeout(
        Duration::from_secs_f64(monitor.timeout_seconds),
        TcpStream::connect((host, port as u16)),
    )
    .await
    {
        Ok(Ok(stream)) => {
            drop(stream);
            CheckResult::up(
                started.elapsed().as_secs_f64() * 1000.0,
                None,
                format!("TCP connection to {host}:{port} succeeded."),
            )
        }
        Ok(Err(error)) => CheckResult::down(
            Some(round_ms(started.elapsed().as_secs_f64() * 1000.0)),
            format!("TCP connection failed: {error}"),
        ),
        Err(_) => CheckResult::down(
            Some(round_ms(started.elapsed().as_secs_f64() * 1000.0)),
            "TCP connection timed out.",
        ),
    }
}

async fn check_udp(monitor: &Monitor) -> CheckResult {
    let Some(host) = monitor.hostname.as_deref() else {
        return CheckResult::down(None, "No hostname configured.");
    };
    let Some(port) = monitor.port else {
        return CheckResult::down(None, "No UDP port configured.");
    };
    let addresses = match timeout(
        Duration::from_secs_f64(monitor.timeout_seconds),
        tokio::net::lookup_host((host, port as u16)),
    )
    .await
    {
        Ok(Ok(addresses)) => addresses.collect::<Vec<_>>(),
        Ok(Err(error)) => {
            return CheckResult::down(None, format!("Could not resolve {host}: {error}"));
        }
        Err(_) => return CheckResult::down(None, "UDP hostname resolution timed out."),
    };
    let Some(address) = addresses.first().copied() else {
        return CheckResult::down(None, "No addresses returned.");
    };
    let bind_address = if address.is_ipv4() {
        "0.0.0.0:0"
    } else {
        "[::]:0"
    };
    let socket = match tokio::net::UdpSocket::bind(bind_address).await {
        Ok(socket) => socket,
        Err(error) => {
            return CheckResult::down(None, format!("Could not open UDP socket: {error}"));
        }
    };
    if let Err(error) = socket.connect(address).await {
        return CheckResult::down(None, format!("Could not connect UDP socket: {error}"));
    }
    let payload = monitor.udp_payload.as_deref().unwrap_or("ping").as_bytes();
    let started = Instant::now();
    if let Err(error) = socket.send(payload).await {
        return CheckResult::down(
            Some(round_ms(started.elapsed().as_secs_f64() * 1000.0)),
            format!("UDP send failed: {error}"),
        );
    }
    let expect_response = monitor.udp_expect_response;
    let wait_seconds = if expect_response {
        monitor.timeout_seconds
    } else {
        monitor.timeout_seconds.clamp(0.1, 0.5)
    };
    let mut buffer = [0u8; 4096];
    match timeout(
        Duration::from_secs_f64(wait_seconds),
        socket.recv(&mut buffer),
    )
    .await
    {
        Ok(Ok(size)) => CheckResult::up(
            started.elapsed().as_secs_f64() * 1000.0,
            None,
            format!("UDP response received from {host}:{port} ({size} bytes)."),
        ),
        Ok(Err(error)) => CheckResult::down(
            Some(round_ms(started.elapsed().as_secs_f64() * 1000.0)),
            format!("UDP check failed: {error}"),
        ),
        Err(_) if expect_response => CheckResult::down(
            Some(round_ms(started.elapsed().as_secs_f64() * 1000.0)),
            format!("No UDP response from {host}:{port}."),
        ),
        Err(_) => CheckResult::up(
            started.elapsed().as_secs_f64() * 1000.0,
            None,
            format!("UDP datagram sent to {host}:{port} (no response required)."),
        ),
    }
}

async fn check_gamedig(monitor: &Monitor) -> CheckResult {
    let Some(host) = monitor.hostname.as_deref() else {
        return CheckResult::down(None, "No hostname configured.");
    };
    let Some(game_key) = monitor.game_key.as_deref() else {
        return CheckResult::down(None, "No GameDig game configured.");
    };
    let Some(game) = gamedig::GAMES.get(game_key) else {
        return CheckResult::down(None, format!("Unknown GameDig game: {game_key}"));
    };
    let port = monitor
        .port
        .and_then(|port| u16::try_from(port).ok())
        .unwrap_or(game.default_port);
    let started = Instant::now();
    let addresses = match timeout(
        Duration::from_secs_f64(monitor.timeout_seconds),
        tokio::net::lookup_host((host, port)),
    )
    .await
    {
        Ok(Ok(addresses)) => addresses.take(3).collect::<Vec<_>>(),
        Ok(Err(error)) => {
            return CheckResult::down(None, format!("Could not resolve {host}: {error}"));
        }
        Err(_) => return CheckResult::down(None, "GameDig hostname resolution timed out."),
    };
    if addresses.is_empty() {
        return CheckResult::down(None, "No addresses returned.");
    }
    let timeout_seconds = monitor.timeout_seconds;
    let game_name = game.name;
    let mut last_error = String::new();
    for address in addresses {
        let key = game_key.to_string();
        let query = tokio::task::spawn_blocking(move || {
            let Some(game) = gamedig::GAMES.get(&key) else {
                return Err("Unknown GameDig game.".to_string());
            };
            let settings = gamedig::TimeoutSettings::new(
                Some(Duration::from_secs_f64(timeout_seconds)),
                Some(Duration::from_secs_f64(timeout_seconds)),
                Some(Duration::from_secs_f64(timeout_seconds)),
                0,
            )
            .map_err(|error| format!("Invalid GameDig timeout: {error}"))?;
            gamedig::query_with_timeout(game, &address.ip(), Some(address.port()), Some(settings))
                .map(|response| {
                    let server_name = response
                        .name()
                        .or_else(|| response.description())
                        .unwrap_or("Unnamed server");
                    let map = response.map().unwrap_or("unknown map");
                    let players = response.players_online();
                    let maximum = response.players_maximum();
                    format!(
                        "{game_name} responded: {server_name} · {map} · {players}/{maximum} players"
                    )
                })
                .map_err(|error| error.to_string())
        })
        .await;
        match query {
            Ok(Ok(message)) => {
                return CheckResult::up(started.elapsed().as_secs_f64() * 1000.0, None, message);
            }
            Ok(Err(error)) => last_error = error,
            Err(error) => last_error = format!("GameDig task failed: {error}"),
        }
    }
    CheckResult::down(
        Some(round_ms(started.elapsed().as_secs_f64() * 1000.0)),
        format!("GameDig query failed: {last_error}"),
    )
}

async fn check_ping(monitor: &Monitor) -> CheckResult {
    let Some(host) = monitor.hostname.as_deref() else {
        return CheckResult::down(None, "No hostname configured.");
    };
    let wait = monitor.timeout_seconds.max(1.0).ceil() as u64;
    let started = Instant::now();
    let command = tokio::process::Command::new("ping")
        .arg("-c")
        .arg("1")
        .arg("-W")
        .arg(wait.to_string())
        .arg(host)
        .output();
    let output = match timeout(
        Duration::from_secs_f64(monitor.timeout_seconds + 2.0),
        command,
    )
    .await
    {
        Ok(Ok(output)) => output,
        Ok(Err(error)) => {
            return CheckResult::down(None, format!("Could not run ping: {error}"));
        }
        Err(_) => return CheckResult::down(None, "Ping timed out."),
    };
    let elapsed = started.elapsed().as_secs_f64() * 1000.0;
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    if output.status.success() {
        let reported = parse_ping_time(&stdout).unwrap_or(round_ms(elapsed));
        CheckResult::up(reported, None, format!("Ping to {host} succeeded."))
    } else {
        let detail = if !stderr.trim().is_empty() {
            stderr.trim()
        } else {
            stdout.trim()
        };
        CheckResult::down(
            Some(round_ms(elapsed)),
            format!("Ping failed: {}", truncate(detail, 180)),
        )
    }
}

fn parse_ping_time(output: &str) -> Option<f64> {
    for part in output.split_whitespace() {
        if let Some(value) = part.strip_prefix("time=") {
            return value.trim_end_matches("ms").parse::<f64>().ok();
        }
    }
    None
}

async fn check_dns(monitor: &Monitor) -> CheckResult {
    let Some(host) = monitor.hostname.as_deref() else {
        return CheckResult::down(None, "No hostname configured.");
    };
    let record_type = monitor.dns_record_type.to_ascii_uppercase();
    let started = Instant::now();
    let mut command = tokio::process::Command::new("dig");
    command.arg("+short").arg("+tries=1").arg(format!(
        "+time={}",
        monitor.timeout_seconds.max(1.0).ceil() as u64
    ));
    if let Some(resolver) = &monitor.dns_resolver {
        command.arg(format!("@{resolver}"));
    }
    command.arg(&record_type).arg(host);
    let output = match timeout(
        Duration::from_secs_f64(monitor.timeout_seconds + 2.0),
        command.output(),
    )
    .await
    {
        Ok(Ok(output)) => Some(output),
        Ok(Err(error)) if error.kind() == std::io::ErrorKind::NotFound => None,
        Ok(Err(error)) => {
            return CheckResult::down(None, format!("Could not run dig: {error}"));
        }
        Err(_) => return CheckResult::down(None, "DNS lookup timed out."),
    };
    if let Some(output) = output {
        let elapsed = started.elapsed().as_secs_f64() * 1000.0;
        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);
        if output.status.success() && !stdout.trim().is_empty() {
            let first = stdout.lines().next().unwrap_or("").trim().to_string();
            return CheckResult::up(
                elapsed,
                None,
                format!("{record_type} record found: {}", truncate(&first, 120)),
            );
        }
        let detail = if !stderr.trim().is_empty() {
            stderr.trim().to_string()
        } else if stdout.trim().is_empty() {
            "No records returned.".to_string()
        } else {
            stdout.trim().to_string()
        };
        return CheckResult::down(
            Some(round_ms(elapsed)),
            format!("DNS lookup failed: {}", truncate(&detail, 180)),
        );
    }
    if matches!(record_type.as_str(), "A" | "AAAA") {
        if monitor.dns_resolver.is_some() {
            return CheckResult::down(
                None,
                "Custom DNS resolvers require the dig command to be installed.",
            );
        }
        let started = Instant::now();
        match timeout(
            Duration::from_secs_f64(monitor.timeout_seconds),
            tokio::net::lookup_host((host, 0)),
        )
        .await
        {
            Ok(Ok(addresses)) => {
                let want_v4 = record_type == "A";
                match addresses.into_iter().find(|address| {
                    if want_v4 {
                        address.is_ipv4()
                    } else {
                        address.is_ipv6()
                    }
                }) {
                    Some(address) => CheckResult::up(
                        started.elapsed().as_secs_f64() * 1000.0,
                        None,
                        format!("Resolved {host} to {}.", address.ip()),
                    ),
                    None => {
                        CheckResult::down(None, format!("No {record_type} addresses returned."))
                    }
                }
            }
            Ok(Err(error)) => CheckResult::down(
                Some(round_ms(started.elapsed().as_secs_f64() * 1000.0)),
                format!("DNS lookup failed: {error}"),
            ),
            Err(_) => CheckResult::down(None, "DNS lookup timed out."),
        }
    } else {
        CheckResult::down(
            None,
            format!("{record_type} lookups need the dig command installed."),
        )
    }
}

static TLS_CLIENT_CONFIG: LazyLock<Arc<ClientConfig>> = LazyLock::new(|| {
    let mut roots = RootCertStore::empty();
    roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    Arc::new(
        ClientConfig::builder()
            .with_root_certificates(roots)
            .with_no_client_auth(),
    )
});

pub async fn fetch_ssl_expiry(
    host: &str,
    port: u16,
    timeout_seconds: f64,
    insecure: bool,
) -> Option<String> {
    if insecure {
        return fetch_ssl_expiry_insecure(host, port, timeout_seconds).await;
    }
    let connector = TlsConnector::from(TLS_CLIENT_CONFIG.clone());
    let stream = timeout(
        Duration::from_secs_f64(timeout_seconds),
        TcpStream::connect((host, port)),
    )
    .await
    .ok()?
    .ok()?;
    let server_name = ServerName::try_from(host.to_string()).ok()?;
    let tls = timeout(
        Duration::from_secs_f64(timeout_seconds),
        connector.connect(server_name, stream),
    )
    .await
    .ok()?
    .ok()?;
    let certificates = tls.get_ref().1.peer_certificates()?;
    let der = certificates.first()?;
    parse_certificate_expiry(der.as_ref())
}

async fn fetch_ssl_expiry_insecure(host: &str, port: u16, timeout_seconds: f64) -> Option<String> {
    let connector = native_tls::TlsConnector::builder()
        .danger_accept_invalid_certs(true)
        .danger_accept_invalid_hostnames(true)
        .build()
        .ok()?;
    let connector = NativeTlsConnector::from(connector);
    let stream = timeout(
        Duration::from_secs_f64(timeout_seconds),
        TcpStream::connect((host, port)),
    )
    .await
    .ok()?
    .ok()?;
    let tls = timeout(
        Duration::from_secs_f64(timeout_seconds),
        connector.connect(host, stream),
    )
    .await
    .ok()?
    .ok()?;
    let certificate = tls.get_ref().peer_certificate().ok()??;
    parse_certificate_expiry(&certificate.to_der().ok()?)
}

fn parse_certificate_expiry(der: &[u8]) -> Option<String> {
    let (_, certificate) = x509_parser::parse_x509_certificate(der).ok()?;
    let timestamp = certificate.validity().not_after.timestamp();
    let expires = DateTime::<Utc>::from_timestamp(timestamp, 0)?;
    Some(iso(&expires))
}

pub fn parse_accepted_codes(spec: &str) -> anyhow::Result<Vec<(u16, u16)>> {
    let mut ranges = Vec::new();
    for part in spec.split(',') {
        let part = part.trim();
        if part.is_empty() {
            continue;
        }
        if part.len() == 3 && part.ends_with("xx") {
            let prefix: u16 = part[..1]
                .parse()
                .with_context(|| format!("Invalid status code: {part}"))?;
            if prefix > 5 {
                bail!("Invalid status code range: {part}");
            }
            ranges.push((prefix * 100, prefix * 100 + 99));
            continue;
        }
        if let Some((low, high)) = part.split_once('-') {
            let low: u16 = low.trim().parse().context("Invalid status code range")?;
            let high: u16 = high.trim().parse().context("Invalid status code range")?;
            if !(100..=599).contains(&low) || !(100..=599).contains(&high) || low > high {
                bail!("Invalid status code range: {part}");
            }
            ranges.push((low, high));
        } else {
            let code: u16 = part
                .parse()
                .with_context(|| format!("Invalid status code: {part}"))?;
            if !(100..=599).contains(&code) {
                bail!("Invalid status code: {part}");
            }
            ranges.push((code, code));
        }
    }
    if ranges.is_empty() {
        bail!("At least one accepted status code is required.");
    }
    Ok(ranges)
}

pub fn status_accepted(code: u16, spec: &str) -> bool {
    parse_accepted_codes(spec)
        .map(|ranges| {
            ranges
                .iter()
                .any(|(low, high)| (*low..=*high).contains(&code))
        })
        .unwrap_or(false)
}

pub fn ssl_days_left(expiry: Option<&str>) -> Option<i64> {
    let expiry = expiry.and_then(crate::util::parse_iso)?;
    Some((expiry - Utc::now()).num_days())
}

pub fn error_result(error: anyhow::Error) -> CheckResult {
    CheckResult::down(None, format!("Check error: {error}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_status_code_ranges() {
        assert!(status_accepted(200, "200-299"));
        assert!(status_accepted(204, "200-299, 301"));
        assert!(status_accepted(301, "200-299,301"));
        assert!(!status_accepted(500, "200-299"));
        assert!(status_accepted(302, "3xx"));
        assert!(parse_accepted_codes("nope").is_err());
    }

    #[test]
    fn parses_ping_times() {
        let output = "64 bytes from 1.1.1.1: icmp_seq=1 ttl=57 time=12.3 ms";
        assert_eq!(parse_ping_time(output), Some(12.3));
    }
}
