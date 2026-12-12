<div align="center">

# Snekkie

**A fast, tabbed SSH, Telnet, raw TCP and serial terminal built for network engineers.**

Written in Rust for Windows, Linux and macOS.

[![Latest release](https://img.shields.io/github/v/release/Dynamitecrown/Snekkie?sort=semver&label=release)](https://github.com/Dynamitecrown/Snekkie/releases/latest)
[![CI](https://img.shields.io/github/actions/workflow/status/Dynamitecrown/Snekkie/ci.yml?branch=main&label=CI)](https://github.com/Dynamitecrown/Snekkie/actions/workflows/ci.yml)
[![Downloads](https://img.shields.io/github/downloads/Dynamitecrown/Snekkie/total)](https://github.com/Dynamitecrown/Snekkie/releases)
[![License: GPL-3.0](https://img.shields.io/github/license/Dynamitecrown/Snekkie)](LICENSE)
![Platforms](https://img.shields.io/badge/platforms-Windows%20%7C%20Linux%20%7C%20macOS-informational)

[**Download for Windows**](https://github.com/Dynamitecrown/Snekkie/releases/download/installer-v1.0.0/Snekkie-Setup.exe) ·
[Linux & macOS](#linux-and-macos) ·
[All downloads](https://github.com/Dynamitecrown/Snekkie/releases/latest) ·
[Documentation](docs/README.md) ·
[Release notes](docs/releases/3.0.1.md)

<img src="docs/media/typing.gif" alt="Typing show commands into a Cisco switch with syntax highlighting" width="100%">

</div>

## Why Snekkie?

- **Every console in one window.** SSH, Telnet, raw TCP, serial and local shells, each in its own tab, side by side when you need them.
- **Made for network gear.** Device-aware highlighting for 8 vendor platforms, `--More--` paging, prompt and CLI-mode detection, break signals and safe multiline pastes.
- **Files without another app.** A built-in SFTP/SCP file explorer that reuses your SSH login.
- **Your setup on every computer.** Sign in with GitHub to sync saved sessions and snippets across devices, encrypted with a passphrase only you know.
- **Private by default.** No stored passwords, no telemetry, optional offline mode, and everything saved as plain JSON on your computer unless you turn on sync.

## Features

<table>
<tr>
<td width="50%" valign="top">

### Device syntax highlighting

Cisco IOS / IOS XE, NX-OS, ASA, Juniper Junos, Aruba AOS-CX, Arista EOS, Fortinet FortiOS and Palo Alto PAN-OS. One slider sets how much is colored, and your own highlight rules go on top. Copied text and logs stay plain.

</td>
<td width="50%" valign="top">

### Find in output

**Ctrl+F** searches the screen and all scrollback, with match case and regular expressions. Every match is highlighted and counted.

</td>
</tr>
<tr>
<td><img src="docs/media/hero.png" alt="Cisco output with syntax highlighting, session folders and a button bar"></td>
<td><img src="docs/media/find.gif" alt="Searching terminal output for trunk"></td>
</tr>
<tr>
<td width="50%" valign="top">

### Split view

Drag tabs into the workspace to watch up to eight sessions at once, four across and two down, with resizable dividers.

</td>
<td width="50%" valign="top">

### File explorer

A two-pane view of your computer and the server with a transfer queue. Drag and drop, move whole folders, change permissions, and edit server files in your own editor with upload on save.

</td>
</tr>
<tr>
<td><img src="docs/media/split-view.png" alt="Four switch sessions in a two by two split view"></td>
<td><img src="docs/media/file-explorer.png" alt="File explorer showing local and server files"></td>
</tr>
<tr>
<td width="50%" valign="top">

### Safe pastes

Multiline pastes open a review first, where you can edit them, and go out line by line with a delay you can stop at any time. Bracketed paste keeps shells from running them line by line.

</td>
<td width="50%" valign="top">

### Command snippets

Save templates with `{{placeholders}}`, fill them in, and review the final commands and destination tab before anything is sent. Pin them to a one-click button bar, or share them as JSON.

</td>
</tr>
<tr>
<td><img src="docs/media/paste-review.png" alt="Paste review dialog before sending configuration lines"></td>
<td><img src="docs/screenshots/command-snippets.png" alt="Command snippets with a variable filled in"></td>
</tr>
</table>

### Themes and animations

30 built-in palettes, your own saved palettes, and seven complete app appearances: **CRT, Amber, E-Ink, Blueprint, Space, Neon and Sonar**. Optional animations for the cursor, typing and new output are off by default, and never change what is sent, copied or logged.

<div align="center">
<img src="docs/media/themes.gif" alt="The same session in each of the seven app appearances" width="100%">
</div>

<table>
<tr>
<td width="50%"><img src="docs/media/animations.gif" alt="Typing sparks and fading output in Neon Super"></td>
<td width="50%"><img src="docs/media/space.gif" alt="Space Super's sky reacting to terminal output"></td>
</tr>
<tr>
<td align="center">Typing and output animations (Neon Super)</td>
<td align="center">Space Super reacts to new output and your pointer</td>
</tr>
</table>

### Everything else

<details>
<summary><b>Connections</b></summary>

- **SSH** with passwords, private keys, your SSH agent and `known_hosts` checking. One-time codes and other MFA prompts open a dialog.
- **Local shells:** Command Prompt, PowerShell, WSL or your login shell in a tab, or any console program with its own arguments and start folder. Not in the Flatpak build.
- **Jump hosts** (ProxyJump), chains of up to 5, each hop with its own password and host key. See [Jump hosts](docs/jump-hosts.md).
- **Tunnels:** local, remote and dynamic (SOCKS5) port forwards per session, shown in the status bar. See [Tunnels](docs/tunnels.md).
- **Serial consoles** with USB details, baud, parity, stop bits and flow control per profile. **Ctrl+Shift+B** sends a break on serial and Telnet.
- **Keepalives, local echo, Backspace and Enter behavior** per profile.
- **Reconnect, Duplicate,** and **Reconnect when back**, which waits up to 30 minutes for a rebooting host to answer.
- **Reopen tabs from last time** (off by default). Nothing connects until you choose **Reconnect**.

</details>

<details>
<summary><b>Saved sessions</b></summary>

- **Folders** up to six levels deep, favorites, filter by name, host, device or protocol, and tab colors.
- **Import from PuTTY** (registry or `.reg` file) and **from OpenSSH** `~/.ssh/config`, with a preview first. Existing profiles are never replaced.
- **Import and export** Snekkie profiles as JSON. Passwords, key contents and host-key trust are never exported.
- **Check port** tries one TCP connection and reports open, refused or timed out.

See the [session sidebar guide](docs/session-sidebar.md).

</details>

<details>
<summary><b>Working in the terminal</b></summary>

- **Copy, save and append** output including scrollback, as `.txt`, `.cisco`, `.md`, `.cfg`, `.conf` or `.log`.
- **Bracketed paste** for bash, zsh and vim; PuTTY-style right-click paste or a context menu.
- **Clickable links:** Ctrl+click a URL to open it, or an IP address to start a new session to it.
- **Device prompt** detection names tabs, and the status bar shows user, privileged or config mode.
- **Automatic paging** (off by default) answers `--More--` for `show` commands on Cisco IOS and ASA.
- **Bell marks, remote titles and OSC 52 clipboard**, the last two off by default.

</details>

<details>
<summary><b>Session logging</b></summary>

Record both directions per profile, as readable text with timestamps or as raw output, rotated by size or day. Password prompts are redacted and **Private input** keeps what you type out of the log. See [Session logging](docs/session-logging.md).

</details>

<details>
<summary><b>AI agent access (optional)</b></summary>

Let a local AI agent such as Claude Code, Claude Desktop or OpenAI Codex work in your open sessions over the Model Context Protocol.

- **Off by default**; turn it on under **Preferences → Network**.
- Agents can't open or close sessions and never see your passwords. Snekkie listens only on 127.0.0.1 with a fresh token.
- File access and local shell tabs are separate opt-ins.
- Tabs glow cyan while an agent reads and amber while it types, and everything it types is shown and logged.

See [AI agent access](docs/ai-agents.md).

</details>

## Sync across computers

New in 3.0.0. Open **Settings → GitHub sync…**, sign in with a short code at github.com/login/device, and choose a sync passphrase. **Sync now** keeps your saved sessions, folders, snippets and other app data the same on every computer you use.

- **Stored in your own account,** in one secret gist. Snekkie asks only for access to your gists and runs no server of its own.
- **Encrypted end to end** with AES-256-GCM under your passphrase, so GitHub can't read it.
- **Merged both ways:** the newer edit wins, deletions carry over, and nothing is lost when two computers made a session with the same name.
- **Never synced:** passwords, passphrases and private key files. Your sign-in is kept in Windows Credential Manager.

Sign-in is available on Windows for now. See [GitHub sync](docs/github-sync.md).

## Install

### Windows

Download and run [**Snekkie-Setup.exe**](https://github.com/Dynamitecrown/Snekkie/releases/download/installer-v1.0.0/Snekkie-Setup.exe). It fetches and verifies the latest version and installs for the current user without administrator rights. After that, Snekkie updates itself through its **Update** button.

Offline installers and a portable build are on the [releases page](https://github.com/Dynamitecrown/Snekkie/releases/latest). For unattended installs use `/S`, optionally with `/OFFLINE` or `/NOUPDATES` (see the [installer guide](docs/master-installer.md)). Windows downloads are currently unsigned, so SmartScreen may warn; see the [signing policy](docs/code-signing.md).

### Linux and macOS

One script picks the `.deb`, `.rpm`, Flatpak, AppImage or universal macOS app for your computer, verifies it against the release checksums and installs it. Run it again to update.

```bash
curl -fsSLO https://github.com/Dynamitecrown/Snekkie/releases/download/unix-installer-v1.0.0/snekkie-install.sh
sh snekkie-install.sh
```

Per-distribution commands, macOS first launch and serial permissions are in [Installing on Linux and macOS](docs/linux-and-macos.md).

## Keyboard shortcuts

<details>
<summary>Show shortcuts (use <b>Cmd</b> in place of <b>Ctrl</b> on macOS)</summary>

| Action | Shortcut |
| --- | --- |
| New session | Ctrl+Shift+N |
| Duplicate tab / Reconnect | Ctrl+Shift+D / Ctrl+Shift+R |
| Close tab | Ctrl+W |
| Next / previous tab | Ctrl+Tab / Ctrl+Shift+Tab, or Ctrl+PageDown / Ctrl+PageUp |
| Copy / Paste | Ctrl+Shift+C / Ctrl+Shift+V |
| Find in output | Ctrl+F |
| Open link / new session to an address | Ctrl+click it in the output |
| Command snippets | Ctrl+Shift+S |
| Clear screen | Ctrl+Shift+L |
| Send break (serial, Telnet) | Ctrl+Shift+B |
| Show or hide the sidebar | Ctrl+B |
| Preferences | Ctrl+, |
| Quit | Ctrl+Q |

</details>

## Privacy

- **No stored passwords.** Snekkie asks when you connect and never writes them to disk.
- **Plain files.** Profiles, preferences, snippets and themes are JSON in `%APPDATA%\snekkie`, `~/.config/snekkie` or `~/Library/Application Support/snekkie`.
- **Sync is opt-in.** Nothing leaves your computer until you sign in under **Settings → GitHub sync…**, and what does is encrypted with your passphrase. See [GitHub sync](docs/github-sync.md).
- **Offline mode** turns off update checks and asks before connecting outside private ranges or looking up a hostname. See [Network privacy](docs/new-features.md#network-privacy-and-installation).

## Build from source

Install [Rust stable](https://rustup.rs), then:

```bash
cargo run --release
cargo test --locked
```

On Windows, `build-windows.bat` also builds the installer when [NSIS 3](https://nsis.sourceforge.io) is installed. Linux and macOS packaging is described in [packaging/README.md](packaging/README.md). The screenshots and GIFs above are rendered from the app itself with `cargo run --release --example readme_media` and `python scripts/readme-gifs.py`.

## Documentation

| Guide | What it covers |
| --- | --- |
| [Preferences](docs/preferences.md) | Every settings section, themes and animations |
| [Session sidebar](docs/session-sidebar.md) | Saved sessions, folders, connection options and tab status |
| [Syntax highlighting](docs/syntax-highlighting.md) | Platforms and intensity levels |
| [File transfers](docs/file-transfers.md) | Quick transfers, the file explorer and editing server files |
| [Jump hosts](docs/jump-hosts.md) and [Tunnels](docs/tunnels.md) | ProxyJump chains and port forwarding |
| [Command snippets](docs/command-snippets.md) | Templates, variables, review and sharing |
| [GitHub sync](docs/github-sync.md) | Signing in, what syncs, merging and encryption |
| [Paste behavior](docs/paste-behavior.md) | Multiline review, pacing and right-click options |
| [Session logging](docs/session-logging.md) | Formats, timestamps, password controls and rotation |
| [AI agent access](docs/ai-agents.md) | Connecting a local MCP agent and what it can do |
| [All guides and release history](docs/README.md) | Everything else |

## License

Snekkie is free software under the [GPL-3.0-or-later](LICENSE) license.
