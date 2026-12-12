const $ = (selector, root = document) => root.querySelector(selector);
const $$ = (selector, root = document) => Array.from(root.querySelectorAll(selector));

const STATUS_LABELS = {
  up: "Operational",
  down: "Down",
  degraded: "Degraded",
  maintenance: "Under maintenance",
  paused: "Paused",
  pending: "Pending",
  operational: "Operational",
};

const GROUP_LABELS = {
  up: "Operational",
  operational: "Operational",
  down: "Outage",
  degraded: "Degraded",
  maintenance: "Maintenance",
  pending: "Pending",
  paused: "Paused",
};

const INCIDENT_LABELS = {
  investigating: "Investigating",
  identified: "Identified",
  monitoring: "Monitoring",
  resolved: "Resolved",
};

function esc(value) {
  return String(value ?? "").replace(/[&<>"']/g, (character) => ({
    "&": "&amp;",
    "<": "&lt;",
    ">": "&gt;",
    '"': "&quot;",
    "'": "&#39;",
  }[character]));
}

function fmtPct(value) {
  return typeof value === "number" && Number.isFinite(value) ? `${value.toFixed(2)}%` : "—";
}

function fmtDuration(seconds) {
  const value = Math.max(0, Number(seconds) || 0);
  if (value < 60) return `${Math.round(value)}s`;
  const minutes = Math.floor(value / 60);
  if (minutes < 60) return `${minutes}m ${Math.round(value % 60)}s`;
  const hours = Math.floor(minutes / 60);
  if (hours < 24) return `${hours}h ${minutes % 60}m`;
  return `${Math.floor(hours / 24)}d ${hours % 24}h`;
}

function fmtUtc(value, withTime = true) {
  if (!value) return "—";
  const date = new Date(value);
  if (Number.isNaN(date.getTime())) return "—";
  return new Intl.DateTimeFormat("en-GB", {
    timeZone: "UTC",
    month: "short",
    day: "numeric",
    year: "numeric",
    ...(withTime ? { hour: "2-digit", minute: "2-digit", hour12: false } : {}),
  }).format(date) + (withTime ? " UTC" : "");
}

function toast(message, type = "ok") {
  const stack = $("#toast-stack");
  if (!stack) return;
  const node = document.createElement("div");
  node.className = `toast ${type === "error" ? "error" : "ok"}`;
  node.innerHTML = `<span class="status-dot ${type === "error" ? "status-down" : "status-up"}"></span><span>${esc(message)}</span>`;
  stack.appendChild(node);
  setTimeout(() => node.remove(), 4500);
}

function barClass(percentage) {
  if (percentage === null || percentage === undefined) return "bar-empty";
  if (percentage >= 99.9) return "bar-ok";
  if (percentage >= 99) return "bar-good";
  if (percentage >= 95) return "bar-degraded";
  if (percentage >= 90) return "bar-partial";
  return "bar-down";
}

function barStyle(up, degraded, down) {
  const total = up + degraded + down;
  if (!total) return "";
  const downEnd = (down / total) * 100;
  const degradedEnd = ((down + degraded) / total) * 100;
  return `background:linear-gradient(to top,var(--down) 0%,var(--down) ${downEnd.toFixed(3)}%,var(--degraded) ${downEnd.toFixed(3)}%,var(--degraded) ${degradedEnd.toFixed(3)}%,var(--ok) ${degradedEnd.toFixed(3)}%,var(--ok) 100%)`;
}

function openDialog(dialog) {
  if (!dialog) return;
  $$("dialog[open]").forEach((item) => {
    if (item !== dialog) item.close();
  });
  if (typeof dialog.showModal === "function") dialog.showModal();
  else dialog.setAttribute("open", "");
  document.body.classList.add("no-scroll");
}

function closeDialog(dialog) {
  if (!dialog) return;
  if (typeof dialog.close === "function") dialog.close();
  else dialog.removeAttribute("open");
  if (!$$("dialog[open]").length) document.body.classList.remove("no-scroll");
}

function setupDialogs() {
  $$("dialog").forEach((dialog) => {
    dialog.addEventListener("click", (event) => {
      if (event.target === dialog) closeDialog(dialog);
    });
    dialog.addEventListener("close", () => {
      if (!$$("dialog[open]").length) document.body.classList.remove("no-scroll");
    });
  });
  $$("[data-close-dialog]").forEach((button) => {
    button.addEventListener("click", () => closeDialog(button.closest("dialog")));
  });
  document.addEventListener("keydown", (event) => {
    if (event.key === "Escape") {
      const open = $("dialog[open]");
      if (open) closeDialog(open);
    }
  });
}

function setupTheme() {
  $$(".js-theme-toggle").forEach((button) => {
    button.addEventListener("click", () => {
      const dark = document.documentElement.classList.toggle("dark");
      try {
        localStorage.setItem("pulse-theme", dark ? "dark" : "light");
      } catch (error) {}
    });
  });
}

function setupGroups() {
  $$(".js-group-toggle").forEach((button) => {
    const card = button.closest(".group-card");
    if (!card) return;
    const key = `pulse-group-${card.dataset.groupId || "other"}`;
    let collapsed = false;
    try {
      collapsed = localStorage.getItem(key) === "1";
    } catch (error) {}
    if (collapsed) {
      card.classList.add("collapsed");
      button.setAttribute("aria-expanded", "false");
    }
    button.addEventListener("click", () => {
      const next = !card.classList.contains("collapsed");
      card.classList.toggle("collapsed", next);
      button.setAttribute("aria-expanded", String(!next));
      try {
        localStorage.setItem(key, next ? "1" : "0");
      } catch (error) {}
    });
  });
}

