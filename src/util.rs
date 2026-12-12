use chrono::{DateTime, Duration as ChronoDuration, NaiveDate, SecondsFormat, TimeZone, Utc};
use serde_json::Value;

pub const UTC_FORMAT: &str = "%b %d, %Y %H:%M UTC";

pub fn now() -> DateTime<Utc> {
    Utc::now()
}

pub fn now_iso() -> String {
    iso(&now())
}

pub fn iso(value: &DateTime<Utc>) -> String {
    value.to_rfc3339_opts(SecondsFormat::Secs, true)
}

pub fn parse_iso(value: &str) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(value)
        .ok()
        .map(|parsed| parsed.with_timezone(&Utc))
}

pub fn format_datetime(value: Option<&str>, fmt: &str) -> String {
    value
        .and_then(parse_iso)
        .map(|dt| dt.format(fmt).to_string())
        .unwrap_or_else(|| "—".to_string())
}

pub fn format_date(value: Option<&str>) -> String {
    format_datetime(value, "%b %d, %Y")
}

pub fn humanize_duration(seconds: Option<i64>) -> String {
    let mut seconds = seconds.unwrap_or(0).max(0);
    if seconds < 60 {
        return format!("{seconds}s");
    }
    let minutes = seconds / 60;
    seconds %= 60;
    if minutes < 60 {
        return if seconds > 0 {
            format!("{minutes}m {seconds}s")
        } else {
            format!("{minutes}m")
        };
    }
    let hours = minutes / 60;
    let minutes = minutes % 60;
    if hours < 24 {
        return if minutes > 0 {
            format!("{hours}h {minutes}m")
        } else {
            format!("{hours}h")
        };
    }
    let days = hours / 24;
    let hours = hours % 24;
    if hours > 0 {
        format!("{days}d {hours}h")
    } else {
        format!("{days}d")
    }
}

pub fn duration_between(start: Option<&str>, end: Option<&str>) -> String {
    match (start.and_then(parse_iso), end.and_then(parse_iso)) {
        (Some(start), Some(end)) => humanize_duration(Some((end - start).num_seconds())),
        _ => "—".to_string(),
    }
}

pub fn humanize_ago(value: Option<&str>) -> String {
    let Some(dt) = value.and_then(parse_iso) else {
        return "Never".to_string();
    };
    let diff = (now() - dt).num_seconds().max(0);
    format!("{} ago", humanize_duration(Some(diff)))
}

pub fn contrast_fg(hex: &str) -> &'static str {
    let value = hex.trim_start_matches('#');
    if value.len() != 6 {
        return "#ffffff";
    }
    let Ok(r) = u8::from_str_radix(&value[0..2], 16) else {
        return "#ffffff";
    };
    let Ok(g) = u8::from_str_radix(&value[2..4], 16) else {
        return "#ffffff";
    };
    let Ok(b) = u8::from_str_radix(&value[4..6], 16) else {
        return "#ffffff";
    };
    let channel = |value: u8| {
        let value = value as f64 / 255.0;
        if value <= 0.04045 {
            value / 12.92
        } else {
            ((value + 0.055) / 1.055).powf(2.4)
        }
    };
    let luminance = 0.2126 * channel(r) + 0.7152 * channel(g) + 0.0722 * channel(b);
    if luminance > 0.179 {
        "#0a0a0a"
    } else {
        "#ffffff"
    }
}

pub fn percent(value: Option<f64>, digits: usize) -> String {
    match value {
        Some(value) => format!("{value:.digits$}%"),
        None => "—".to_string(),
    }
}

pub fn bar_style(up: i64, degraded: i64, down: i64) -> String {
    let up = up.max(0);
    let degraded = degraded.max(0);
    let down = down.max(0);
    let total = up + degraded + down;
    if total == 0 {
        return String::new();
    }
    let down_end = down as f64 / total as f64 * 100.0;
    let degraded_end = (down + degraded) as f64 / total as f64 * 100.0;
    format!(
        "background:linear-gradient(to top,var(--down) 0%,var(--down) {down_end:.3}%,\
         var(--degraded) {down_end:.3}%,var(--degraded) {degraded_end:.3}%,\
         var(--ok) {degraded_end:.3}%,var(--ok) 100%)"
    )
}

pub fn response_label(value: Option<f64>) -> String {
    match value {
        Some(ms) if ms < 1000.0 => format!("{ms:.0} ms"),
        Some(ms) => format!("{:.2} s", ms / 1000.0),
        None => "—".to_string(),
    }
}

pub fn short_number(value: i64) -> String {
    if value >= 1_000_000 {
        format!("{:.1}M", value as f64 / 1_000_000.0)
    } else if value >= 1_000 {
        format!("{:.1}k", value as f64 / 1_000.0)
    } else {
        value.to_string()
    }
}

pub fn html_escape(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#x27;")
}

