# Rustpush-Matrix

A Matrix-iMessage puppeting bridge. Built using [rustpush](https://github.com/OpenBubbles/rustpush) (direct Apple IDS/APNs connection) and the [mautrix-go bridgev2](https://github.com/mautrix/go) framework.

**Platforms**: Linux (via hardware key extracted once from a Mac) and macOS 13+ on Apple Silicon (runs natively, no key and no NAC relay; see [Running on macOS](#running-on-macos)).

> Contact Key Verification must be disabled on your Apple ID for the bridge to function.

## Features

- Text, images, video, audio, files
- Reactions/tapbacks, edits, unsends
- Typing indicators, read receipts
- Group chats, SMS forwarding
- Contact name resolution (iCloud, external CardDAV)
- CloudKit message history backfill
- FaceTime call notices (incoming and missed calls; answer on an Apple device)
- iOS 18 Focus / Do Not Disturb status
- iCloud Shared Albums
- Name & Photo Sharing fallback for unknown senders

## Installation

This is a standard [mautrix bridgev2](https://docs.mau.fi/bridges/) bridge for self-hosted Matrix homeservers. Setup follows the usual mautrix flow: generate a config, edit it, generate an appservice registration, register it with your homeserver, run the bridge, then log in through the bridge bot.

On Linux the bridge also needs a hardware key extracted from a Mac before it can connect to Apple — see [Linux Hardware Key](#linux-hardware-key) below.

### 1. Get the bridge

**Docker (Linux — recommended).** Images are available for `linux/amd64`:

```bash
docker pull ghcr.io/jasonlaguidice/imessage:latest
```

See [compose.yml](compose.yml) for a reference deployment. It mounts `./data` at `/data` (`config.yaml`, `registration.yaml`, database) and `./state` at `/state` (Apple session and per-user state), and publishes the appservice port `29332`.

**From source (Linux or macOS).** See [Development](#development) for toolchain requirements.

```bash
git clone https://github.com/jasonlaguidice/imessage.git
cd imessage
make build
```

`make build` runs `make check-deps` first, which installs missing build dependencies (Homebrew on macOS, `scripts/bootstrap-linux.sh` on Linux). It produces `./matrix-rustpush` on Linux and `matrix-rustpush.app` (binary at `matrix-rustpush.app/Contents/MacOS/matrix-rustpush`) on macOS.

### 2. Generate and edit the config

```bash
./matrix-rustpush -c config.yaml -e

# Docker
mkdir -p data state
docker run --rm -v "$PWD/data:/data" ghcr.io/jasonlaguidice/imessage:latest -c /data/config.yaml -e
```

Edit `config.yaml`:

- `homeserver.address` / `homeserver.domain` — your homeserver's URL and server name.
- `appservice.address` — the URL your homeserver uses to reach the bridge (default port `29332`). `appservice.hostname` / `appservice.port` set where the bridge listens; use `0.0.0.0` under Docker.
- `database` — `sqlite3-fk-wal` or `postgres`, plus the URI.
- `bridge.permissions` — who may use (`user`) and administer (`admin`) the bridge.
- `network` — bridge-wide defaults (see [Configuration](#configuration)).

### 3. Register the bridge with your homeserver

```bash
./matrix-rustpush -c config.yaml -g -r registration.yaml

# Docker
docker run --rm -v "$PWD/data:/data" ghcr.io/jasonlaguidice/imessage:latest -c /data/config.yaml -g -r /data/registration.yaml
```

Add `registration.yaml` to your homeserver's appservice config (for Synapse, list it under `app_service_config_files` in `homeserver.yaml`) and restart the homeserver. Re-run `-g` whenever you change the `appservice` section.

### 4. Run it

**Docker:** `docker compose -f compose.yml up -d` (the image runs `matrix-rustpush -c /data/config.yaml`).

**systemd:** a minimal unit:

```ini
[Unit]
Description=matrix-rustpush iMessage bridge
After=network-online.target

[Service]
User=matrix-rustpush
WorkingDirectory=/opt/matrix-rustpush
ExecStart=/opt/matrix-rustpush/matrix-rustpush -c config.yaml
Restart=on-failure

[Install]
WantedBy=multi-user.target
```

Apple session state is stored in `$XDG_DATA_HOME/mautrix-imessage` (default `~/.local/share/mautrix-imessage`) of the user running the bridge.

On macOS, run `matrix-rustpush.app/Contents/MacOS/matrix-rustpush -c config.yaml`, or see [Running on macOS](#running-on-macos) to start it at login.

## Running on macOS

On a Mac the bridge talks to Apple with the Mac's own hardware identity and Apple's native validation, so you need **neither a hardware key nor the NAC relay**. (The relay in `tools/nac-relay` is only for a Linux bridge that borrows an Apple Silicon Mac.)

> Status: the macOS build is verified by CI only on manual dispatch (`Actions → CI → Run workflow`, `macos-15` and `macos-26`). Please report problems in the support room.

**1. Prerequisites**: `brew install libheif protobuf`, and `rustup component add llvm-tools` (see [Go toolchain note](#go-toolchain-note)). Optional: `ffmpeg` for `video_transcoding`. The macOS build uses mautrix's pure-Go Olm (`-tags goolm`), so there is no libolm to install (Homebrew dropped that formula).

**2. Get the bridge.** Either download `matrix-rustpush-macos-arm64.tar.gz` from a [release](https://github.com/jasonlaguidice/imessage/releases) (when one includes it) and unpack it, or build it with `make build` (see [Development](#development)). A downloaded, unsigned app is quarantined by Gatekeeper; clear it once with:

```bash
xattr -dr com.apple.quarantine matrix-rustpush.app
```

**3. Configure and register**, exactly as in [Installation](#installation) steps 2 and 3 (use the `matrix-rustpush.app/Contents/MacOS/matrix-rustpush` binary).

**4. Log in** through the bridge bot and choose the **Apple ID** flow (see [Login](#login)).

**5. Start at login** (optional). A LaunchAgent keeps the bridge running while you are logged in and restarts it if it exits:

```bash
scripts/macos-launchagent.sh install --config /path/to/config.yaml
scripts/macos-launchagent.sh status
scripts/macos-launchagent.sh uninstall
```

`install` finds the app bundle next to `scripts/` (override with `--binary`), runs the bridge with the config's directory as its working directory, and writes logs to `~/Library/Logs/matrix-rustpush/`. `print` renders the plist without installing it. Run it as your normal user, not root. The bridge only runs while you are logged in, and it will disconnect while the Mac sleeps; for an always-on bridge, turn off sleep in System Settings → Energy.

Backfill from the Mac's local `chat.db` (`cloudkit_backfill: true` together with `backfill_source: chatdb`) needs Full Disk Access. That database belongs to the Mac's own user, not to a particular bridge login, so use it only when the bridge's user is the Mac's user; otherwise keep the default `cloudkit` source.

## Linux Hardware Key

The bridge needs hardware identifiers from a real Mac to authenticate with Apple's IDS layer. This is a one-time extraction.

**Intel Mac** — extract the key once; the Mac is not needed at runtime:

```bash
# GUI app (recommended)
cd tools/extract-key-app && ./build.sh
# Copy ExtractKey.app to the Mac and run it

# Or CLI (macOS 13+, requires Go)
go run tools/extract-key/main.go
```

**Apple Silicon Mac** — requires the NAC relay from this project running on the Mac whenever the bridge is online:

```bash
# GUI menubar app (recommended)
cd tools/nac-relay-app && ./build.sh && open NACRelay.app

# Or CLI
go build -o ~/bin/nac-relay ./tools/nac-relay/
~/bin/nac-relay --setup
```

Then extract the key with the relay URL embedded:

```bash
go run tools/extract-key/main.go -relay https://<mac-ip>:5001/validation-data
```

Paste the base64 key when the login flow asks for it.

## Login

Start a DM with the bridge bot (`@imessagebot:<your domain>` by default) and send `login`. On Linux, pick the **Apple ID (External Key)** flow; on macOS, **Apple ID** is also offered.

Prompts: Apple ID → password → 2FA (if needed) → handle selection. The flow also asks for your per-user settings: video transcoding, HEIC conversion, CloudKit backfill, contact source (iCloud or external CardDAV), FaceTime call notices and StatusKit notifications.

All of these can be changed later with bot commands, without logging in again: `set-video-transcoding on|off`, `set-heic-conversion on|off`, `set-cloudkit-backfill on|off|reset`, `set-carddav` (contact source), `set-facetime-notices on|off|reset`, `set-statuskit on|off|reset`, `set-statuskit-style topic|notice|reset` and `set-identity` (outgoing handle). `reset` drops your override and uses the bridge's global config value. Run `help` for the full list.

`set-cloudkit-backfill on` only works when the bridge admin has enabled `cloudkit_backfill` (with `backfill_source: cloudkit`), and needs your login to have joined iCloud Keychain: run `keychain-join` first if you skipped CloudKit backfill at login. Changing it reconnects your login (only yours) so the CloudKit sync starts or stops. The other settings apply immediately.

## Usage

In the **management room** (bot DM), commands run bare:

```
start-chat [+15551234567 | user@icloud.com]
contacts
restore-chat
logout
help
```

In **portal rooms** (bridged DMs/groups), prefix with `!im`:

```
!im help
```

## Configuration

Bridge-specific options live in the `network` section of `config.yaml`. These are the global defaults; the per-user choices made during login override them. Key options:

| Field | Default | Description |
|---|---|---|
| `cloudkit_backfill` | `false` | Enable iMessage history backfill from iCloud |
| `disable_facetime` | `false` | Suppress the incoming / missed FaceTime call notices |
| `statuskit_notifications` | `true` | Post Focus/DND notices when contacts silence notifications |
| `video_transcoding` | `false` | Auto-remux non-MP4 video to MP4 (requires `ffmpeg`) |
| `heic_conversion` | `false` | Auto-convert HEIC images to JPEG (requires `libheif`) |
| `preferred_handle` | *(from login)* | Fallback outgoing iMessage identity (`tel:+1...` or `mailto:...`); a user's own login / `set-identity` choice wins |

External CardDAV contacts (Google, Nextcloud, Fastmail, etc.) have no global setting: each user configures their own server during login or with `set-carddav`.

### Bridge defaults

mautrix writes its own stock values for every `bridge.*` and `backfill.*` key into `config.yaml`, so the bridge cannot tell an unset key from one set to the stock value. When one of the keys below still holds mautrix's stock value, the bridge uses its own default instead (in memory only; `config.yaml` is not rewritten) and logs one info line for it. Any other value is yours and is kept. Because `false` is the stock value, `bridge.phone_numbers_in_profile`, `backfill.enabled` and `backfill.queue.enabled` cannot be turned off. The `backfill.queue.enabled` default only applies when the homeserver supports Beeper batch sending (`com.beeper.batch_sending`), which bridgev2's backfill queue requires; on other homeservers (such as Synapse) it stays `false` unless you set it, and history comes in through forward backfill. These defaults apply whether or not `network.cloudkit_backfill` is on; without a history source, backfill finds no messages.

| Key | mautrix stock value | Bridge default | Why |
|---|---|---|---|
| `bridge.phone_numbers_in_profile` | `false` | `true` | Keeps `tel:` identifiers in ghost profiles, for call buttons and phone contact info |
| `bridge.unknown_error_auto_reconnect` | `null` | `5m` | Lets the receive-wedge watchdog rebuild a stuck client |
| `bridge.unknown_error_max_auto_reconnects` | `10` | `100` | bridgev2 never resets this counter until restart |
| `backfill.enabled` | `false` | `true` | CloudKit backfill cannot deliver history without it |
| `backfill.max_initial_messages` | `50` | `2147483647` | Uncapped; any smaller value is a per-chat cap and turns off backward backfill |
| `backfill.max_catchup_messages` | `500` | `2147483647` | Catches up on every message missed while the bridge was down |
| `backfill.queue.enabled` | `false` | `true` (only if the homeserver supports `com.beeper.batch_sending`) | Runs the backward backfill of older history; other homeservers get history through forward backfill |
| `backfill.queue.batch_size` | `100` | `10000` | Small batches fragment room history |

If you set `bridge.unknown_error_auto_reconnect` below `1m`, the bridge logs a warning: bridgev2 treats such values as disabled.

## Development

Building from source needs **Rust 1.95 or newer** (rustpush uses `atomic_try_update`, stable since 1.95). The Makefile checks this before compiling and fails with a clear error on older toolchains. `make check-deps` on Linux runs `rustup update stable` when the installed stable is too old; elsewhere run it yourself, or build with a specific installed toolchain via `RUSTUP_TOOLCHAIN=<version> make build`. The Docker image and CI always install the latest stable.

```bash
make build      # Go + Rust
make rust       # Rust library only
make bindings   # Regenerate Go FFI bindings
make clean
```

| Package | Description |
|---|---|
| `pkg/connector/` | Bridge business logic (48 files) |
| `pkg/rustpushgo/` | Rust FFI wrapper (uniffi → cgo) |
| `rustpush/open-absinthe/` | NAC emulator for Linux (Intel key path) |
| `tools/` | Key extraction and NAC relay apps |
| `scripts/` | Build helpers: `patch_bindings.py` (`make bindings`), `bootstrap-linux.sh` (`make check-deps`) |
| `cmd/matrix-rustpush/` | Bridge entrypoint |

### Go toolchain note

Go 1.27.4 and 1.26.11 reject every Rust static library with `disallowed LTO section __LLVM,__bitcode in #cgo LDFLAGS: .../librustpushgo.a` (golang/go#83126; fixed upstream, not yet released). `make build` works around it by stripping the embedded bitcode with `scripts/strip-bitcode.sh` (`objcopy` on Linux, `llvm-objcopy` on macOS: `rustup component add llvm-tools`). Without that tool, build with a Go release that predates the check instead: `GOTOOLCHAIN=go1.26.10 make build`. If you already have a `librustpushgo.a` from a failed build, just run `make build` again; the strip is repeated on every build.

### Linux: anisette server

On Linux the bridge fetches Apple "anisette" data from a remote server. New installs provision on `https://new.ani.sidestore.io`; an installation that already has an identity keeps the server that provisioned it (recorded in the `anisette_server` file next to `state.plist`, in `anisette_<device id>/` under `$XDG_DATA_HOME/mautrix-imessage`). Set `IMESSAGE_ANISETTE_URL` to use a different anisette v3 server; on an installation that already has an identity this re-provisions it, and Apple will ask for 2FA again.

## Support

- **Matrix room**: [#matrix-rustpush-bridge:shadowdrake.org](https://matrix.to/#/#matrix-rustpush-bridge:shadowdrake.org)
- **License**: AGPL-3.0 — see [LICENSE](LICENSE)
