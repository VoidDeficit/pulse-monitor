<p align="center">
  <img src="static/logo.svg" width="128" height="128" alt="Pulse logo">
</p>

<h1 align="center">Pulse</h1>

<p align="center">
  <strong>Self-hosted uptime monitoring with a clean, modern status page.</strong><br>
  Watch HTTP, TCP, UDP, DNS, GameDig and push monitors from one Rust binary.
  Incidents, maintenance, announcements and a polished public page — backed by SQLite.
</p>

<p align="center">
  <a href="https://github.com/VoidDeficit/pulse-monitor/releases/tag/v0.1.0-pre.2"><img alt="Release" src="https://img.shields.io/badge/release-v0.1.0--pre.2-f97316?style=flat-square"></a>
  <a href="https://github.com/VoidDeficit/pulse-monitor/blob/main/LICENSE"><img alt="License" src="https://img.shields.io/badge/license-MIT-3b82f6?style=flat-square"></a>
  <img alt="Rust" src="https://img.shields.io/badge/rust-1.85%2B-orange?style=flat-square">
  <a href="https://github.com/VoidDeficit/pulse-monitor/pkgs/container/pulse-monitor"><img alt="Docker" src="https://img.shields.io/badge/docker-ready-2496ED?style=flat-square"></a>
  <img alt="NetBird" src="https://img.shields.io/badge/netbird-optional-22c55e?style=flat-square">
  <img alt="Telemetry" src="https://img.shields.io/badge/telemetry-none-22c55e?style=flat-square">
</p>

<hr>

> [!WARNING]
> **Pulse is in active development.** Expect changes between pre-releases.
> Back up your data before upgrading, and review the security guidance below
> before exposing an instance to the public internet.

<p align="center">
  <img src="docs/status-page.png" alt="Pulse public status page" width="100%">
</p>
<p align="center"><sub>Public status page · services, 90-day uptime and incident history</sub></p>

## Features

- **Monitor types** — HTTP(S), keyword, TCP port, UDP ping, ICMP ping, DNS, GameDig game-server queries, push heartbeats and manual components.
- **Uptime that adds up** — 24h, 7d, 30d and 90-day uptime, daily history bars and admin response-time graphs.
- **Monitor drill-down** — click any monitor for heartbeats, 90-day history and recent checks; click a daily bar for a day-detail card with availability, uptime/outage durations and status segments.
- **Automatic incidents** — failures create incidents after the configured retries; recovery resolves them.
- **Planned maintenance** — suppress noise during a window, show it publicly and post updates. Optionally hide affected monitors from the public page while the window is active.
- **Announcements** — publish notices from the admin console and pin important updates on a dedicated public page.
- **Notifications** — Discord, Slack, Telegram, ntfy, SMTP email and generic JSON webhooks.
- **Status page subscribers** — visitors can subscribe by email; an SMTP integration can deliver incident updates to them.
- **A status page that looks like a product** — glass header, service groups with aggregate 90-day availability, per-monitor bars, a filterable event timeline with monitor/timeframe filters, keyboard-friendly drawers, light/dark theme, responsive layout.
- **Privacy-first public data** — response times stay in the admin console; public snapshots, monitor details and history expose only availability and status data.
- **Brand logo uploads** — PNG, JPEG, GIF, WebP or sanitized SVG up to 1 MiB, stored in SQLite so database backups include it; external HTTPS or data-image URLs still work.
- **Public plumbing** — RSS and JSON feeds, SVG badges with one-click embed snippets, health endpoint, manifest, canonical metadata.
- **One-click backup** — download a consistent SQLite snapshot of the entire instance.
- **Secure console** — first-run setup, Argon2id password hashing, server-side sessions, CSRF protection, rate-limited login and security headers.
- **One binary, one database** — SQLite in WAL mode, embedded templates and assets, no Node.js build step and no external runtime.

## Screenshots

<p align="center">
  <img src="docs/admin.png" alt="Pulse admin dashboard" width="100%">