function setupSubscribe() {
  const dialog = $("#subscribe-dialog");
  const form = $("#subscribe-form");
  if (!dialog || !form) return;
  $$(".js-subscribe-open").forEach((button) => {
    button.addEventListener("click", () => {
      $("#subscribe-success").hidden = true;
      form.hidden = false;
      $("#subscribe-error").hidden = true;
      openDialog(dialog);
      setTimeout(() => $("#subscribe-email")?.focus(), 80);
    });
  });
  form.addEventListener("submit", async (event) => {
    event.preventDefault();
    const button = $("#subscribe-submit");
    const errorBox = $("#subscribe-error");
    errorBox.hidden = true;
    const email = $("#subscribe-email").value.trim();
    const website = $("#subscribe-website")?.value || "";
    if (!email) return;
    button.disabled = true;
    button.textContent = "Subscribing…";
    try {
      const response = await fetch("/api/subscribe", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ email, website }),
      });
      const payload = await response.json().catch(() => ({}));
      if (!response.ok) throw new Error(payload.error || "Could not subscribe right now.");
      form.hidden = true;
      $("#subscribe-success").hidden = false;
      $("#subscribe-success-title")?.focus();
    } catch (error) {
      errorBox.textContent = error.message;
      errorBox.hidden = false;
    } finally {
      button.disabled = false;
      button.textContent = "Subscribe";
    }
  });
}

let dialogRequestId = 0;

function detailHead({ eyebrow, status, label, subtitle }) {
  return `
    <div class="detail-head">
      <div>
        <span class="eyebrow">${esc(eyebrow)}</span>
        ${subtitle ? `<p class="detail-subtitle">${esc(subtitle)}</p>` : ""}
      </div>
      <span class="detail-status status-${esc(status)}"><span class="status-dot status-${esc(status)}"></span>${esc(label || STATUS_LABELS[status] || status)}</span>
    </div>`;
}

function monitorDialogContent(detail) {
  const monitor = detail.monitor;
  const history = Array.isArray(monitor.history) ? monitor.history : [];
  const checks = Array.isArray(detail.recent_checks) ? detail.recent_checks : [];
  const uptime = monitor.uptime_90d;
  const stats = [
    ["Uptime 24h", fmtPct(monitor.uptime_24h)],
    ["Uptime 7d", fmtPct(monitor.uptime_7d)],
    ["Uptime 30d", fmtPct(monitor.uptime_30d)],
    ["Uptime 90d", fmtPct(uptime)],
  ];
  const lastCheck = monitor.last_checked_at ? fmtUtc(monitor.last_checked_at) : "Never";
  const sslDays = detail.ssl_days_left;
  const sslLeft = typeof sslDays === "number"
    ? sslDays < 0
      ? "expired"
      : sslDays === 1
        ? "1 day left"
        : `${sslDays} days left`
    : "";
  const ssl = detail.ssl_expiry
    ? `${fmtUtc(detail.ssl_expiry, false)}${sslLeft ? ` · ${sslLeft}` : ""}`
    : "Not available";
  const checkRows = checks.length ? checks.slice(0, 14).map((check) => `
    <div class="check-row ${esc(check.in_maintenance ? "maintenance" : check.status)}">
      <span class="check-dot"></span>
      <span class="check-message">${esc(check.message || (check.in_maintenance ? "Maintenance check" : "No message"))}</span>
      <span class="check-meta">${esc(fmtUtc(check.checked_at))}</span>
    </div>`).join("") : `<div class="check-row"><span class="check-dot"></span><span class="check-message">No checks recorded yet.</span></div>`;
  const bars = history.map((bar) => {
    const barTitle = `${bar.date} · ${bar.percentage === null ? "No data" : fmtPct(bar.percentage)} uptime`;
    const up = Number(bar.up_count) || 0;
    const degraded = Number(bar.degraded_count) || 0;
    const down = Number(bar.down_count) || 0;
    return `<span class="bar ${barClass(bar.percentage)}" data-date="${esc(bar.date)}" data-day-uptime="${bar.percentage === null ? "" : bar.percentage}" data-count="${bar.count || 0}" data-up-count="${up}" data-down-count="${down}" data-degraded-count="${degraded}" data-maintenance-count="${Number(bar.maintenance_count) || 0}" data-monitor-name="${esc(monitor.name)}" data-interval="${esc(monitor.interval_seconds || 60)}" style="${esc(barStyle(up, degraded, down))}" title="${esc(barTitle)}"></span>`;
  }).join("");
  return `
    ${detailHead({
      eyebrow: monitor.type === "manual" ? "Manual component" : `${monitor.type} monitor`,
      status: monitor.status,
      subtitle: monitor.description || `Last check ${lastCheck}`,
    })}
    <div class="detail-stats">
      ${stats.map(([label, value]) => `<div class="detail-stat"><span>${esc(label)}</span><strong>${esc(value)}</strong></div>`).join("")}
    </div>
    <div class="detail-stats" style="grid-template-columns:repeat(2,minmax(0,1fr));margin-top:-12px">
      <div class="detail-stat"><span>Last check</span><strong style="font-size:12px;line-height:1.4">${esc(lastCheck)}</strong></div>
      <div class="detail-stat"><span>TLS certificate</span><strong style="font-size:12px;line-height:1.4">${esc(ssl)}</strong></div>
    </div>
    ${monitor.type === "push" ? `<div class="muted-box" style="margin-top:18px">This is a passive monitor. It stays up while heartbeats arrive at least every ${esc(fmtDuration(monitor.interval_seconds || 60))}.</div>` : ""}
    <div class="detail-section">
      <h4>90-day uptime <span>${esc(fmtPct(uptime))}</span></h4>
      <div class="detail-bars" role="img" aria-label="90-day uptime ${esc(fmtPct(uptime))}">
        ${bars}
      </div>
      <div class="bars-scale"><span>90 days ago</span><span>Today</span></div>
    </div>
    <div class="detail-section">
      <h4>Recent checks <span>${Math.min(14, checks.length)} of ${checks.length} shown</span></h4>
      <div class="checks-list">${checkRows}</div>
    </div>`;
}

