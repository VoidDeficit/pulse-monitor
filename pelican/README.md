# Pelican Panel egg

Import `egg-pulse-monitor.yaml` into Pelican Panel under **Admin → Nests → Import Egg**.

## Import notes

- The egg uses `ghcr.io/pelican-eggs/yolks:rust_latest` because it compiles Pulse from source during installation.
- The installer clones the public repository and builds the release binary into the server volume.
- The startup command binds Pulse to the allocated Pelican port and stores SQLite data under `data/`.
- After the first start, open the server console and copy the generated **Pulse setup token** from the log. Then visit `/setup` on the assigned allocation.
- Set `PULSE_BASE_URL` to the public URL, and enable `PULSE_SECURE_COOKIES` / `PULSE_TRUST_PROXY` when running behind HTTPS.

## NetBird / OpenZiti

Pulse itself does not need NetBird. A NetBird client or self-hosted NetBird server needs a TUN device and `NET_ADMIN` (or a privileged sidecar), which a normal Pelican game-server container does not provide. For remote access, run NetBird outside the Pelican container, or add it to a custom privileged runtime image on the node. OpenZiti/OIDC login for NetBird is likewise a NetBird deployment concern, not part of the Pulse egg.