</p>
<p align="center"><sub>Admin dashboard · monitor health, incidents and checks</sub></p>

<p align="center">
  <img src="docs/admin-monitor-modal.png" alt="Pulse monitor form on a short viewport" width="70%">
</p>
<p align="center"><sub>Monitor form · scrolls inside the dialog with a sticky footer</sub></p>

## Quick start

Requirements: Rust 1.85+ (edition 2024), SQLite is bundled. `ping` and `dig` are optional, but enable those monitor types.

```bash
git clone https://github.com/VoidDeficit/pulse-monitor.git
cd pulse-monitor
cargo run
```

Open **http://localhost:3001** and follow the one-time setup at `/setup`. The setup page asks for a one-time token printed in the server logs on first start:

```bash
# when running directly
# look for: "Pulse setup token: ..."
# when running with Docker
docker compose logs pulse | grep "setup token"
```

You can also set a known token with `PULSE_SETUP_TOKEN`. The public status page lives at `/`, the console at `/admin`.

The database and configuration live in `./data` by default. Back up that directory or use **Admin → Settings → Download backup**.

## Prebuilt release

Download the prebuilt Linux x86_64 binary from the current pre-release:

```bash
curl -LO https://github.com/VoidDeficit/pulse-monitor/releases/download/v0.1.0-pre.2/pulse-monitor-linux-x86_64.tar.gz
tar -xzf pulse-monitor-linux-x86_64.tar.gz
PULSE_DATA_DIR=./data ./pulse
```

The archive includes the binary, README, `.env.example` and `docker-compose.yml`.
Requires a current Linux x86_64 system with `libssl3` (Debian/Ubuntu packages are available).

The matching prebuilt container image is versioned:

```bash
docker run -d --name pulse -p 3001:3001 -v pulse-data:/data ghcr.io/voiddeficit/pulse-monitor:v0.1.0-pre.2
```

Or use the moving `latest` tag with `docker compose up -d`.

## Docker

The image is built and pushed by the GitHub Actions workflow. Pull it and start
the container; no local build is needed:

```bash
docker compose pull
docker compose up -d
```

Then visit `http://localhost:3001/setup`.

Pin a specific release with `PULSE_IMAGE`:

```bash
PULSE_IMAGE=ghcr.io/voiddeficit/pulse-monitor:v0.1.0-pre.2 docker compose up -d
```

The image includes `ping`, `dig`, `curl`, CA certificates and the **NetBird client**. Data is persisted in the named volume `pulse-data`; NetBird identity data persists in `pulse-netbird` (both explicitly named in `docker-compose.yml`). Back up Pulse with:

```bash
docker run --rm -v pulse-data:/data -v "$PWD":/backup debian:bookworm-slim \
  tar czf /backup/pulse-backup.tgz -C /data .
```

To use a host directory instead, replace the volume with `./data:/data` and make sure the Docker user can write to it:

```bash
mkdir -p data
```

### NetBird

NetBird is baked into the image and the helper command `/login` is available in the container:

```bash
docker exec -it pulse /login --management-url https://netbird.example.com --setup-key SETUP_KEY
```

Without arguments it uses `NETBIRD_MANAGEMENT_URL` and `NETBIRD_SETUP_KEY`. You can also attach to the container and type `/login ...` in the Pulse console.

NetBird needs `/dev/net/tun` and `NET_ADMIN`, which the provided Compose file grants. On hosts where TUN is unavailable, remove those settings and run NetBird outside the container instead. The NetBird log is written to `/data/netbird.log`.

## Configuration