async function showMonitor(id) {
  const dialog = $("#detail-dialog");
  const body = $("#detail-dialog-body");
  const requestId = ++dialogRequestId;
  openDialog(dialog);
  body.innerHTML = `<div class="empty-panel"><div class="is-loading" style="margin:0 auto 10px"></div>Loading monitor…</div>`;
  try {
    const response = await fetch(`/api/monitors/${encodeURIComponent(id)}`);
    if (!response.ok) throw new Error("Monitor not found.");
    const detail = await response.json();
    if (requestId !== dialogRequestId || !dialog.open) return;
    $("#detail-dialog-eyebrow").textContent = "Monitor detail";
    $("#detail-dialog-title").textContent = detail.monitor.name;
    body.innerHTML = monitorDialogContent(detail);
  } catch (error) {
    if (requestId === dialogRequestId && dialog.open) {
      body.innerHTML = `<div class="form-error">${esc(error.message)}</div>`;
    }
  }
}

function incidentDialogContent(incident) {
  const statusClass = incident.status === "resolved" ? "up" : "down";
  const updates = (incident.updates || []).slice().reverse().map((update) => `
    <div class="incident-update">
      <div class="update-head">
        <span class="update-status">${esc(INCIDENT_LABELS[update.status] || update.status)}</span>
        <span class="update-time">${esc(fmtUtc(update.created_at))}</span>
      </div>
      <p>${esc(update.message)}</p>
    </div>`).join("");
  return `
    ${detailHead({
      eyebrow: incident.auto ? "Automated incident" : "Incident",
      status: statusClass,
      label: incident.status === "resolved" ? "Resolved" : INCIDENT_LABELS[incident.status] || incident.status,
      subtitle: `${fmtUtc(incident.started_at)} · ${fmtDuration(incident.duration_seconds)}${incident.resolved_at ? " · Resolved" : " · Ongoing"}`,
    })}
    <div class="detail-stats" style="grid-template-columns:repeat(3,minmax(0,1fr))">
      <div class="detail-stat"><span>Status</span><strong style="font-size:13px">${esc(INCIDENT_LABELS[incident.status] || incident.status)}</strong></div>
      <div class="detail-stat"><span>Severity</span><strong style="font-size:13px">${esc(incident.severity[0].toUpperCase() + incident.severity.slice(1))}</strong></div>
      <div class="detail-stat"><span>Duration</span><strong style="font-size:13px">${esc(fmtDuration(incident.duration_seconds))}</strong></div>
    </div>
    ${incident.summary ? `<p class="muted" style="white-space:pre-line;font-size:12.5px">${esc(incident.summary)}</p>` : ""}
    <div class="detail-section">
      <h4>Affected services</h4>
      <div class="muted-box">${incident.monitors.length ? incident.monitors.map((monitor) => `<span class="badge" style="margin:2px 4px 2px 0">${esc(monitor.name)}</span>`).join("") : "Status page wide"}</div>
    </div>
    <div class="detail-section">
      <h4>Updates</h4>
      <div class="incident-updates">${updates || `<p class="muted">No updates have been posted.</p>`}</div>
    </div>`;
}

async function showIncident(id) {
  const dialog = $("#detail-dialog");
  const body = $("#detail-dialog-body");
  const requestId = ++dialogRequestId;
  openDialog(dialog);
  body.innerHTML = `<div class="empty-panel"><div class="is-loading" style="margin:0 auto 10px"></div>Loading incident…</div>`;
  try {
    const response = await fetch(`/api/incidents/${encodeURIComponent(id)}`);
    if (!response.ok) throw new Error("Incident not found.");
    const incident = await response.json();
    if (requestId !== dialogRequestId || !dialog.open) return;
    $("#detail-dialog-eyebrow").textContent = "Incident detail";
    $("#detail-dialog-title").textContent = incident.title;
    body.innerHTML = incidentDialogContent(incident);
  } catch (error) {
    if (requestId === dialogRequestId && dialog.open) {
      body.innerHTML = `<div class="form-error">${esc(error.message)}</div>`;
    }
  }
}

function maintenanceDialogContent(item) {
  const statusClass = item.effective_status === "completed" ? "up" : item.effective_status === "in_progress" ? "maintenance" : "pending";
  const updates = (item.updates || []).slice().reverse().map((update) => `
    <div class="incident-update">
      <div class="update-head">
        <span class="update-status">${esc(update.status.replace("_", " "))}</span>
        <span class="update-time">${esc(fmtUtc(update.created_at))}</span>
      </div>
      <p>${esc(update.message)}</p>
    </div>`).join("");
  return `
    ${detailHead({
      eyebrow: "Maintenance window",
      status: statusClass,
      label: item.effective_status === "completed" ? "Completed" : item.effective_status === "in_progress" ? "In progress" : "Scheduled",
      subtitle: `${fmtUtc(item.start_at)} → ${fmtUtc(item.end_at)}`,
    })}
    ${item.summary ? `<p class="muted" style="white-space:pre-line;font-size:12.5px">${esc(item.summary)}</p>` : ""}
    <div class="detail-section">
      <h4>Affected services</h4>
      <div class="muted-box">${item.affects_all ? "All services" : item.monitors.length ? item.monitors.map((monitor) => `<span class="badge" style="margin:2px 4px 2px 0">${esc(monitor.name)}</span>`).join("") : "No services selected"}</div>
    </div>
    <div class="detail-section">
      <h4>Updates</h4>
      <div class="incident-updates">${updates || `<p class="muted">No updates have been posted.</p>`}</div>
    </div>`;
}