pub fn xml_escape(value: &str) -> String {
    value
        .chars()
        .filter(|character| {
            matches!(
                *character,
                '\u{9}' | '\u{A}' | '\u{D}'
                    | '\u{20}'..='\u{D7FF}'
                    | '\u{E000}'..='\u{FFFD}'
                    | '\u{10000}'..='\u{10FFFF}'
            )
        })
        .collect::<String>()
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

pub fn text_html(value: Option<&str>) -> String {
    let Some(value) = value else {
        return String::new();
    };
    value
        .split("\n\n")
        .filter(|paragraph| !paragraph.trim().is_empty())
        .map(|paragraph| format!("<p>{}</p>", html_escape(paragraph).replace('\n', "<br>")))
        .collect()
}

pub fn truncate(value: &str, length: usize) -> String {
    let trimmed = value.trim();
    if trimmed.chars().count() <= length {
        return trimmed.to_string();
    }
    let cut: String = trimmed.chars().take(length.saturating_sub(1)).collect();
    format!("{}…", cut.trim_end())
}

pub fn slugify(value: &str) -> String {
    let mut slug = String::new();
    let mut last_dash = false;
    for ch in value.trim().to_lowercase().chars() {
        if ch.is_ascii_alphanumeric() {
            slug.push(ch);
            last_dash = false;
        } else if !last_dash && !slug.is_empty() {
            slug.push('-');
            last_dash = true;
        }
        if slug.chars().count() >= 80 {
            break;
        }
    }
    let slug = slug.trim_matches('-').to_string();
    if slug.is_empty() {
        "status".to_string()
    } else {
        slug
    }
}

pub fn day_range(days: i64) -> Vec<String> {
    let days = days.max(1);
    let end = now().date_naive();
    let start = end - ChronoDuration::days(days - 1);
    (0..days)
        .map(|offset| {
            (start + ChronoDuration::days(offset))
                .format("%Y-%m-%d")
                .to_string()
        })
        .collect()
}

pub fn day_key(value: &str) -> String {
    value.get(0..10).unwrap_or("").to_string()
}

pub fn month_key(value: &str) -> String {
    value.get(0..7).unwrap_or("").to_string()
}

pub fn month_label(key: &str) -> String {
    NaiveDate::parse_from_str(&format!("{key}-01"), "%Y-%m-%d")
        .map(|date| date.format("%B %Y").to_string())
        .unwrap_or_else(|_| key.to_string())
}

pub fn parse_boolish(value: &Value, default: bool) -> bool {
    match value {
        Value::Bool(value) => *value,
        Value::Number(number) => number.as_i64().unwrap_or(0) != 0,
        Value::String(text) => matches!(
            text.trim().to_ascii_lowercase().as_str(),
            "1" | "true" | "yes" | "on"
        ),
        Value::Null => default,
        _ => default,
    }
}

pub fn json_string(value: &str, fallback: &str) -> String {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        fallback.to_string()
    } else {
        trimmed.to_string()
    }
}

pub fn percent_value(up: i64, down: i64) -> Option<f64> {
    let total = up + down;
    if total <= 0 {
        None
    } else {
        Some(((up as f64 / total as f64) * 10_000.0).round() / 100.0)
    }
}

pub fn safe_json_for_html(value: &Value) -> String {
    serde_json::to_string(value)
        .unwrap_or_else(|_| "{}".to_string())
        .replace('<', "\\u003c")
        .replace('>', "\\u003e")
        .replace('&', "\\u0026")
        .replace('\u{2028}', "\\u2028")
        .replace('\u{2029}', "\\u2029")
}

pub fn status_label(status: &str) -> &'static str {
    match status {
        "up" => "Operational",
        "down" => "Down",
        "degraded" => "Degraded",
        "maintenance" => "Under maintenance",
        "paused" => "Paused",
        "pending" => "Pending",
        _ => "Unknown",
    }
}

pub fn overall_label(status: &str) -> &'static str {
    match status {
        "operational" => "All systems operational.",
        "degraded" => "Some systems are degraded.",
        "maintenance" => "Scheduled maintenance in progress.",
        "down" => "Major service outage.",
        _ => "Status unknown.",
    }
}

pub fn overall_description(status: &str, total: usize) -> String {
    match status {
        "operational" => {
            if total == 1 {
                "The tracked service is responding normally.".to_string()
            } else {
                format!("All {total} tracked services are responding normally.")
            }
        }
        "degraded" => "A service is responding slower than expected.".to_string(),
        "maintenance" => "A planned maintenance window is currently active.".to_string(),
        "down" => "One or more services are currently unavailable.".to_string(),
        _ => "Live service status will appear here.".to_string(),
    }
}

pub fn start_of_day(value: DateTime<Utc>) -> DateTime<Utc> {
    Utc.from_utc_datetime(&value.date_naive().and_hms_opt(0, 0, 0).unwrap())
}

pub fn seconds_between(start: Option<&str>, end: Option<&str>) -> i64 {
    let start = start.and_then(parse_iso);
    let end = end.and_then(parse_iso).unwrap_or_else(now);
    match start {
        Some(start) => (end - start).num_seconds().max(0),
        None => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn humanizes_durations() {
        assert_eq!(humanize_duration(Some(12)), "12s");
        assert_eq!(humanize_duration(Some(159)), "2m 39s");
        assert_eq!(humanize_duration(Some(3 * 3600 + 7 * 60)), "3h 7m");
        assert_eq!(humanize_duration(Some(86400 * 2 + 3600)), "2d 1h");
        assert_eq!(
            duration_between(Some("2026-12-04T10:00:00Z"), Some("2026-12-04T12:30:00Z")),
            "2h 30m"
        );
        assert_eq!(duration_between(None, Some("2026-12-04T12:30:00Z")), "—");
        assert!(bar_style(0, 0, 0).is_empty());
        assert!(bar_style(100, 0, 0).contains("var(--ok) 0.000%"));
        assert!(bar_style(99, 1, 1).contains("var(--down)"));
    }

    #[test]
    fn escapes_markup() {
        assert_eq!(html_escape("<script>"), "&lt;script&gt;");
    }

    #[test]
    fn computes_percentages() {
        assert_eq!(percent_value(999, 1), Some(99.9));
        assert_eq!(percent_value(0, 0), None);
    }
}
