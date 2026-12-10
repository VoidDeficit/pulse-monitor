use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Context, bail};
use chrono::{DateTime, Utc};
use reqwest::redirect::Policy;
use reqwest::{Client, Method};
use serde_json::Value;
use tokio::net::TcpStream;
use tokio::time::timeout;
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
        "ping" => check_ping(monitor).await,
        "dns" => check_dns(monitor).await,
        "push" => CheckResult::down(None, "Push monitors wait for an incoming heartbeat."),
        "manual" => CheckResult::up(0.0, None, "Manual component"),
        other => CheckResult::down(None, format!("Unsupported monitor type: {other}")),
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
    let Some(host) = url.host_str().map(str::to_string) else {
        return CheckResult::down(None, "URL has no hostname.");
    };
    let method = match Method::from_bytes(monitor.method.as_bytes()) {
        Ok(method) => method,
        Err(_) => return CheckResult::down(None, "Invalid HTTP method."),
    };
    let redirect = if monitor.follow_redirects {
        Policy::limited(5)
    } else {
        Policy::none()
    };
    let client = match Client::builder()
        .timeout(Duration::from_secs_f64(monitor.timeout_seconds))
        .redirect(redirect)
        .danger_accept_invalid_certs(monitor.ignore_tls)
        .user_agent("Pulse/1.0 (uptime monitor)")
        .build()
    {
        Ok(client) => client,
        Err(error) => return CheckResult::down(None, format!("HTTP client error: {error}")),
    };
    let mut request = client.request(method.clone(), url.clone());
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
    let elapsed = started.elapsed().as_secs_f64() * 1000.0;
    let accepted = status_accepted(code, &monitor.accepted_status_codes);
    let mut ssl_expiry = None;
    if fetch_certificate && url.scheme() == "https" {
        let port = url.port_or_known_default().unwrap_or(443);
        ssl_expiry = fetch_ssl_expiry(&host, port, monitor.timeout_seconds).await;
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
    if monitor.monitor_type == "keyword" {
        let keyword = monitor.keyword.as_deref().unwrap_or("");
        let body = match read_body_limited(response, 2 * 1024 * 1024).await {
            Ok(body) => body,
            Err(error) => {
                return CheckResult::down(
                    Some(round_ms(elapsed)),
                    format!("Could not read response: {error}"),
                );
            }
        };
        let haystack = if monitor.keyword_case_sensitive {
            body
        } else {
            body.to_lowercase()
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
            message: format!("HTTP {code}, keyword matched."),
            ssl_expiry,
        };
    }
    CheckResult {
        status: "up".to_string(),
        response_ms: Some(round_ms(elapsed)),
        status_code: Some(code as i64),
        message: format!("HTTP {code} in {} ms.", round_ms(elapsed)),
        ssl_expiry,
    }
}

async fn read_body_limited(
    mut response: reqwest::Response,
    limit: usize,
) -> Result<String, reqwest::Error> {
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await? {
        let remaining = limit.saturating_sub(body.len());
        if remaining == 0 {
            break;
        }
        body.extend_from_slice(&chunk[..chunk.len().min(remaining)]);
    }
    Ok(String::from_utf8_lossy(&body).to_string())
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
    let dig_available = std::process::Command::new("dig")
        .arg("-v")
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok();
    if dig_available {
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
            Ok(Ok(output)) => output,
            Ok(Err(error)) => {
                return CheckResult::down(None, format!("Could not run dig: {error}"));
            }
            Err(_) => return CheckResult::down(None, "DNS lookup timed out."),
        };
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
        let started = Instant::now();
        match timeout(
            Duration::from_secs_f64(monitor.timeout_seconds),
            tokio::net::lookup_host((host, 0)),
        )
        .await
        {
            Ok(Ok(mut addresses)) => match addresses.next() {
                Some(address) => CheckResult::up(
                    started.elapsed().as_secs_f64() * 1000.0,
                    None,
                    format!("Resolved {host} to {}.", address.ip()),
                ),
                None => CheckResult::down(None, "No addresses returned."),
            },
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

pub async fn fetch_ssl_expiry(host: &str, port: u16, timeout_seconds: f64) -> Option<String> {
    let mut roots = RootCertStore::empty();
    roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    let config = ClientConfig::builder()
        .with_root_certificates(roots)
        .with_no_client_auth();
    let connector = TlsConnector::from(Arc::new(config));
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
    let (_, certificate) = x509_parser::parse_x509_certificate(der.as_ref()).ok()?;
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