async function showMaintenance(id) {
  const dialog = $("#detail-dialog");
  const body = $("#detail-dialog-body");
  const requestId = ++dialogRequestId;
  openDialog(dialog);
  body.innerHTML = `<div class="empty-panel"><div class="is-loading" style="margin:0 auto 10px"></div>Loading maintenance…</div>`;
  try {
    const response = await fetch(`/api/maintenance/${encodeURIComponent(id)}`);
    if (!response.ok) throw new Error("Maintenance window not found.");
    const item = await response.json();
    if (requestId !== dialogRequestId || !dialog.open) return;
    $("#detail-dialog-eyebrow").textContent = "Maintenance detail";
    $("#detail-dialog-title").textContent = item.title;
    body.innerHTML = maintenanceDialogContent(item);
  } catch (error) {
    if (requestId === dialogRequestId && dialog.open) {
      body.innerHTML = `<div class="form-error">${esc(error.message)}</div>`;
    }
  }
}

function setupDetailLinks() {
  $$(".js-monitor").forEach((row) => {
    const open = () => showMonitor(row.dataset.monitorId);
    row.addEventListener("click", (event) => {
      if (event.target.closest("[data-badge-monitor]")) return;
      open();
    });
    row.addEventListener("keydown", (event) => {
      if (event.target !== row) return;
      if (event.key !== "Enter" && event.key !== " ") return;
      event.preventDefault();
      open();
    });
  });
  $$(".js-incident").forEach((button) => {
    button.addEventListener("click", (event) => {
      event.stopPropagation();
      showIncident(button.dataset.incidentId);
    });
  });
  $$(".js-maintenance").forEach((button) => {
    button.addEventListener("click", (event) => {
      event.stopPropagation();
      showMaintenance(button.dataset.maintenanceId);
    });
  });
}

async function copyText(value) {
  if (navigator.clipboard && window.isSecureContext) {
    try {
      await navigator.clipboard.writeText(value);
      return true;
    } catch (error) {}
  }
  const area = document.createElement("textarea");
  area.value = value;
  area.setAttribute("readonly", "");
  area.style.position = "fixed";
  area.style.top = "0";
  area.style.left = "-9999px";
  area.style.opacity = "0";
  document.body.appendChild(area);
  area.focus();
  area.select();
  area.setSelectionRange(0, value.length);
  let copied = false;
  try {
    copied = document.execCommand("copy");
  } catch (error) {
    copied = false;
  } finally {
    area.remove();
  }
  return copied;
}

function badgeSnippet(label, value) {
  return `
    <div class="badge-snippet">
      <div class="badge-snippet-head">
        <span>${esc(label)}</span>
        <button class="badge-copy" type="button" data-copy-snippet>Copy</button>
      </div>
      <code>${esc(value)}</code>
    </div>`;
}

function badgeDialogSection({ title, subtitle, url, alt }) {
  const markdown = `![Pulse status](${url})`;
  const html = `<img src="${url}" alt="Pulse status">`;
  return `
    <section class="badge-section">
      <div class="badge-section-head">
        <h3>${esc(title)}</h3>
        ${subtitle ? `<span>${esc(subtitle)}</span>` : ""}
      </div>
      <div class="badge-preview">
        <img src="${esc(url)}" alt="${esc(alt)}" loading="lazy" decoding="async">
      </div>
      ${badgeSnippet("Markdown", markdown)}
      ${badgeSnippet("HTML", html)}
      ${badgeSnippet("Direct URL", url)}
    </section>`;
}

function badgeDialogContent({ monitorId, monitorName, groupId, groupName }) {
  const origin = window.location.origin;
  const statusUrl = `${origin}/badge.svg`;
  const group = Boolean(groupId);
  const scopeUrl = group
    ? `${origin}/badge/group/${encodeURIComponent(groupId)}.svg`
    : `${origin}/badge/${encodeURIComponent(monitorId)}.svg`;
  const scopeName = group ? groupName : monitorName;
  const scopeTitle = group ? "Group badge" : "Monitor badge";
  return `
    <p class="badge-intro">Use these badges to show live status wherever your project is documented or deployed. Every snippet updates automatically.</p>
    ${badgeDialogSection({
      title: "Status page badge",
      subtitle: "Overall status",
      url: statusUrl,
      alt: "Pulse status",
    })}
    ${badgeDialogSection({
      title: scopeTitle,
      subtitle: scopeName,
      url: scopeUrl,
      alt: `Pulse status for ${scopeName}`,
    })}`;
}

