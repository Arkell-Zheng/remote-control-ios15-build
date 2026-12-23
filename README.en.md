<div align="center">
  <img src="apps/remote-control/assets/icon.svg" width="84" alt="Remote Control" />
  <h1>Remote Control</h1>
  <p><a href="README.md">简体中文</a> · <strong>English</strong></p>
  <p>
    <img src="https://img.shields.io/badge/Windows-10%2F11-0078D4?style=flat&labelColor=1e293b&logo=data:image/svg%2Bxml;base64,PHN2ZyB4bWxucz0iaHR0cDovL3d3dy53My5vcmcvMjAwMC9zdmciIHZpZXdCb3g9IjAgMCAyNCAyNCIgZmlsbD0id2hpdGUiPjxwYXRoIGQ9Ik0yIDMuNWg5LjJ2OC4ySDJWMy41em0xMC44IDBIMjJ2OC4yaC05LjJWMy41ek0yIDEyLjhoOS4yVjIxSDJ2LTguMnptMTAuOCAwSDIyVjIxaC05LjJ2LTguMnoiLz48L3N2Zz4%3D" alt="Windows 10/11" />
    <img src="https://img.shields.io/badge/macOS-13%2B-475569?style=flat&labelColor=1e293b&logo=apple&logoColor=white" alt="macOS 13+" />
    <img src="https://img.shields.io/badge/Linux-X11%20%2F%20Wayland-D97706?style=flat&labelColor=1e293b&logo=linux&logoColor=white" alt="Linux" />
    <img src="https://img.shields.io/badge/Android-10%2B-16A34A?style=flat&labelColor=1e293b&logo=android&logoColor=white" alt="Android 10+" />
    <img src="https://img.shields.io/badge/iOS-16%2B-0284C7?style=flat&labelColor=1e293b&logo=apple&logoColor=white" alt="iOS 16+" />
    <img src="https://img.shields.io/badge/HarmonyOS-NEXT%205.0%2B-0A59F7?style=flat&labelColor=1e293b&logo=harmonyos&logoColor=white" alt="HarmonyOS NEXT 5.0+" />
    <a href="LICENSE"><img src="https://img.shields.io/badge/License-AGPL--3.0-64748b?style=flat&labelColor=1e293b" alt="License" /></a>
  </p>
  <p><strong>Open-source, account-free cross-platform remote desktop, terminal &amp; AI Agent control tool</strong></p>
  <p>Rust &amp; iroh · Windows / macOS / Linux Cross-Control · 4K / 144 fps / 4:4:4 · Two-Way File Transfer<br />Virtual &amp; Privacy Display · Xbox Gamepad &amp; Virtual KBM · Built-in EasyTier &amp; Self-Hosted Relay</p>
  <p>
    <a href="https://github.com/Peteroooooooo/remote-control/releases/latest"><strong>Download (GitHub)</strong></a> ·
    <a href="https://cnb.cool/peteroooooooo/remote-control/-/releases"><strong>CNB Mirror</strong></a>
  </p>
  <p>
    <a href="https://peteroooooooo.github.io/remote-control/?lang=en"><strong>Live Demo →</strong></a>
  </p>
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/images/lobby-devices-en-dark.png" />
    <source media="(prefers-color-scheme: light)" srcset="docs/images/lobby-devices-en-light.png" />
    <img src="docs/images/lobby-devices-en.png" width="800" alt="Remote Control Lobby" />
  </picture>
</div>

> [!IMPORTANT]
> **Updating & Compatibility**: Major releases are **not guaranteed to stay backward-compatible**. When upgrading across major versions, please **update all Windows / macOS / Linux desktops, Android / iOS / HarmonyOS NEXT devices, and self-hosted `rc-relay` servers together** — mixing old and new versions may cause connection failures or mid-session disconnects.

---

## Key Highlights

