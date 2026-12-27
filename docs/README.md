# Snekkie documentation

Current release: **[Snekkie 3.1.0](https://github.com/Dynamitecrown/Snekkie/releases/tag/v3.1.0)**. See the [release notes](releases/3.1.0.md) for ARM Linux and Steam Frame packages, the [3.0.1 notes](releases/3.0.1.md) for sync fixes, the [3.0.0 notes](releases/3.0.0.md) for GitHub sync, the [2.10.1 notes](releases/2.10.1.md) for local shell sessions, and the [2.10.0 notes](releases/2.10.0.md) for jump hosts, tunnels, OpenSSH config import, terminal improvements and new themes, and the [main README](../README.md) for installation and build instructions.

**[Download Snekkie for Windows](https://github.com/Dynamitecrown/Snekkie/releases/download/installer-v1.0.0/Snekkie-Setup.exe)** — download `Snekkie-Setup.exe` once to fetch and install the latest stable app from GitHub. Installed users then use the **Update** button for future versions, preserving saved sessions and preferences. The master has its own version and remains unchanged during ordinary app releases; see the [master installer guide](master-installer.md).

Installed Windows users can choose **Help → Check for updates…**, then **Update to 3.1.0**, when online updates are enabled. The updater downloads `Snekkie-Setup-3.1.0.exe` and verifies its published SHA-256. Full `Snekkie-Setup-<version>.exe` installers for offline use, portable Windows files, Linux packages and the macOS app are on the [app release downloads](https://github.com/Dynamitecrown/Snekkie/releases/latest). The master, full installer and app are currently unsigned.

## Guides

| Guide | What it covers |
| --- | --- |
| [Preferences](preferences.md) | Settings sections, font previews, save/cancel behavior and compact layouts |
| [Session sidebar](session-sidebar.md) | Saved-profile connection actions, compact layout, connection options and tab status |
| [3.1.0 release notes](releases/3.1.0.md) | 64-bit ARM Linux and Steam Frame packages |
| [3.0.1 release notes](releases/3.0.1.md) | Sync fixes and safety checks |
| [3.0.0 release notes](releases/3.0.0.md) | GitHub sync for sessions, snippets and app data |
| [GitHub sync](github-sync.md) | Signing in, what syncs, how changes merge, encryption and limits |
| [2.10.1 release notes](releases/2.10.1.md) | Local shell sessions and a refreshed README |
| [2.10.0 release notes](releases/2.10.0.md) | Jump hosts, tunnels, OpenSSH config import, terminal improvements, themes and animations |
| [2.9.0 release notes](releases/2.9.0.md) | File transfers, the file explorer, side-by-side tabs, session folders and agent file tools |
| [2.8.0 release notes](releases/2.8.0.md) | AI agent access, workspace themes, security fixes and dependency updates |
| [2.7.0 release notes](releases/2.7.0.md) | Preferences, themes, animations, session-sidebar improvements and Linux/macOS packages |
| [2.6.0 release notes](releases/2.6.0.md) | Snippets, paste controls, logging, search fixes and validation |
| [Jump hosts](jump-hosts.md) | Connecting through bastions and chains of saved SSH sessions, prompts, host keys and offline mode |
| [Tunnels](tunnels.md) | SSH port forwarding: local, remote and SOCKS rules, their status, offline mode and import |
| [File transfers](file-transfers.md) | Quick transfers, the two-pane file explorer, the queue, editing server files and showing tabs side by side |
| [Command snippets](command-snippets.md) | Saved templates, temporary variables, preview, drafts and JSON sharing |
| [Paste behavior](paste-behavior.md) | Multiline review, pacing, Stop, destination binding and right-click preferences |
| [AI agent access](ai-agents.md) | Letting a local MCP agent such as Claude Code, Codex or a self-hosted agent read and run commands in open sessions |
| [Session logging](session-logging.md) | Per-profile TX/RX logs, timestamps, raw format, password controls, Private input and rotation |
| [Master installer](master-installer.md) | Download-once Windows installation, updates, verification, silent setup and independent releases |
| [Linux and macOS](linux-and-macos.md) | Install script, `.deb`, `.rpm`, Flatpak, AppImage and macOS app in 2.7.0, serial permissions and settings locations |
| [Syntax highlighting](syntax-highlighting.md) | Device platforms, intensity levels and display behavior |
| [2.5.0 feature guide](new-features.md) | Themes, animations, search, session organization, imports and network privacy retained in current releases |

Multiline paste review defaults on with a 100 ms delay; single-line paste stays immediate. Logging is enabled per profile. Password logging defaults off, and Private input suppresses both directions for unusual sensitive workflows. Older profiles retain raw logging and their previous rotation defaults. See the relevant guides for the full behavior.

## Release history

- [3.1.0](releases/3.1.0.md)
- [3.0.1](releases/3.0.1.md)
- [3.0.0](releases/3.0.0.md)
- [2.10.1](releases/2.10.1.md)
- [2.10.0](releases/2.10.0.md)
- [2.9.0](releases/2.9.0.md)
- [2.8.0](releases/2.8.0.md)
- [2.7.0](releases/2.7.0.md)
- [2.6.0](releases/2.6.0.md)
- [2.5.0](releases/2.5.0.md)
- [2.4.1](releases/2.4.1.md)
- [2.4.0](releases/2.4.0.md)
- [Retired Python 1.x archive](archive/1.x/README.md)

The release workflow tests Windows, Linux and macOS before building packages. Native clipboard/file dialogs, physical serial hardware and real vendor-device workflows remain separate checks from automated and headless UI validation.
