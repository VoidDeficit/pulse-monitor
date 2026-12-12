use minijinja::value::Value;
use minijinja::{AutoEscape, Environment};

use crate::util::{
    UTC_FORMAT, bar_style, duration_between, format_date, format_datetime, humanize_duration,
    month_label, percent, response_label, status_label, truncate,
};

fn value_f64(value: &Value) -> Option<f64> {
    if value.is_none() || value.is_undefined() {
        return None;
    }
    value
        .as_i64()
        .map(|number| number as f64)
        .or_else(|| value.to_string().parse::<f64>().ok())
}

pub fn environment() -> Environment<'static> {
    let mut env = Environment::new();
    env.set_auto_escape_callback(|name| {
        if name.ends_with(".html") {
            AutoEscape::Html
        } else {
            AutoEscape::None
        }
    });
    env.set_undefined_behavior(minijinja::UndefinedBehavior::Lenient);
    env.add_template("base.html", include_str!("../../templates/base.html"))
        .expect("base template");
    env.add_template("status.html", include_str!("../../templates/status.html"))
        .expect("status template");
    env.add_template("history.html", include_str!("../../templates/history.html"))
        .expect("history template");
    env.add_template(
        "announcements.html",
        include_str!("../../templates/announcements.html"),
    )
    .expect("announcements template");
    env.add_template("admin.html", include_str!("../../templates/admin.html"))
        .expect("admin template");
    env.add_template("login.html", include_str!("../../templates/login.html"))
        .expect("login template");
    env.add_template("error.html", include_str!("../../templates/error.html"))
        .expect("error template");
    env.add_template(
        "unsubscribe.html",
        include_str!("../../templates/unsubscribe.html"),
    )
    .expect("unsubscribe template");
    env.add_template(
        "partials/public_header.html",
        include_str!("../../templates/partials/public_header.html"),
    )
    .expect("public header");
    env.add_template(
        "partials/public_footer.html",
        include_str!("../../templates/partials/public_footer.html"),
    )
    .expect("public footer");
    env.add_template(
        "partials/public_dialogs.html",
        include_str!("../../templates/partials/public_dialogs.html"),
    )
    .expect("public dialogs");
    env.add_template(
        "partials/history_list.html",
        include_str!("../../templates/partials/history_list.html"),
    )
    .expect("history list");
    env.add_template(
        "partials/history_controls.html",
        include_str!("../../templates/partials/history_controls.html"),
    )
    .expect("history controls");

    env.add_filter("dt", |value: Value| {
        format_datetime(value.as_str(), UTC_FORMAT)
    });
    env.add_filter("date", |value: Value| format_date(value.as_str()));
    env.add_filter("duration", |value: Value| humanize_duration(value.as_i64()));
    env.add_filter("uptime", |value: Value| percent(value_f64(&value), 2));
    env.add_filter("percent", |value: Value| percent(value_f64(&value), 2));
    env.add_filter("response", |value: Value| response_label(value_f64(&value)));
    env.add_filter("status_label", |value: Value| {
        status_label(value.as_str().unwrap_or(""))
    });
    env.add_filter("group_label", |value: Value| {
        match value.as_str().unwrap_or("") {
            "up" | "operational" => "Operational",
            "down" => "Outage",
            "degraded" => "Degraded",
            "maintenance" => "Maintenance",
            "pending" => "Pending",
            "paused" => "Paused",
            _ => "Operational",
        }
    });
    env.add_filter("overall_short", |value: Value| {
        match value.as_str().unwrap_or("") {
            "operational" => "Operational",
            "down" => "Outage",
            "degraded" => "Degraded",
            "maintenance" => "Maintenance",
            "pending" => "Pending",
            _ => "Operational",
        }
    });
    env.add_filter("incident_label", |value: Value| {
        match value.as_str().unwrap_or("") {
            "investigating" => "Investigating".to_string(),
            "identified" => "Identified".to_string(),
            "monitoring" => "Monitoring".to_string(),
            "resolved" => "Resolved".to_string(),
            other => other.to_string(),
        }
    });
    env.add_filter("month_label", |value: Value| {
        month_label(value.as_str().unwrap_or(""))
    });
    env.add_filter("day_num", |value: Value| {
        format_datetime(value.as_str(), "%d")
    });
    env.add_filter("month_abbr", |value: Value| {
        format_datetime(value.as_str(), "%b")
    });
    env.add_filter("weekday_abbr", |value: Value| {
        format_datetime(value.as_str(), "%a")
    });
    env.add_filter("year_num", |value: Value| {
        format_datetime(value.as_str(), "%Y")
    });
    env.add_filter("time_hm", |value: Value| {
        format_datetime(value.as_str(), "%H:%M")
    });
    env.add_filter("duration_between", |start: Value, end: Value| {
        duration_between(start.as_str(), end.as_str())
    });
    env.add_filter("bar_style", |up: Value, degraded: Value, down: Value| {
        bar_style(
            up.as_i64().unwrap_or(0),
            degraded.as_i64().unwrap_or(0),
            down.as_i64().unwrap_or(0),
        )
    });
    env.add_filter("urlencode", |value: Value| {
        let encoded: String =
            url::form_urlencoded::byte_serialize(value.as_str().unwrap_or("").as_bytes()).collect();
        encoded
    });
    env.add_filter("truncate", |value: Value, length: Option<usize>| {
        truncate(value.as_str().unwrap_or(""), length.unwrap_or(120))
    });
    env
}