- **High-FPS Cross-Platform Desktop**: Windows, macOS, and Linux (X11 / Wayland & headless) can all host and control—up to 144 fps, 4:4:4 crisp text (Windows / Apple Silicon macOS), lossless audio (including muted-host capture on Windows / macOS), clipboard sharing (two-way file clipboard on Windows, macOS, and Linux X11 hosts), cross-monitor window pulling, custom hotkeys & boss key (quick hide), and adjustable cross-platform glass translucency. Both Windows and macOS hosts support virtual displays (60–240Hz; macOS uses built-in system virtual displays with no driver install), multi-monitor pop-out windows, and remote lock-screen unlock / Auto-Unlock; Windows hosts add arbitrary per-monitor scaling, game mouse, and pre-login / UAC control; macOS and Linux viewers add trackpad pinch-to-zoom, and Linux desktop supports viewer pop-out windows and `install-unlock-helper` remote unlock.
- **Two-Way File & Text Transfer**: Send files and text across all 6 platforms—Windows, macOS, Linux, Android, iOS, and HarmonyOS NEXT (folders supported on desktop, Android, and iOS)—with resumable transfers, offline queued delivery, accept/decline prompts, custom save folders, and live lock-screen/permission revocation.
- **Privacy Screen**: One click hides the remote screen and locks local input against onlookers, with optional auto-enable on connect and auto-lock on disconnect (Windows and macOS hosts; Windows with virtual display adds a physical screen-off mode).
- **Mobile & Tablet PC Hub**: Android, iOS, and HarmonyOS NEXT (phone / tablet / 2in1) all control Windows, macOS, and Linux with a live desktop & window hub, Trackpad / Direct-Touch modes, floating keyboard, external mouse/keyboard, Privacy Screen, and remote lock-screen unlock (including screensaver overlay dismissal):
  - **Android**: Two-way clipboard sync, virtual display refresh-rate selection, native multitouch, automatic external game mouse lock, virtual gamepads, and Virtual KBM with FPS/MMO presets, custom layout editor, radial shortcuts, turbo, gyro aiming, share codes, and per-device state memory ([Android Guide](docs/guides/android.en.md)).
  - **iOS / iPadOS**: Picture-in-Picture (PiP), Apple Pencil, native multitouch (Windows hosts, up to 10 fingers), physical Bluetooth/USB gamepad passthrough with rumble, automatic external mouse lock in iPad fullscreen, Direct committed-text IME & Auto-IME (Windows hosts), per-monitor DPI scaling, Shortcuts / Spotlight workspace restore, and automatic HEVC fallback ([iOS Guide](docs/guides/ios.en.md)).
  - **HarmonyOS NEXT**: Virtual display refresh-rate selection (60/90/120/144Hz), native multitouch, pinch-to-zoom, stylus, Direct IME, on-screen virtual gamepads, and Virtual KBM (presets, layout editor, radial wheel, turbo, gyro aiming, and share codes).
- **Xbox Gamepad**: Windows hosts support physical controller passthrough (from Windows, macOS, Android, and iOS controllers) and on-screen virtual gamepads (Android and HarmonyOS NEXT, up to 4 slots with rumble).
- **Native AI Agent & CLI**: One-click Skill install lets Claude Code and Codex do two things across your machines—**directly click and drive desktop apps like a human** (Windows & macOS hosts: screenshots, UI element recognition, clicking & typing without needing a CLI) and **run remote shell commands & file transfers** (Windows / macOS / Linux). **My Devices** run unattended; other trusted or temporary devices on Windows / macOS prompt once with a 10-minute idle grace window.
- **Lightweight & Account-Free**: One ~24 MB portable Windows exe, a native macOS app ([macOS Guide (Chinese)](docs/guides/macos.md)), and Linux `desktop` / `desktop-legacy` (`.deb`) & `headless` (`.tar.gz`) packages—no sign-in required, with custom themes and QR pairing.
- **Steady on Weak Networks & Built-in EasyTier on All 6 Platforms**: End-to-end encrypted over QUIC + BBRv3 so hotspots and cross-border links stay smooth. When direct connections are blocked, Windows, macOS, Linux desktop, and Android can install the built-in **EasyTier** plugin in one click, while iOS and HarmonyOS NEXT bundle EasyTier directly inside the app package—just enter the same room name and password (or scan the room QR code), with all 6 peer protocols (`tcp` / `udp` / `ws` / `wss` / `wg` / `quic`), or self-host `rc-relay` with automatic multi-relay failover and built-in Network Diagnostics.