| Variable | Default | Description |
| --- | --- | --- |
| `PULSE_HOST` | `0.0.0.0` | Bind address. |
| `PULSE_PORT` | `3001` | HTTP port. |
| `PULSE_DATA_DIR` | `./data` | Directory for the SQLite database. |
| `PULSE_DATABASE_URL` | derived | Full SQLite URL, if you do not want the default. |
| `PULSE_BASE_URL` | empty | Public URL used in links and notifications, e.g. `https://status.example.com`. |
| `PULSE_SECURE_COOKIES` | `false` | Add `Secure` to the session cookie and send HSTS. Enable behind HTTPS. |
| `PULSE_TRUST_PROXY` | `false` | Trust `X-Forwarded-*` headers for host, IP and scheme. |
| `PULSE_WORKERS` | `16` | Maximum concurrent monitor checks. |
| `PULSE_DISABLE_SCHEDULER` | `false` | Disable background checks (useful for API-only instances). |
| `PULSE_SETUP_TOKEN` | generated | One-time token required by `/setup`; printed in the logs when generated. |
| `PULSE_LOG` | `pulse_monitor=info,...` | `tracing` filter, e.g. `pulse_monitor=debug`. |

A reverse proxy should forward `Host`, `X-Forwarded-For` and `X-Forwarded-Proto`. Set `PULSE_SECURE_COOKIES=true`, `PULSE_TRUST_PROXY=true` and `PULSE_BASE_URL` when TLS terminates at the proxy. Forwarded headers are ignored unless `PULSE_TRUST_PROXY=true`; make sure your proxy overwrites client-supplied `X-Forwarded-For` values.

## Monitor types

| Type | What it does | Notes |
| --- | --- | --- |
| HTTP(S) | Requests a URL and checks the status code. | Methods, custom headers, body, redirects, ignored TLS errors and accepted status codes. |
| Keyword | HTTP request plus a body check. | Contains / does not contain, optional case sensitivity. |
| TCP | Opens a TCP connection. | Hostname and port. |
| UDP | Sends a UDP datagram to a host/port. | Optional payload; optionally require a response. Closed ports are detected through ICMP unreachable where the OS reports it. |
| Ping | Sends one ICMP echo. | Uses the system `ping`; install it if missing. |
| GameDig | Queries a game server using rust-gamedig definitions. | Game key, hostname, optional query port. Shows server name/map/player counts. |
| DNS | Resolves a record. | A, AAAA, CNAME, MX, TXT, NS, SRV; optional resolver; uses `dig` for non-A/AAAA. |
| Push | Waits for incoming heartbeats. | Unique URL at `/api/push/<token>`; overdue after interval + grace. |
| Manual | A component with an operator-set state. | Up, degraded or down; no checks. |

Each check supports interval, timeout, retries, retry interval, a slow-response threshold (marks degraded) and TLS expiry warnings. HTTPS certificates are inspected every 12 hours and can trigger an `ssl` notification.

## Incidents and maintenance

- Automatic incidents are created once failures exceed the configured retry count and resolved when checks recover.
- Manual incidents support investigating / identified / monitoring / resolved states, severities, affected services and a public update timeline.
- Maintenance windows apply to selected services or all services. During an active window the public page shows maintenance instead of an outage, and automatic incidents are suppressed; checks are still recorded but excluded from uptime. Set **Hide monitors** to omit affected monitors from the public page entirely while the window is active.

## Notifications

Create integrations in **Admin → Notifications**. Each integration selects events and, optionally, a subset of monitors. Leaving monitors unchecked makes it global.

| Provider | Configuration |
| --- | --- |
| Webhook | Any URL receiving a JSON POST. |
| Discord | Discord webhook URL. |
| Slack | Slack incoming webhook URL. |
| Telegram | Bot token and chat ID. |
| ntfy | Server, topic and optional access token. |
| SMTP | Host, port, username/password, from, recipients, STARTTLS. Enable *Also email status page subscribers* to include subscribers in incident and maintenance updates. |

Notifications are delivered asynchronously. Failures are stored on the integration for troubleshooting.

## Public endpoints

