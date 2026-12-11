# Pelican Panel egg

Import `egg-pulse-monitor.yaml` into Pelican Panel under **Admin → Nests → Import Egg**.

## Image

The egg uses `ghcr.io/voiddeficit/pulse-monitor:pelican`, a Pelican-compatible
Debian image with:

- the compiled Pulse binary
- `curl`, `ping`, `dig`
- the **NetBird client** preinstalled
- a `/login` helper command

The image is public, so Pull credentials are not required.

## Install

The installer creates `/home/container/data`. All SQLite data stays in the
server volume.

On first start, copy the generated **Pulse setup token** from the console and
visit `/setup` on the assigned allocation.

## NetBird

The container includes the NetBird client. Set:

- **NetBird Management URL** — e.g. `https://netbird.example.com`
- **NetBird Setup Key** — your reusable setup key
- **NetBird Auto Login** — `1` to run `/login` at startup, or `0` to keep it manual

`/login` starts NetBird in the background and logs to
`data/netbird.log`. You can pass the NetBird arguments directly:

```sh
/login --management-url https://netbird.example.com --setup-key SETUP_KEY
```

From the Pelican server console you can run:

```text
/login --management-url https://netbird.example.com --setup-key SETUP_KEY
```

Pulse forwards `/login` to the helper without using a shell. Without arguments
it falls back to `NETBIRD_MANAGEMENT_URL` and `NETBIRD_SETUP_KEY`.

If the client is missing it runs the official installer
(`curl -fsSL https://pkgs.netbird.io/install.sh | sh`) first, then:

```sh
netbird up --foreground-mode --management-url ... --setup-key ...
```

The connecting container must have access to `/dev/net/tun` and `NET_ADMIN`.
Standard Pelican containers do not grant those capabilities. If NetBird cannot
create its interface, enable TUN/NET_ADMIN for this server on the node, or run
NetBird outside the Pelican container in a privileged sidecar.

## Reverse proxy

Set `PULSE_BASE_URL`, and enable **Secure Cookies** and **Trust Proxy** when
HTTPS is terminated by a reverse proxy.