---

## Comparison

| | Remote Control | RustDesk | Sunshine / Apollo + Moonlight | UU Remote | ToDesk / Sunlogin |
| --- | --- | --- | --- | --- | --- |
| **Platforms** | Win / macOS / Linux (host & control); Android / iOS / HarmonyOS NEXT (controller only) | All platforms (incl. Web) | All platforms (Apollo host is Win-only) | All platforms | All platforms |
| **Account & Pricing** | No account · Open-source & free | No account · Open-source (Pro paid) | No account · Open-source & free | Login required · Closed-source (VIP for high quality) | Account required · Closed-source (paid tiers) |
| **Connection** | Direct first · Built-in EasyTier on all 6 platforms · Self-hostable relay | Direct first · Free public relays or self-hosted | LAN / own VPN (no relay) | Built-in commercial relays | Built-in relays; Sunlogin adds wake hardware |
| **Video & Audio** | Up to 4K 144 fps · 4:4:4 · High-bitrate Opus audio (no HDR / mic) | Up to 120 fps · 4:4:4 · AV1 | 120+ fps · 4:4:4 · AV1 & True HDR | Free: 30 fps (with mic); VIP: 4K 144 fps / HDR | Free: 1080p 30 fps; Paid: 4K 144 Hz / HDR |
| **Displays & Privacy** | Virtual display & Privacy Screen on Win / macOS + window pulling; arbitrary per-monitor scaling Win-only | Virtual display + Privacy Mode + multi-monitor | Apollo auto virtual displays (with HDR) | Free privacy screen; VIP virtual & secondary displays | Virtual display & privacy screen (mostly paid) |
| **Mobile UX** | PC Hub + Trackpad/Touch; Android & HarmonyOS add virtual gamepad & custom Virtual KBM; iOS adds PiP, Pencil & physical gamepad | Full-screen + trackpad/touch | Full-screen; Artemis adds trackpad/touch | Full-screen + game overlay (VIP cloud keymaps) | Full-screen + trackpad / Bluetooth KB & mouse |
| **Gamepad** | Xbox 360 + rumble (Win host only; physical passthrough from Win/macOS/Android/iOS + virtual pad on Android/HarmonyOS) | No | Multi-gamepad (incl. PS gyro) + virtual pad | Free physical & virtual gamepad | Gamepad mapping (mostly paid) |
| **AI / CLI** | Native CLI (shell, files, Win & macOS GUI control) for Claude Code / Codex | No official CLI (third-party MCPs exist) | No | Built-in `uuyc-cli` (devices & shell) | No official CLI |

> Note: Based on public information as of December 2026. PRs and Issues to correct anything outdated are welcome.

**When is another tool a better fit?**

- Need **mobile hosting / web client**, or a **store-distributed, notarized commercial suite** → **RustDesk** or commercial tools.
- Primary goal is **AAA game streaming** (true HDR, AV1, PlayStation gyro) → **Sunshine / Apollo + Moonlight / Artemis**.
- Want **built-in commercial relay servers**, cloud game keymaps, kernel-level anti-cheat game compatibility, or wake hardware → **UU Remote, ToDesk, or Sunlogin**.

---

## Current Limitations