| Endpoint | Purpose |
| --- | --- |
| `GET /` | Public status page. |
| `GET /history` | Incident and maintenance history. |
| `GET /announcements` | Incident announcements and updates. |
| `GET /maintenance` | Maintenance-only history. |
| `GET /brand/logo` | Uploaded brand logo bytes, with ETag revalidation; 404 when none is uploaded. |
| `GET /api/status` | JSON snapshot used by the live status page. |
| `GET /api/monitors/{id}` | Monitor detail, recent checks and 90-day history. |
| `GET /api/incidents/{id}` | Incident and updates. |
| `GET /api/maintenance/{id}` | Maintenance window and updates. |
| `GET /api/history?kind=all&q=&limit=50` | History feed. |
| `POST /api/subscribe` | `{ "email": "..." }` — subscribe to status updates. |
| `GET/POST /api/push/{token}` | Push-monitor heartbeat. |
| `GET /badge.svg` | Overall status badge. |
| `GET /badge/group/{id}` | Group status badge (`/badge/group/1.svg` also works). |
| `GET /badge/{id}` | Monitor status badge (`/badge/1.svg` also works). |
| `GET /feed.xml`, `/feed.json` | RSS and JSON Feed. |
| `GET /healthz` | Liveness and uptime JSON. |

### Status badges

Pulse serves SVG badges at `/badge.svg` for the overall page, `/badge/group/{id}.svg` for a service group and `/badge/{id}.svg` for a single monitor (the `.svg` suffix is optional on monitor and group badges). On the public status page, the `</>` button beside each group's aggregate availability and each monitor's uptime opens an **Embed badges** dialog with live previews and copy-ready snippets.

```markdown
![Pulse status](https://status.example.com/badge.svg)
![Pulse status](https://status.example.com/badge/group/1.svg)
![Pulse status](https://status.example.com/badge/1.svg)
```

```html
<img src="https://status.example.com/badge.svg" alt="Pulse status">
<img src="https://status.example.com/badge/group/1.svg" alt="Pulse status">
<img src="https://status.example.com/badge/1.svg" alt="Pulse status">
```

Replace `https://status.example.com` with your instance's public URL.

## Architecture

```
src/
  main.rs           binary entry point
  config.rs         environment configuration
  db.rs             SQLite pool and schema bootstrap
  store.rs          data access and uptime aggregation
  checks.rs         HTTP, keyword, TCP, UDP, ping, DNS, GameDig and TLS checks
  scheduler.rs      concurrent checks, retries, incidents, maintenance, pruning
  notifications.rs  provider integrations + async delivery queue
  status.rs         public snapshot and detail view models
  web/              Axum routes, auth, renderers and public/admin JSON APIs
templates/          MiniJinja server-side templates
static/             CSS, ES modules and SVG assets (embedded into the binary)
migrations/         SQLite schema
```

- **Web:** Axum + Tokio
- **Database:** SQLite via SQLx
- **Templates:** MiniJinja
- **Checks:** reqwest/rustls, tokio sockets, rust-gamedig, system ping/dig
- **Frontend:** hand-written CSS and vanilla ES modules — no framework, no build step
- **Auth:** Argon2id, opaque server-side sessions, per-session CSRF tokens

## Development

```bash
cargo check
cargo test
cargo clippy --all-targets -- -D warnings
cargo fmt
```

Run with a disposable database:

```bash
PULSE_DATA_DIR=/tmp/pulse-dev PULSE_PORT=3099 cargo run
```

The status page and admin console are server-rendered; the live layer polls `/api/status` and the admin console uses the authenticated JSON API.

## Security notes

- Change the setup password immediately; only one administrator account is supported by the UI.
- Serve Pulse over HTTPS in production. Use `PULSE_SECURE_COOKIES=true` and `PULSE_TRUST_PROXY=true` behind a proxy.
- The admin API requires both an authenticated session cookie and the `X-CSRF-Token` header.
- Monitor targets and headers can contain secrets. The admin API exposes them; keep `/admin` private.
- Public status pages reveal monitor names, targets? No — targets, headers, bodies and push tokens are never included in public responses.

## Credits and scope

Pulse is an independent implementation. It is not affiliated with Uptime Kuma or m0nitor. The UI takes visual inspiration from modern status pages, while the monitoring workflow covers the core service types and incident model popularised by Uptime Kuma.

## License

MIT — see [LICENSE](LICENSE).
