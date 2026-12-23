# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Added

- **OpenCode support**: `opencode` joins the sidebar/skill launcher agents; a `velocitty-status` plugin (auto-installed in `~/.config/opencode/plugins/`) feeds tab activity, prompt titles, session resume (`--session`) and footer token stats. Velocitty launches it with `--standalone` so the plugin sees the tab.

## [2.2.0] - 2026-12-23

### Added

- **Agent Footer & Token Tracking**: Live one-line terminal footer showing active agent, status, model, context window usage (`ctx X / Y (Z%)`), and billed session tokens from Claude Code JSONL transcripts and Copilot CLI usage records, toggleable via *Show Agent Footer* preference (with `pt_BR` translations).
- **Sidebar SVG Context Pie & Agent Icons**: Replaced sidebar text status pills with crisp color-coded 8-step SVG context usage pie gauges and agent brand SVG icons (`claude`, `copilot`, `agy`, `opencode`).
- **Copy on Select** (#3): Automatically copy selected terminal text to clipboard (and primary selection on Linux/FreeBSD), configurable in Preferences (enabled by default).
- **BlackProfundo iTerm Palette** (#2): True-black (`#000000`) dark mode background and updated *BlackProfundo iTerm* naming.
- **Workspace AI Session Persistence & Default Agent Double-Click**: Persist workspace AI sessions across restarts, double-click an agent to set it as default, and fix root submission crash.
- **Crash Diagnostics**: Appends panic messages and `file:line` release backtraces (`debug = "line-tables-only"`) to `<state_dir>/panic.log`.
- **Open-Source Standards & Multi-Platform Release Pipeline**: Added macOS (Apple Silicon & Intel `.dmg`), Linux (`x86_64`/`aarch64` `.rpm`, `.tar.gz`, `amd64`/`arm64` `.deb`), Windows (`x86_64` `.zip`), SHA-256 checksums, SLSA build provenance attestations, `CHANGELOG.md`, `LICENSE`, `CONTRIBUTING.md`, `SECURITY.md`, `CODE_OF_CONDUCT.md`, Dependabot, and GitHub Issue/PR templates.

### Changed

- Refactored `src/window.rs` into dedicated submodules (`close_confirm`, `context_menus`, `overview`) and added module-level documentation across `src/`.

### Fixed

- Prevent panic in `extract_local_file_link` when hovering multibyte UTF-8 characters (e.g., box-drawing glyphs), with regression test.
- Bundle Geist fonts on Linux and replace glyph buttons with SVG icons (#1).
- Handle `Cmd+A`/`C`/`V` inside `TextInput` without leaking keystrokes to the underlying PTY.

## [2.1.0] - 2026-12-17

### Added

- AI Context Manager and Agent-Deck UI.
- Fedora RPM packaging and GitHub Actions workflow.
- Homebrew installation instructions in `README.md`.

### Fixed

- Match iTerm2 Option/Cmd word and line navigation keys.

## [2.0.0] - 2026-12-16

### Added

- Complete Rust + GPUI rewrite.
- IME input support in the terminal view.
- OSC color query responses and `COLORFGBG` export for theme detection.
- Linux and macOS packaging scripts and client-side decorations on Linux.
- Dynamic color palettes and preferences theme synchronization.

[Unreleased]: https://github.com/webjoaoneto/velocitty/compare/v2.2.0...HEAD
[2.2.0]: https://github.com/webjoaoneto/velocitty/compare/v2.1.0...v2.2.0
[2.1.0]: https://github.com/webjoaoneto/velocitty/compare/v2.0.0...v2.1.0
[2.0.0]: https://github.com/webjoaoneto/velocitty/releases/tag/v2.0.0
