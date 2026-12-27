# Velocitty — Terminal & AI Context Manager

[![CI](https://github.com/webjoaoneto/velocitty/actions/workflows/ci.yml/badge.svg)](https://github.com/webjoaoneto/velocitty/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/webjoaoneto/velocitty?display_name=tag)](https://github.com/webjoaoneto/velocitty/releases/latest)
[![License: GPL-3.0-or-later](https://img.shields.io/badge/License-GPL--3.0--or--later-blue.svg)](LICENSES/GPL-3.0-or-later.txt)

A GPU-accelerated terminal emulator and **AI Context / Agent Session Manager** written in Rust using **[GPUI](https://gpui.rs)**, **`alacritty_terminal`**, and **`portable-pty`**.

Runs natively on **Fedora / Linux** (Wayland & X11 via Vulkan), **macOS** (Metal), and **Windows**.

> Forked from [carlosxfelipe/velocitty](https://github.com/carlosxfelipe/velocitty) (itself inspired by [Linux Mint's Velocitty](https://github.com/xapp-project/velocitty)) and extended into a keyboard-first host for AI coding agents (`agy`, `claude`, `copilot`, and `opencode`), multi-hub workspaces, foldered skills, and resizable split canvases.

---

## Screenshots

### AI Contexts Sidebar, Foldered Skills & Active Workspace

<p align="center">
  <img src="preview/workspace-dark.png" alt="Velocitty AI Contexts Sidebar & Foldered Skills" width="90%">
</p>

### Resizable Split Panes & Drag-Tab-to-Split Canvas

<p align="center">
  <img src="preview/split-panes.png" alt="Velocitty Vertical and Horizontal Split Panes" width="49%">
  <img src="preview/skill-launcher.png" alt="Velocitty Skill Launcher Modal" width="49%">
</p>

### Hub-Grouped Tab Overview & Built-in Palettes

<p align="center">
  <img src="preview/tab-overview.png" alt="Velocitty Hub-Grouped Tab Overview" width="49%">
  <img src="preview/preferences.png" alt="Velocitty Preferences — Appearance & Palettes" width="49%">
</p>

---

## Installation

### Fedora Linux (Recommended — Native `.rpm`)

Install the latest release directly with `dnf`:

```bash
# x86_64
sudo dnf install -y https://github.com/webjoaoneto/velocitty/releases/latest/download/velocitty-x86_64.rpm

# aarch64 (ARM64)
sudo dnf install -y https://github.com/webjoaoneto/velocitty/releases/latest/download/velocitty-aarch64.rpm
```

Or use the one-line installer (auto-detects `x86_64` / `aarch64` and `dnf`):

```bash
curl -fsSL https://raw.githubusercontent.com/webjoaoneto/velocitty/main/scripts/install-linux.sh | bash
```

### Rootless Linux Install (Any Distro — `~/.local`, No `sudo`)

Installs the binary, `.desktop` launcher, and icons into `~/.local`:

```bash
curl -fsSL https://raw.githubusercontent.com/webjoaoneto/velocitty/main/scripts/install-linux.sh | bash -s -- --tar
```

### Debian / Ubuntu

Download `velocitty-amd64.deb` or `velocitty-arm64.deb` (or the versioned `velocitty_<version>_amd64.deb` / `velocitty_<version>_arm64.deb` packages) from [GitHub Releases](https://github.com/webjoaoneto/velocitty/releases/latest) and install:

```bash
# amd64 (x86_64)
sudo apt install ./velocitty-amd64.deb

# arm64 (aarch64)
sudo apt install ./velocitty-arm64.deb

# Or install a versioned package
sudo apt install ./velocitty_*_amd64.deb
```

### macOS (Apple Silicon & Intel `.dmg`)

Download the `.dmg` matching your architecture from [GitHub Releases](https://github.com/webjoaoneto/velocitty/releases/latest):

- **Apple Silicon (`arm64`)**: `velocitty-darwin-arm64.dmg`
- **Intel (`x86_64`)**: `velocitty-darwin-x86_64.dmg`

Open the `.dmg` and drag **Velocitty.app** into **Applications**.

> Note: Builds are ad-hoc signed rather than Apple-notarized. If macOS Gatekeeper blocks launch, clear the quarantine attribute:
>
> ```bash
> xattr -dr com.apple.quarantine /Applications/Velocitty.app
> ```

### Windows (`x86_64` `.zip`)

Download `velocitty-windows-x86_64.zip` from [GitHub Releases](https://github.com/webjoaoneto/velocitty/releases/latest), extract it to a folder of your choice, and run `velocitty.exe`.

---

## Key Features

- **Agent-Deck Sidebar (`Cmd+B` / `Ctrl+Shift+B`)**:
  - Automatically discovers multi-repo **Hubs** (`*-Hub` directories or folders with `AGENTS.md` / `CLAUDE.md` / `CONTEXT.md`) under `~/Projects/Workspace`, `~/Projects/Personal`, or custom roots via `Roots` / `--contexts-root`.
  - Shows active tabs nested directly under each Hub with live status dots, split count badges, pin stars, inline rename/color, and one-click clean shell (`>_`) or AI session (`+`).
  - **Resizable layout**: drag the vertical handle to resize the sidebar (`200px`–`520px`) and the horizontal handle to resize the `SKILLS` panel (`110px`–`460px`).
  - **Right-click context menus** on Hubs, sessions, and skills for custom colors, ordering, pin/unpin, rename, split, detach/reattach, and revealing folders.
- **Live Agent Activity & AI-Inferred Tab Titles**:
  - Tracks `Working`, `Waiting`, `Done`, and `Idle` states with iTerm2-style visual cues and hook integration for `claude`, `agy`, `copilot`, and `opencode` (via an auto-installed plugin).
  - Automatically adopts concise topic titles emitted by agents while keeping manual renames pinned.
- **Foldered Skills & Quick Launcher (`F6` / `Cmd+Shift+S` / `Ctrl+Shift+S`)**:
  - Discovers `SKILL.md` skills organized into collapsible folders by scope (**Project / Hub** > **Shared-Hub** > **Global** `~/.agents/skills`, `~/.claude/skills`, `~/.config/opencode/skills`).
  - Switch between **`agy`**, **`claude`**, **`copilot`**, and **`opencode`**.
  - Supports **`No Gatilho`** mode (opens the agent and stages the skill prompt as an editable bracketed-paste draft) or **`Immediate`** mode (`▶` / `Shift+Enter`).
- **Canvas Tabs, Resizable Splits & Detach / Reattach**:
  - **Vertical & horizontal splits** (`Cmd+D` / `Cmd+Shift+D` on macOS, `Ctrl+Shift+D` / `Ctrl+Shift+E` on Linux) with **draggable split dividers** (double-click to reset `50/50`) and **2D directional pane focus** (`Cmd+Alt+Arrows` / `Ctrl+Alt+Arrows`).
  - **Drag-tab-to-split**: drag any tab onto the left, right, top, or bottom drop zone of the terminal canvas to open a companion pane or split against an existing tab.
  - **Detach to TTY-only window (`↗`) & Reattach (`↙`)**: pop any tab out to a distraction-free terminal window, then click `↙` (or press `Cmd+Alt+R` / `Ctrl+Alt+R`) to return it to the main window.
  - **Hub-grouped Overview (`F4`)**: bird's-eye grid grouped by Hub/Project.
- **Full TUI & Terminal Support**:
  - Complete mouse reporting (`?1000h`, `?1002h`, `?1003h`, `?1005h`, `?1006h` SGR/UTF-8/Normal press, drag, motion, wheel, modifiers), `Option+Click` prompt cursor positioning, and `?1004h` focus reporting for TUIs like `claude`, `agy`, `vim`, and `tmux`.
  - Clickable URLs, OSC 8 hyperlinks, and local `file://` / existing file paths (`Cmd+Click` / `Ctrl+Click`).
  - 15+ built-in color palettes, find bar with regex/case/whole-word options, and 46 UI translations (`po/*.po`).

---

## Building from Source

### Prerequisites (Fedora)

```bash
sudo dnf install -y \
  gcc gcc-c++ clang pkgconf-pkg-config rpm-build desktop-file-utils librsvg2-tools \
  libxkbcommon-devel libxkbcommon-x11-devel libxcb-devel wayland-devel \
  libX11-devel freetype-devel fontconfig-devel openssl-devel vulkan-loader-devel
```

Install Rust (`1.85+`, Edition 2024):

```bash
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
```

### Build & Package

```bash
git clone https://github.com/webjoaoneto/velocitty.git
cd velocitty

# Run unit & E2E tests
cargo test

# Run in release mode
cargo run --release

# Build Fedora .rpm + portable .tar.gz in dist/
./build_linux.sh --no-deb

# Build macOS Velocitty.app bundle (+ .dmg unless --no-dmg)
./build_mac.sh
```

---

## CLI Options

```text
velocitty [OPTIONS] [-- COMMAND...]
  -d, --working-directory DIR   Start in DIR
  -T, --title TITLE             Give the initial tab a custom title
  -e, --command COMMAND         Run COMMAND instead of the shell
      --new-window              Open a new window
      --tab                     Open in a tab
      --contexts-root DIR       Scan DIR as a Context Root for this session (repeatable)
      --context NAME_OR_ID      Focus and open the matching AI Context on startup
      --agent PROFILE           Initial agent profile (agy | claude | copilot | opencode)
```

---

## Keyboard Shortcuts

| Action | macOS | Linux / Windows |
| --- | --- | --- |
| New Tab | `Cmd+T` | `Ctrl+Shift+T` |
| New Window | `Cmd+N` | `Ctrl+Shift+N` |
| Close Pane / Tab | `Cmd+W` | `Ctrl+Shift+W` |
| Split Vertically / Horizontally | `Cmd+D` / `Cmd+Shift+D` | `Ctrl+Shift+D` / `Ctrl+Shift+E` |
| Focus Pane (Up/Down/Left/Right) | `Cmd+Alt+Arrows` | `Ctrl+Alt+Arrows` |
| Detach Tab to TTY Window | `Cmd+Alt+N` | `Ctrl+Alt+N` |
| Reattach Tab to Main Window | `Cmd+Alt+R` | `Ctrl+Alt+R` |
| Toggle AI Contexts Sidebar | `Cmd+B` | `Ctrl+Shift+B` |
| Focus Context & Skill Search | `Cmd+K` / `F5` | `Ctrl+Shift+K` / `F5` |
| Open Skill Launcher | `Cmd+Shift+S` / `F6` | `Ctrl+Shift+S` / `F6` |
| Hub-Grouped Tab Overview | `F4` | `F4` |
| Customize Tab | `F2` | `F2` |
| Saved Custom Tabs | `F3` | `F3` |
| Find | `Cmd+F` | `Ctrl+Shift+F` |
| Copy / Paste | `Cmd+C` / `Cmd+V` | `Ctrl+Shift+C` / `Ctrl+Shift+V` |
| Zoom In / Out / Reset | `Cmd++` / `Cmd+-` / `Cmd+0` | `Ctrl++` / `Ctrl+-` / `Ctrl+0` |
| Preferences | `Cmd+,` | `Ctrl+,` |
| Keyboard Shortcuts | `Cmd+/` | `Ctrl+Shift+?` |

---

## Documentation & Contributing

- [CHANGELOG.md](CHANGELOG.md) — release history and notable changes
- [CONTRIBUTING.md](CONTRIBUTING.md) — build prerequisites, checks, and PR guidelines
- [SECURITY.md](SECURITY.md) — supported versions and private vulnerability reporting
- [CODE_OF_CONDUCT.md](CODE_OF_CONDUCT.md) — community guidelines
- [CONTEXT.md](CONTEXT.md) — canonical domain terminology

---

## License

Licensed under **GPL-3.0-or-later** — see [LICENSE](LICENSE) and [LICENSES/](LICENSES/).