function setupBadgeEmbeds() {
  const dialog = $("#badge-dialog");
  const body = $("#badge-dialog-body");
  if (!dialog || !body) return;
  $$("[data-badge-monitor], [data-badge-group]").forEach((button) => {
    button.addEventListener("click", (event) => {
      event.preventDefault();
      event.stopPropagation();
      const monitorId = button.dataset.badgeMonitor;
      const groupId = button.dataset.badgeGroup;
      if (!monitorId && !groupId) return;
      const detail = $("#detail-dialog");
      if (detail?.open) closeDialog(detail);
      $("#badge-dialog-title").textContent = "Embed badges";
      body.innerHTML = badgeDialogContent({
        monitorId,
        monitorName: button.dataset.monitorName || "Monitor",
        groupId,
        groupName: button.dataset.groupName || "Service group",
      });
      openDialog(dialog);
    });
  });
  body.addEventListener("click", async (event) => {
    const button = event.target.closest("[data-copy-snippet]");
    if (!button) return;
    const snippet = button.closest(".badge-snippet")?.querySelector("code");
    if (!snippet) return;
    const value = snippet.textContent.trim();
    if (!value) return;
    const copied = await copyText(value);
    if (!copied) {
      toast("Could not copy to the clipboard.", "error");
      return;
    }
    button.textContent = "Copied";
    button.classList.add("copied");
    clearTimeout(Number(button.dataset.resetTimer || 0));
    const timer = window.setTimeout(() => {
      button.textContent = "Copy";
      button.classList.remove("copied");
    }, 1500);
    button.dataset.resetTimer = String(timer);
  });
}

function fmtDayDate(value) {
  const date = new Date(`${value}T00:00:00Z`);
  if (Number.isNaN(date.getTime())) return value;
  return new Intl.DateTimeFormat("en-GB", {
    timeZone: "UTC",
    weekday: "long",
    day: "2-digit",
    month: "long",
    year: "numeric",
  }).format(date);
}

function dayRow(kind, label, status, count, interval) {
  const seconds = Math.min(Math.max(0, count) * interval, 24 * 60 * 60);
  return `
    <div class="day-row">
      <span class="day-row-label"><span class="day-dot ${kind}"></span>${esc(label)}</span>
      <span class="day-row-status">${esc(status)}</span>
      <strong>${esc(fmtDuration(seconds))}</strong>
    </div>`;
}

function dayDialogContent({ date, interval, percentage, up, down, degraded, maintenance }) {
  const checks = up + down + degraded;
  const total = checks + maintenance;
  const percentageText = percentage === null || !Number.isFinite(percentage)
    ? "No data"
    : `${percentage.toFixed(2)}%`;
  let segments = `<span class="day-segment empty" style="width:100%"></span>`;
  if (total > 0) {
    const segment = (kind, count) => count > 0
      ? `<span class="day-segment ${kind}" style="width:${((count / total) * 100).toFixed(3)}%"></span>`
      : "";
    segments = [
      segment("ok", up),
      segment("degraded", degraded),
      segment("down", down),
      segment("maintenance", maintenance),
    ].join("");
  }
  const rows = [];
  if (checks > 0) {
    rows.push(dayRow("ok", "Uptime", "Operational", up, interval));
    rows.push(dayRow("down", "Outage", "Outage", down, interval));
  }
  if (degraded > 0) rows.push(dayRow("degraded", "Degraded", "Degraded", degraded, interval));
  if (maintenance > 0) rows.push(dayRow("maintenance", "Maintenance", "Maintenance", maintenance, interval));
  const note = checks > 0
    ? `${checks} check${checks === 1 ? "" : "s"} recorded · ${fmtDuration(interval)} monitoring interval`
    : maintenance > 0
      ? `${maintenance} maintenance check${maintenance === 1 ? "" : "s"} recorded · ${fmtDuration(interval)} monitoring interval`
      : "No monitoring checks were recorded on this day.";
  return `
    <div class="day-availability">
      <span>Availability</span>
      <strong class="${percentage === null ? "is-empty" : ""}">${esc(percentageText)}</strong>
    </div>
    <div class="day-segments" role="img" aria-label="Availability breakdown for ${esc(date)}">${segments}</div>
    <div class="day-rows">${rows.join("")}</div>
    <p class="day-note">${esc(note)}</p>`;
}

function showDayDetail(bar) {
  const dialog = $("#day-dialog");
  const body = $("#day-dialog-body");
  if (!dialog || !body) return;
  const date = bar.dataset.date || "";
  const interval = Math.max(1, Number(bar.dataset.interval) || 60);
  const rawPercentage = bar.dataset.dayUptime;
  const percentage = rawPercentage === "" ? null : Number(rawPercentage);
  $("#day-dialog-eyebrow").textContent = bar.dataset.monitorName || "Monitor";
  $("#day-dialog-title").textContent = fmtDayDate(date);
  body.innerHTML = dayDialogContent({
    date,
    interval,
    percentage: Number.isFinite(percentage) ? percentage : null,
    up: Number(bar.dataset.upCount) || 0,
    down: Number(bar.dataset.downCount) || 0,
    degraded: Number(bar.dataset.degradedCount) || 0,
    maintenance: Number(bar.dataset.maintenanceCount) || 0,
  });
  openDialog(dialog);
}

function setupDayDetails() {
  const dialog = $("#day-dialog");
  if (!dialog) return;
  document.addEventListener("click", (event) => {
    const bar = event.target.closest(".bar[data-date]:not(.group-bar)");
    if (!bar) return;
    event.preventDefault();
    event.stopPropagation();
    showDayDetail(bar);
  }, true);
}

function setHero(overall, headline, description) {  const title = $("#overall-headline");
  if (!title) return;
  title.textContent = headline;
  const descriptionNode = $("#overall-description");
  if (descriptionNode) descriptionNode.textContent = description;
  const hero = $(".hero");
  if (hero) {
    hero.className = `hero state-${overall}`;
  }
  const orbit = $(".hero-orbit");
  if (orbit) {
    orbit.className = `hero-orbit state-${overall}`;
    const label = $(".orbit-status strong");
    if (label) label.textContent = GROUP_LABELS[overall] || "Operational";
  }
  const dot = $("#live-dot");
  if (dot) dot.className = `status-dot status-${overall}`;
}

