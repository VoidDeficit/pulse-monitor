const boot = JSON.parse(document.getElementById("pulse-admin-data").textContent);
const $ = (selector, root = document) => root.querySelector(selector);
const $$ = (selector, root = document) => Array.from(root.querySelectorAll(selector));

const state = {
  user: boot.user,
  csrf: boot.csrf,
  statusPage: boot.status_page,
  settings: boot.app_settings,
  groups: boot.groups || [],
  gamedigGames: [],
  monitors: boot.monitors || [],
  notifications: boot.notifications || [],
  view: "dashboard",
  detailMonitorId: null,
  monitorDetail: null,
  announcements: null,
  detailRequestId: 0,
  routeSeq: 0,
  overview: null,
  incidents: null,
  maintenance: null,
  subscribers: null,
  selectedMonitors: new Set(),
};

const HOLD_MS = 550;
const HOLD_SELECTOR = [
  "[data-delete]",
  "[data-detail-delete]",
  "[data-incident-delete]",
  "[data-announcement-delete]",
  "[data-maintenance-delete]",
  "[data-notification-delete]",
  "[data-group-delete]",
  "[data-subscriber-delete]",
  "[data-bulk='delete']",
].join(",");

function reduceMotion() {
  return window.matchMedia("(prefers-reduced-motion: reduce)").matches;
}

const TITLES = {
  dashboard: ["Dashboard", "Live overview of your monitors and incidents."],
  monitors: ["Monitors", "HTTP, keyword, TCP, ping, DNS, push and manual checks."],
  incidents: ["Incidents", "Investigate, update and resolve outages."],
  maintenance: ["Maintenance", "Plan windows that pause incidents and show on the status page."],
  notifications: ["Notifications", "Send alerts to Discord, Slack, Telegram, email and more."],
  announcements: ["Announcements", "Publish notices on the public status page."],
  "status-page": ["Status page", "Brand, group and publish your public page."],
  settings: ["Settings", "Account, retention and subscriber settings."],
};

const STATUS_LABELS = {
  up: "Operational",
  down: "Down",
  degraded: "Degraded",
  maintenance: "Maintenance",
  paused: "Paused",
  pending: "Pending",
};

const TYPE_LABELS = {
  http: "HTTP(S)",
  keyword: "Keyword",
  tcp: "TCP port",
  udp: "UDP ping",
  ping: "Ping",
  dns: "DNS",
  gamedig: "GameDig",
  push: "Push",
  manual: "Manual",
};

const EVENT_LABELS = {
  down: "Down",
  up: "Recovered",
  degraded: "Degraded",
  incident: "Incident updates",
  maintenance: "Maintenance",
  ssl: "TLS expiry",
};

const NOTIFICATION_LABELS = {
  webhook: "Webhook",
  discord: "Discord",
  slack: "Slack",
  telegram: "Telegram",
  smtp: "Email / SMTP",
  ntfy: "ntfy",
};

const MAX_LOGO_BYTES = 1024 * 1024;
const LOGO_TYPES = ["image/png", "image/jpeg", "image/gif", "image/webp", "image/svg+xml"];
const PULSE_MARK = '<svg viewBox="0 0 32 32" fill="none"><path d="M3 17h6l3-8 5 15 4-10h8" stroke="currentColor" stroke-width="2.4" stroke-linecap="round" stroke-linejoin="round"/><circle cx="16" cy="16" r="13" stroke="currentColor" stroke-width="1.4" opacity=".28"/></svg>';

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

function fmtMs(value) {
  if (typeof value !== "number" || !Number.isFinite(value)) return "—";
  if (value < 1) return `${(Math.round(value * 100) / 100).toFixed(2)} ms`;
  if (value < 10) return `${(Math.round(value * 10) / 10).toFixed(1)} ms`;
  return value < 1000 ? `${Math.round(value)} ms` : `${(value / 1000).toFixed(2)} s`;
}

