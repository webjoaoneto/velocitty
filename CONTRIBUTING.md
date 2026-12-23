# Contributing to Velocitty

Thank you for your interest in contributing to **Velocitty**. This guide covers setup, local checks, commit conventions, and pull requests.

## Prerequisites

- **Rust 1.85+** (Edition `2024`). Note that dependencies in the current `Cargo.lock` may require a newer `rustc` via [`rustup`](https://rustup.rs/).

### Fedora

```bash
sudo dnf install -y \
  gcc gcc-c++ clang pkgconf-pkg-config rpm-build desktop-file-utils librsvg2-tools \
  curl git make libxkbcommon-devel libxkbcommon-x11-devel libxcb-devel wayland-devel \
  libX11-devel freetype-devel fontconfig-devel openssl-devel vulkan-loader-devel \
  procps-ng findutils
```

### Ubuntu / Debian

```bash
sudo apt-get update && sudo apt-get install -y \
  build-essential pkg-config librsvg2-bin desktop-file-utils \
  libxkbcommon-dev libxkbcommon-x11-dev libxcb1-dev libwayland-dev \
  libx11-dev libfreetype-dev libfontconfig-dev libssl-dev
```

### macOS

Install Xcode Command Line Tools (`xcode-select --install`) and the Rust stable toolchain via `rustup`. No extra system libraries are required.

## Local Development Checks

Before opening a pull request, run the test suite, linter, and formatter check:

```bash
# Run unit and integration tests
cargo test

# Lint all targets
cargo clippy --all-targets

# Verify formatting (use `cargo fmt` to apply)
cargo fmt --check
```

## Domain Terminology

Refer to [CONTEXT.md](CONTEXT.md) for canonical workspace, session, and skill terminology (e.g., **Context Root**, **AI Context**, **Hub**, **Sub-Repository**, **Context Session**, **Agent Profile**, **Skill**, **Launch Spec**, **Trigger Mode**). Keep code, comments, UI copy, and docs aligned with those terms.

## Commit Convention

Follow [Conventional Commits](https://www.conventionalcommits.org/):

- `feat:` — new user-facing features
- `fix:` — bug fixes
- `refactor:` — code restructuring without behavior changes
- `docs:` — documentation updates
- `ci:` — CI/CD workflow changes
- `chore:` — maintenance, dependencies, and tooling

Keep commits focused and atomic.

## Pull Request Checklist

- [ ] Code follows existing patterns and uses canonical terminology from [CONTEXT.md](CONTEXT.md).
- [ ] `cargo test` passes locally.
- [ ] `cargo clippy --all-targets` reports no new warnings or errors.
- [ ] `cargo fmt --check` passes.
- [ ] Relevant documentation (`README.md`, `CONTEXT.md`, etc.) is updated if behavior or options changed.
- [ ] Screenshots or short recordings are attached for UI changes.

## Code of Conduct

Participation in this project is governed by our [Code of Conduct](CODE_OF_CONDUCT.md).