function setupLiveStatus() {
  const groupsRoot = $("#groups");
  if (!groupsRoot && !$("#overall-headline")) return;
  let incidentCount = $$(".alert-banner:not(.maintenance)").length;
  let maintenanceCount = $$(".alert-banner.maintenance").length;
  const initialMonitorIds = new Set($$("[data-monitor-id]").map((row) => String(row.dataset.monitorId)));
  let initialised = false;
  let busy = false;
  async function refresh() {
    if (busy || document.hidden) return;
    busy = true;
    try {
      const response = await fetch("/api/status", { cache: "no-store" });
      if (!response.ok) return;
      const snapshot = await response.json();
      setHero(snapshot.overall, snapshot.headline, snapshot.description);
      const last = $("#last-updated");
      if (last) last.textContent = fmtUtc(snapshot.updated_at);
      const byId = new Map();
      for (const group of snapshot.groups) {
        const groupLabel = $(`#group-status-${group.id ?? "other"}`);
        if (groupLabel) {
          groupLabel.textContent = GROUP_LABELS[group.status] || group.status;
          const container = groupLabel.closest(".group-status");
          if (container) container.className = `group-status status-${group.status}`;
          const dot = container?.querySelector(".status-dot");
          if (dot) dot.className = `status-dot status-${group.status}`;
        }
        const groupUptime = document.querySelector(
          `[data-group-uptime="${group.id ?? "other"}"]`,
        );
        if (groupUptime) {
          groupUptime.textContent = fmtPct(group.uptime_90d);
          const wrap = groupUptime.closest(".group-uptime");
          if (wrap) wrap.className = `group-uptime status-${group.status}`;
        }
        for (const monitor of group.monitors) byId.set(String(monitor.id), monitor);
      }
      $$("[data-monitor-id]").forEach((row) => {
        const monitor = byId.get(String(row.dataset.monitorId));
        if (!monitor) return;
        const dot = row.querySelector("[data-status-dot]");
        if (dot) dot.className = `status-dot status-${monitor.status}`;
        const label = row.querySelector("[data-status-label]");
        if (label) label.textContent = STATUS_LABELS[monitor.status] || monitor.status;
        const uptime = row.querySelector("[data-uptime]");
        if (uptime) uptime.textContent = fmtPct(monitor.uptime_90d);
      });
      const nextMonitorIds = new Set(byId.keys());
      const membershipChanged =
        nextMonitorIds.size !== initialMonitorIds.size ||
        [...nextMonitorIds].some((id) => !initialMonitorIds.has(id)) ||
        [...initialMonitorIds].some((id) => !nextMonitorIds.has(id));
      if (initialised) {
        const nextIncidents = snapshot.incidents.length;
        const nextMaintenance = snapshot.maintenances.length;
        if (
          membershipChanged ||
          nextIncidents !== incidentCount ||
          nextMaintenance !== maintenanceCount
        ) {
          setTimeout(() => window.location.reload(), 350);
        }
      }
      initialised = true;
    } catch (error) {
      // A transient network failure should not disturb the page.
    } finally {
      busy = false;
    }
  }
  refresh();
  setInterval(refresh, 30000);
  document.addEventListener("visibilitychange", () => {
    if (!document.hidden) refresh();
  });
}