function fmtDate(value, withTime = true) {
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

function fmtAgo(value) {
  if (!value) return "Never";
  const diff = Math.max(0, Date.now() - new Date(value).getTime());
  const seconds = Math.floor(diff / 1000);
  if (seconds < 60) return `${seconds}s ago`;
  const minutes = Math.floor(seconds / 60);
  if (minutes < 60) return `${minutes}m ago`;
  const hours = Math.floor(minutes / 60);
  if (hours < 24) return `${hours}h ago`;
  return `${Math.floor(hours / 24)}d ago`;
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

function toLocalInput(value) {
  if (!value) return "";
  const date = new Date(value);
  if (Number.isNaN(date.getTime())) return "";
  const local = new Date(date.getTime() - date.getTimezoneOffset() * 60000);
  return local.toISOString().slice(0, 16);
}

function statusClass(status) {
  return ["up", "down", "degraded", "maintenance", "paused", "pending"].includes(status) ? status : "pending";
}

function badge(status, label) {
  return `<span class="badge ${statusClass(status)}"><span class="badge-dot"></span>${esc(label || STATUS_LABELS[status] || status)}</span>`;
}

function icon(name) {
  const paths = {
    search: '<circle cx="11" cy="11" r="7"/><path d="m20 20-4-4"/>',
    plus: '<path d="M12 5v14M5 12h14"/>',
    edit: '<path d="M12 20h9"/><path d="M16.5 3.5a2.1 2.1 0 0 1 3 3L7 19l-4 1 1-4Z"/>',
    trash: '<path d="M3 6h18M8 6V4h8v2M6 6l1 15h10l1-15"/><path d="M10 11v6M14 11v6"/>',
    refresh: '<path d="M21 12a9 9 0 1 1-2.64-6.36"/><path d="M21 3v6h-6"/>',
    pause: '<path d="M8 5v14M16 5v14"/>',
    play: '<path d="m7 4 13 8-13 8V4Z"/>',
    external: '<path d="M14 3h7v7M10 14 21 3M21 14v7H3V3h7"/>',
    close: '<path d="m6 6 12 12M18 6 6 18"/>',
    send: '<path d="m22 2-7 20-4-9-9-4 20-7Z"/><path d="M22 2 11 13"/>',
    check: '<path d="m5 12 4 4L19 6"/>',
    "arrow-left": '<path d="M19 12H5"/><path d="m12 19-7-7 7-7"/>',
    "chevron-left": '<path d="m15 18-6-6 6-6"/>',
    "chevron-right": '<path d="m9 18 6-6-6-6"/>',
    "chevron-down": '<path d="m6 9 6 6 6-6"/>',
    globe: '<circle cx="12" cy="12" r="9"/><path d="M3 12h18"/><path d="M12 3a14 14 0 0 1 0 18 14 14 0 0 1 0-18Z"/>',
    plug: '<path d="M9 3v5M15 3v5"/><path d="M7 8h10v4a5 5 0 0 1-10 0V8Z"/><path d="M12 17v4"/>',
    activity: '<path d="M3 12h4l3-8 4 16 3-8h4"/>',
    server: '<rect x="3" y="4" width="18" height="7" rx="2"/><rect x="3" y="13" width="18" height="7" rx="2"/><path d="M7 7.5h.01M7 16.5h.01"/>',
    gamepad: '<path d="M6 7h12a4 4 0 0 1 3.9 4.9l-1 4A3 3 0 0 1 15.8 17L14 15h-4l-1.8 2a3 3 0 0 1-5.1-1.1l-1-4A4 4 0 0 1 6 7Z"/><path d="M8 10v3M6.5 11.5h3M16 11h.01M18 13h.01"/>',
    hand: '<path d="M18 11V6a2 2 0 0 0-4 0v5"/><path d="M14 10V4a2 2 0 0 0-4 0v6"/><path d="M10 10V6a2 2 0 0 0-4 0v8"/><path d="M18 8a2 2 0 0 1 4 0v6a7 7 0 0 1-7 7h-2a7 7 0 0 1-7-7v-1.5"/>',
  };
  return `<svg class="icon" viewBox="0 0 24 24">${paths[name] || ""}</svg>`;
}

function toast(message, type = "ok") {
  const stack = $("#toast-stack");
  const node = document.createElement("div");
  node.className = `toast ${type === "error" ? "error" : "ok"}`;
  node.setAttribute("role", type === "error" ? "alert" : "status");
  node.innerHTML = `<span class="status-dot ${type === "error" ? "status-down" : "status-up"}"></span><span>${esc(message)}</span>`;
  stack.appendChild(node);
  if (type !== "error") burstParticles(node, { count: 11, spread: 58 });
  setTimeout(() => node.remove(), 4500);
}

/* ---------------------------------------------------------- progress + motion */
const progress = (() => {
  let element = null;
  let fill = null;
  let active = 0;
  let indeterminate = 0;
  let startedAt = 0;
  let hideTimer = 0;
  let completeTimer = 0;

  function ensure() {
    element = $("#admin-progress");
    if (!element) document.body.insertAdjacentHTML("afterbegin", '<div class="admin-progress" id="admin-progress" role="progressbar" aria-label="Loading" aria-hidden="true"><span class="admin-progress-fill"></span></div>');
    element = $("#admin-progress");
    fill = $(".admin-progress-fill", element);
  }

  function clearTimers() {
    clearTimeout(hideTimer);
    clearTimeout(completeTimer);
  }

  function start(mode = "mutation") {
    if (!fill) ensure();
    clearTimers();
    if (active === 0) {
      startedAt = performance.now();
      element.classList.remove("is-complete");
      element.classList.add("is-active");
      element.setAttribute("aria-hidden", "false");
      fill.style.width = "6%";
      requestAnimationFrame(() => {
        if (!element.classList.contains("is-indeterminate")) fill.style.width = "34%";
      });
    }
    active += 1;
    if (mode === "route") indeterminate += 1;
    element.classList.toggle("is-indeterminate", indeterminate > 0);
    element.setAttribute("aria-valuetext", mode === "route" ? "Loading" : "Saving");
  }

  function end() {
    if (!fill) return;
    active = Math.max(0, active - 1);
    if (active > 0) return;
    indeterminate = 0;
    element.classList.remove("is-indeterminate");
    const remaining = Math.max(0, 340 - (performance.now() - startedAt));
    hideTimer = window.setTimeout(() => {
      fill.style.width = "100%";
      element.classList.add("is-complete");
      completeTimer = window.setTimeout(() => {
        element.classList.remove("is-active", "is-complete");
        element.setAttribute("aria-hidden", "true");
        element.removeAttribute("aria-valuetext");
        fill.style.width = "0%";
      }, 260);
    }, remaining);
  }

  function reset() {
    if (!fill) ensure();
    active = 0;
    indeterminate = 0;
    clearTimers();
    element.classList.remove("is-active", "is-complete", "is-indeterminate");
    element.setAttribute("aria-hidden", "true");
    fill.style.width = "0%";
  }

  return { start, end, reset };
})();

function progressStart(mode) {
  progress.start(mode);
}

function progressEnd() {
  progress.end();
}

function burstParticles(target, { count = 10, spread = 54 } = {}) {
  if (reduceMotion() || !target) return;
  const rect = target.getBoundingClientRect();
  if (!rect.width && !rect.height) return;
  const layer = document.createElement("div");
  layer.className = "particle-layer";
  layer.setAttribute("aria-hidden", "true");
  layer.style.left = `${rect.left + rect.width / 2}px`;
  layer.style.top = `${rect.top + Math.min(rect.height / 2, 30)}px`;
  const palette = ["var(--accent)", "var(--ok)", "var(--degraded)", "var(--accent)"];
  for (let index = 0; index < count; index += 1) {
    const particle = document.createElement("span");
    const angle = (-Math.PI / 2) + (Math.random() - 0.5) * Math.PI * 1.7;
    const distance = spread * (0.35 + Math.random() * 0.75);
    const size = 2.5 + Math.random() * 4;
    particle.className = "particle";
    particle.style.setProperty("--dx", `${Math.cos(angle) * distance}px`);
    particle.style.setProperty("--dy", `${Math.sin(angle) * distance}px`);
    particle.style.setProperty("--size", `${size.toFixed(1)}px`);
    particle.style.setProperty("--particle-color", palette[index % palette.length]);
    particle.style.setProperty("--rot", `${Math.round((Math.random() - 0.5) * 260)}deg`);
    particle.style.animationDelay = `${Math.round(Math.random() * 45)}ms`;
    layer.appendChild(particle);
  }
  document.body.appendChild(layer);
  setTimeout(() => layer.remove(), 820);
}

function flashSaveButton(button) {
  if (!button || !button.isConnected) return;
  if (!button.matches("button.btn-primary, button[type='submit']") || button.classList.contains("btn-danger")) return;
  button.classList.remove("save-success");
  void button.offsetWidth;
  button.classList.add("save-success");
  setTimeout(() => button.classList.remove("save-success"), 900);
}

function activeSubmitButton() {
  const active = document.activeElement;
  const button = active?.closest?.("button");
  if (button) return button;
  const form = active?.form || active?.closest?.("form");
  return form ? $("button[type='submit']", form) : null;
}

async function api(path, options = {}) {
  const method = (options.method || "GET").toUpperCase();
  const mutation = method !== "GET";
  const submitter = mutation ? activeSubmitButton() : null;
  if (mutation) progressStart("mutation");
  let succeeded = false;
  try {
    const response = await fetch(path, {
      method,
      headers: {
        "Content-Type": "application/json",
        "X-CSRF-Token": state.csrf,
        ...(options.headers || {}),
      },
      body: options.body === undefined ? undefined : JSON.stringify(options.body),
      cache: "no-store",
    });
    if (response.status === 401) {
      window.location.href = "/login?next=/admin";
      throw new Error("Session expired.");
    }
    const data = await response.json().catch(() => ({}));
    if (!response.ok) throw new Error(data.error || `Request failed (${response.status}).`);
    succeeded = true;
    return data;
  } finally {
    if (mutation) progressEnd();
    if (succeeded) flashSaveButton(submitter);
  }
}

function openModal({ eyebrow = "Pulse", title, body = "", footer = "", small = false, onOpen }) {
  const dialog = $("#admin-dialog");
  if (dialog.open) dialog.close();
  dialog.classList.toggle("modal-sm", small);
  $("#admin-dialog-eyebrow").textContent = eyebrow;
  $("#admin-dialog-title").textContent = title;
  $("#admin-dialog-body").innerHTML = body;
  $("#admin-dialog-foot").innerHTML = footer;
  dialog.showModal();
  document.body.classList.add("no-scroll");
  onOpen?.();
}

function closeModal() {
  const dialog = $("#admin-dialog");
  if (dialog.open) dialog.close();
  document.body.classList.remove("no-scroll");
}

function modalError(message) {
  let box = $("#modal-form-error");
  if (!box) {
    box = document.createElement("div");
    box.id = "modal-form-error";
    box.className = "form-error";
  }
  box.setAttribute("role", "alert");
  box.setAttribute("tabindex", "-1");
  box.textContent = message;
  box.hidden = false;
  const body = $("#admin-dialog-body");
  if (body && box.parentElement !== body) body.prepend(box);
  box.scrollIntoView({ block: "nearest" });
  box.focus({ preventScroll: true });
}

async function confirmAction(title, message, confirmLabel = "Delete") {
  return new Promise((resolve) => {
    openModal({
      eyebrow: "Confirm",
      title,
      small: true,
      body: `<p class="muted" style="font-size:12.5px">${esc(message)}</p>`,
      footer: `<button class="btn btn-ghost" type="button" data-close-dialog>Cancel</button><button class="btn btn-danger" type="button" id="confirm-action">${esc(confirmLabel)}</button>`,
      onOpen() {
        $("#confirm-action").addEventListener("click", () => {
          closeModal();
          resolve(true);
        });
      },
    });
    $("#admin-dialog").addEventListener("close", () => resolve(false), { once: true });
  });
}

function setNav(view) {
  $$("[data-view]").forEach((button) => button.classList.toggle("active", button.dataset.view === view));
  const [title] = TITLES[view] || TITLES.dashboard;
  $("#topbar-title").textContent = title;
  document.title = `${title} · Pulse`;
}

function updateNavCounts() {
  const count = (value) => (typeof value === "number" ? value : 0);
  const monitorCount = $("[data-nav-count='monitors']");
  if (monitorCount) monitorCount.textContent = String(state.monitors.length);
  const incidentCount = $("[data-nav-count='incidents']");
  if (incidentCount) {
    const overviewIncidents = state.overview?.active_incidents;
    const overviewCount = state.overview?.stats?.active_incidents;
    const active =
      overviewCount ??
      (Array.isArray(overviewIncidents) ? overviewIncidents.length : null) ??
      (state.incidents
        ? state.incidents.filter((incident) => incident.status !== "resolved").length
        : boot.stats?.active_incidents ?? 0);
    incidentCount.textContent = String(active);
  }
}

function skeletonRows(count = 5) {
  return Array.from({ length: count }, (_, index) => `<div class="skeleton-row" style="--row-delay:${index * 55}ms">
    <span class="skeleton-block skeleton-dot"></span>
    <span class="skeleton-block skeleton-line skeleton-line-lg"></span>
    <span class="skeleton-block skeleton-line skeleton-line-sm"></span>
    <span class="skeleton-block skeleton-pill"></span>
  </div>`).join("");
}

function skeletonView() {
  const stats = Array.from({ length: 4 }, (_, index) => `<div class="stat-card skeleton-card" style="--row-delay:${index * 60}ms">
    <span class="skeleton-block skeleton-line skeleton-line-xs"></span>
    <span class="skeleton-block skeleton-line skeleton-line-value"></span>
    <span class="skeleton-block skeleton-line skeleton-line-sm"></span>
  </div>`).join("");
  return `<div class="skeleton-view" role="status" aria-live="polite" aria-label="Loading admin view">
    <div class="page-head skeleton-head">
      <div class="skeleton-stack">
        <span class="skeleton-block skeleton-line skeleton-line-title"></span>
        <span class="skeleton-block skeleton-line skeleton-line-sub"></span>
      </div>
      <div class="skeleton-actions"><span class="skeleton-block skeleton-pill"></span><span class="skeleton-block skeleton-pill skeleton-pill-wide"></span></div>
    </div>
    <div class="stats-grid">${stats}</div>
    <div class="panel skeleton-panel">
      <div class="skeleton-panel-head"><span class="skeleton-block skeleton-line skeleton-line-sm"></span><span class="skeleton-block skeleton-line skeleton-line-xs"></span></div>
      <div class="skeleton-table">${skeletonRows()}</div>
    </div>
    <span class="sr-only">Loading…</span>
  </div>`;
}

function loading() {
  return `<div class="modal-skeleton" role="status" aria-live="polite">
    <span class="skeleton-block skeleton-line skeleton-line-title"></span>
    <span class="skeleton-block skeleton-line skeleton-line-lg"></span>
    <span class="skeleton-block skeleton-line skeleton-line-lg"></span>
    <span class="skeleton-block skeleton-line skeleton-line-sm"></span>
    <span class="sr-only">Loading…</span>
  </div>`;
}

function playViewEnter() {
  const view = $("#admin-view");
  if (!view || reduceMotion()) return;
  view.classList.remove("view-enter");
  void view.offsetWidth;
  view.classList.add("view-enter");
}

function errorPanel(error) {
  return `<div class="panel"><div class="panel-body"><div class="form-error">${esc(error.message || String(error))}</div></div></div>`;
}

function refreshView() {
  return route(true);
}

/* ------------------------------------------------------------------ router */
const routes = {
  dashboard: loadDashboard,
  monitors: loadMonitors,
  incidents: loadIncidents,
  maintenance: loadMaintenance,
  notifications: loadNotifications,
  announcements: loadAnnouncements,
  "status-page": loadStatusPage,
  settings: loadSettings,
};

async function route(force = false) {
  const rawHash = window.location.hash.replace(/^#\/?/, "");
  const hash = rawHash.split(/[?#]/)[0].replace(/\/+$/, "");
  if (rawHash !== hash) {
    history.replaceState(null, "", hash ? `#/${hash}` : "#/dashboard");
  }
  const detailMatch = hash.match(/^monitors\/(\d+)$/);
  const next = detailMatch ? "monitor-detail" : routes[hash] ? hash : "dashboard";
  const detailId = detailMatch ? Number(detailMatch[1]) : null;
  if (
    !force &&
    state.view === next &&
    state.detailMonitorId === detailId &&
    $("#admin-view").dataset.loaded === "1"
  ) {
    return;
  }
  const previousView = state.view;
  const previousDetail = state.detailMonitorId;
  const token = ++state.routeSeq;
  state.detailRequestId += 1;
  state.view = next;
  state.detailMonitorId = detailId;
  setNav(next === "monitor-detail" ? "monitors" : next);
  const view = $("#admin-view");
  view.dataset.loaded = "0";
  view.setAttribute("aria-busy", "true");
  view.innerHTML = skeletonView();
  resetOverscroll();
  if (next !== "monitors") clearMonitorSelection();
  progressStart("route");
  document.body.classList.remove("sidebar-open");
  if (next !== previousView || detailId !== previousDetail) {
    window.scrollTo({ top: 0, left: 0 });
  }
  try {
    if (next === "monitor-detail") await loadMonitorDetail(detailId);
    else await routes[next]();
    if (token !== state.routeSeq) return;
    view.dataset.loaded = "1";
    updateNavCounts();
  } catch (error) {
    if (token === state.routeSeq) view.innerHTML = errorPanel(error);
  } finally {
    progressEnd();
    if (token === state.routeSeq) {
      view.setAttribute("aria-busy", "false");
      playViewEnter();
      updateScrollTop();
    }
  }
}

/* ------------------------------------------------------------------ dashboard */
async function loadDashboard() {
  const data = await api("/api/admin/overview");
  state.overview = data;
  state.monitors = data.monitors;
  state.groups = data.groups;
  $("#topbar-status").textContent = data.stats.monitors.down > 0 ? "Attention" : "All clear";
  $("#topbar-status").className = `badge ${data.stats.monitors.down > 0 ? "down" : "ok"}`;
  const view = $("#admin-view");
  view.innerHTML = renderDashboard(data);
  bindDashboard();
}

function renderDashboard(data) {
  const counts = data.stats.monitors;
  const monitorRows = data.monitors.slice(0, 9).map((monitor) => {
    const status = monitorStatus(monitor);
    return `<tr class="clickable-row" data-dashboard-monitor="${monitor.id}" tabindex="0" role="link" aria-label="Open ${esc(monitor.name)} details">
      <td><div class="cell-main">${esc(monitor.name)}</div><div class="cell-sub">${esc(TYPE_LABELS[monitor.type] || monitor.type)} · ${esc(monitorTarget(monitor))}</div></td>
      <td><span class="status-cell"><span class="status-dot status-${statusClass(status)}"></span>${esc(STATUS_LABELS[status] || status)}</span></td>
      <td class="table-num">${esc(fmtMs(monitor.last_response_ms))}</td>
      <td class="table-num muted">${esc(fmtAgo(monitor.last_checked_at))}</td>
      <td><div class="cell-actions"><button class="btn btn-ghost btn-sm" type="button" data-dashboard-edit="${monitor.id}">${icon("edit")} Edit</button></div></td>
    </tr>`;
  }).join("");

  const incidents = data.active_incidents.length
    ? data.active_incidents.map((incident) => `<div class="quick-item">
        <span class="status-dot status-down"></span>
        <span class="quick-copy"><strong>${esc(incident.title)}</strong><span>${esc(incident.monitors.map((monitor) => monitor.name).join(", ") || "Status page")} · ${esc(fmtDuration(incident.duration_seconds))}</span></span>
        <span class="quick-time">${esc(fmtAgo(incident.started_at))}</span>
      </div>`).join("")
    : `<div class="empty-panel"><strong>No active incidents</strong>Everything is quiet right now.</div>`;

  const checks = data.recent_checks.length
    ? data.recent_checks.slice(0, 8).map((check) => `<div class="quick-item">
        <span class="status-dot status-${check.in_maintenance ? "maintenance" : statusClass(check.status)}"></span>
        <span class="quick-copy"><strong>${esc(check.monitor_name)}</strong><span>${esc(check.message || "Check completed")}</span></span>
        <span class="quick-time">${esc(fmtAgo(check.checked_at))}</span>
      </div>`).join("")
    : `<div class="empty-panel"><strong>No checks yet</strong>Add a monitor to start collecting data.</div>`;

  return `
    <div class="page-head">
      <div><h1>Dashboard</h1><p>${esc(TITLES.dashboard[1])}</p></div>
      <div class="page-actions">
        <button class="btn btn-ghost btn-sm" type="button" data-refresh>${icon("refresh")} Refresh</button>
        <button class="btn btn-ghost btn-sm" type="button" data-new-incident>${icon("plus")} Incident</button>
        <button class="btn btn-primary btn-sm" type="button" data-new-monitor>${icon("plus")} Add monitor</button>
      </div>
    </div>
    <div class="stats-grid">
      <div class="stat-card"><div class="stat-label">Monitors</div><div class="stat-value">${counts.total}</div><div class="stat-sub">${counts.up} operational · ${counts.down} down</div></div>
      <div class="stat-card"><div class="stat-label">Operational</div><div class="stat-value">${counts.total ? Math.round((counts.up / Math.max(1, counts.total - counts.paused)) * 100) : 0}<small>%</small></div><div class="stat-sub">${counts.degraded} degraded · ${counts.maintenance} in maintenance</div></div>
      <div class="stat-card"><div class="stat-label">Avg response · 1h</div><div class="stat-value">${esc(fmtMs(data.stats.avg_response_ms))}</div><div class="stat-sub">Across all checks</div></div>
      <div class="stat-card"><div class="stat-label">Active incidents</div><div class="stat-value">${data.stats.active_incidents}</div><div class="stat-sub">${data.stats.subscribers} status subscribers</div></div>
    </div>
    <div class="dashboard-grid">
      <div class="panel">
        <div class="panel-head"><div><h2>Monitor health</h2><p>Current state of every check.</p></div><a class="btn btn-ghost btn-sm" href="#/monitors">Manage ${icon("external")}</a></div>
        <div class="table-wrap">
          <table class="table">
            <thead><tr><th>Monitor</th><th>Status</th><th>Response</th><th>Last check</th><th></th></tr></thead>
            <tbody>${monitorRows || `<tr class="empty-row"><td colspan="5">No monitors yet. Add your first check.</td></tr>`}</tbody>
          </table>
        </div>
      </div>
      <div>
        <div class="panel">
          <div class="panel-head"><div><h2>Active incidents</h2><p>What needs attention.</p></div><a class="btn btn-ghost btn-sm" href="#/incidents">All</a></div>
          <div class="quick-list">${incidents}</div>
        </div>
        <div class="panel">
          <div class="panel-head"><div><h2>Recent checks</h2><p>Latest heartbeats.</p></div></div>
          <div class="quick-list">${checks}</div>
        </div>
      </div>
    </div>`;
}

function bindDashboard() {
  $$("[data-refresh]").forEach((button) => button.addEventListener("click", refreshView));
  $$("[data-new-monitor]").forEach((button) => button.addEventListener("click", () => openMonitorForm(null)));
  $$("[data-new-incident]").forEach((button) => button.addEventListener("click", openIncidentForm));
  $$("[data-dashboard-edit]").forEach((button) => button.addEventListener("click", () => {
    const monitor = state.monitors.find((item) => String(item.id) === button.dataset.dashboardEdit);
    if (monitor) openMonitorForm(monitor);
  }));
  $$("[data-dashboard-monitor]").forEach((row) => {
    row.addEventListener("click", (event) => {
      if (event.target.closest("button")) return;
      window.location.hash = `#/monitors/${row.dataset.dashboardMonitor}`;
    });
    row.addEventListener("keydown", (event) => {
      if (event.key !== "Enter" && event.key !== " ") return;
      if (event.target.closest("button")) return;
      event.preventDefault();
      window.location.hash = `#/monitors/${row.dataset.dashboardMonitor}`;
    });
  });
}

function monitorStatus(monitor) {
  if (!monitor.active) return "paused";
  return monitor.last_status || "pending";
}

function monitorTarget(monitor) {
  if (monitor.type === "http" || monitor.type === "keyword") return monitor.url || "No URL";
  if (monitor.type === "gamedig") {
    return `${monitor.hostname || "host"}:${monitor.port || "default"} · ${monitor.game_key || "game"}`;
  }
  if (monitor.type === "tcp" || monitor.type === "udp") {
    return `${monitor.hostname || "host"}:${monitor.port || "default"}`;
  }
  if (monitor.type === "ping" || monitor.type === "dns") return monitor.hostname || "No hostname";
  if (monitor.type === "push") return "Heartbeat endpoint";
  return "Manual component";
}

/* ------------------------------------------------------------------ monitors */
async function loadMonitors() {
  const data = await api("/api/admin/monitors");
  state.monitors = data.monitors;
  state.groups = data.groups;
  state.notifications = data.notifications;
  const valid = new Set(state.monitors.map((monitor) => String(monitor.id)));
  Array.from(state.selectedMonitors).forEach((id) => {
    if (!valid.has(id)) state.selectedMonitors.delete(id);
  });
  const view = $("#admin-view");
  view.innerHTML = renderMonitors();
  bindMonitors();
  updateNavCounts();
}

function renderMonitors() {
  return `
    <div class="page-head">
      <div><h1>Monitors</h1><p>${esc(TITLES.monitors[1])}</p></div>
      <div class="page-actions">
        <button class="btn btn-ghost btn-sm" type="button" data-refresh>${icon("refresh")} Refresh</button>
        <button class="btn btn-primary btn-sm" type="button" data-new-monitor>${icon("plus")} Add monitor</button>
      </div>
    </div>
    <div class="toolbar">
      <label class="search-wrap"><span class="sr-only">Search monitors</span>${icon("search")}<input class="input" type="search" id="monitor-search" placeholder="Search monitors…"></label>
      <select class="select" id="monitor-type-filter"><option value="all">All types</option>${Object.entries(TYPE_LABELS).map(([value, label]) => `<option value="${value}">${label}</option>`).join("")}</select>
      <span class="badge" id="monitor-visible-count">${state.monitors.length} monitors</span>
    </div>
    <div class="panel"><div class="table-wrap">
      <table class="table" id="monitors-table">
        <thead><tr><th class="select-col"><input class="row-select row-select-all" type="checkbox" id="monitor-select-all" aria-label="Select all visible monitors"></th><th>Monitor</th><th>Type</th><th class="col-group">Group</th><th>Status</th><th>Response</th><th class="col-interval">Interval</th><th class="col-checked">Last check</th><th></th></tr></thead>
        <tbody></tbody>
      </table>
    </div></div>`;
}

function monitorRows() {
  return state.monitors.map((monitor) => {
    const status = monitorStatus(monitor);
    const selected = state.selectedMonitors.has(String(monitor.id));
    return `<tr data-monitor-row="${monitor.id}" data-type="${esc(monitor.type)}" data-search="${esc((monitor.name + " " + monitorTarget(monitor) + " " + (monitor.group_name || "")).toLowerCase())}" tabindex="0" role="link" aria-label="Open ${esc(monitor.name)} details"${selected ? ' class="is-selected"' : ""}>
      <td class="select-col"><input class="row-select" type="checkbox" data-select-monitor="${monitor.id}" aria-label="Select ${esc(monitor.name)}"${selected ? " checked" : ""}></td>
      <td><div class="cell-main">${esc(monitor.name)}</div><div class="cell-sub">${esc(monitorTarget(monitor))}</div></td>
      <td><span class="badge">${esc(TYPE_LABELS[monitor.type] || monitor.type)}</span></td>
      <td class="muted col-group">${esc(monitor.group_name || "Ungrouped")}</td>
      <td><span class="status-cell"><span class="status-dot status-${statusClass(status)}"></span>${esc(STATUS_LABELS[status] || status)}</span></td>
      <td class="table-num">${esc(fmtMs(monitor.last_response_ms))}</td>
      <td class="table-num muted col-interval">${esc(fmtDuration(monitor.interval_seconds))}</td>
      <td class="table-num muted col-checked">${esc(fmtAgo(monitor.last_checked_at))}</td>
      <td><div class="cell-actions">
        ${monitor.active && monitor.type !== "manual" && monitor.type !== "push" ? `<button class="btn btn-ghost btn-sm" type="button" title="Check now" data-check="${monitor.id}">${icon("refresh")}</button>` : ""}
        <button class="btn btn-ghost btn-sm" type="button" title="${monitor.active ? "Pause" : "Resume"}" data-toggle="${monitor.id}">${monitor.active ? icon("pause") : icon("play")}</button>
        <button class="btn btn-ghost btn-sm" type="button" title="Edit" data-edit="${monitor.id}">${icon("edit")}</button>
        <button class="btn btn-ghost btn-sm" type="button" title="Hold to delete" data-delete="${monitor.id}">${icon("trash")}</button>
      </div></td>
    </tr>`;
  }).join("");
}

function bindMonitors() {
  const tbody = $("#monitors-table tbody");
  tbody.innerHTML = monitorRows() || `<tr class="empty-row"><td colspan="9">No monitors yet. Add your first check.</td></tr>`;
  const openRow = (row) => {
    if (row) window.location.hash = `#/monitors/${row.dataset.monitorRow}`;
  };
  tbody.addEventListener("click", (event) => {
    if (event.target.closest("button, input, label, a, select, .select-col")) return;
    openRow(event.target.closest("[data-monitor-row]"));
  });
  tbody.addEventListener("keydown", (event) => {
    if (event.key !== "Enter" && event.key !== " ") return;
    if (event.target.closest("button, input, label, a, select")) return;
    event.preventDefault();
    openRow(event.target.closest("[data-monitor-row]"));
  });
  tbody.addEventListener("change", (event) => {
    const box = event.target.closest("[data-select-monitor]");
    if (!box) return;
    if (box.checked) state.selectedMonitors.add(String(box.dataset.selectMonitor));
    else state.selectedMonitors.delete(String(box.dataset.selectMonitor));
    syncMonitorSelection();
  });
  $("#monitor-select-all")?.addEventListener("change", (event) => {
    const visible = $$("[data-monitor-row]").filter((row) => !row.hidden);
    visible.forEach((row) => {
      const id = String(row.dataset.monitorRow);
      if (event.target.checked) state.selectedMonitors.add(id);
      else state.selectedMonitors.delete(id);
    });
    syncMonitorSelection();
  });
  const search = $("#monitor-search");
  const filter = $("#monitor-type-filter");
  const applyFilter = () => {
    const query = (search?.value || "").trim().toLowerCase();
    const type = filter?.value || "all";
    let visible = 0;
    $$("[data-monitor-row]").forEach((row) => {
      const show = (type === "all" || row.dataset.type === type) && (!query || row.dataset.search.includes(query));
      row.hidden = !show;
      if (show) visible += 1;
    });
    $("#monitor-visible-count").textContent = `${visible} monitor${visible === 1 ? "" : "s"}`;
    syncMonitorSelection();
  };
  search?.addEventListener("input", applyFilter);
  filter?.addEventListener("change", applyFilter);
  syncMonitorSelection();
  $$("[data-new-monitor]").forEach((button) => button.addEventListener("click", () => openMonitorForm(null)));
  $$("[data-refresh]").forEach((button) => button.addEventListener("click", refreshView));
  $$("[data-edit]").forEach((button) => button.addEventListener("click", () => {
    const monitor = state.monitors.find((item) => String(item.id) === button.dataset.edit);
    if (monitor) openMonitorForm(monitor);
  }));
  $$("[data-check]").forEach((button) => button.addEventListener("click", async () => {
    button.disabled = true;
    try {
      await api(`/api/admin/monitors/${button.dataset.check}/check`, { method: "POST" });
      toast("Check queued.");
      setTimeout(refreshView, 1200);
    } catch (error) {
      toast(error.message, "error");
    } finally {
      button.disabled = false;
    }
  }));
  $$("[data-toggle]").forEach((button) => button.addEventListener("click", async () => {
    const monitor = state.monitors.find((item) => String(item.id) === button.dataset.toggle);
    if (!monitor) return;
    try {
      await api(`/api/admin/monitors/${monitor.id}/${monitor.active ? "pause" : "resume"}`, { method: "POST" });
      toast(monitor.active ? "Monitor paused." : "Monitor resumed.");
      await loadMonitors();
    } catch (error) {
      toast(error.message, "error");
    }
  }));
  $$("[data-delete]").forEach((button) => button.addEventListener("click", async () => {
    const monitor = state.monitors.find((item) => String(item.id) === button.dataset.delete);
    if (!monitor) return;
    if (!(await confirmAction("Delete monitor?", `${monitor.name} and all of its check history will be removed.`))) return;
    try {
      await api(`/api/admin/monitors/${monitor.id}`, { method: "DELETE" });
      toast("Monitor deleted.");
      await loadMonitors();
    } catch (error) {
      toast(error.message, "error");
    }
  }));
}

/* ---------------------------------------------------- monitor selection + bulk */
function syncMonitorSelection() {
  const toolbar = $("#selection-toolbar");
  const table = $("#monitors-table");
  if (!toolbar) return;
  if (!table || state.view !== "monitors") {
    toolbar.hidden = true;
    document.body.classList.remove("has-selection-toolbar");
    return;
  }
  const rows = $$("[data-monitor-row]", table);
  rows.forEach((row) => {
    const selected = state.selectedMonitors.has(String(row.dataset.monitorRow));
    row.classList.toggle("is-selected", selected);
    const box = $("[data-select-monitor]", row);
    if (box) box.checked = selected;
  });
  const visibleRows = rows.filter((row) => !row.hidden);
  const visibleSelected = visibleRows.filter((row) => state.selectedMonitors.has(String(row.dataset.monitorRow)));
  const selectAll = $("#monitor-select-all");
  if (selectAll) {
    selectAll.checked = visibleRows.length > 0 && visibleSelected.length === visibleRows.length;
    selectAll.indeterminate = visibleSelected.length > 0 && visibleSelected.length < visibleRows.length;
    selectAll.disabled = visibleRows.length === 0;
    selectAll.setAttribute("aria-label", selectAll.checked ? "Clear all visible monitors" : "Select all visible monitors");
  }
  const selectedMonitors = state.monitors.filter((monitor) => state.selectedMonitors.has(String(monitor.id)));
  const count = selectedMonitors.length;
  toolbar.hidden = count === 0;
  document.body.classList.toggle("has-selection-toolbar", count > 0);
  if (!count) return;
  $("#selection-count").textContent = `${count} monitor${count === 1 ? "" : "s"} selected`;
  const preview = $("#selection-preview");
  if (preview) {
    const shown = selectedMonitors.slice(0, 4);
    preview.innerHTML = shown.map((monitor) => {
      const initial = (monitor.name || "?").trim().charAt(0).toUpperCase() || "?";
      return `<span class="selection-chip" title="${esc(monitor.name)}" style="--chip-index:${shown.indexOf(monitor)}">${esc(initial)}</span>`;
    }).join("") + (count > shown.length ? `<span class="selection-chip selection-chip-more" style="--chip-index:${shown.length}">+${count - shown.length}</span>` : "");
  }
}

function clearMonitorSelection() {
  state.selectedMonitors.clear();
  const toolbar = $("#selection-toolbar");
  if (toolbar) toolbar.hidden = true;
  document.body.classList.remove("has-selection-toolbar");
  $$("[data-select-monitor]").forEach((box) => { box.checked = false; });
  $$("[data-monitor-row].is-selected").forEach((row) => row.classList.remove("is-selected"));
  const selectAll = $("#monitor-select-all");
  if (selectAll) {
    selectAll.checked = false;
    selectAll.indeterminate = false;
  }
}

function selectAllVisibleMonitors() {
  $$("[data-monitor-row]").forEach((row) => {
    if (!row.hidden) state.selectedMonitors.add(String(row.dataset.monitorRow));
  });
  syncMonitorSelection();
}

async function runBulkMonitorAction(action) {
  const toolbar = $("#selection-toolbar");
  if (!toolbar || state.view !== "monitors") return;
  if (action === "select") {
    selectAllVisibleMonitors();
    return;
  }
  const ids = Array.from(state.selectedMonitors);
  if (!ids.length) return;
  const controls = $$("[data-bulk]", toolbar);
  controls.forEach((button) => { button.disabled = true; });
  toolbar.setAttribute("aria-busy", "true");
  try {
    if (action === "delete") {
      const label = ids.length === 1 ? "1 monitor" : `${ids.length} monitors`;
      if (!(await confirmAction(`Delete ${label}?`, `${label} and all of their check history will be removed.`))) return;
      const results = await Promise.allSettled(ids.map((id) => api(`/api/admin/monitors/${id}`, { method: "DELETE" })));
      const okCount = results.filter((result) => result.status === "fulfilled").length;
      if (okCount) toast(okCount === 1 ? "Monitor deleted." : `${okCount} monitors deleted.`);
      if (okCount < ids.length) toast(`${ids.length - okCount} monitor${ids.length - okCount === 1 ? "" : "s"} could not be deleted.`, "error");
    } else {
      const verb = action === "pause" ? "pause" : "resume";
      const targets = ids
        .map((id) => state.monitors.find((monitor) => String(monitor.id) === id))
        .filter((monitor) => monitor && (action === "pause" ? monitor.active : !monitor.active));
      if (!targets.length) {
        toast(`All selected monitors are already ${action === "pause" ? "paused" : "running"}.`);
        return;
      }
      const results = await Promise.allSettled(targets.map((monitor) => api(`/api/admin/monitors/${monitor.id}/${verb}`, { method: "POST" })));
      const okCount = results.filter((result) => result.status === "fulfilled").length;
      const doneVerb = action === "pause" ? "paused" : "resumed";
      if (okCount) toast(okCount === 1 ? `Monitor ${doneVerb}.` : `${okCount} monitors ${doneVerb}.`);
      if (okCount < targets.length) toast(`${targets.length - okCount} monitor${targets.length - okCount === 1 ? "" : "s"} could not be ${doneVerb}.`, "error");
    }
    clearMonitorSelection();
    await loadMonitors();
  } catch (error) {
    toast(error.message, "error");
  } finally {
    controls.forEach((button) => { button.disabled = false; });
    toolbar.removeAttribute("aria-busy");
  }
}

function groupOptions(selected) {
  return `<option value="0">Ungrouped</option>${state.groups.map((group) => `<option value="${group.id}" ${String(group.id) === String(selected) ? "selected" : ""}>${esc(group.name)}</option>`).join("")}`;
}

function notificationChecks(selected = []) {
  if (!state.notifications.length) return `<p class="field-hint">No notification integrations yet. You can add them in Notifications.</p>`;
  return `<div class="check-grid">${state.notifications.map((notification) => `<label class="check-card"><input type="checkbox" name="notification_ids" value="${notification.id}" ${selected.map(String).includes(String(notification.id)) ? "checked" : ""}><span>${esc(notification.name)}<small>${esc(NOTIFICATION_LABELS[notification.type] || notification.type)}</small></span></label>`).join("")}</div>`;
}

function monitorForm(monitor) {
  const isEdit = Boolean(monitor);
  const m = monitor || {
    type: "http",
    method: "GET",
    accepted_status_codes: "200-299",
    interval_seconds: 60,
    timeout_seconds: 10,
    retries: 0,
    retry_interval_seconds: 30,
    ssl_warning_days: 14,
    push_grace_seconds: 60,
    follow_redirects: true,
    active: true,
    keyword_type: "contains",
    dns_record_type: "A",
    udp_payload: "ping",
    udp_expect_response: false,
    manual_status: "up",
    notification_ids: [],
  };
  return `<form class="modal-form" id="monitor-form">
    <div class="form-grid">
      <div class="field span-2"><label for="monitor-name">Name</label><input class="input" id="monitor-name" name="name" value="${esc(m.name || "")}" placeholder="Website" required maxlength="80"></div>
      <div class="field"><label for="monitor-type">Type</label><select class="select" id="monitor-type" name="type">${Object.entries(TYPE_LABELS).map(([value, label]) => `<option value="${value}" ${m.type === value ? "selected" : ""}>${label}</option>`).join("")}</select></div>
      <div class="field"><label for="monitor-group">Group</label><select class="select" id="monitor-group" name="group_id">${groupOptions(m.group_id)}</select></div>
      <div class="field span-2"><label for="monitor-description">Description</label><input class="input" id="monitor-description" name="description" value="${esc(m.description || "")}" placeholder="Optional note shown on the status page" maxlength="160"></div>
    </div>
    <div data-type-section="http keyword">
      <div class="form-grid">
        <div class="field span-2"><label for="monitor-url">URL</label><input class="input" id="monitor-url" name="url" value="${esc(m.url || "")}" placeholder="https://example.com/health"></div>
        <div class="field"><label for="monitor-method">Method</label><select class="select" id="monitor-method" name="method">${["GET", "HEAD", "POST", "PUT", "PATCH", "DELETE", "OPTIONS"].map((method) => `<option value="${method}" ${m.method === method ? "selected" : ""}>${method}</option>`).join("")}</select></div>
        <div class="field"><label for="monitor-status-codes">Accepted status codes</label><input class="input" id="monitor-status-codes" name="accepted_status_codes" value="${esc(m.accepted_status_codes || "200-299")}" placeholder="200-299"></div>
        <div class="field span-2" data-type-section="keyword">
          <label for="monitor-keyword">Keyword</label>
          <div style="display:flex;gap:8px">
            <input class="input" id="monitor-keyword" name="keyword" value="${esc(m.keyword || "")}" placeholder="Expected text in the response">
            <select class="select" id="monitor-keyword-type" name="keyword_type" style="max-width:160px"><option value="contains" ${m.keyword_type === "contains" ? "selected" : ""}>Contains</option><option value="not_contains" ${m.keyword_type === "not_contains" ? "selected" : ""}>Does not contain</option></select>
          </div>
        </div>
        <label class="check-card span-2"><input type="checkbox" name="keyword_case_sensitive" ${m.keyword_case_sensitive ? "checked" : ""}><span>Case-sensitive keyword match</span></label>
        <label class="check-card"><input type="checkbox" name="follow_redirects" ${m.follow_redirects ? "checked" : ""}><span>Follow redirects</span></label>
        <label class="check-card"><input type="checkbox" name="ignore_tls" ${m.ignore_tls ? "checked" : ""}><span>Ignore TLS errors</span></label>
        <div class="field span-2"><label for="monitor-headers">Custom headers (JSON, optional)</label><textarea class="textarea" id="monitor-headers" name="headers_json" rows="2" placeholder='{"Authorization":"Bearer …"}'>${esc(m.headers_json || "")}</textarea></div>
        <div class="field span-2"><label for="monitor-body">Request body (optional)</label><textarea class="textarea" id="monitor-body" name="body" rows="2" placeholder="Only used for POST/PUT/PATCH requests">${esc(m.body || "")}</textarea></div>
      </div>
    </div>
    <div data-type-section="tcp">
      <div class="form-grid">
        <div class="field"><label for="monitor-hostname-tcp">Hostname</label><input class="input" id="monitor-hostname-tcp" name="hostname_tcp" value="${esc(m.hostname || "")}" placeholder="db.example.com"></div>
        <div class="field"><label for="monitor-port-tcp">Port</label><input class="input" id="monitor-port-tcp" name="port_tcp" type="number" min="1" max="65535" value="${esc(m.port || "")}" placeholder="5432"></div>
      </div>
    </div>
    <div data-type-section="udp">
      <div class="form-grid">
        <div class="field"><label for="monitor-hostname-udp">Hostname</label><input class="input" id="monitor-hostname-udp" name="hostname_udp" value="${esc(m.hostname || "")}" placeholder="game.example.com"></div>
        <div class="field"><label for="monitor-port-udp">Port</label><input class="input" id="monitor-port-udp" name="port_udp" type="number" min="1" max="65535" value="${esc(m.port || "")}" placeholder="27015"></div>
        <div class="field span-2"><label for="monitor-udp-payload">Payload (optional)</label><input class="input" id="monitor-udp-payload" name="udp_payload" value="${esc(m.udp_payload || "ping")}" maxlength="4096" placeholder="ping"><span class="field-hint">Sent as a single UDP datagram. Empty uses <span class="inline-code">ping</span>.</span></div>
        <label class="check-card span-2"><input type="checkbox" name="udp_expect_response" ${m.udp_expect_response ? "checked" : ""}><span>Require a UDP response<small>Off: a sent datagram is considered up unless the network reports the port unreachable.</small></span></label>
      </div>
    </div>
    <div data-type-section="gamedig">
      <div class="form-grid">
        <div class="field"><label for="monitor-hostname-gamedig">Hostname</label><input class="input" id="monitor-hostname-gamedig" name="hostname_gamedig" value="${esc(m.hostname || "")}" placeholder="mc.example.com"></div>
        <div class="field"><label for="monitor-port-gamedig">Query port (optional)</label><input class="input" id="monitor-port-gamedig" name="port_gamedig" type="number" min="1" max="65535" value="${esc(m.port || "")}" placeholder="Use game default"></div>
        <div class="field span-2"><label for="monitor-gamedig-game">Game</label><input class="input" id="monitor-gamedig-game" name="game_key" list="gamedig-games" value="${esc(m.game_key || "")}" placeholder="minecraft, csgo, rust, tf2…"><datalist id="gamedig-games">${state.gamedigGames.map((game) => `<option value="${esc(game.key)}">${esc(game.name)} (port ${game.default_port})</option>`).join("")}</datalist><span class="field-hint">Uses the rust-gamedig definitions. Port is optional and defaults to the game's standard query port.</span></div>
      </div>
    </div>
    <div data-type-section="ping dns">
      <div class="form-grid">
        <div class="field"><label for="monitor-hostname-network">Hostname</label><input class="input" id="monitor-hostname-network" name="hostname_network" value="${esc(m.hostname || "")}" placeholder="example.com"></div>
        <div class="field" data-type-section="dns"><label for="monitor-dns-type">Record type</label><select class="select" id="monitor-dns-type" name="dns_record_type">${["A", "AAAA", "CNAME", "MX", "TXT", "NS", "SRV"].map((record) => `<option value="${record}" ${m.dns_record_type === record ? "selected" : ""}>${record}</option>`).join("")}</select></div>
        <div class="field" data-type-section="dns"><label for="monitor-dns-resolver">Resolver (optional)</label><input class="input" id="monitor-dns-resolver" name="dns_resolver" value="${esc(m.dns_resolver || "")}" placeholder="1.1.1.1"></div>
      </div>
    </div>
    <div data-type-section="push">
      <div class="form-grid">
        <div class="field span-2"><label for="monitor-grace">Heartbeat grace period (seconds)</label><input class="input" id="monitor-grace" name="push_grace_seconds" type="number" min="0" max="86400" value="${esc(m.push_grace_seconds ?? 60)}"><span class="field-hint">${isEdit && m.push_url ? `Send heartbeats to <span class="inline-code">${esc(m.push_url)}</span>` : "A unique heartbeat URL is generated after saving."}</span></div>
      </div>
    </div>
    <div data-type-section="manual">
      <div class="field"><label for="monitor-manual-status">Manual status</label><select class="select" id="monitor-manual-status" name="manual_status">${["up", "degraded", "down"].map((status) => `<option value="${status}" ${m.manual_status === status ? "selected" : ""}>${STATUS_LABELS[status]}</option>`).join("")}</select><span class="field-hint">Manual components show a set state and do not run checks.</span></div>
    </div>
    <div class="modal-section">
      <h3>Schedule</h3>
      <div class="form-grid">
        <div class="field"><label for="monitor-interval">Interval (seconds)</label><input class="input" id="monitor-interval" name="interval_seconds" type="number" min="10" max="86400" value="${esc(m.interval_seconds)}"></div>
        <div class="field"><label for="monitor-timeout">Timeout (seconds)</label><input class="input" id="monitor-timeout" name="timeout_seconds" type="number" min="1" max="120" step="0.5" value="${esc(m.timeout_seconds)}"></div>
        <div class="field"><label for="monitor-retries">Retries before down</label><input class="input" id="monitor-retries" name="retries" type="number" min="0" max="10" value="${esc(m.retries)}"></div>
        <div class="field"><label for="monitor-retry-interval">Retry interval (seconds)</label><input class="input" id="monitor-retry-interval" name="retry_interval_seconds" type="number" min="10" max="3600" value="${esc(m.retry_interval_seconds)}"></div>
        <div class="field"><label for="monitor-slow">Slow threshold (ms, optional)</label><input class="input" id="monitor-slow" name="slow_threshold_ms" type="number" min="1" value="${m.slow_threshold_ms || ""}" placeholder="e.g. 1200"></div>
        <div class="field"><label for="monitor-ssl">TLS warning (days)</label><input class="input" id="monitor-ssl" name="ssl_warning_days" type="number" min="1" max="365" value="${esc(m.ssl_warning_days)}"></div>
      </div>
      <label class="check-card" style="margin-top:10px"><input type="checkbox" name="active" ${m.active !== false ? "checked" : ""}><span>Monitor is active<small>Paused monitors are hidden from the public page.</small></span></label>
    </div>
    <div class="modal-section">
      <h3>Notifications</h3>
      ${notificationChecks(m.notification_ids || [])}
    </div>
    <div class="form-error" id="modal-form-error" hidden></div>
  </form>`;
}

function openMonitorForm(monitor) {
  const isEdit = Boolean(monitor);
  openModal({
    eyebrow: isEdit ? "Edit monitor" : "New monitor",
    title: isEdit ? monitor.name : "Add monitor",
    body: monitorForm(monitor),
    footer: `<button class="btn btn-ghost" type="button" data-close-dialog>Cancel</button><button class="btn btn-primary" type="submit" form="monitor-form" id="monitor-save">${isEdit ? "Save changes" : "Create monitor"}</button>`,
    onOpen() {
      const errorBox = $("#modal-form-error");
      if (errorBox) {
        errorBox.setAttribute("role", "alert");
        errorBox.setAttribute("tabindex", "-1");
        $("#admin-dialog-body").prepend(errorBox);
      }
      const form = $("#monitor-form");
      const type = $("#monitor-type");
      const applyType = () => {
        const value = type.value;
        $$("[data-type-section]").forEach((section) => {
          const types = section.dataset.typeSection.split(" ");
          section.hidden = !types.includes(value);
        });
      };
      type.addEventListener("change", applyType);
      applyType();
      form.addEventListener("submit", async (event) => {
        event.preventDefault();
        const save = $("#monitor-save");
        save.disabled = true;
        const errorBox = $("#modal-form-error");
        errorBox.hidden = true;
        try {
          const payload = buildMonitorPayload(form);
          const result = isEdit
            ? await api(`/api/admin/monitors/${monitor.id}`, { method: "PUT", body: payload })
            : await api("/api/admin/monitors", { method: "POST", body: payload });
          closeModal();
          if (!isEdit && result.push_url) {
            openModal({
              eyebrow: "Push monitor",
              title: "Heartbeat URL ready",
              small: true,
              body: `<p class="muted" style="font-size:12.5px">Send a GET or POST request to this URL at least every ${esc(fmtDuration(result.interval_seconds || 60))}. The monitor goes down after the interval and grace period without a heartbeat.</p><div class="mono-block" style="margin-top:14px">${esc(result.push_url)}</div>`,
              footer: `<button class="btn btn-primary" type="button" data-close-dialog>Done</button>`,
            });
          } else {
            toast(isEdit ? "Monitor updated." : "Monitor created.");
          }
          try {
            if (state.view === "monitors") await loadMonitors();
            else if (state.view === "monitor-detail") await loadMonitorDetail(state.detailMonitorId);
            else await refreshView();
          } catch (refreshError) {
            toast(refreshError.message, "error");
          }
        } catch (error) {
          modalError(error.message);
          save.disabled = false;
        }
      });
    },
  });
}

function buildMonitorPayload(form) {
  const data = new FormData(form);
  const value = (name) => data.get(name)?.toString() ?? "";
  const num = (name) => {
    const raw = value(name).trim();
    return raw === "" ? null : Number(raw);
  };
  const type = value("type");
  const payload = {
    name: value("name"),
    description: value("description"),
    type,
    group_id: Number(value("group_id")) || 0,
    interval_seconds: Number(value("interval_seconds")) || 60,
    timeout_seconds: Number(value("timeout_seconds")) || 10,
    retries: Number(value("retries")) || 0,
    retry_interval_seconds: Number(value("retry_interval_seconds")) || 30,
    slow_threshold_ms: Number(value("slow_threshold_ms")) || 0,
    ssl_warning_days: Number(value("ssl_warning_days")) || 14,
    active: data.has("active"),
    notification_ids: data.getAll("notification_ids").map(Number),
  };
  if (type === "manual") payload.manual_status = value("manual_status");
  if (type === "push") {
    const grace = value("push_grace_seconds").trim();
    payload.push_grace_seconds = grace === "" ? 60 : Number(grace);
  }
  if (type === "tcp") {
    payload.hostname = value("hostname_tcp");
    payload.port = Number(value("port_tcp")) || null;
  }
  if (type === "udp") {
    payload.hostname = value("hostname_udp");
    payload.port = Number(value("port_udp")) || null;
    payload.udp_payload = value("udp_payload") || "ping";
    payload.udp_expect_response = data.has("udp_expect_response");
  }
  if (type === "gamedig") {
    payload.hostname = value("hostname_gamedig");
    payload.port = Number(value("port_gamedig")) || null;
    payload.game_key = value("game_key");
  }
  if (type === "ping") payload.hostname = value("hostname_network");
  if (type === "dns") {
    payload.hostname = value("hostname_network");
    payload.dns_record_type = value("dns_record_type");
    payload.dns_resolver = value("dns_resolver");
  }
  if (type === "http" || type === "keyword") {
    payload.url = value("url");
    payload.method = value("method");
    payload.accepted_status_codes = value("accepted_status_codes");
    payload.follow_redirects = data.has("follow_redirects");
    payload.ignore_tls = data.has("ignore_tls");
    payload.headers_json = value("headers_json");
    payload.body = value("body");
  }
  if (type === "keyword") {
    payload.keyword = value("keyword");
    payload.keyword_type = value("keyword_type");
    payload.keyword_case_sensitive = data.has("keyword_case_sensitive");
  }
  return payload;
}

/* ------------------------------------------------------------------ monitor detail */
function uptimeTone(percentage) {
  if (percentage === null || percentage === undefined) return "empty";
  if (percentage >= 99.9) return "ok";
  if (percentage >= 99) return "good";
  if (percentage >= 95) return "degraded";
  if (percentage >= 90) return "partial";
  return "down";
}

function monitorGlyph(type) {
  return {
    http: "globe",
    keyword: "search",
    tcp: "plug",
    udp: "send",
    ping: "activity",
    dns: "server",
    gamedig: "gamepad",
    push: "send",
    manual: "hand",
  }[type] || "activity";
}

function fmtShortDate(value) {
  if (!value) return "—";
  const date = new Date(value);
  if (Number.isNaN(date.getTime())) return "—";
  const today = new Date().toISOString().slice(0, 10) === date.toISOString().slice(0, 10);
  return new Intl.DateTimeFormat("en-GB", {
    timeZone: "UTC",
    ...(today ? {} : { month: "short", day: "numeric" }),
    hour: "2-digit",
    minute: "2-digit",
    hour12: false,
  }).format(date);
}

function fmtClock(value) {
  if (!value) return "—";
  const date = new Date(value);
  if (Number.isNaN(date.getTime())) return "—";
  return new Intl.DateTimeFormat("en-GB", {
    timeZone: "UTC",
    hour: "2-digit",
    minute: "2-digit",
    hour12: false,
  }).format(date) + " UTC";
}

function heartbeatStrip(checks, monitor) {
  const recent = checks.slice(0, 60).reverse();
  if (!recent.length) {
    const message =
      monitor.type === "manual"
        ? "Manual components are updated by hand and do not record heartbeats."
        : monitor.type === "push"
          ? "Waiting for the first heartbeat. Send a request to the heartbeat URL."
          : !monitor.active
            ? "This monitor is paused, so no new checks are running."
            : "No heartbeats yet. Run a check to start the timeline.";
    return `<div class="heartbeat-empty">${esc(message)}</div>`;
  }
  const slots = [...Array(60 - recent.length).fill(null), ...recent];
  return `<div class="heartbeat-strip" role="img" aria-label="Latest ${recent.length} heartbeats">${slots
    .map((check) => {
      if (!check) return `<span class="heartbeat empty"></span>`;
      const tone = check.in_maintenance ? "maintenance" : statusClass(check.status);
      const label = check.in_maintenance ? "Maintenance" : STATUS_LABELS[check.status] || check.status;
      const detail = `${fmtDate(check.checked_at)} · ${label} · ${fmtMs(check.response_ms)}`;
      return `<span class="heartbeat ${tone}" title="${esc(detail)}"></span>`;
    })
    .join("")}</div>`;
}

function uptimeBars(history) {
  const bars = (history || [])
    .map((bar) => {
      const tone = uptimeTone(bar.percentage);
      const label = bar.percentage === null ? "No data" : fmtPct(bar.percentage);
      const response =
        typeof bar.avg_response_ms === "number" ? ` · ${fmtMs(bar.avg_response_ms)} avg` : "";
      const title = `${fmtDate(bar.date, false)} · ${label} · ${bar.count} checks${response}`;
      return `<span class="uptime-bar ${tone}" title="${esc(title)}"></span>`;
    })
    .join("");
  return `<div class="uptime-bars">${bars}</div>
    <div class="uptime-scale"><span>90 days ago</span><span>Today</span></div>
    <div class="uptime-legend">
      <span><i class="tone-dot ok"></i>Operational</span>
      <span><i class="tone-dot degraded"></i>Degraded</span>
      <span><i class="tone-dot down"></i>Outage</span>
      <span><i class="tone-dot empty"></i>No data</span>
    </div>`;
}

function responseChart(series) {
  const all = Array.isArray(series) ? series : [];
  const points = all
    .map((entry, index) => ({ ...entry, index, value: Number(entry.response_ms) }))
    .filter((entry) => entry.response_ms !== null && entry.response_ms !== undefined && !entry.in_maintenance && Number.isFinite(entry.value));
  if (points.length < 2) {
    return `<div class="empty-panel"><strong>Not enough samples</strong>Response time will chart after two completed checks.</div>`;
  }
  const width = 760;
  const height = 180;
  const top = 14;
  const bottom = 158;
  const peak = Math.max(...points.map((point) => point.value), 1);
  const scale = peak * 1.14;
  const allStep = all.length > 1 ? (width - 28) / (all.length - 1) : 0;
  const coords = points.map((point) => [
    14 + point.index * allStep,
    top + (1 - point.value / scale) * (bottom - top),
  ]);
  const line = coords
    .map(([x, y], index) => `${index ? "L" : "M"}${x.toFixed(1)} ${y.toFixed(1)}`)
    .join(" ");
  const area = `${line} L${coords[coords.length - 1][0].toFixed(1)} ${bottom} L${coords[0][0].toFixed(1)} ${bottom} Z`;
  const ticks = all
    .map((entry, index) => {
      if (!entry.status || entry.status === "up" || entry.in_maintenance) return "";
      const tone = statusClass(entry.status);
      return `<rect class="chart-tick chart-tick-${tone}" x="${(14 + index * allStep).toFixed(1)}" y="${bottom + 5}" width="2.4" height="7" rx="1"></rect>`;
    })
    .join("");
  const average = points.reduce((sum, point) => sum + point.value, 0) / points.length;
  const maxPoint = Math.max(...points.map((point) => point.value));
  return `
    <div class="chart-meta">
      <span><strong>${esc(fmtMs(average))}</strong> average</span>
      <span>${esc(fmtMs(maxPoint))} peak</span>
      <span>${points.length} samples</span>
    </div>
    <svg class="response-chart" viewBox="0 0 ${width} ${height}" preserveAspectRatio="none" role="img" aria-label="Response time for the last 24 hours">
      <defs>
        <linearGradient id="response-area" x1="0" y1="0" x2="0" y2="1">
          <stop offset="0%" style="stop-color:var(--accent);stop-opacity:0.2"></stop>
          <stop offset="100%" style="stop-color:var(--accent);stop-opacity:0"></stop>
        </linearGradient>
      </defs>
      <path class="chart-grid" d="M14 14 H746 M14 86 H746 M14 158 H746" vector-effect="non-scaling-stroke"></path>
      <path class="chart-area" d="${area}" fill="url(#response-area)"></path>
      <path class="chart-line" d="${line}" vector-effect="non-scaling-stroke"></path>
      ${ticks}
    </svg>
    <div class="chart-axis"><span>${esc(fmtClock(all[0]?.checked_at))}</span><span>${esc(fmtClock(all[all.length - 1]?.checked_at))}</span></div>`;
}

function checkRow(check) {
  const tone = check.in_maintenance ? "maintenance" : statusClass(check.status);
  const label = check.in_maintenance ? "Maintenance" : STATUS_LABELS[check.status] || check.status;
  return `<tr>
    <td><span class="status-cell"><span class="status-dot status-${tone}"></span>${esc(label)}</span><span class="check-message-sub">${esc(check.message || "")}</span></td>
    <td class="table-num">${esc(fmtMs(check.response_ms))}</td>
    <td class="table-num muted">${esc(check.status_code ?? "—")}</td>
    <td><div class="check-message" title="${esc(check.message || "")}">${esc(check.message || "—")}</div></td>
    <td class="table-num muted" title="${esc(fmtDate(check.checked_at))}"><span class="check-time-full">${esc(fmtDate(check.checked_at))}</span><span class="check-time-compact">${esc(fmtShortDate(check.checked_at))}</span></td>
  </tr>`;
}

function checkPageSequence(page, pageCount) {
  if (pageCount <= 7) {
    return Array.from({ length: pageCount }, (_, index) => index + 1);
  }
  const pages = [1];
  const start = Math.max(2, page - 1);
  const end = Math.min(pageCount - 1, page + 1);
  if (start > 2) pages.push("…");
  for (let value = start; value <= end; value += 1) pages.push(value);
  if (end < pageCount - 1) pages.push("…");
  pages.push(pageCount);
  return pages;
}

function checkPagination(page, pageCount) {
  if (!pageCount || pageCount <= 1) return "";
  const pages = checkPageSequence(page, pageCount);
  return `<div class="check-pagination" aria-label="Check history pages">
    <div class="check-page-pill">
      <button class="check-page-arrow" type="button" data-check-page="${page - 1}" ${page <= 1 ? "disabled" : ""} aria-label="Previous checks page">${icon("chevron-left")}</button>
      ${pages
        .map((value) =>
          value === "…"
            ? `<span class="check-page-gap">…</span>`
            : `<button class="check-page-number ${value === page ? "active" : ""}" type="button" data-check-page="${value}" ${value === page ? 'aria-current="page"' : ""}>${value}</button>`,
        )
        .join("")}
      <button class="check-page-arrow" type="button" data-check-page="${page + 1}" ${page >= pageCount ? "disabled" : ""} aria-label="Next checks page">${icon("chevron-right")}</button>
    </div>
  </div>`;
}

function detailRow(label, value) {
  return `<div class="detail-row"><dt>${esc(label)}</dt><dd>${value}</dd></div>`;
}

function monitorDetailRows(data) {
  const monitor = data.monitor;
  const notifications = (monitor.notification_ids || [])
    .map((id) => state.notifications.find((item) => String(item.id) === String(id))?.name)
    .filter(Boolean);
  const retries = monitor.retries
    ? `${monitor.retries} × ${fmtDuration(monitor.retry_interval_seconds)}`
    : "None";
  const rows = [
    detailRow("Type", `<span class="badge">${esc(TYPE_LABELS[monitor.type] || monitor.type)}</span>`),
    detailRow("Target", `<span class="mono detail-break">${esc(monitorTarget(monitor))}</span>`),
    detailRow("Group", esc(monitor.group_name || "Ungrouped")),
    detailRow("Interval", esc(fmtDuration(monitor.interval_seconds))),
    detailRow("Timeout", esc(`${Number(monitor.timeout_seconds)}s`)),
    detailRow("Retries", esc(retries)),
  ];
  if (monitor.slow_threshold_ms) {
    rows.push(detailRow("Slow threshold", `<span class="mono">${esc(fmtMs(monitor.slow_threshold_ms))}</span>`));
  }
  if (monitor.type === "http" || monitor.type === "keyword") {
    rows.push(detailRow("Method", esc(monitor.method)));
    rows.push(detailRow("Accepted codes", `<span class="mono">${esc(monitor.accepted_status_codes)}</span>`));
    rows.push(detailRow("Follow redirects", monitor.follow_redirects ? "Yes" : "No"));
    rows.push(detailRow("Ignore TLS errors", monitor.ignore_tls ? "Yes" : "No"));
    rows.push(detailRow("TLS warning", esc(`${monitor.ssl_warning_days} days`)));
    rows.push(detailRow("Custom headers", (monitor.headers_json || "").trim() ? "Yes" : "No"));
    rows.push(detailRow("Request body", (monitor.body || "").trim() ? "Yes" : "No"));
    const ssl = monitor.ssl_expiry
      ? `${fmtDate(monitor.ssl_expiry, false)}${
          typeof data.ssl_days_left === "number"
            ? ` · ${data.ssl_days_left < 0 ? `${Math.abs(data.ssl_days_left)}d expired` : `${data.ssl_days_left}d left`}`
            : ""
        }`
      : "Not tracked";
    rows.push(detailRow("TLS expiry", esc(ssl)));
  }
  if (monitor.type === "keyword") {
    rows.push(detailRow("Keyword", `<span class="mono detail-break">${esc(monitor.keyword || "—")}</span>`));
    rows.push(detailRow("Match", esc(monitor.keyword_type === "not_contains" ? "Does not contain" : "Contains")));
    rows.push(detailRow("Case sensitive", monitor.keyword_case_sensitive ? "Yes" : "No"));
  }
  if (monitor.type === "dns") {
    rows.push(detailRow("Record type", `<span class="mono">${esc(monitor.dns_record_type)}</span>`));
    rows.push(detailRow("Resolver", `<span class="mono detail-break">${esc(monitor.dns_resolver || "System default")}</span>`));
  }
  if (monitor.type === "gamedig") {
    rows.push(detailRow("Game", `<span class="mono">${esc(monitor.game_key || "—")}</span>`));
  }
  if (monitor.type === "udp") {
    rows.push(detailRow("Payload", `<span class="mono">${esc(monitor.udp_payload || "ping")}</span>`));
    rows.push(detailRow("Needs response", monitor.udp_expect_response ? "Yes" : "No"));
  }
  if (monitor.type === "push") {
    rows.push(detailRow("Grace period", esc(fmtDuration(monitor.push_grace_seconds))));
    if (monitor.push_url) {
      rows.push(detailRow("Heartbeat URL", `<span class="mono detail-break">${esc(monitor.push_url)}</span>`));
    }
  }
  if (monitor.type === "manual") {
    rows.push(detailRow("Manual status", esc(STATUS_LABELS[monitor.manual_status] || monitor.manual_status)));
  }
  if (monitor.last_status_code !== null && monitor.last_status_code !== undefined) {
    rows.push(detailRow("Last status code", `<span class="mono">${esc(monitor.last_status_code)}</span>`));
  }
  rows.push(detailRow("Notifications", esc(notifications.join(", ") || "None")));
  rows.push(detailRow("Last check", esc(fmtDate(monitor.last_checked_at))));
  rows.push(detailRow("Created", esc(fmtDate(monitor.created_at))));
  return rows.join("");
}

function incidentItems(incidents) {
  if (!incidents.length) {
    return `<div class="empty-panel"><strong>No incidents</strong>This monitor has a clean record.</div>`;
  }
  return `<div class="detail-incident-list">${incidents
    .map((incident) => {
      const resolved = incident.status === "resolved";
      return `<div class="detail-incident">
        <span class="status-dot status-${resolved ? "up" : "down"}"></span>
        <div class="detail-incident-copy">
          <strong>${esc(incident.title)}</strong>
          <span>${esc(fmtDate(incident.started_at))} · ${esc(fmtDuration(incident.duration_seconds))}</span>
        </div>
        <span class="badge ${resolved ? "ok" : "down"}">${esc(resolved ? "Resolved" : incident.status)}</span>
      </div>`;
    })
    .join("")}</div>`;
}

function renderMonitorDetail(data) {
  const monitor = data.monitor;
  const status = monitorStatus(monitor);
  const uptime = data.uptime || {};
  const checks = data.checks || [];
  const recentChecks = checks.slice(0, 60);
  const incidents = data.incidents || [];
  const up = recentChecks.filter((check) => check.status === "up" && !check.in_maintenance).length;
  const degraded = recentChecks.filter((check) => check.status === "degraded" && !check.in_maintenance).length;
  const down = recentChecks.filter((check) => check.status === "down" && !check.in_maintenance).length;
  const maintenance = recentChecks.filter((check) => check.in_maintenance).length;
  const heartbeatCounts = [
    `<span><span class="status-dot status-up"></span>${up} up</span>`,
    degraded ? `<span><span class="status-dot status-degraded"></span>${degraded} degraded</span>` : "",
    down ? `<span><span class="status-dot status-down"></span>${down} down</span>` : "",
    maintenance ? `<span><span class="status-dot status-maintenance"></span>${maintenance} maintenance</span>` : "",
  ].join("");
  const canCheck = monitor.active && monitor.type !== "manual" && monitor.type !== "push";
  return `
    <div class="detail-crumbs">
      <a href="#/monitors">${icon("arrow-left")} Monitors</a>
      <span class="crumb-sep">/</span>
      <span>${esc(monitor.name)}</span>
    </div>
    <div class="detail-hero">
      <div class="detail-hero-main">
        <span class="detail-avatar status-${status}">${icon(monitorGlyph(monitor.type))}</span>
        <div class="detail-heading">
          <div class="detail-title-row"><h1>${esc(monitor.name)}</h1>${badge(status)}</div>
          <div class="detail-subline">
            <span class="badge">${esc(TYPE_LABELS[monitor.type] || monitor.type)}</span>
            <span class="mono">${esc(monitorTarget(monitor))}</span>
            <span class="detail-group">${esc(monitor.group_name || "Ungrouped")}</span>
          </div>
          ${monitor.description ? `<p class="detail-description">${esc(monitor.description)}</p>` : ""}
        </div>
      </div>
      <div class="page-actions detail-actions">
        ${canCheck ? `<button class="btn btn-ghost btn-sm" type="button" data-detail-check>${icon("refresh")} Check now</button>` : ""}
        <button class="btn btn-ghost btn-sm" type="button" data-detail-toggle>${monitor.active ? icon("pause") : icon("play")} ${monitor.active ? "Pause" : "Resume"}</button>
        <button class="btn btn-ghost btn-sm" type="button" data-detail-edit>${icon("edit")} Edit</button>
        <div class="detail-data-menu">
          <button class="btn btn-danger btn-sm" type="button" data-detail-data-toggle aria-haspopup="menu" aria-expanded="false" aria-controls="detail-data-dropdown">${icon("trash")} Clear data ${icon("chevron-down")}</button>
          <div class="detail-data-dropdown" id="detail-data-dropdown" role="menu" hidden>
            <button type="button" role="menuitem" data-clear-data="events">Events</button>
            <button type="button" role="menuitem" data-clear-data="checks">Heartbeats</button>
            <div class="detail-data-separator" role="separator"></div>
            <button type="button" role="menuitem" class="danger" title="Hold to delete" data-detail-delete>Delete monitor</button>
          </div>
        </div>
      </div>
    </div>
    <div class="stats-grid detail-stats">
      <div class="stat-card"><div class="stat-label">Uptime · 24 hours</div><div class="stat-value">${esc(fmtPct(uptime["24h"]))}</div><div class="stat-sub">Live availability</div></div>
      <div class="stat-card"><div class="stat-label">Uptime · 30 days</div><div class="stat-value">${esc(fmtPct(uptime["30d"]))}</div><div class="stat-sub">7 days ${esc(fmtPct(uptime["7d"]))} · 90 days ${esc(fmtPct(uptime["90d"]))}</div></div>
      <div class="stat-card"><div class="stat-label">Avg response · 24 hours</div><div class="stat-value">${esc(fmtMs(data.average_response_24h))}</div><div class="stat-sub">Last ${esc(fmtMs(monitor.last_response_ms))}</div></div>
      <div class="stat-card"><div class="stat-label">Last check</div><div class="stat-value detail-ago">${esc(fmtAgo(monitor.last_checked_at))}</div><div class="stat-sub">${esc(fmtDate(monitor.last_checked_at))}</div></div>
    </div>
    <div class="panel detail-heartbeat-panel">
      <div class="panel-head">
        <div><h2>Heartbeats</h2><p>Latest ${recentChecks.length} checks, oldest to newest.</p></div>
        <div class="detail-heartbeat-count">${heartbeatCounts}</div>
      </div>
      <div class="panel-body">${heartbeatStrip(recentChecks, monitor)}</div>
    </div>
    <div class="detail-layout">
      <div class="detail-main">
        <div class="panel">
          <div class="panel-head">
            <div><h2>Uptime</h2><p>Daily availability over the last 90 days.</p></div>
            <span class="badge">${esc(fmtPct(uptime["90d"]))}</span>
          </div>
          <div class="panel-body">${uptimeBars(data.history)}</div>
        </div>
        <div class="panel">
          <div class="panel-head">
            <div><h2>Response time</h2><p>Completed checks over the last 24 hours.</p></div>
            <span class="badge">${esc(fmtMs(data.average_response_24h))} avg</span>
          </div>
          <div class="panel-body">${responseChart(data.series)}</div>
        </div>
        <div class="panel">
          <div class="panel-head">
            <div><h2>Recent checks</h2><p>Newest first. ${data.checks_page?.page_size || 15} per page.</p></div>
            <button class="btn btn-ghost btn-sm" type="button" data-detail-refresh>${icon("refresh")} Refresh</button>
          </div>
          <div class="table-wrap">
            <table class="table detail-checks">
              <thead><tr><th>Status</th><th>Response</th><th>Code</th><th>Message</th><th>Checked</th></tr></thead>
              <tbody id="detail-checks-body">${checks.map(checkRow).join("") || `<tr class="empty-row"><td colspan="5">No checks recorded yet.</td></tr>`}</tbody>
            </table>
          </div>
          <div id="detail-checks-pagination">${checkPagination(
            data.checks_page?.page || 1,
            data.checks_page?.page_count || 1,
          )}</div>
        </div>
      </div>
      <aside class="detail-side">
        <div class="panel">
          <div class="panel-head"><div><h2>Monitor details</h2><p>Configuration snapshot.</p></div></div>
          <dl class="detail-list">${monitorDetailRows(data)}</dl>
        </div>
        <div class="panel">
          <div class="panel-head">
            <div><h2>Recent incidents</h2><p>Outages involving this monitor.</p></div>
            <a class="btn btn-ghost btn-sm" href="#/incidents">All</a>
          </div>
          ${incidentItems(incidents)}
        </div>
      </aside>
    </div>`;
}

function applyMonitorDetail(data) {
  state.monitorDetail = data;
  const existing = state.monitors.find((monitor) => String(monitor.id) === String(data.monitor.id));
  if (existing) Object.assign(existing, data.monitor);
  else state.monitors.push(data.monitor);
  $("#admin-view").innerHTML = renderMonitorDetail(data);
  $("#topbar-title").textContent = data.monitor.name;
  document.title = `${data.monitor.name} · Pulse`;
  bindMonitorDetail(data);
}

async function loadMonitorDetail(id) {
  const requestId = ++state.detailRequestId;
  const data = await api(`/api/admin/monitors/${id}/detail`);
  if (
    requestId !== state.detailRequestId ||
    state.view !== "monitor-detail" ||
    state.detailMonitorId !== id
  ) {
    return;
  }
  applyMonitorDetail(data);
}

function bindMonitorDetail(data) {
  const monitor = data.monitor;
  const reload = async () => {
    try {
      await loadMonitorDetail(monitor.id);
    } catch (error) {
      toast(error.message, "error");
    }
  };
  const checkButton = $("[data-detail-check]");
  checkButton?.addEventListener("click", async () => {
    checkButton.disabled = true;
    const beforeCheckId = data.checks?.[0]?.id ?? 0;
    const beforeCheckedAt = monitor.last_checked_at;
    const budget = Math.min(
      180000,
      Math.max(
        8000,
        Number(monitor.timeout_seconds) * 1000 +
          (Number(monitor.retries) + 1) * Number(monitor.retry_interval_seconds) * 1000 +
          5000,
      ),
    );
    const deadline = Date.now() + budget;
    const current = () =>
      state.view === "monitor-detail" && state.detailMonitorId === monitor.id;
    const poll = async () => {
      if (!current()) return;
      try {
        const fresh = await api(`/api/admin/monitors/${monitor.id}/detail`);
        if (!current()) return;
        const newestCheck = fresh.checks?.[0]?.id ?? 0;
        if (newestCheck > beforeCheckId || fresh.monitor.last_checked_at !== beforeCheckedAt) {
          state.detailRequestId += 1;
          applyMonitorDetail(fresh);
          toast("Check finished.");
          return;
        }
      } catch (error) {
        if (current()) {
          toast(error.message, "error");
          checkButton.disabled = false;
        }
        return;
      }
      if (Date.now() < deadline) {
        window.setTimeout(poll, 1500);
      } else if (current()) {
        checkButton.disabled = false;
        toast("The check is still running. Refresh for the result.");
      }
    };
    try {
      await api(`/api/admin/monitors/${monitor.id}/check`, { method: "POST" });
      toast("Check queued.");
      window.setTimeout(poll, 1000);
    } catch (error) {
      toast(error.message, "error");
      checkButton.disabled = false;
    }
  });
  $("[data-detail-refresh]")?.addEventListener("click", reload);
  $("[data-detail-toggle]")?.addEventListener("click", async () => {
    try {
      await api(`/api/admin/monitors/${monitor.id}/${monitor.active ? "pause" : "resume"}`, {
        method: "POST",
      });
      toast(monitor.active ? "Monitor paused." : "Monitor resumed.");
      await reload();
    } catch (error) {
      toast(error.message, "error");
    }
  });
  $("[data-detail-edit]")?.addEventListener("click", () => {
    openMonitorForm(state.monitorDetail?.monitor || monitor);
  });
  const dataMenu = $(".detail-data-menu");
  const dataToggle = $("[data-detail-data-toggle]", dataMenu);
  const dataDropdown = $(".detail-data-dropdown", dataMenu);
  const closeDataMenu = () => {
    if (!dataDropdown) return;
    dataDropdown.hidden = true;
    dataMenu?.classList.remove("open");
    dataToggle?.setAttribute("aria-expanded", "false");
  };
  dataToggle?.addEventListener("click", (event) => {
    event.stopPropagation();
    if (!dataDropdown) return;
    const willOpen = dataDropdown.hidden;
    dataDropdown.hidden = !willOpen;
    dataMenu.classList.toggle("open", willOpen);
    dataToggle.setAttribute("aria-expanded", String(willOpen));
  });
  $$("[data-clear-data]", dataMenu).forEach((button) => {
    button.addEventListener("click", async () => {
      closeDataMenu();
      const kind = button.dataset.clearData;
      const heartbeats = kind === "checks";
      const confirmed = await confirmAction(
        heartbeats ? "Clear heartbeat history?" : "Clear event history?",
        heartbeats
          ? `Every check and daily uptime record for ${monitor.name} will be removed. This cannot be undone.`
          : `All automatically generated incidents for ${monitor.name} will be removed. This cannot be undone.`,
        "Clear data",
      );
      if (!confirmed) return;
      try {
        await api(`/api/admin/monitors/${monitor.id}/${heartbeats ? "checks" : "events"}`, {
          method: "DELETE",
        });
        toast(heartbeats ? "Heartbeat history cleared." : "Event history cleared.");
        await reload();
      } catch (error) {
        toast(error.message, "error");
      }
    });
  });
  $("[data-detail-delete]")?.addEventListener("click", async () => {
    closeDataMenu();
    if (!(await confirmAction("Delete monitor?", `${monitor.name} and all of its check history will be removed.`))) return;
    try {
      await api(`/api/admin/monitors/${monitor.id}`, { method: "DELETE" });
      toast("Monitor deleted.");
      history.replaceState(null, "", "#/monitors");
      await route(true);
    } catch (error) {
      toast(error.message, "error");
    }
  });

  const pagination = $("#detail-checks-pagination");
  const loadCheckPage = async (page) => {
    const owner = state.monitorDetail;
    const requestId = state.detailRequestId;
    if (!owner || !Number.isFinite(page) || page < 1) return;
    const pageSize = owner.checks_page?.page_size || 15;
    pagination?.classList.add("is-loading");
    try {
      const result = await api(
        `/api/admin/monitors/${monitor.id}/checks?page=${page}&page_size=${pageSize}`,
      );
      if (
        requestId !== state.detailRequestId ||
        state.view !== "monitor-detail" ||
        state.detailMonitorId !== monitor.id ||
        state.monitorDetail !== owner
      ) {
        return;
      }
      owner.checks = result.checks;
      owner.checks_page = {
        page: result.page,
        page_size: result.page_size,
        total: result.total,
        page_count: result.page_count,
      };
      const tbody = $("#detail-checks-body");
      if (!tbody) return;
      tbody.innerHTML =
        result.checks.map(checkRow).join("") ||
        `<tr class="empty-row"><td colspan="5">No checks recorded yet.</td></tr>`;
      if (pagination) pagination.innerHTML = checkPagination(result.page, result.page_count);
    } catch (error) {
      if (state.view === "monitor-detail" && state.detailMonitorId === monitor.id) {
        toast(error.message, "error");
      }
    } finally {
      pagination?.classList.remove("is-loading");
    }
  };
  pagination?.addEventListener("click", (event) => {
    const button = event.target.closest("[data-check-page]");
    if (!button || button.disabled) return;
    loadCheckPage(Number(button.dataset.checkPage));
  });
}

/* ------------------------------------------------------------------ incidents */
async function loadIncidents() {
  const data = await api("/api/admin/incidents?limit=200");
  state.incidents = data.incidents;
  const view = $("#admin-view");
  view.innerHTML = renderIncidents(data.incidents);
  bindIncidents();
  updateNavCounts();
}

function renderIncidents(incidents) {
  const cards = incidents.map((incident) => `<div class="admin-list-item" data-incident-card="${incident.id}" data-status="${esc(incident.status)}" data-search="${esc((incident.title + " " + (incident.summary || "")).toLowerCase())}">
    <span class="status-dot status-${incident.status === "resolved" ? "up" : "down"}"></span>
    <div class="admin-list-copy">
      <div class="admin-list-title">${esc(incident.title)} ${incident.status === "resolved" ? badge("up", "Resolved") : badge("down", incident.status)} ${incident.severity !== "minor" ? `<span class="badge degraded">${esc(incident.severity)}</span>` : ""}</div>
      ${incident.summary ? `<div class="admin-list-summary">${esc(incident.summary)}</div>` : ""}
      <div class="admin-list-meta"><span>${esc(incident.monitors.map((monitor) => monitor.name).join(", ") || "Status page")}</span><span>·</span><span>${esc(fmtDate(incident.started_at))}</span><span>·</span><span>${esc(fmtDuration(incident.duration_seconds))}</span></div>
    </div>
    <div class="admin-list-actions">
      <button class="btn btn-ghost btn-sm" type="button" data-incident-open="${incident.id}">Open</button>
      <button class="btn btn-ghost btn-sm" type="button" data-incident-delete="${incident.id}" title="Hold to delete">${icon("trash")}</button>
    </div>
  </div>`).join("");
  return `<div class="page-head"><div><h1>Incidents</h1><p>${esc(TITLES.incidents[1])}</p></div><div class="page-actions"><button class="btn btn-ghost btn-sm" type="button" data-refresh>${icon("refresh")} Refresh</button><button class="btn btn-primary btn-sm" type="button" data-new-incident>${icon("plus")} New incident</button></div></div>
    <div class="toolbar">
      <div class="filter-tabs"><button class="filter-tab active" type="button" data-incident-filter="all">All</button><button class="filter-tab" type="button" data-incident-filter="active">Active</button><button class="filter-tab" type="button" data-incident-filter="resolved">Resolved</button></div>
      <label class="search-wrap"><span class="sr-only">Search incidents</span>${icon("search")}<input class="input" id="incident-search" type="search" placeholder="Search incidents…"></label>
    </div>
    <div class="admin-list" id="incident-list">${cards || `<div class="empty-panel"><strong>No incidents yet</strong>When a monitor goes down, an incident appears here automatically.</div>`}</div>`;
}

function bindIncidents() {
  const apply = () => {
    const filter = $(".filter-tab.active")?.dataset.incidentFilter || "all";
    const query = ($("#incident-search")?.value || "").trim().toLowerCase();
    $$("[data-incident-card]").forEach((card) => {
      const status = card.dataset.status;
      const matchStatus = filter === "all" || (filter === "active" ? status !== "resolved" : status === "resolved");
      const matchQuery = !query || card.dataset.search.includes(query);
      card.hidden = !(matchStatus && matchQuery);
    });
  };
  $$("[data-incident-filter]").forEach((tab) => tab.addEventListener("click", () => {
    $$("[data-incident-filter]").forEach((item) => item.classList.toggle("active", item === tab));
    apply();
  }));
  $("#incident-search")?.addEventListener("input", apply);
  $$("[data-new-incident]").forEach((button) => button.addEventListener("click", openIncidentForm));
  $$("[data-refresh]").forEach((button) => button.addEventListener("click", refreshView));
  $$("[data-incident-open]").forEach((button) => button.addEventListener("click", () => openIncidentDetail(button.dataset.incidentOpen)));
  $$("[data-incident-delete]").forEach((button) => button.addEventListener("click", async () => {
    if (!(await confirmAction("Delete incident?", "The incident and all of its updates will be removed."))) return;
    try {
      await api(`/api/admin/incidents/${button.dataset.incidentDelete}`, { method: "DELETE" });
      toast("Incident deleted.");
      await loadIncidents();
    } catch (error) {
      toast(error.message, "error");
    }
  }));
}

async function ensureMonitors() {
  if (!state.monitors.length) {
    const data = await api("/api/admin/monitors");
    state.monitors = data.monitors;
    state.groups = data.groups;
  }
}

async function openIncidentForm() {
  await ensureMonitors();
  openModal({
    eyebrow: "Incident",
    title: "New incident",
    body: `<form class="modal-form" id="incident-form">
      <div class="form-grid">
        <div class="field span-2"><label for="incident-title">Title</label><input class="input" id="incident-title" name="title" placeholder="Elevated error rates on the API" required></div>
        <div class="field"><label for="incident-severity">Severity</label><select class="select" id="incident-severity" name="severity"><option value="minor">Minor</option><option value="major">Major</option><option value="critical">Critical</option></select></div>
        <div class="field"><label for="incident-status">Status</label><select class="select" id="incident-status" name="status"><option value="investigating">Investigating</option><option value="identified">Identified</option><option value="monitoring">Monitoring</option></select></div>
        <div class="field span-2"><label for="incident-summary">Summary</label><textarea class="textarea" id="incident-summary" name="summary" placeholder="What happened and what is affected?"></textarea></div>
        <div class="field span-2"><label>Affected services</label><div class="check-grid">${state.monitors.map((monitor) => `<label class="check-card"><input type="checkbox" name="monitor_ids" value="${monitor.id}"><span>${esc(monitor.name)}<small>${esc(TYPE_LABELS[monitor.type] || monitor.type)}</small></span></label>`).join("") || `<p class="field-hint">No monitors yet.</p>`}</div></div>
        <div class="field span-2"><label for="incident-message">Initial update</label><textarea class="textarea" id="incident-message" name="message" placeholder="We are investigating…"></textarea></div>
      </div>
      <div class="form-error" id="modal-form-error" hidden></div>
    </form>`,
    footer: `<button class="btn btn-ghost" type="button" data-close-dialog>Cancel</button><button class="btn btn-primary" type="submit" form="incident-form" id="incident-save">Create incident</button>`,
    onOpen() {
      $("#incident-form").addEventListener("submit", async (event) => {
        event.preventDefault();
        const form = event.currentTarget;
        const data = new FormData(form);
        const save = $("#incident-save");
        save.disabled = true;
        try {
          await api("/api/admin/incidents", {
            method: "POST",
            body: {
              title: data.get("title"),
              summary: data.get("summary"),
              severity: data.get("severity"),
              status: data.get("status"),
              monitor_ids: data.getAll("monitor_ids").map(Number),
              message: data.get("message"),
            },
          });
          closeModal();
          toast("Incident created.");
          await refreshView();
        } catch (error) {
          const box = $("#modal-form-error");
          box.textContent = error.message;
          box.hidden = false;
          save.disabled = false;
        }
      });
    },
  });
}

async function openIncidentDetail(id) {
  openModal({ eyebrow: "Incident", title: "Loading…", body: loading(), small: false });
  try {
    const incident = await api(`/api/admin/incidents/${id}`);
    const updates = incident.updates.slice().reverse().map((update) => `<div class="incident-update">
      <div class="update-head"><span class="update-status">${esc(update.status)}</span><span class="update-time">${esc(fmtDate(update.created_at))}</span></div>
      <p>${esc(update.message)}</p>
    </div>`).join("");
    const body = `
      <div class="detail-head">
        <div><span class="eyebrow">${incident.auto ? "Automated incident" : "Incident"}</span><h2 class="detail-title" style="font-size:19px">${esc(incident.title)}</h2><p class="detail-subtitle">${esc(fmtDate(incident.started_at))} · ${esc(fmtDuration(incident.duration_seconds))}</p></div>
        <div>${incident.status === "resolved" ? badge("up", "Resolved") : badge("down", incident.status)} <span class="badge ${incident.severity === "minor" ? "" : "degraded"}">${esc(incident.severity)}</span></div>
      </div>
      ${incident.summary ? `<p class="muted" style="white-space:pre-line;font-size:12.5px;margin-top:16px">${esc(incident.summary)}</p>` : ""}
      <div class="detail-section"><h4>Affected services</h4><div class="muted-box">${incident.monitors.map((monitor) => `<span class="badge" style="margin:2px 4px 2px 0">${esc(monitor.name)}</span>`).join("") || "Status page wide"}</div></div>
      <div class="detail-section"><h4>Updates</h4><div class="incident-updates" id="incident-updates">${updates || `<p class="muted">No updates yet.</p>`}</div></div>
      ${incident.status !== "resolved" ? `<form class="modal-form" id="incident-update-form" style="margin-top:18px;padding-top:16px;border-top:1px solid var(--border)">
        <div class="form-grid">
          <div class="field"><label for="update-status">New status</label><select class="select" id="update-status" name="status"><option value="investigating">Investigating</option><option value="identified">Identified</option><option value="monitoring">Monitoring</option><option value="resolved">Resolved</option></select></div>
          <div class="field span-2"><label for="update-message">Update message</label><textarea class="textarea" id="update-message" name="message" placeholder="What changed?" required></textarea></div>
        </div>
        <div class="form-error" id="modal-form-error" hidden></div>
        <div style="display:flex;justify-content:flex-end;margin-top:8px"><button class="btn btn-primary btn-sm" type="submit" id="update-save">Post update</button></div>
      </form>` : ""}`;
    openModal({
      eyebrow: "Incident detail",
      title: incident.title,
      body,
      footer: `${incident.status !== "resolved" ? `<button class="btn btn-ghost" type="button" id="resolve-incident">Resolve now</button>` : ""}<button class="btn btn-ghost" type="button" data-close-dialog>Close</button>`,
    });
    $("#incident-update-form")?.addEventListener("submit", async (event) => {
      event.preventDefault();
      const data = new FormData(event.currentTarget);
      try {
        await api(`/api/admin/incidents/${id}/updates`, { method: "POST", body: { status: data.get("status"), message: data.get("message") } });
        toast("Incident updated.");
        await openIncidentDetail(id);
        await loadIncidents();
      } catch (error) {
        const box = $("#modal-form-error");
        box.textContent = error.message;
        box.hidden = false;
      }
    });
    $("#resolve-incident")?.addEventListener("click", async () => {
      try {
        await api(`/api/admin/incidents/${id}/updates`, { method: "POST", body: { status: "resolved", message: "This incident has been resolved." } });
        toast("Incident resolved.");
        closeModal();
        await loadIncidents();
        await refreshView();
      } catch (error) {
        toast(error.message, "error");
      }
    });
  } catch (error) {
    openModal({ eyebrow: "Incident", title: "Error", body: `<div class="form-error">${esc(error.message)}</div>`, footer: `<button class="btn btn-ghost" type="button" data-close-dialog>Close</button>` });
  }
}

/* ------------------------------------------------------------------ announcements */
async function loadAnnouncements() {
  const data = await api("/api/admin/announcements");
  state.announcements = data.announcements || [];
  const view = $("#admin-view");
  view.innerHTML = renderAnnouncements(state.announcements);
  bindAnnouncements();
  updateNavCounts();
}

function renderAnnouncements(announcements) {
  const items = announcements.map((announcement) => `<div class="admin-list-item" data-announcement-card="${announcement.id}" data-search="${esc((announcement.title + " " + announcement.body).toLowerCase())}">
    <span class="status-dot status-${announcement.published ? "up" : "paused"}"></span>
    <div class="admin-list-copy">
      <div class="admin-list-title">${esc(announcement.title)}
        ${announcement.pinned ? `<span class="badge degraded">Pinned</span>` : ""}
        ${announcement.published ? "" : `<span class="badge pending">Draft</span>`}
      </div>
      ${announcement.body ? `<div class="admin-list-summary">${esc(announcement.body.replace(/\s+/g, " ").slice(0, 180))}</div>` : ""}
      <div class="admin-list-meta">
        <span>${announcement.published ? "Published" : "Draft"}</span>
        ${announcement.published_at ? `<span>·</span><span>${esc(fmtDate(announcement.published_at))}</span>` : ""}
      </div>
    </div>
    <div class="admin-list-actions">
      <button class="btn btn-ghost btn-sm" type="button" data-announcement-edit="${announcement.id}">${icon("edit")} Edit</button>
      <button class="btn btn-ghost btn-sm" type="button" data-announcement-delete="${announcement.id}" title="Hold to delete">${icon("trash")}</button>
    </div>
  </div>`).join("");
  return `<div class="page-head"><div><h1>Announcements</h1><p>${esc(TITLES.announcements[1])}</p></div><div class="page-actions"><button class="btn btn-primary btn-sm" type="button" data-new-announcement>${icon("plus")} New announcement</button></div></div>
    <div class="panel"><div class="admin-list">${items || `<div class="empty-panel"><strong>No announcements yet</strong>Create an announcement to publish it on your status page.</div>`}</div></div>`;
}

function bindAnnouncements() {
  $$("[data-new-announcement]").forEach((button) => button.addEventListener("click", () => openAnnouncementForm(null)));
  $$("[data-announcement-edit]").forEach((button) => button.addEventListener("click", () => {
    const announcement = state.announcements?.find((item) => String(item.id) === button.dataset.announcementEdit);
    if (announcement) openAnnouncementForm(announcement);
  }));
  $$("[data-announcement-delete]").forEach((button) => button.addEventListener("click", async () => {
    if (!(await confirmAction("Delete announcement?", "This announcement will be removed from the status page."))) return;
    try {
      await api(`/api/admin/announcements/${button.dataset.announcementDelete}`, { method: "DELETE" });
      toast("Announcement deleted.");
      await loadAnnouncements();
    } catch (error) {
      toast(error.message, "error");
    }
  }));
}

function openAnnouncementForm(announcement) {
  const isEdit = Boolean(announcement);
  const a = announcement || { title: "", body: "", published: true, pinned: false };
  openModal({
    eyebrow: isEdit ? "Edit announcement" : "New announcement",
    title: isEdit ? a.title : "New announcement",
    body: `<form class="modal-form" id="announcement-form">
      <div class="field"><label for="announcement-title">Title</label><input class="input" id="announcement-title" name="title" value="${esc(a.title)}" maxlength="160" required placeholder="Scheduled maintenance this weekend"></div>
      <div class="field"><label for="announcement-body">Message</label><textarea class="textarea" id="announcement-body" name="body" rows="7" maxlength="5000" placeholder="Share an update with everyone visiting your status page.">${esc(a.body || "")}</textarea></div>
      <label class="check-card"><input type="checkbox" name="published" ${a.published ? "checked" : ""}><span>Published<small>Visible on the public announcements page.</small></span></label>
      <label class="check-card"><input type="checkbox" name="pinned" ${a.pinned ? "checked" : ""}><span>Pin to top<small>Keep this announcement above newer updates.</small></span></label>
      <div class="form-error" id="modal-form-error" hidden></div>
    </form>`,
    footer: `<button class="btn btn-ghost" type="button" data-close-dialog>Cancel</button><button class="btn btn-primary" type="submit" form="announcement-form" id="announcement-save">${isEdit ? "Save changes" : "Publish announcement"}</button>`,
    onOpen() {
      const errorBox = $("#modal-form-error");
      if (errorBox) {
        errorBox.setAttribute("role", "alert");
        errorBox.setAttribute("tabindex", "-1");
        $("#admin-dialog-body").prepend(errorBox);
      }
      $("#announcement-form").addEventListener("submit", async (event) => {
        event.preventDefault();
        const data = new FormData(event.currentTarget);
        const save = $("#announcement-save");
        save.disabled = true;
        try {
          const payload = {
            title: data.get("title"),
            body: data.get("body"),
            published: data.has("published"),
            pinned: data.has("pinned"),
          };
          if (isEdit) await api(`/api/admin/announcements/${announcement.id}`, { method: "PUT", body: payload });
          else await api("/api/admin/announcements", { method: "POST", body: payload });
          closeModal();
          toast(isEdit ? "Announcement updated." : "Announcement published.");
          await loadAnnouncements();
        } catch (error) {
          modalError(error.message);
          save.disabled = false;
        }
      });
    },
  });
}

/* ------------------------------------------------------------------ maintenance */
async function loadMaintenance() {
  const data = await api("/api/admin/maintenance");
  state.maintenance = data.maintenance;
  state.monitors = data.monitors || state.monitors;
  const view = $("#admin-view");
  view.innerHTML = renderMaintenance(data.maintenance);
  bindMaintenance();
  updateNavCounts();
}

function renderMaintenance(items) {
  const cards = items.map((item) => `<div class="admin-list-item" data-maintenance-card="${item.id}">
    <span class="status-dot status-${item.effective_status === "completed" ? "up" : item.effective_status === "in_progress" ? "maintenance" : "pending"}"></span>
    <div class="admin-list-copy">
      <div class="admin-list-title">${esc(item.title)} ${item.effective_status === "completed" ? badge("up", "Completed") : item.effective_status === "in_progress" ? badge("maintenance", "In progress") : badge("pending", "Scheduled")}</div>
      ${item.summary ? `<div class="admin-list-summary">${esc(item.summary)}</div>` : ""}
      <div class="admin-list-meta"><span>${esc(fmtDate(item.start_at))}</span><span>→</span><span>${esc(fmtDate(item.end_at))}</span><span>·</span><span>${item.affects_all ? "All services" : `${item.monitors.length} service${item.monitors.length === 1 ? "" : "s"}`}</span></div>
    </div>
    <div class="admin-list-actions">
      <button class="btn btn-ghost btn-sm" type="button" data-maintenance-open="${item.id}">Open</button>
      <button class="btn btn-ghost btn-sm" type="button" data-maintenance-delete="${item.id}" title="Hold to delete">${icon("trash")}</button>
    </div>
  </div>`).join("");
  return `<div class="page-head"><div><h1>Maintenance</h1><p>${esc(TITLES.maintenance[1])}</p></div><div class="page-actions"><button class="btn btn-ghost btn-sm" type="button" data-refresh>${icon("refresh")} Refresh</button><button class="btn btn-primary btn-sm" type="button" data-new-maintenance>${icon("plus")} Schedule window</button></div></div>
    <div class="admin-list">${cards || `<div class="empty-panel"><strong>No maintenance scheduled</strong>Plan a window to suppress alerts and show it on your status page.</div>`}</div>`;
}

function bindMaintenance() {
  $$("[data-new-maintenance]").forEach((button) => button.addEventListener("click", () => openMaintenanceForm()));
  $$("[data-refresh]").forEach((button) => button.addEventListener("click", refreshView));
  $$("[data-maintenance-open]").forEach((button) => button.addEventListener("click", () => openMaintenanceDetail(button.dataset.maintenanceOpen)));
  $$("[data-maintenance-delete]").forEach((button) => button.addEventListener("click", async () => {
    if (!(await confirmAction("Delete maintenance window?", "This cannot be undone."))) return;
    try {
      await api(`/api/admin/maintenance/${button.dataset.maintenanceDelete}`, { method: "DELETE" });
      toast("Maintenance window deleted.");
      await loadMaintenance();
    } catch (error) {
      toast(error.message, "error");
    }
  }));
}

async function openMaintenanceForm(item = null) {
  await ensureMonitors();
  const selected = new Set((item?.monitors || []).map((monitor) => monitor.id));
  openModal({
    eyebrow: item ? "Edit maintenance" : "Maintenance",
    title: item ? item.title : "Schedule maintenance",
    body: `<form class="modal-form" id="maintenance-form">
      <div class="form-grid">
        <div class="field span-2"><label for="maintenance-title">Title</label><input class="input" id="maintenance-title" name="title" value="${esc(item?.title || "")}" placeholder="Scheduled network maintenance" required></div>
        <div class="field span-2"><label for="maintenance-summary">Summary</label><textarea class="textarea" id="maintenance-summary" name="summary" placeholder="What is happening and why?">${esc(item?.summary || "")}</textarea></div>
        <div class="field"><label for="maintenance-start">Start</label><input class="input" id="maintenance-start" name="start_at" type="datetime-local" value="${toLocalInput(item?.start_at)}" required></div>
        <div class="field"><label for="maintenance-end">End</label><input class="input" id="maintenance-end" name="end_at" type="datetime-local" value="${toLocalInput(item?.end_at)}" required></div>
        <label class="check-card span-2"><input type="checkbox" name="hide_monitors" ${item?.hide_monitors ? "checked" : ""}><span>Hide affected monitors from the public status page during this window<small>They automatically return to the status page after the window ends.</small></span></label>
        <div class="field span-2"><label>Affected services</label>
          <label class="check-card" style="margin-bottom:8px"><input type="checkbox" id="maintenance-all" name="affects_all" ${item?.affects_all ? "checked" : ""}><span>All services<small>Apply this window to every monitor.</small></span></label>
          <div class="check-grid" id="maintenance-monitors">${state.monitors.map((monitor) => `<label class="check-card"><input type="checkbox" name="monitor_ids" value="${monitor.id}" ${selected.has(monitor.id) ? "checked" : ""}><span>${esc(monitor.name)}<small>${esc(TYPE_LABELS[monitor.type] || monitor.type)}</small></span></label>`).join("")}</div>
        </div>
      </div>
      <div class="form-error" id="modal-form-error" hidden></div>
    </form>`,
    footer: `<button class="btn btn-ghost" type="button" data-close-dialog>Cancel</button><button class="btn btn-primary" type="submit" form="maintenance-form" id="maintenance-save">${item ? "Save changes" : "Schedule window"}</button>`,
    onOpen() {
      const form = $("#maintenance-form");
      form.addEventListener("submit", async (event) => {
        event.preventDefault();
        const data = new FormData(form);
        const save = $("#maintenance-save");
        save.disabled = true;
        try {
          const payload = {
            title: data.get("title"),
            summary: data.get("summary"),
            start_at: new Date(data.get("start_at")).toISOString(),
            end_at: new Date(data.get("end_at")).toISOString(),
            affects_all: data.has("affects_all"),
            hide_monitors: data.has("hide_monitors"),
            monitor_ids: data.getAll("monitor_ids").map(Number),
          };
          if (item) await api(`/api/admin/maintenance/${item.id}`, { method: "PUT", body: payload });
          else await api("/api/admin/maintenance", { method: "POST", body: payload });
          closeModal();
          toast(item ? "Maintenance updated." : "Maintenance window scheduled.");
          await loadMaintenance();
        } catch (error) {
          const box = $("#modal-form-error");
          box.textContent = error.message;
          box.hidden = false;
          save.disabled = false;
        }
      });
    },
  });
}

async function openMaintenanceDetail(id) {
  openModal({ eyebrow: "Maintenance", title: "Loading…", body: loading() });
  try {
    const item = await api(`/api/admin/maintenance/${id}`);
    const updates = item.updates.slice().reverse().map((update) => `<div class="incident-update">
      <div class="update-head"><span class="update-status">${esc(update.status)}</span><span class="update-time">${esc(fmtDate(update.created_at))}</span></div>
      <p>${esc(update.message)}</p>
    </div>`).join("");
    openModal({
      eyebrow: "Maintenance window",
      title: item.title,
      body: `<div class="detail-head"><div><span class="eyebrow">${esc(item.effective_status)}</span><h2 class="detail-title" style="font-size:19px">${esc(item.title)}</h2><p class="detail-subtitle">${esc(fmtDate(item.start_at))} → ${esc(fmtDate(item.end_at))}</p></div>${item.effective_status === "completed" ? badge("up", "Completed") : item.effective_status === "in_progress" ? badge("maintenance", "In progress") : badge("pending", "Scheduled")}</div>
        ${item.summary ? `<p class="muted" style="white-space:pre-line;font-size:12.5px;margin-top:16px">${esc(item.summary)}</p>` : ""}
        <div class="detail-section"><h4>Affected services</h4><div class="muted-box">${item.affects_all ? "All services" : item.monitors.map((monitor) => `<span class="badge" style="margin:2px 4px 2px 0">${esc(monitor.name)}</span>`).join("") || "No services selected"}</div></div>
        <div class="detail-section"><h4>Updates</h4><div class="incident-updates">${updates || `<p class="muted">No updates yet.</p>`}</div></div>
        ${item.status !== "completed" ? `<form class="modal-form" id="maintenance-update-form" style="margin-top:18px;padding-top:16px;border-top:1px solid var(--border)">
          <div class="form-grid"><div class="field"><label for="maintenance-update-status">Status</label><select class="select" id="maintenance-update-status" name="status"><option value="in_progress">In progress</option><option value="scheduled">Scheduled</option><option value="completed">Completed</option></select></div><div class="field span-2"><label for="maintenance-update-message">Message</label><textarea class="textarea" id="maintenance-update-message" name="message" required placeholder="Post a maintenance update…"></textarea></div></div>
          <div class="form-error" id="modal-form-error" hidden></div>
          <div style="display:flex;justify-content:flex-end"><button class="btn btn-primary btn-sm" type="submit">Post update</button></div>
        </form>` : ""}`,
      footer: `<button class="btn btn-ghost" type="button" id="maintenance-edit">Edit window</button><button class="btn btn-ghost" type="button" data-close-dialog>Close</button>`,
    });
    $("#maintenance-edit")?.addEventListener("click", () => openMaintenanceForm(item));
    $("#maintenance-update-form")?.addEventListener("submit", async (event) => {
      event.preventDefault();
      const data = new FormData(event.currentTarget);
      try {
        await api(`/api/admin/maintenance/${id}/updates`, { method: "POST", body: { status: data.get("status"), message: data.get("message") } });
        toast("Maintenance updated.");
        await openMaintenanceDetail(id);
        await loadMaintenance();
      } catch (error) {
        const box = $("#modal-form-error");
        box.textContent = error.message;
        box.hidden = false;
      }
    });
  } catch (error) {
    openModal({ eyebrow: "Maintenance", title: "Error", body: `<div class="form-error">${esc(error.message)}</div>`, footer: `<button class="btn btn-ghost" type="button" data-close-dialog>Close</button>` });
  }
}

/* ------------------------------------------------------------------ notifications */
async function loadNotifications() {
  const data = await api("/api/admin/notifications");
  state.notifications = data.notifications;
  state.monitors = data.monitors;
  const view = $("#admin-view");
  view.innerHTML = renderNotifications(data.notifications);
  bindNotifications();
}

function renderNotifications(notifications) {
  const cards = notifications.map((notification) => `<div class="notification-card">
    <span class="notification-icon">${icon("send")}</span>
    <div class="notification-copy">
      <strong>${esc(notification.name)} ${notification.active ? badge("up", "Active") : badge("pending", "Paused")}</strong>
      <p>${esc(NOTIFICATION_LABELS[notification.type] || notification.type)} · ${notification.global ? "All monitors" : notification.monitors.length ? notification.monitors.map((monitor) => esc(monitor.name)).join(", ") : "No monitors selected"}</p>
      <div class="notification-events">${notification.events.map((event) => `<span class="badge">${esc(EVENT_LABELS[event] || event)}</span>`).join("")}</div>
      ${notification.last_error ? `<p style="color:var(--down)">Last error: ${esc(notification.last_error)}</p>` : notification.last_sent_at ? `<p>Last sent ${esc(fmtAgo(notification.last_sent_at))}</p>` : ""}
    </div>
    <div class="notification-actions">
      <button class="btn btn-ghost btn-sm" type="button" data-notification-test="${notification.id}">Test</button>
      <button class="btn btn-ghost btn-sm" type="button" data-notification-edit="${notification.id}">${icon("edit")}</button>
      <button class="btn btn-ghost btn-sm" type="button" data-notification-delete="${notification.id}" title="Hold to delete">${icon("trash")}</button>
    </div>
  </div>`).join("");
  return `<div class="page-head"><div><h1>Notifications</h1><p>${esc(TITLES.notifications[1])}</p></div><div class="page-actions"><button class="btn btn-ghost btn-sm" type="button" data-refresh>${icon("refresh")} Refresh</button><button class="btn btn-primary btn-sm" type="button" data-new-notification>${icon("plus")} Add integration</button></div></div>
    <div class="admin-list">${cards || `<div class="empty-panel"><strong>No notifications configured</strong>Add Discord, Slack, Telegram, ntfy, email or a webhook.</div>`}</div>`;
}

function bindNotifications() {
  $$("[data-new-notification]").forEach((button) => button.addEventListener("click", () => openNotificationForm(null)));
  $$("[data-refresh]").forEach((button) => button.addEventListener("click", refreshView));
  $$("[data-notification-edit]").forEach((button) => button.addEventListener("click", () => {
    const item = state.notifications.find((notification) => String(notification.id) === button.dataset.notificationEdit);
    if (item) openNotificationForm(item);
  }));
  $$("[data-notification-test]").forEach((button) => button.addEventListener("click", async () => {
    button.disabled = true;
    try {
      const result = await api(`/api/admin/notifications/${button.dataset.notificationTest}/test`, { method: "POST" });
      toast(result.message || "Test notification sent.");
    } catch (error) {
      toast(error.message, "error");
    } finally {
      button.disabled = false;
    }
  }));
  $$("[data-notification-delete]").forEach((button) => button.addEventListener("click", async () => {
    if (!(await confirmAction("Delete integration?", "It will stop receiving Pulse alerts."))) return;
    try {
      await api(`/api/admin/notifications/${button.dataset.notificationDelete}`, { method: "DELETE" });
      toast("Integration deleted.");
      await loadNotifications();
    } catch (error) {
      toast(error.message, "error");
    }
  }));
}

function configValue(config, key) {
  return esc(config?.[key] ?? "");
}

function notificationForm(item) {
  const config = item?.config || {};
  const type = item?.type || "webhook";
  const events = item?.events || ["down", "up", "degraded", "incident", "maintenance"];
  const selectedMonitors = (item?.monitors || []).map((monitor) => monitor.id);
  return `<form class="modal-form" id="notification-form">
    <div class="form-grid">
      <div class="field"><label for="notification-name">Name</label><input class="input" id="notification-name" name="name" value="${esc(item?.name || "")}" placeholder="Ops Discord" required></div>
      <div class="field"><label for="notification-type">Type</label><select class="select" id="notification-type" name="type">${Object.entries(NOTIFICATION_LABELS).map(([value, label]) => `<option value="${value}" ${type === value ? "selected" : ""}>${label}</option>`).join("")}</select></div>
    </div>
    <div data-provider="webhook"><div class="field"><label for="webhook-url">Webhook URL</label><input class="input" id="webhook-url" name="config_webhook_url" value="${configValue(config, "url")}" placeholder="https://example.com/hooks/pulse"></div></div>
    <div data-provider="discord"><div class="field"><label for="discord-url">Discord webhook URL</label><input class="input" id="discord-url" name="config_discord_url" value="${configValue(config, "url")}" placeholder="https://discord.com/api/webhooks/…"></div></div>
    <div data-provider="slack"><div class="field"><label for="slack-url">Slack webhook URL</label><input class="input" id="slack-url" name="config_slack_url" value="${configValue(config, "url")}" placeholder="https://hooks.slack.com/services/…"></div></div>
    <div data-provider="telegram"><div class="form-grid"><div class="field"><label for="telegram-token">Bot token</label><input class="input secret-input" id="telegram-token" name="config_bot_token" value="${configValue(config, "bot_token")}"></div><div class="field"><label for="telegram-chat">Chat ID</label><input class="input" id="telegram-chat" name="config_chat_id" value="${configValue(config, "chat_id")}" placeholder="-100123456789"></div></div></div>
    <div data-provider="ntfy"><div class="form-grid"><div class="field"><label for="ntfy-url">Server</label><input class="input" id="ntfy-url" name="config_ntfy_url" value="${configValue(config, "url") || "https://ntfy.sh"}"></div><div class="field"><label for="ntfy-topic">Topic</label><input class="input" id="ntfy-topic" name="config_topic" value="${configValue(config, "topic")}"></div><div class="field span-2"><label for="ntfy-token">Access token (optional)</label><input class="input secret-input" id="ntfy-token" name="config_token" value="${configValue(config, "token")}"></div></div></div>
    <div data-provider="smtp"><div class="form-grid"><div class="field"><label for="smtp-host">SMTP host</label><input class="input" id="smtp-host" name="config_host" value="${configValue(config, "host")}"></div><div class="field"><label for="smtp-port">Port</label><input class="input" id="smtp-port" name="config_port" type="number" value="${configValue(config, "port") || 587}"></div><div class="field"><label for="smtp-username">Username</label><input class="input" id="smtp-username" name="config_username" value="${configValue(config, "username")}"></div><div class="field"><label for="smtp-password">Password</label><input class="input secret-input" id="smtp-password" name="config_password" type="password" value="${configValue(config, "password")}"></div><div class="field"><label for="smtp-from">From address</label><input class="input" id="smtp-from" name="config_from" value="${configValue(config, "from")}" placeholder="status@example.com"></div><div class="field"><label for="smtp-to">Recipients</label><input class="input" id="smtp-to" name="config_to" value="${configValue(config, "to")}" placeholder="ops@example.com, oncall@example.com"></div><label class="check-card span-2"><input type="checkbox" name="config_tls" ${config.tls !== false ? "checked" : ""}><span>Use STARTTLS<small>Recommended for port 587.</small></span></label><label class="check-card span-2"><input type="checkbox" name="include_subscribers" ${item?.include_subscribers ? "checked" : ""}><span>Also email status page subscribers<small>They receive incident and maintenance updates.</small></span></label></div></div>
    <div class="modal-section"><h3>Trigger on</h3><div class="check-grid">${Object.entries(EVENT_LABELS).map(([value, label]) => `<label class="check-card"><input type="checkbox" name="events" value="${value}" ${events.includes(value) ? "checked" : ""}><span>${esc(label)}</span></label>`).join("")}</div></div>
    <div class="modal-section"><h3>Monitors</h3>
      <label class="check-card" style="margin-bottom:8px"><input type="checkbox" id="notification-all-monitors" name="all_monitors" ${item?.global !== false ? "checked" : ""}><span>All monitors<small>Send events for every current and future monitor.</small></span></label>
      <div class="check-grid" id="notification-monitor-grid">${state.monitors.map((monitor) => `<label class="check-card"><input type="checkbox" name="monitor_ids" value="${monitor.id}" ${selectedMonitors.includes(monitor.id) ? "checked" : ""}><span>${esc(monitor.name)}<small>${esc(TYPE_LABELS[monitor.type] || monitor.type)}</small></span></label>`).join("")}</div>
      <p class="field-hint" style="margin-top:6px">When All monitors is off, select at least one monitor.</p>
    </div>
    <label class="check-card" style="margin-top:12px"><input type="checkbox" name="active" ${item?.active !== false ? "checked" : ""}><span>Integration is active</span></label>
    <div class="form-error" id="modal-form-error" hidden></div>
  </form>`;
}

function openNotificationForm(item) {
  const isEdit = Boolean(item);
  openModal({
    eyebrow: isEdit ? "Edit integration" : "New integration",
    title: isEdit ? item.name : "Add notification",
    body: notificationForm(item),
    footer: `<button class="btn btn-ghost" type="button" data-close-dialog>Cancel</button><button class="btn btn-primary" type="submit" form="notification-form" id="notification-save">${isEdit ? "Save changes" : "Create integration"}</button>`,
    onOpen() {
      const form = $("#notification-form");
      const type = $("#notification-type");
      const applyProvider = () => {
        $$("[data-provider]").forEach((section) => {
          section.hidden = section.dataset.provider !== type.value;
        });
      };
      type.addEventListener("change", applyProvider);
      applyProvider();
      const allMonitors = $("#notification-all-monitors");
      const monitorGrid = $("#notification-monitor-grid");
      const applyMonitorScope = () => {
        const inputs = $$("input[name='monitor_ids']", monitorGrid);
        inputs.forEach((input) => { input.disabled = allMonitors.checked; });
        monitorGrid.style.opacity = allMonitors.checked ? "0.55" : "1";
      };
      allMonitors?.addEventListener("change", applyMonitorScope);
      applyMonitorScope();
      form.addEventListener("submit", async (event) => {
        event.preventDefault();
        const data = new FormData(form);
        const save = $("#notification-save");
        save.disabled = true;
        try {
          const config = {};
          const put = (key, value) => {
            if (value !== null && value !== undefined && String(value).trim() !== "") config[key] = value;
          };
          const urlField = {
            webhook: "config_webhook_url",
            discord: "config_discord_url",
            slack: "config_slack_url",
            ntfy: "config_ntfy_url",
          }[type.value];
          if (urlField) put("url", data.get(urlField));
          put("bot_token", data.get("config_bot_token"));
          put("chat_id", data.get("config_chat_id"));
          put("topic", data.get("config_topic"));
          put("token", data.get("config_token"));
          put("host", data.get("config_host"));
          if (type.value === "smtp") put("port", Number(data.get("config_port")) || undefined);
          put("username", data.get("config_username"));
          put("password", data.get("config_password"));
          put("from", data.get("config_from"));
          put("to", data.get("config_to"));
          if (type.value === "smtp") config.tls = data.has("config_tls");
          const all = data.has("all_monitors");
          const payload = {
            name: data.get("name"),
            type: type.value,
            config,
            events: data.getAll("events"),
            active: data.has("active"),
            include_subscribers: data.has("include_subscribers"),
            all_monitors: all,
            monitor_ids: all ? [] : data.getAll("monitor_ids").map(Number),
          };
          if (isEdit) await api(`/api/admin/notifications/${item.id}`, { method: "PUT", body: payload });
          else await api("/api/admin/notifications", { method: "POST", body: payload });
          closeModal();
          toast(isEdit ? "Integration updated." : "Integration created.");
          await loadNotifications();
        } catch (error) {
          const box = $("#modal-form-error");
          box.textContent = error.message;
          box.hidden = false;
          save.disabled = false;
        }
      });
    },
  });
}

/* ------------------------------------------------------------------ status page */
async function loadStatusPage() {
  const data = await api("/api/admin/status-page");
  state.statusPage = data.status_page;
  state.groups = data.groups;
  const view = $("#admin-view");
  view.innerHTML = renderStatusPage();
  bindStatusPage();
}

function logoPreviewInner(url) {
  return url ? `<img src="${esc(url)}" alt="">` : PULSE_MARK;
}

function updateLogoPreview() {
  const preview = $("#page-logo-preview");
  if (!preview) return;
  preview.innerHTML = logoPreviewInner($("#page-logo")?.value.trim() || "");
}

function updateLogoRemove() {
  const button = $("#page-logo-remove");
  if (button) button.hidden = state.statusPage.logo_url !== "/brand/logo";
}

function setStatusPageLogo(url) {
  state.statusPage.logo_url = url;
  const input = $("#page-logo");
  if (input) input.value = url;
  updateLogoPreview();
  updateLogoRemove();
}

async function logoRequest(path, options = {}) {
  const response = await fetch(path, {
    method: options.method || "GET",
    headers: {
      "X-CSRF-Token": state.csrf,
      ...(options.headers || {}),
    },
    body: options.body,
    cache: "no-store",
  });
  if (response.status === 401) {
    window.location.href = "/login?next=/admin";
    throw new Error("Session expired.");
  }
  const data = await response.json().catch(() => ({}));
  if (!response.ok) throw new Error(data.error || `Request failed (${response.status}).`);
  return data;
}

function renderStatusPage() {
  const page = state.statusPage;
  return `<div class="page-head"><div><h1>Status page</h1><p>${esc(TITLES["status-page"][1])}</p></div><div class="page-actions"><a class="btn btn-ghost btn-sm" href="/" target="_blank" rel="noopener">${icon("external")} Open page</a></div></div>
    <div class="panel form-card"><div class="panel-head"><div><h2>Brand & content</h2><p>Everything visitors see when they open your page.</p></div></div><div class="panel-body">
      <form id="status-page-form" class="modal-form">
        <div class="form-grid">
          <div class="field"><label for="page-title">Title</label><input class="input" id="page-title" name="title" value="${esc(page.title)}" required></div>
          <div class="field"><label for="page-accent">Accent colour</label><div style="display:flex;gap:8px"><input type="color" id="page-accent-picker" value="${esc(page.accent)}" style="width:42px;height:40px;border:1px solid var(--border);border-radius:9px;background:var(--card);padding:3px"><input class="input" id="page-accent" name="accent" value="${esc(page.accent)}" pattern="#[0-9a-fA-F]{6}"></div></div>
          <div class="field span-2"><label for="page-description">Description</label><input class="input" id="page-description" name="description" value="${esc(page.description)}"></div>
          <div class="field span-2"><label for="page-logo">Logo</label>
            <div class="logo-uploader">
              <span class="logo-preview" id="page-logo-preview" aria-hidden="true">${logoPreviewInner(page.logo_url)}</span>
              <div class="logo-uploader-copy">
                <div class="logo-uploader-actions">
                  <button class="btn btn-ghost btn-sm" type="button" id="page-logo-upload">Upload image</button>
                  <input class="sr-only" type="file" id="page-logo-file" accept="image/png,image/jpeg,image/gif,image/webp,image/svg+xml" tabindex="-1">
                  <button class="btn btn-ghost btn-sm" type="button" id="page-logo-remove" ${page.logo_url === "/brand/logo" ? "" : "hidden"}>Remove uploaded logo</button>
                </div>
                <span class="field-hint">PNG, JPEG, GIF, WebP or SVG up to 1 MiB. SVGs are sanitized. Uploads are stored in the database.</span>
                <input class="input" id="page-logo" name="logo_url" value="${esc(page.logo_url)}" placeholder="https://example.com/logo.svg">
                <span class="field-hint">Leave blank to use the Pulse mark. You can also paste an HTTPS or data:image URL.</span>
              </div>
            </div>
          </div>
          <div class="field"><label for="page-theme">Default theme</label><select class="select" id="page-theme" name="theme">${["system", "light", "dark"].map((value) => `<option value="${value}" ${page.theme === value ? "selected" : ""}>${value[0].toUpperCase() + value.slice(1)}</option>`).join("")}</select></div>
          <div class="field span-2"><label for="page-footer">Footer text</label><input class="input" id="page-footer" name="footer_text" value="${esc(page.footer_text)}" placeholder="Copyright © 2026 Acme"></div>
        </div>
        <div class="modal-section"><h3>Visibility</h3>
          ${toggle("show_hero", "Hero headline", "Show the large status headline and orbit.", page.show_hero)}
          ${toggle("show_uptime_bars", "90-day uptime bars", "Show daily uptime history on each service.", page.show_uptime_bars)}
          ${toggle("show_response_time", "Response times", "Show the last response time next to uptime.", page.show_response_time)}
          ${toggle("show_history", "Recent history", "Show the incident timeline below services.", page.show_history)}
          ${toggle("show_subscribe", "Email subscriptions", "Allow visitors to subscribe to updates.", page.show_subscribe)}
          ${toggle("show_powered_by", "Powered by Pulse", "Show a small attribution in the footer.", page.show_powered_by)}
        </div>
        <div class="modal-section"><h3>Footer links</h3>
          <div id="footer-links" class="admin-list"></div>
          <button class="btn btn-ghost btn-sm" type="button" id="add-footer-link" style="margin-top:8px">${icon("plus")} Add link</button>
        </div>
        <div class="form-error" id="page-form-error" hidden></div>
        <div class="form-actions"><button class="btn btn-primary" type="submit" id="page-save">Save status page</button></div>
      </form>
    </div></div>

    <div class="panel form-card" style="margin-top:14px"><div class="panel-head"><div><h2>Service groups</h2><p>Group monitors into logical sections. Empty groups are hidden.</p></div><button class="btn btn-ghost btn-sm" type="button" id="add-group">${icon("plus")} Add group</button></div><div class="panel-body"><div id="groups-editor" class="admin-list"></div></div></div>`;
}

function toggle(name, title, description, checked) {
  return `<label class="toggle-row"><span class="toggle-copy"><strong>${esc(title)}</strong><span>${esc(description)}</span></span><span class="switch"><input type="checkbox" name="${name}" ${checked ? "checked" : ""}><span class="switch-track"></span></span></label>`;
}

function bindStatusPage() {
  const form = $("#status-page-form");
  renderFooterLinks();
  renderGroupsEditor();
  $("#page-accent-picker")?.addEventListener("input", (event) => {
    $("#page-accent").value = event.target.value;
  });
  $("#page-accent")?.addEventListener("input", (event) => {
    if (/^#[0-9a-fA-F]{6}$/.test(event.target.value)) $("#page-accent-picker").value = event.target.value;
  });
  $("#page-logo")?.addEventListener("input", updateLogoPreview);
  $("#page-logo-upload")?.addEventListener("click", () => $("#page-logo-file")?.click());
  $("#page-logo-file")?.addEventListener("change", async (event) => {
    const input = event.currentTarget;
    const file = input.files?.[0];
    if (!file) return;
    try {
      if (!LOGO_TYPES.includes(file.type)) throw new Error("Choose a PNG, JPEG, GIF, WebP or SVG image.");
      if (!file.size) throw new Error("That image file is empty.");
      if (file.size > MAX_LOGO_BYTES) throw new Error("Logo images must be 1 MiB or smaller.");
      const data = await logoRequest("/api/admin/status-page/logo", {
        method: "POST",
        headers: { "Content-Type": file.type },
        body: file,
      });
      state.statusPage = data.status_page;
      setStatusPageLogo(data.logo_url || data.status_page.logo_url || "/brand/logo");
      toast("Logo uploaded.");
    } catch (error) {
      toast(error.message, "error");
    } finally {
      input.value = "";
    }
  });
  $("#page-logo-remove")?.addEventListener("click", async (event) => {
    const button = event.currentTarget;
    button.disabled = true;
    try {
      const data = await logoRequest("/api/admin/status-page/logo", { method: "DELETE" });
      state.statusPage = data.status_page;
      setStatusPageLogo(data.status_page.logo_url || "");
      toast("Uploaded logo removed.");
    } catch (error) {
      toast(error.message, "error");
    } finally {
      button.disabled = false;
    }
  });
  $("#add-footer-link")?.addEventListener("click", () => {
    syncFooterLinksFromDom();
    state.statusPage.footer_links.push({ label: "", url: "" });
    renderFooterLinks();
  });
  $("#add-group")?.addEventListener("click", openGroupForm);
  form.addEventListener("submit", async (event) => {
    event.preventDefault();
    const data = new FormData(form);
    const save = $("#page-save");
    save.disabled = true;
    try {
      const footerLinks = $$("[data-footer-link]").map((row) => ({ label: $("[data-link-label]", row).value.trim(), url: $("[data-link-url]", row).value.trim() })).filter((link) => link.label || link.url);
      const invalidLink = footerLinks.find((link) => !link.label || !/^https?:\/\//i.test(link.url));
      if (invalidLink) throw new Error("Footer links need a label and an http(s) URL.");
      const payload = {
        title: data.get("title"),
        description: data.get("description"),
        logo_url: data.get("logo_url"),
        accent: data.get("accent"),
        theme: data.get("theme"),
        footer_text: data.get("footer_text"),
        show_hero: data.has("show_hero"),
        show_uptime_bars: data.has("show_uptime_bars"),
        show_response_time: data.has("show_response_time"),
        show_history: data.has("show_history"),
        show_subscribe: data.has("show_subscribe"),
        show_powered_by: data.has("show_powered_by"),
        footer_links: footerLinks,
      };
      const result = await api("/api/admin/status-page", { method: "PUT", body: payload });
      state.statusPage = result.status_page;
      setStatusPageLogo(result.status_page.logo_url || "");
      toast("Status page saved.");
      save.disabled = false;
    } catch (error) {
      const box = $("#page-form-error");
      box.textContent = error.message;
      box.hidden = false;
      save.disabled = false;
    }
  });
}

function syncFooterLinksFromDom() {
  const rows = $$("[data-footer-link]");
  if (!rows.length) return;
  state.statusPage.footer_links = rows.map((row) => ({
    label: $("[data-link-label]", row).value.trim(),
    url: $("[data-link-url]", row).value.trim(),
  })).filter((link) => link.label || link.url);
}

function renderFooterLinks() {
  const root = $("#footer-links");
  if (!root) return;
  root.innerHTML = (state.statusPage.footer_links || []).map((link, index) => `<div class="footer-link-row" data-footer-link="${index}"><input class="input" data-link-label value="${esc(link.label)}" placeholder="Label"><input class="input" data-link-url value="${esc(link.url)}" placeholder="https://example.com"><button class="icon-button" type="button" data-remove-footer-link="${index}" aria-label="Remove link">${icon("trash")}</button></div>`).join("") || `<p class="field-hint">No footer links. Add one for your website, panel or support.</p>`;
  $$("[data-remove-footer-link]").forEach((button) => button.addEventListener("click", () => {
    syncFooterLinksFromDom();
    state.statusPage.footer_links.splice(Number(button.dataset.removeFooterLink), 1);
    renderFooterLinks();
  }));
}

function renderGroupsEditor() {
  const root = $("#groups-editor");
  if (!root) return;
  root.innerHTML = state.groups.map((group) => `<div class="group-editor-row" data-group-row="${group.id}">
    <label class="group-editor-field">
      <span>Name</span>
      <input class="input" data-group-name value="${esc(group.name)}" placeholder="Group name">
    </label>
    <label class="group-editor-field">
      <span>Description</span>
      <input class="input" data-group-description value="${esc(group.description || "")}" placeholder="Optional description">
    </label>
    <div class="group-editor-actions">
      <button class="btn btn-ghost btn-sm" type="button" data-group-save="${group.id}">${icon("check")} Save</button>
      <button class="icon-button" type="button" data-group-delete="${group.id}" aria-label="Hold to delete group" title="Hold to delete group">${icon("trash")}</button>
    </div>
  </div>`).join("") || `<p class="field-hint">No groups yet. Add a group to organise the page.</p>`;
  $$("[data-group-save]").forEach((button) => button.addEventListener("click", async () => {
    const row = button.closest("[data-group-row]");
    try {
      await api(`/api/admin/groups/${button.dataset.groupSave}`, {
        method: "PUT",
        body: {
          name: $("[data-group-name]", row).value,
          description: $("[data-group-description]", row).value,
        },
      });
      toast("Group saved.");
      await refreshGroupsEditor();
    } catch (error) {
      toast(error.message, "error");
    }
  }));
  $$("[data-group-delete]").forEach((button) => button.addEventListener("click", async () => {
    const group = state.groups.find((item) => String(item.id) === button.dataset.groupDelete);
    if (!group) return;
    if (!(await confirmAction("Delete group?", `${group.name} will be removed. Its monitors become ungrouped.`))) return;
    try {
      await api(`/api/admin/groups/${group.id}`, { method: "DELETE" });
      toast("Group deleted.");
      await refreshGroupsEditor();
    } catch (error) {
      toast(error.message, "error");
    }
  }));
}

async function refreshGroupsEditor() {
  const data = await api("/api/admin/status-page");
  state.groups = data.groups;
  renderGroupsEditor();
}

function openGroupForm() {
  openModal({
    eyebrow: "Status page",
    title: "Add service group",
    small: true,
    body: `<form class="modal-form" id="group-form"><div class="field"><label for="group-name">Name</label><input class="input" id="group-name" name="name" required placeholder="Core services"></div><div class="field"><label for="group-description">Description (optional)</label><input class="input" id="group-description" name="description" placeholder="Customer-facing services"></div><div class="form-error" id="modal-form-error" hidden></div></form>`,
    footer: `<button class="btn btn-ghost" type="button" data-close-dialog>Cancel</button><button class="btn btn-primary" type="submit" form="group-form">Add group</button>`,
    onOpen() {
      $("#group-form").addEventListener("submit", async (event) => {
        event.preventDefault();
        const data = new FormData(event.currentTarget);
        try {
          await api("/api/admin/groups", { method: "POST", body: { name: data.get("name"), description: data.get("description") } });
          closeModal();
          toast("Group created.");
          await refreshGroupsEditor();
        } catch (error) {
          const box = $("#modal-form-error");
          box.textContent = error.message;
          box.hidden = false;
        }
      });
    },
  });
}

/* ------------------------------------------------------------------ settings */
async function loadSettings() {
  const data = await api("/api/admin/settings");
  state.settings = data.app_settings;
  state.subscribers = data.subscribers;
  const view = $("#admin-view");
  view.innerHTML = renderSettings(data);
  bindSettings();
}

function renderSettings(data) {
  const settings = data.app_settings;
  const subscribers = data.subscribers || [];
  return `<div class="page-head"><div><h1>Settings</h1><p>${esc(TITLES.settings[1])}</p></div></div>
    <div class="panel form-card"><div class="panel-head"><div><h2>Account</h2><p>Your administrator login.</p></div></div><div class="panel-body">
      <form id="account-form" class="modal-form">
        <div class="form-grid"><div class="field"><label for="account-username">Username</label><input class="input" id="account-username" name="username" value="${esc(state.user.username)}" required></div></div>
        <div class="form-section"><h3>Change password</h3><div class="form-grid">
          <div class="field"><label for="account-current">Current password</label><input class="input" id="account-current" name="current_password" type="password" autocomplete="current-password"></div>
          <div class="field"><label for="account-new">New password</label><input class="input" id="account-new" name="new_password" type="password" autocomplete="new-password" minlength="8"></div>
          <div class="field span-2"><label for="account-confirm">Confirm new password</label><input class="input" id="account-confirm" name="new_password_confirm" type="password" autocomplete="new-password" minlength="8"></div>
        </div></div>
        <div class="form-error" id="account-error" hidden></div>
        <div class="form-actions"><button class="btn btn-primary" type="submit" id="account-save">Save account</button></div>
      </form>
    </div></div>

    <div class="panel form-card" style="margin-top:14px"><div class="panel-head"><div><h2>Application</h2><p>Public URL, retention and timezone.</p></div></div><div class="panel-body">
      <form id="app-settings-form" class="modal-form">
        <div class="form-grid">
          <div class="field span-2"><label for="app-base-url">Public status page URL</label><input class="input" id="app-base-url" name="base_url" value="${esc(settings.base_url)}" placeholder="https://status.example.com"><span class="field-hint">Used in notification links and feeds. Leave blank to use the request host.</span></div>
          <div class="field"><label for="app-retention">Raw check retention (days)</label><input class="input" id="app-retention" name="check_retention_days" type="number" min="7" max="3650" value="${esc(settings.check_retention_days)}"></div>
          <div class="field"><label for="app-incident-retention">Resolved incident retention (days)</label><input class="input" id="app-incident-retention" name="incident_retention_days" type="number" min="30" max="3650" value="${esc(settings.incident_retention_days)}"></div>

        </div>
        <div class="form-error" id="app-settings-error" hidden></div>
        <div class="form-actions"><button class="btn btn-primary" type="submit" id="app-settings-save">Save application settings</button></div>
      </form>
    </div></div>

    <div class="panel form-card" style="margin-top:14px"><div class="panel-head"><div><h2>Status page subscribers</h2><p>${subscribers.length} active subscriber${subscribers.length === 1 ? "" : "s"}.</p></div><a class="btn btn-ghost btn-sm" href="/api/admin/export" download>${icon("external")} Download backup</a></div><div class="panel-body flush">
      ${subscribers.length ? `<div class="table-wrap"><table class="table"><thead><tr><th>Email</th><th>Subscribed</th><th></th></tr></thead><tbody>${subscribers.map((subscriber) => `<tr><td>${esc(subscriber.email)}</td><td class="muted">${esc(fmtDate(subscriber.created_at))}</td><td><div class="cell-actions"><button class="btn btn-ghost btn-sm" type="button" data-subscriber-delete="${subscriber.id}" title="Hold to delete">${icon("trash")}</button></div></td></tr>`).join("")}</tbody></table></div>` : `<div class="empty-panel"><strong>No subscribers yet</strong>Visitors can subscribe from the public status page.</div>`}
    </div></div>

    <div class="panel form-card" style="margin-top:14px"><div class="panel-head"><div><h2>About</h2><p>Pulse ${esc(boot.version || "1.0.0")} · Rust + SQLite</p></div></div><div class="panel-body"><p class="muted" style="font-size:12px">Pulse is a self-hosted uptime monitor. Data lives in <span class="inline-code">${esc(boot.data_dir || "data/pulse.db")}</span>. Back up the data directory to keep your history.</p></div></div>`;
}

function bindSettings() {
  $("#account-form")?.addEventListener("submit", async (event) => {
    event.preventDefault();
    const data = new FormData(event.currentTarget);
    const box = $("#account-error");
    box.hidden = true;
    try {
      const payload = { username: data.get("username") };
      if (data.get("new_password")) {
        payload.current_password = data.get("current_password");
        payload.new_password = data.get("new_password");
        payload.new_password_confirm = data.get("new_password_confirm");
      }
      const result = await api("/api/admin/account", { method: "PUT", body: payload });
      state.user = result.user;
      const sidebarName = $(".sidebar-user-copy strong");
      if (sidebarName) sidebarName.textContent = result.user.username;
      const avatar = $(".sidebar-user .avatar");
      if (avatar) avatar.textContent = (result.user.username[0] || "A").toUpperCase();
      toast("Account updated.");
    } catch (error) {
      box.textContent = error.message;
      box.hidden = false;
    }
  });
  $("#app-settings-form")?.addEventListener("submit", async (event) => {
    event.preventDefault();
    const data = new FormData(event.currentTarget);
    const box = $("#app-settings-error");
    box.hidden = true;
    try {
      const result = await api("/api/admin/settings", {
        method: "PUT",
        body: {
          base_url: data.get("base_url"),
          check_retention_days: Number(data.get("check_retention_days")),
          incident_retention_days: Number(data.get("incident_retention_days")),
        },
      });
      state.settings = result.app_settings;
      toast("Settings saved.");
    } catch (error) {
      box.textContent = error.message;
      box.hidden = false;
    }
  });
  $$("[data-subscriber-delete]").forEach((button) => button.addEventListener("click", async () => {
    if (!(await confirmAction("Remove subscriber?", "They will stop receiving status update emails."))) return;
    try {
      await api(`/api/admin/subscribers/${button.dataset.subscriberDelete}`, { method: "DELETE" });
      toast("Subscriber removed.");
      await loadSettings();
    } catch (error) {
      toast(error.message, "error");
    }
  }));
}

/* ------------------------------------------------------------------ shell */
async function loadReferenceData() {
  try {
    const data = await api("/api/admin/gamedig-games");
    state.gamedigGames = data.games || [];
  } catch (error) {
    // GameDig still works with a manually typed game key.
  }
}

/* ------------------------------------------------------- motion + interaction */
function syncThemeButtons() {
  const dark = document.documentElement.classList.contains("dark");
  $$(".js-theme-toggle").forEach((button) => {
    button.setAttribute("aria-pressed", String(dark));
    button.setAttribute("aria-label", dark ? "Switch to light theme" : "Switch to dark theme");
    button.title = dark ? "Switch to light theme" : "Switch to dark theme";
  });
  const meta = $('meta[name="theme-color"]');
  if (meta) meta.setAttribute("content", dark ? "#000000" : "#fafafa");
}

function applyTheme(dark) {
  document.documentElement.classList.toggle("dark", dark);
  document.documentElement.dataset.theme = dark ? "dark" : "light";
  try { localStorage.setItem("pulse-theme", dark ? "dark" : "light"); } catch (error) {}
  syncThemeButtons();
}

function toggleTheme() {
  const root = document.documentElement;
  const dark = !root.classList.contains("dark");
  if (!reduceMotion() && typeof document.startViewTransition === "function") {
    try {
      const transition = document.startViewTransition(() => applyTheme(dark));
      transition.finished.catch(() => {
        if (document.documentElement.classList.contains("dark") !== dark) applyTheme(dark);
      });
      return;
    } catch (error) {
      // Fall through to the CSS crossfade.
    }
  }
  root.classList.add("theme-crossfade");
  applyTheme(dark);
  setTimeout(() => root.classList.remove("theme-crossfade"), 420);
}

function setupInputFeedback() {
  const clearInvalid = (event) => {
    const field = event.target;
    if (!field?.matches?.(".input, .select, .textarea")) return;
    field.classList.remove("field-invalid");
    field.removeAttribute("aria-invalid");
  };
  document.addEventListener("invalid", (event) => {
    const field = event.target;
    if (!field?.matches?.(".input, .select, .textarea")) return;
    field.setAttribute("aria-invalid", "true");
    field.classList.remove("field-invalid");
    void field.offsetWidth;
    field.classList.add("field-invalid");
  }, true);
  document.addEventListener("input", clearInvalid, true);
  document.addEventListener("change", clearInvalid, true);
  let frame = 0;
  const observer = new MutationObserver(() => {
    if (frame) return;
    frame = requestAnimationFrame(() => {
      frame = 0;
      $$(".form-error:not([hidden])").forEach((box) => {
        if (!box.textContent.trim() || box.classList.contains("shake")) return;
        box.classList.remove("shake");
        void box.offsetWidth;
        box.classList.add("shake");
        setTimeout(() => box.classList.remove("shake"), 620);
      });
    });
  });
  observer.observe(document.body, { subtree: true, childList: true, characterData: true, attributes: true, attributeFilter: ["hidden"] });
}

let holdState = null;

function cancelHoldVisual(button) {
  if (!button) return;
  button.classList.remove("hold-active", "hold-ready");
  button.style.setProperty("--hold-progress", "0");
}

function finishHold(passed) {
  const state = holdState;
  if (!state) return;
  holdState = null;
  cancelAnimationFrame(state.raf);
  const button = state.button;
  if (passed) {
    button.dataset.holdPass = "1";
    button.classList.add("hold-ready");
    button.style.setProperty("--hold-progress", "1");
    setTimeout(() => {
      delete button.dataset.holdPass;
      button.classList.remove("hold-ready", "hold-active");
      button.style.setProperty("--hold-progress", "0");
    }, 520);
  } else {
    cancelHoldVisual(button);
  }
}

function setupHoldToConfirm() {
  document.addEventListener("pointerdown", (event) => {
    if (event.pointerType === "mouse" && event.button !== 0) return;
    const button = event.target.closest(HOLD_SELECTOR);
    if (!button || button.disabled) return;
    if (holdState) finishHold(false);
    const started = performance.now();
    const state = {
      button,
      pointerId: event.pointerId,
      startX: event.clientX,
      startY: event.clientY,
      started,
      raf: 0,
    };
    button.classList.remove("hold-ready");
    button.classList.add("hold-active");
    button.style.setProperty("--hold-progress", "0");
    const tick = () => {
      if (holdState !== state) return;
      const progress = Math.min(1, (performance.now() - started) / HOLD_MS);
      button.style.setProperty("--hold-progress", progress.toFixed(3));
      if (progress >= 1) {
        button.classList.add("hold-ready");
        return;
      }
      state.raf = requestAnimationFrame(tick);
    };
    state.raf = requestAnimationFrame(tick);
    holdState = state;
  }, true);

  document.addEventListener("pointermove", (event) => {
    if (!holdState) return;
    const limit = event.pointerType === "touch" ? 22 : 14;
    if (Math.hypot(event.clientX - holdState.startX, event.clientY - holdState.startY) > limit) finishHold(false);
  }, true);

  window.addEventListener("blur", () => finishHold(false));

  document.addEventListener("pointerup", (event) => {
    if (!holdState || event.pointerId !== holdState.pointerId) return;
    finishHold(performance.now() - holdState.started >= HOLD_MS);
  }, true);

  document.addEventListener("pointercancel", () => finishHold(false), true);

  document.addEventListener("contextmenu", (event) => {
    if (holdState) event.preventDefault();
  }, true);

  document.addEventListener("click", (event) => {
    const button = event.target.closest(HOLD_SELECTOR);
    if (!button) return;
    if (event.detail === 0) return;
    if (button.dataset.holdPass === "1") {
      delete button.dataset.holdPass;
      return;
    }
    event.preventDefault();
    event.stopImmediatePropagation();
    button.classList.remove("hold-nudge");
    void button.offsetWidth;
    button.classList.add("hold-nudge");
    setTimeout(() => button.classList.remove("hold-nudge"), 480);
  }, true);
}

let swipeState = null;

function swipeRail(card) {
  const rail = $(".admin-list-actions, .notification-actions", card);
  return Math.min(Math.max((rail?.scrollWidth || 96) + 22, 92), 196);
}

function closeSwipe(card) {
  if (!card) return;
  card.classList.remove("swipe-open");
  card.style.setProperty("--swipe", "0px");
  clearTimeout(card._swipeTimer);
  card._swipeTimer = window.setTimeout(() => {
    if (card.classList.contains("swipe-open")) return;
    card.classList.remove("swipe-card", "swipe-tracking");
    card.style.removeProperty("--swipe");
  }, 240);
}

function closeAllSwipes(except) {
  $$(".swipe-open, .swipe-card").forEach((card) => {
    if (card !== except) closeSwipe(card);
  });
}

function setupSwipeActions() {
  if (window.matchMedia("(hover: none) and (pointer: coarse)").matches) document.body.classList.add("touch-ui");
  document.addEventListener("touchstart", (event) => {
    if (event.touches.length !== 1) return;
    const target = event.target;
    const card = target.closest(".admin-list-item, .notification-card");
    if (!card) {
      closeAllSwipes();
      return;
    }
    if (target.closest("button, a, input, select, textarea, label")) return;
    closeAllSwipes(card);
    const railWidth = swipeRail(card);
    swipeState = {
      card,
      startX: event.touches[0].clientX,
      startY: event.touches[0].clientY,
      tracked: false,
      railWidth,
      startReveal: card.classList.contains("swipe-open") ? railWidth : 0,
      reveal: card.classList.contains("swipe-open") ? railWidth : 0,
    };
  }, { passive: true });

  document.addEventListener("touchmove", (event) => {
    if (!swipeState) return;
    const touch = event.touches[0];
    if (!touch) return;
    const dx = touch.clientX - swipeState.startX;
    const dy = touch.clientY - swipeState.startY;
    if (!swipeState.tracked) {
      if (Math.abs(dx) < 10) return;
      if (Math.abs(dy) > Math.abs(dx)) {
        swipeState = null;
        return;
      }
      swipeState.tracked = true;
      swipeState.card.classList.add("swipe-card", "swipe-tracking");
    }
    if (!event.cancelable) return;
    event.preventDefault();
    const reveal = Math.max(0, Math.min(swipeState.railWidth, swipeState.startReveal - dx));
    swipeState.reveal = reveal;
    swipeState.card.style.setProperty("--swipe", `${reveal}px`);
  }, { passive: false });

  document.addEventListener("touchend", () => {
    if (!swipeState) return;
    const state = swipeState;
    swipeState = null;
    if (!state.tracked) return;
    state.card.classList.remove("swipe-tracking");
    if (state.reveal > state.railWidth * 0.4) {
      state.card.classList.add("swipe-open");
      state.card.style.setProperty("--swipe", `${state.railWidth}px`);
    } else {
      closeSwipe(state.card);
    }
  }, { passive: true });

  document.addEventListener("touchcancel", () => {
    if (swipeState?.tracked) closeSwipe(swipeState.card);
    swipeState = null;
  }, { passive: true });

  document.addEventListener("pointerdown", (event) => {
    if (event.pointerType === "mouse") {
      $$(".swipe-open").forEach((card) => {
        if (!card.contains(event.target)) closeSwipe(card);
      });
    }
    const open = event.target.closest(".swipe-open");
    if (open && !event.target.closest(".admin-list-actions, .notification-actions")) closeSwipe(open);
  }, true);

  document.addEventListener("click", (event) => {
    if (event.target.closest(".swipe-open .admin-list-actions, .swipe-open .notification-actions")) closeAllSwipes();
  });

  window.addEventListener("wheel", () => closeAllSwipes(), { passive: true });
}

const overscroll = { value: 0, target: 0, raf: 0, timer: 0 };

function resetOverscroll() {
  const view = $("#admin-view");
  overscroll.value = 0;
  overscroll.target = 0;
  clearTimeout(overscroll.timer);
  if (overscroll.raf) cancelAnimationFrame(overscroll.raf);
  overscroll.raf = 0;
  if (view) {
    view.style.removeProperty("--overscroll");
    view.classList.remove("is-overscroll");
  }
}

function setupOverscroll() {
  const view = $("#admin-view");
  if (!view) return;
  const doc = document.scrollingElement || document.documentElement;
  let touchStart = null;

  const canAnimate = () => !reduceMotion() && !$("dialog[open]");

  const paint = () => {
    overscroll.raf = 0;
    overscroll.value += (overscroll.target - overscroll.value) * 0.38;
    if (Math.abs(overscroll.target - overscroll.value) < 0.25) overscroll.value = overscroll.target;
    const moving = Math.abs(overscroll.value) > 0.15;
    if (moving) {
      view.style.setProperty("--overscroll", `${overscroll.value.toFixed(2)}px`);
      view.classList.add("is-overscroll");
    } else {
      view.style.removeProperty("--overscroll");
      view.classList.remove("is-overscroll");
    }
    if (overscroll.value !== overscroll.target || moving) overscroll.raf = requestAnimationFrame(paint);
  };

  const setTarget = (value) => {
    overscroll.target = Math.max(-24, Math.min(24, value));
    if (!overscroll.raf) overscroll.raf = requestAnimationFrame(paint);
  };

  const release = () => {
    overscroll.target = 0;
    if (!overscroll.raf) overscroll.raf = requestAnimationFrame(paint);
  };

  window.addEventListener("wheel", (event) => {
    if (!canAnimate()) return;
    const atTop = doc.scrollTop <= 0;
    const atBottom = doc.scrollTop + window.innerHeight >= doc.scrollHeight - 2;
    if ((atTop && event.deltaY < 0) || (atBottom && event.deltaY > 0)) {
      const push = Math.max(-9, Math.min(9, event.deltaY * 0.14));
      setTarget(overscroll.target - push);
      clearTimeout(overscroll.timer);
      overscroll.timer = window.setTimeout(release, 140);
    } else if (overscroll.target !== 0) {
      release();
    }
  }, { passive: true });

  document.addEventListener("touchstart", (event) => {
    if (!canAnimate() || event.touches.length !== 1) return;
    touchStart = {
      y: event.touches[0].clientY,
      atTop: doc.scrollTop <= 0,
      atBottom: doc.scrollTop + window.innerHeight >= doc.scrollHeight - 2,
    };
  }, { passive: true });

  document.addEventListener("touchmove", (event) => {
    if (!touchStart || !canAnimate()) return;
    const touch = event.touches[0];
    if (!touch) return;
    const dy = touch.clientY - touchStart.y;
    const atTop = doc.scrollTop <= 0;
    const atBottom = doc.scrollTop + window.innerHeight >= doc.scrollHeight - 2;
    if ((touchStart.atTop && atTop && dy > 0) || (touchStart.atBottom && atBottom && dy < 0)) {
      setTarget(dy * 0.34);
    } else if (overscroll.target !== 0) {
      release();
    }
  }, { passive: true });

  document.addEventListener("touchend", () => {
    touchStart = null;
    release();
  }, { passive: true });
  document.addEventListener("touchcancel", () => {
    touchStart = null;
    release();
  }, { passive: true });
  window.addEventListener("scroll", () => {
    if (overscroll.target !== 0) release();
  }, { passive: true });
}

function updateScrollTop() {
  const button = $("#scroll-top");
  if (!button) return;
  const doc = document.scrollingElement || document.documentElement;
  const isLong = doc.scrollHeight > window.innerHeight + 520;
  button.hidden = !(isLong && (window.scrollY || doc.scrollTop) > 560);
}

function setupScrollTop() {
  let frame = 0;
  const schedule = () => {
    if (frame) return;
    frame = requestAnimationFrame(() => {
      frame = 0;
      updateScrollTop();
    });
  };
  window.addEventListener("scroll", schedule, { passive: true });
  window.addEventListener("resize", schedule, { passive: true });
  $("#scroll-top")?.addEventListener("click", () => {
    window.scrollTo({ top: 0, behavior: reduceMotion() ? "auto" : "smooth" });
  });
  if ("ResizeObserver" in window) new ResizeObserver(schedule).observe($("#admin-view"));
}

function setupSelectionToolbar() {
  $$("[data-bulk]").forEach((button) => {
    button.addEventListener("click", () => runBulkMonitorAction(button.dataset.bulk));
  });
  $("[data-bulk-clear]")?.addEventListener("click", clearMonitorSelection);
}


function setupShell() {
  $$(".js-theme-toggle").forEach((button) => button.addEventListener("click", toggleTheme));
  syncThemeButtons();
  $$("dialog").forEach((dialog) => {
    dialog.addEventListener("click", (event) => {
      if (event.target === dialog) closeModal();
    });
    dialog.addEventListener("close", () => {
      if (!dialog.open) document.body.classList.remove("no-scroll");
    });
  });
  document.addEventListener("click", (event) => {
    const close = event.target.closest("[data-close-dialog]");
    if (close) closeModal();
    if (event.target.closest(".detail-data-menu")) return;
    $$(".detail-data-dropdown").forEach((menu) => {
      menu.hidden = true;
      const wrap = menu.closest(".detail-data-menu");
      if (!wrap) return;
      wrap.classList.remove("open");
      $("[data-detail-data-toggle]", wrap)?.setAttribute("aria-expanded", "false");
    });
  });
  $$("[data-view]").forEach((button) => button.addEventListener("click", () => {
    window.location.hash = `#/${button.dataset.view}`;
  }));
  $$("[data-action='logout']").forEach((button) => button.addEventListener("click", async () => {
    try {
      await api("/api/admin/logout", { method: "POST" });
    } catch (error) {}
    window.location.href = "/login";
  }));
  $("#sidebar-toggle")?.addEventListener("click", () => document.body.classList.toggle("sidebar-open"));
  document.addEventListener("click", (event) => {
    if (!document.body.classList.contains("sidebar-open")) return;
    if (event.target.closest("#admin-sidebar") || event.target.closest("#sidebar-toggle")) return;
    document.body.classList.remove("sidebar-open");
  });
  document.addEventListener("keydown", (event) => {
    if (event.key === "Escape" && document.body.classList.contains("sidebar-open")) {
      document.body.classList.remove("sidebar-open");
    }
  });
  window.addEventListener("hashchange", () => route());
  document.addEventListener("keydown", (event) => {
    if (event.key === "Escape" && $("#admin-dialog").open) closeModal();
    if (event.key === "Escape") {
      if (holdState) finishHold(false);
      closeAllSwipes();
      $$(".detail-data-dropdown").forEach((menu) => {
        menu.hidden = true;
        const wrap = menu.closest(".detail-data-menu");
        if (!wrap) return;
        wrap.classList.remove("open");
        $("[data-detail-data-toggle]", wrap)?.setAttribute("aria-expanded", "false");
      });
    }
  });
  setupInputFeedback();
  setupHoldToConfirm();
  setupSwipeActions();
  setupOverscroll();
  setupScrollTop();
  setupSelectionToolbar();
}

setupShell();
loadReferenceData();
route();