- **Platforms & distribution**: No Windows ARM64 or web client yet; Android, iOS, and HarmonyOS NEXT can only control computers, not be controlled. iOS (unsigned `.ipa`) and HarmonyOS NEXT (unsigned `.hap`) require self-signing and do not support in-app auto-updates; Linux headless builds omit the EasyTier plugin.
- **macOS & Linux differences**: macOS does not support host-side virtual Xbox gamepads, FileVault pre-login or logged-out LoginWindow control, remote DPI scaling on physical displays, touch injection, or batch deployment (`shot` requires macOS 14+, Process Tap audio requires macOS 14.2+). Linux does not support virtual displays, Privacy Screen, gamepads, in-app auto-updates, or AI GUI control, and relies on system FFmpeg and graphics libraries; Wayland hosts are single-monitor, text-only clipboard, and GNOME/KDE-only for input.
- **Mobile differences**: iOS does not yet have on-screen virtual gamepads or Virtual KBM and suspends after ~30 s in background; HarmonyOS NEXT does not yet support game-mouse pointer lock, folder picker, system share-sheet receive intents, or passive device-to-host clipboard sync.
- **No official free relay servers**: Relies on direct connections and hole-punching by default. On strict corporate or campus networks, all 6 platforms support built-in [EasyTier](https://github.com/EasyTier/EasyTier) mesh (one-click plugin install on desktop and Android; pre-bundled on iOS and HarmonyOS NEXT), or self-host `rc-relay`.
- **Video & peripherals**: No true HDR, AV1 encoding, or USB / printer redirection; gamepad support emulates Xbox 360 on Windows hosts only (no PS gyro and no official cloud game-keymap library; Android and HarmonyOS NEXT support local custom Virtual KBM with share codes); uses OS user-mode input without kernel drivers, so strict anti-cheat games may block input.
- **Audio & sessions**: Audio streams one way from the remote computer (no mic passthrough); only one controller can connect at a time, and Wake-on-LAN is not supported.

---

## Network Performance & Self-Hosted Relay

| Network Environment | Connection Method |
| --- | --- |
| Same LAN / Wi-Fi | Direct LAN (1–5 ms) |
| Home broadband / IPv6 or public IP | Direct / automatic hole-punching |
| Strict corporate or campus networks | **Enable built-in EasyTier** (all 6 platforms; manual mesh only on Linux headless) |
| Still blocked, UDP blocked by firewall, or want the steadiest link | **Self-host `rc-relay`** (auto TCP fallback if UDP is blocked) |

> [!TIP]
> **Can't connect across networks? Try in this order: Direct → EasyTier → Self-Hosted Relay**
>
> - **No free public relay**: Public nodes only help devices find each other—video, audio, and input never pass through them.
> - **Easiest fix (all 6 platforms)**: On Windows, macOS, Linux desktop, and Android, open **Plugins → EasyTier** inside the app and click **Install**; on iOS and HarmonyOS NEXT, EasyTier is already bundled in the app package. Enter the **same room name and password** on each device (or scan the room QR code) to auto-discover and connect—direct first, falling back to public or custom peers (`tcp` / `udp` / `ws` / `wss` / `wg` / `quic`) when blocked, with no separate third-party app required.
> - **Lowest latency / dedicated bandwidth**: Deploy your own `rc-relay` server ([Section 5](#5-deploy-a-private-relay-required-when-p2p-fails)) for dedicated bandwidth and Linux headless servers.

Desktop nodes prefer UDP port `47820` so paired devices can reconnect at a stable LAN or VPN address. If the port is unavailable, the OS assigns a free port. This does not fix the router's public NAT port.

- **Weak-network & cross-border optimization**: Runs end-to-end over QUIC with BBRv3 congestion control, prioritizing control and audio over video bursts with dynamic FEC to stay smooth and low-latency over mobile hotspots and unstable links.
- **UDP fast path & multi-relay failover**: `rc-relay` prefers `7843/UDP` (auto-falling back to TCP when blocked) and supports multiple relays with automatic best-route selection and failover.
- **Network Diagnostics**: Run **Settings → Network Diagnostics** or `remote-control doctor` to check IPv6, firewall, and relay reachability in one click.

---

## Quick Start

### 1. Remote Desktop (Windows / macOS / Linux)

- **Windows**: Download `remote-control.exe` from [GitHub Releases](https://github.com/Peteroooooooo/remote-control/releases/latest) or [CNB](https://cnb.cool/peteroooooooo/remote-control/-/releases) and run it directly. Double-clicking runs as a standard user; to control elevated/admin windows (Task Manager, installers, etc.), see UAC prompts, send `Ctrl+Alt+Del`, or unlock the lock screen, install the background service ([Section 3](#3-background-service--auto-start)).
- **macOS (macOS 13+)**: Download the `arm64` or `x86_64` `.zip` from [GitHub Releases](https://github.com/Peteroooooooo/remote-control/releases/latest) or [CNB](https://cnb.cool/peteroooooooo/remote-control/-/releases) and move `Remote Control.app` to `/Applications`; for permissions, built-in virtual displays, and keymaps, see the [macOS Guide (Chinese)](docs/guides/macos.md).
- **Linux (amd64 / arm64)**: Download packages from [GitHub Releases](https://github.com/Peteroooooooo/remote-control/releases/latest) or [CNB](https://cnb.cool/peteroooooooo/remote-control/-/releases) in three variants: `desktop` (`.deb`, Ubuntu 24.04, X11 + Wayland Portal), `desktop-legacy` (`.deb`, glibc 2.28+, Debian 11/12 & Ubuntu 20.04+, X11), or `headless` (`.tar.gz`, glibc 2.28+, AlmaLinux 8 / Debian 11–12 / Ubuntu 20.04+, terminal / `exec` / `cp` only)—see [Linux Packaging Guide](apps/remote-control/src/linux/PACKAGING.md).

Computers on the same LAN appear automatically—click **Control** to connect. Across networks, copy the host's connection code (or QR code) and press `Ctrl+V` / `⌘V` on the controller. Click **Remember** and mark frequent devices as **My Devices** for prompt-free access; virtual displays (Windows & macOS hosts, 60–240Hz), pop-out windows (Windows & macOS hosts; Linux viewer), per-monitor scaling (arbitrary on Windows hosts; 100%/200% HiDPI on macOS virtual displays ≥2560×1440), window pulling, muted-host audio capture (Windows/macOS), Privacy Screen (Windows/macOS hosts), and custom hotkeys / boss key (quick hide) are available in the toolbar menus and Settings.

### 2. Control a Computer from Your Phone / Tablet (Android / iOS / HarmonyOS NEXT)

All three mobile apps control **Windows, macOS, and Linux** hosts (automatically switching to Mac keymaps and shortcuts on Mac hosts) and exchange files and text both ways:

- **Android**: Download `remote-control.apk` (~7.4 MB, Android 10+, arm64) from [GitHub Releases](https://github.com/Peteroooooooo/remote-control/releases/latest) or [CNB](https://cnb.cool/peteroooooooo/remote-control/-/releases) for LAN discovery, offline QR scan, PC Hub, two-way clipboard sync, virtual display refresh-rate selector, Trackpad / Direct-Touch modes, remote lock-screen unlock dialog (with screensaver dismissal), external keyboard & game mouse, virtual gamepads, and Virtual KBM (built-in FPS/MMO presets, custom layout editor, radial shortcuts, turbo, gyro aiming, share-code import/export, and per-device state memory)—see the [Android Guide](docs/guides/android.en.md).
- **iOS / iPadOS (iOS 16+)**: Download the unsigned IPA (`remote-control-ios-unsigned.ipa`) from [GitHub Releases](https://github.com/Peteroooooooo/remote-control/releases/latest) or [CNB](https://cnb.cool/peteroooooooo/remote-control/-/releases) and sideload it for PC Hub, live Picture-in-Picture (PiP), Apple Pencil, native multitouch (Windows hosts, up to 10 fingers), physical Bluetooth/USB gamepad passthrough with rumble, automatic external mouse lock in iPad fullscreen, Direct / Auto-IME, Auto-Unlock, dual-mode Privacy Screen, per-monitor DPI scaling, Shortcuts / Spotlight workspace restore, and pre-bundled EasyTier—see the [iOS Guide](docs/guides/ios.en.md).
- **HarmonyOS NEXT (5.0+ / API 12+, arm64, phone / tablet / 2in1)**: Download the unsigned HAP (`remote-control-harmonyos-v<version>-unsigned.hap`) from [GitHub Releases](https://github.com/Peteroooooooo/remote-control/releases/latest) or [CNB](https://cnb.cool/peteroooooooo/remote-control/-/releases) and self-sign via DevEco Studio or HDC for PC Hub, virtual display refresh-rate selector (60/90/120/144Hz), Privacy Screen, Trackpad / Direct-Touch / native multitouch / pinch-to-zoom / stylus, external keyboard & mouse, on-screen virtual gamepads (Xbox 360 with rumble), Virtual KBM (presets, layout editor, radial wheel, turbo, gyro aiming, share codes), file & text transfer, remote lock-screen unlock, and pre-bundled EasyTier.

> [!TIP]
> **Android External Keyboard & Game Mouse**: Plug in or pair a Bluetooth/USB keyboard and mouse to control your PC directly. 3D camera lock and in-game menus **switch automatically** by default; if a game won't turn the camera, toggle **Game Mouse** in Control Center or press `Ctrl+Alt+Shift+G` to take over manually. Tap `Esc` to send it to the PC (open menus / cancel), or **hold `Esc` for 1 second** to force-release the pointer.

<p align="center">
  <img src="docs/images/android-hub-en.png" width="760" alt="Android PC Hub" />
</p>

<p align="center">
  <img src="docs/images/android-gamepad.png" width="376" alt="Android On-Screen Virtual Gamepad" />
  &nbsp;
  <img src="docs/images/android-kbm.png" width="376" alt="Android Virtual KBM" />
  <br />
  <sub>Left: On-Screen Virtual Gamepad (Xbox 360 with rumble &amp; custom layout) · Right: Virtual KBM (FPS / MMO presets, radial menu, turbo, gyro &amp; share codes)</sub>
</p>

### 3. Background Service & Auto-Start

- **Windows**: Enable in **Settings → Background Service → Install** (admin) for boot auto-start, background presence, and elevated/admin windows, UAC, sign-in, and lock-screen control (lock-screen applies to **My Devices** only). Config lives in `%APPDATA%\remote-control`.
- **macOS**: No system daemon—enable **Start at Login** in Settings (or run `remote-control set boot on`) to install a per-user LaunchAgent that runs hidden in the menu bar. Data lives in `~/Library/Application Support/remote-control`; already-logged-in lock screens support remote unlock and Auto-Unlock (with Accessibility permission for **My Devices**), while pre-login FileVault and logged-out LoginWindow are not supported.
- **Linux**: Desktop supports XDG login autostart, system tray, and windowless hosting via `remote-control host` or `systemd --user`; installing the root unlock helper (`remote-control install-unlock-helper`) enables remote unlock for active graphical sessions (**My Devices**); headless servers can install the `headless` package for remote shell and file transfers.

### 4. AI Agent & CLI

Install via **Settings → AI Integration → AI Skills → Install** on the controller so Claude Code / Codex can work across your machines. It covers two things:

- **Direct desktop GUI control (no CLI needed, Windows & macOS hosts)**: AI can see the screen, read buttons and inputs inside any window, and **click, type, scroll, and switch windows** directly—handy for GUI apps that have no command-line interface (Windows service works even on locked/headless PCs; macOS requires an active unlocked desktop, macOS 14+ for `shot`, and Accessibility permission for `ui`, without `--bg` background clicks).
- **Remote shell & file transfer (Windows / macOS / Linux)**: Open a remote shell, run commands, and copy files or folders both ways.

For safety, **My Devices** run unattended, while other trusted or temporary devices on Windows / macOS prompt once with a 10-minute idle grace window (revoked on lock or disconnect). Actions run as a standard user by default and every call is logged locally; `--admin` elevation is restricted to **My Devices** on Windows background service (or disable it completely with `remote-control set ai-admin off`).

Common commands (on Windows, pass the full path to `remote-control.exe`):

```powershell
# 1. Direct desktop GUI control (Windows / macOS host)
remote-control shot laptop                              # Capture the screen
remote-control windows laptop --filter Notepad --wait 5 # Find a window
remote-control ui tree laptop --hwnd 12345              # Inspect UI buttons/controls, then click or type directly

# 2. Remote shell & file transfer (Windows / macOS / Linux)
remote-control devices                                  # List online devices
remote-control shell laptop                             # Open a remote shell
remote-control exec laptop "git status"                 # Run a command
remote-control cp .\src laptop:Desktop --exclude target # Copy files/folders (reverse to download)
```

<details>
<summary>All CLI commands</summary>

| Command | What it does |
|---|---|
| `remote-control` | Open the lobby window |
| `devices` | List devices and online status (`--json` on Windows / macOS) |
| `view <device>` | Open a remote desktop session window directly |
| `code` | Print a one-time connection code `rc1…` (Windows / macOS, `--json`); add `--batch` on a controller to issue a reusable batch enrollment code (`--ttl` / `--max-devices` / `--revoke`) |
| `shell <device>` | Interactive remote shell (PowerShell on Windows, zsh on macOS, login shell on Linux) |
| `exec <device> "<command>"` | Run a remote command (`--shell`, `--stdin`, `-f`, `--timeout`, `--detach`; `--admin` Windows only) |
| `cp <from> <to>` | Copy files/folders (`--exclude`, `--max-size`, `device:path` for remote side) |
| `windows <device>` | List remote windows (Windows / macOS; `--filter`, `--wait`, `--json`) |
| `shot <device> [out]` | Capture remote screen (Windows / macOS 14+ host; JPEG by default; `--hwnd`, `--monitor`, `--region`, `--vdisplay`, `--format`) |
| `ui <action> <device>` | Drive remote GUI (Windows / macOS host; `tree` / `invoke` / `set-value` / `click` / `type` / `key` / `scroll` / `focus`; `--bg` Windows only) |
| `vdisplay <action>` | Manage local virtual displays (Windows / macOS: `status` / `add` / `list` / `close`; driver `install` / `uninstall` Windows only) |
| `deploy --config <file>` | Provision settings and install the service from `deploy.toml` (Windows only) |
| `set <setting> <value> …` | Change settings (Windows / macOS), see [section 6](#6-command-line-setup--batch-deployment-batch-deploy-windows-hosts-only) |
| `install-service` / `uninstall-service` / `restart-service` | Install / remove / restart background service (Windows only, admin) |
| `service-status` | Show background service status (Windows only) |
| `install-unlock-helper` / `uninstall-unlock-helper` | Install / remove lock-screen unlock helper (Linux desktop only, `pkexec` / root) |
| `doctor` | Diagnose IPv6, firewall, TUN, and relays (omitted on Linux headless) |
| `update` | Check for and install updates (`--check` / `-y`; automatic self-replace on Windows and writable macOS `.app`; unsupported on Linux) |
| `id` / `host` | Print device ID / stay online headless |

> Note: Linux builds expose `id`, `host`, `devices`, `shell`, `exec`, and `cp` (plus `view`, `doctor`, `install-unlock-helper`, and `uninstall-unlock-helper` on Linux desktop).

</details>

### 5. Deploy a Private Relay (Required When P2P Fails)

```yaml
services:
  rc-relay:
    image: ghcr.io/peteroooooooo/rc-relay:latest
    container_name: rc-relay
    restart: unless-stopped
    network_mode: host
    volumes:
      - rc-relay:/var/lib/rc-relay

volumes:
  rc-relay:
```

1. Open `7843/TCP`, `7843/UDP` (relay & UDP fast path), and `7842/UDP` (NAT hole-punching) in your firewall / cloud security group.
2. Copy the relay code `rcr1…` from `docker logs rc-relay` or `docker exec -it rc-relay ui` into **Settings → Private Relays** (or include it in `deploy.toml` / `set relay` for batch deployment).
3. For Raspberry Pi / home broadband setups see [Home Broadband Relay Guide](docs/guides/home-relay.en.md); for custom domains & TLS see [apps/rc-relay/README.en.md](apps/rc-relay/README.en.md).

   <img src="docs/images/relay-tui.png" alt="Self-hosted Relay TUI" />

### 6. Command-Line Setup & Batch Deployment (Batch Deploy Windows Hosts Only)

Supports zero-prompt batch enrollment, remote config / relay updates, and one-click fleet upgrades for Windows hosts—see the [Batch Deployment & Fleet Ops Guide (Chinese)](docs/guides/remote-deploy.md) (basic `set` commands including `set boot` also work on macOS).

- **GUI (share to run on target PCs)**: Enable the Fleet panel on your controller with `remote-control set fleet on`, then export `deploy.toml` (or copy the PowerShell command) and run it on target PCs to install the service and auto-enroll with zero prompts on either side.
- **CLI deployment**:

```powershell
# Controller: issue a reusable batch code rcb1… (default 24h / 50 devices; revoke anytime with --revoke)
remote-control code --batch

# Host: configure and install the background service (omit relay rcr1… on LAN-only setups)
remote-control set relay rcr1… public off host-only on allow <batch-code>
remote-control install-service
```

> Batch enrollment is **one-way** (the controller can connect, change config, and upgrade without prompts; hosts cannot control the controller). Exclude `%APPDATA%\remote-control\device.key` when capturing golden OS images.

<details>
<summary>All <code>set</code> options &amp; batch <code>deploy.bat</code> template</summary>

| Setting | Value | In the window / Notes |
|---|---|---|
| `relay` | relay code `rcr1…` | Private Relays (repeatable, auto-selects best route) |
| `allow` | `rcb1…` / `rc1…` / 64-char device ID | Recommend `rcb1…` batch code (auto-adds to controller across LAN/WAN); device ID only enables local auto-accept |
| `revoke` | device ID or `rc1…` code | Revoke controller authorization and disconnect active sessions |
| `public` / `lan` | `on` / `off` | Public Relay Assist / LAN Discovery |
| `name` | name (`""` for computer name) | Device Name |
| `language` | `auto` / `zh` / `en` | Language |
| `boot` / `lock` / `awake` | `on` / `off` | Auto-start (macOS syncs LaunchAgent) / Lock-screen / Keep awake (last two require Windows service) |
| `host-only` | `on` / `off` | Host Only (hides controller UI) |
| `fleet` | `on` / `off` | Show / hide Fleet & remote-config UI in Settings |
| `ai-admin` | `on` / `off` | Allow AI / CLI `--admin` elevation (on by default, requires Windows service) |

Place `deploy.bat` next to `remote-control.exe` (**Run as administrator**):

```bat
@echo off
"%~dp0remote-control.exe" set relay rcr1… public off host-only on allow <batch-code>
"%~dp0remote-control.exe" install-service
pause
```

</details>

---

## Updating & License

- **In-app auto-update (GitHub + CNB mirrors)**: Windows, Android, and macOS all support upgrading via **Settings → Check for Updates** or `remote-control update` (macOS replaces writable `.app` bundles in place when outside App Translocation; otherwise downloads a verified archive for manual replacement).
- **Manual upgrades (synced to GitHub Releases + CNB mirror)**: Linux (upgrade `.deb` via package manager or replace `.tar.gz`), iOS (re-sideload `.ipa`), and HarmonyOS NEXT (re-sign `.hap`) do not support in-app auto-updates yet.
- Licensed under AGPL-3.0, see [LICENSE](LICENSE). Community: [GitHub Discussions](https://github.com/Peteroooooooo/remote-control/discussions) · [QQ Group](https://qm.qq.com/q/lFZXQWzKuW) · [Telegram](https://t.me/+ajbWIp_ct8kwNzc0).

## Code signing policy

Free code signing provided by [SignPath.io](https://about.signpath.io), certificate by [SignPath Foundation](https://signpath.org).

- **Committers and reviewers**: [Peteroooooooo](https://github.com/Peteroooooooo)
- **Approvers**: [Peteroooooooo](https://github.com/Peteroooooooo)
- **Privacy policy**: This program will not transfer any information to other networked systems unless specifically requested by the user or the person installing or operating it.