function setupHistoryFilters() {
  const controls = $("[data-history-controls]");
  const results = $("#history-results");
  if (!controls || !results) return;
  const tabs = $$("[data-kind-filter]", controls);
  const search = $(".js-history-search", controls);
  const searchForm = $(".js-history-search-form", controls);
  const timeframe = $("[data-history-timeframe]", controls);
  const monitor = $("[data-history-monitor]", controls);
  const empty = $("#history-empty");
  const entries = $$(".history-entry", results);
  const ranges = {
    "24h": 24 * 60 * 60 * 1000,
    "7d": 7 * 24 * 60 * 60 * 1000,
    "30d": 30 * 24 * 60 * 60 * 1000,
    "90d": 90 * 24 * 60 * 60 * 1000,
    "365d": 365 * 24 * 60 * 60 * 1000,
  };
  const params = new URLSearchParams(window.location.search);
  let kind = tabs.find((tab) => tab.classList.contains("active"))?.dataset.kindFilter || "all";

  function setKind(next) {
    kind = next;
    tabs.forEach((tab) => {
      const active = tab.dataset.kindFilter === kind;
      tab.classList.toggle("active", active);
      tab.setAttribute("aria-pressed", String(active));
    });
  }

  const requestedKind = params.get("kind");
  if (["incident", "maintenance"].includes(requestedKind) && tabs.some((tab) => tab.dataset.kindFilter === requestedKind)) {
    setKind(requestedKind);
  }

  if (search && !search.value) search.value = params.get("q") || "";
  let query = (search?.value || "").trim().toLowerCase();
  const requestedRange = params.get("range");
  if (timeframe && requestedRange && Object.prototype.hasOwnProperty.call(ranges, requestedRange)) {
    timeframe.value = requestedRange;
  }
  let range = timeframe?.value || "all";

  if (monitor) {
    const seen = new Map();
    $$("[data-monitor-id][data-monitor-name]", results).forEach((node) => {
      const id = node.dataset.monitorId;
      const name = node.dataset.monitorName;
      if (id && name && !seen.has(id)) seen.set(id, name);
    });
    Array.from(seen.entries())
      .sort((a, b) => a[1].localeCompare(b[1]))
      .forEach(([id, name]) => {
        const option = document.createElement("option");
        option.value = id;
        option.textContent = name;
        monitor.appendChild(option);
      });
    const requestedMonitor = params.get("history_monitor");
    if (requestedMonitor && seen.has(requestedMonitor)) monitor.value = requestedMonitor;
  }
  let monitorId = monitor?.value || "all";

  function apply() {
    const cutoff = ranges[range] ? Date.now() - ranges[range] : null;
    let visible = 0;
    for (const entry of entries) {
      const kindMatch = kind === "all" || entry.dataset.kind === kind;
      const queryMatch = !query || (entry.dataset.search || "").includes(query);
      const timestamp = Date.parse(entry.dataset.timestamp || "");
      const timeMatch = cutoff === null || (Number.isFinite(timestamp) && timestamp >= cutoff);
      const monitorIds = (entry.dataset.monitorIds || "").split(/\s+/).filter(Boolean);
      const monitorMatch = monitorId === "all" || entry.dataset.monitorScope === "all" || monitorIds.includes(monitorId);
      const show = kindMatch && queryMatch && timeMatch && monitorMatch;
      entry.hidden = !show;
      if (show) visible += 1;
    }
    $$("[data-month-group]", results).forEach((group) => {
      group.hidden = !group.querySelector(".history-entry:not([hidden])");
    });
    if (empty) {
      empty.hidden = visible !== 0;
      empty.textContent = entries.length === 0
        ? empty.dataset.emptyLabel || "No history entries yet."
        : "No matching history entries.";
    }
    if (kind === "all") params.delete("kind"); else params.set("kind", kind);
    if (query && search?.value.trim()) params.set("q", search.value.trim()); else params.delete("q");
    if (range === "all") params.delete("range"); else params.set("range", range);
    if (monitorId === "all") params.delete("history_monitor"); else params.set("history_monitor", monitorId);
    const next = `${window.location.pathname}${params.toString() ? `?${params}` : ""}`;
    window.history.replaceState({}, "", next);
  }

  tabs.forEach((tab) => {
    tab.addEventListener("click", () => {
      setKind(tab.dataset.kindFilter || "all");
      apply();
    });
  });
  if (searchForm) {
    searchForm.addEventListener("submit", (event) => {
      event.preventDefault();
      query = (search?.value || "").trim().toLowerCase();
      apply();
    });
  }
  if (search) {
    let timer = 0;
    search.addEventListener("input", () => {
      clearTimeout(timer);
      timer = window.setTimeout(() => {
        query = search.value.trim().toLowerCase();
        apply();
      }, 80);
    });
  }
  if (timeframe) {
    timeframe.addEventListener("change", () => {
      range = timeframe.value;
      apply();
    });
  }
  if (monitor) {
    monitor.addEventListener("change", () => {
      monitorId = monitor.value;
      apply();
    });
  }
  apply();
}

function setupSettingsPopover() {
  const wrap = $("#settings-popover-wrap");
  const toggle = $("#settings-toggle");
  const popover = $("#settings-popover");
  if (!wrap || !toggle || !popover) return;
  let showTimer = 0;
  let hideTimer = 0;
  let openFrame = 0;

  function applyTheme(choice, persist = false) {
    const dark = choice === "dark" || (choice === "system" && window.matchMedia("(prefers-color-scheme: dark)").matches);
    document.documentElement.classList.toggle("dark", dark);
    if (persist) {
      try { localStorage.setItem("pulse-theme", choice); } catch (error) {}
    }
    current = choice;
    $$("[data-theme-choice]", popover).forEach((button) => {
      const active = button.dataset.themeChoice === choice;
      button.classList.toggle("active", active);
      button.setAttribute("aria-pressed", String(active));
    });
  }

  let current = "system";
  try { current = localStorage.getItem("pulse-theme") || document.body.dataset.defaultTheme || "system"; } catch (error) {}
  if (!["light", "dark", "system"].includes(current)) current = "system";
  applyTheme(current);
  window.matchMedia("(prefers-color-scheme: dark)").addEventListener?.("change", () => {
    if (current === "system") applyTheme("system");
  });

  function open() {
    clearTimeout(showTimer);
    clearTimeout(hideTimer);
    popover.hidden = false;
    const frame = ++openFrame;
    requestAnimationFrame(() => {
      if (frame === openFrame && !popover.hidden) popover.classList.add("open");
    });
    toggle.setAttribute("aria-expanded", "true");
  }

  function close() {
    clearTimeout(showTimer);
    openFrame += 1;
    popover.classList.remove("open");
    toggle.setAttribute("aria-expanded", "false");
    hideTimer = window.setTimeout(() => {
      if (!popover.classList.contains("open")) popover.hidden = true;
    }, 160);
  }

  function togglePopover() {
    clearTimeout(showTimer);
    if (popover.hidden || !popover.classList.contains("open")) open();
    else close();
  }

  wrap.addEventListener("pointerenter", (event) => {
    if (event.pointerType === "touch") return;
    clearTimeout(showTimer);
    clearTimeout(hideTimer);
    showTimer = window.setTimeout(open, 220);
  });
  wrap.addEventListener("pointerleave", (event) => {
    if (event.pointerType === "touch") return;
    clearTimeout(showTimer);
    hideTimer = window.setTimeout(close, 140);
  });
  toggle.addEventListener("click", (event) => {
    event.stopPropagation();
    togglePopover();
  });
  wrap.addEventListener("focusin", () => clearTimeout(hideTimer));
  wrap.addEventListener("focusout", (event) => {
    if (!wrap.contains(event.relatedTarget)) close();
  });
  document.addEventListener("click", (event) => {
    if (!wrap.contains(event.target)) close();
  });
  document.addEventListener("keydown", (event) => {
    if (event.key !== "Escape" || !wrap.contains(document.activeElement)) return;
    if (!popover.hidden) {
      close();
      toggle.focus();
    }
  });
  $$("[data-theme-choice]", popover).forEach((button) => {
    button.addEventListener("click", () => applyTheme(button.dataset.themeChoice, true));
  });
}

function setupBarTooltips() {
  const barsRoot = $(".groups");
  if (!barsRoot) return;
  const popover = document.createElement("div");
  popover.className = "bar-popover";
  popover.setAttribute("role", "tooltip");
  popover.setAttribute("aria-hidden", "true");
  const supportsPopover = typeof popover.showPopover === "function";
  if (supportsPopover) popover.setAttribute("popover", "manual");
  document.body.appendChild(popover);
  let timer = 0;
  let activeBar = null;

  function statusFor(percentage) {
    if (percentage === null) return ["", "No data", "var(--pending)"];
    if (percentage >= 99) return ["", "Operational", "var(--ok)"];
    if (percentage >= 95) return ["", "Degraded", "var(--degraded)"];
    if (percentage >= 90) return ["", "Partial", "var(--partial)"];
    return ["", "Outage", "var(--down)"];
  }

  function dateLabel(value) {
    const date = new Date(`${value}T00:00:00Z`);
    if (Number.isNaN(date.getTime())) return value;
    return new Intl.DateTimeFormat("en-GB", { timeZone: "UTC", month: "short", day: "numeric", year: "numeric" }).format(date);
  }

  function show(bar) {
    const percentageRaw = bar.dataset.dayUptime;
    const percentage = percentageRaw === "" ? null : Number(percentageRaw);
    const [, label, color] = statusFor(percentage);
    const count = Number(bar.dataset.count || 0);
    popover.innerHTML = `
      <div class="bar-popover-head">
        <svg class="icon" viewBox="0 0 24 24"><rect x="3" y="5" width="18" height="16" rx="2"/><path d="M16 3v4M8 3v4M3 11h18"/></svg>
        <span>${esc(dateLabel(bar.dataset.date || ""))}</span>
      </div>
      <div class="bar-popover-uptime"><span>Uptime</span><strong>${percentage === null ? "No data" : `${percentage.toFixed(2)}%`}</strong></div>
      <div class="bar-popover-meter"><span style="width:${percentage === null ? 0 : Math.max(0, Math.min(100, percentage))}%;background:${color}"></span></div>
      <div class="bar-popover-meta">
        <span class="status-dot" style="background:${color}"></span>
        <strong>${esc(label)}</strong>
        <span class="bar-popover-count">${count ? `${count} checks` : "No checks"}</span>
      </div>
      <div class="bar-popover-hint">${bar.classList.contains("group-bar") ? "Group availability" : "Click for day details"}</div>`;
    popover.setAttribute("aria-hidden", "false");
    if (supportsPopover && !popover.matches(":popover-open")) popover.showPopover();
    const rect = bar.getBoundingClientRect();
    const width = 252;
    const margin = 12;
    const left = Math.max(margin + width / 2, Math.min(window.innerWidth - margin - width / 2, rect.left + rect.width / 2));
    popover.classList.remove("open", "below");
    popover.style.left = `${left}px`;
    popover.style.top = `${rect.top - 10}px`;
    const tooltipHeight = popover.offsetHeight;
    if (rect.top - tooltipHeight - 16 < 8) {
      popover.classList.add("below");
      popover.style.top = `${rect.bottom + 10}px`;
    }
    requestAnimationFrame(() => popover.classList.add("open"));
    activeBar = bar;
  }

  function hide() {
    clearTimeout(timer);
    activeBar = null;
    popover.classList.remove("open");
    popover.setAttribute("aria-hidden", "true");
    if (supportsPopover && popover.matches(":popover-open")) popover.hidePopover();
  }

  document.addEventListener("pointerover", (event) => {
    if (event.pointerType === "touch") return;
    const bar = event.target.closest(".bar[data-date]");
    if (!bar) return;
    clearTimeout(timer);
    timer = window.setTimeout(() => show(bar), 260);
  });
  document.addEventListener("pointerout", (event) => {
    if (event.pointerType === "touch") return;
    const bar = event.target.closest(".bar[data-date]");
    if (!bar) return;
    if (bar.contains(event.relatedTarget)) return;
    if (activeBar === bar) hide();
    else clearTimeout(timer);
  });
  document.addEventListener("scroll", hide, { passive: true, capture: true });
  document.addEventListener("close", (event) => {
    if (event.target instanceof HTMLDialogElement) hide();
  }, true);
  window.addEventListener("resize", hide);
  document.addEventListener("pointerdown", hide);
  document.addEventListener("keydown", (event) => {
    if (event.key === "Escape") hide();
  });
}

function setupMobileNav() {
  const toggle = $("#sidebar-toggle");
  if (!toggle) return;
  toggle.addEventListener("click", () => document.body.classList.toggle("sidebar-open"));
  document.addEventListener("click", (event) => {
    if (!document.body.classList.contains("sidebar-open")) return;
    if (event.target.closest(".admin-sidebar") || event.target.closest("#sidebar-toggle")) return;
    document.body.classList.remove("sidebar-open");
  });
}

setupTheme();
setupDialogs();
setupGroups();
setupSubscribe();
setupDetailLinks();
setupBadgeEmbeds();
setupDayDetails();
setupHistoryFilters();
setupSettingsPopover();
setupBarTooltips();
setupLiveStatus();
setupMobileNav();

const monitorParam = new URLSearchParams(window.location.search).get("monitor");
if (monitorParam && document.body.dataset.page === "status") {
  setTimeout(() => showMonitor(monitorParam), 150);
}
