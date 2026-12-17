#!/usr/bin/env bash
set -euo pipefail

REPO="webjoaoneto/velocitty"
VERSION="latest"
FORCE_TAR=false

usage() {
	cat <<'EOF'
Install Velocitty on Linux (Fedora RPM via dnf, or portable ~/.local tarball).

Usage:
  install-linux.sh [options]

Options:
  --tar              Install portable .tar.gz into ~/.local (no sudo required)
  --version <tag>    Install a specific release tag (default: latest)
  -h, --help         Show this help message
EOF
}

while [[ $# -gt 0 ]]; do
	case "$1" in
		--tar)
			FORCE_TAR=true
			shift
			;;
		--version)
			if [[ $# -lt 2 ]]; then
				echo "Error: --version requires a tag (e.g. v2.1.0)" >&2
				exit 1
			fi
			VERSION="$2"
			shift 2
			;;
		-h|--help)
			usage
			exit 0
			;;
		*)
			echo "Error: unknown option '$1'" >&2
			usage >&2
			exit 1
			;;
	esac
done

case "$(uname -m)" in
	x86_64|amd64)
		ARCH="x86_64"
		;;
	aarch64|arm64)
		ARCH="aarch64"
		;;
	*)
		echo "Unsupported Linux architecture: $(uname -m)" >&2
		exit 1
		;;
esac

if [[ "$VERSION" == "latest" ]]; then
	BASE_URL="https://github.com/${REPO}/releases/latest/download"
else
	BASE_URL="https://github.com/${REPO}/releases/download/${VERSION}"
fi

if [[ "$FORCE_TAR" == false ]] && command -v dnf >/dev/null 2>&1; then
	RPM_URL="${BASE_URL}/velocitty-${ARCH}.rpm"
	echo "Installing Velocitty RPM for ${ARCH} from ${RPM_URL}..."
	if [[ "$(id -u)" -eq 0 ]]; then
		dnf install -y "$RPM_URL"
	else
		sudo dnf install -y "$RPM_URL"
	fi
	echo "Velocitty installed. Launch 'velocitty' or find it in your app launcher."
	exit 0
fi

TAR_URL="${BASE_URL}/velocitty-linux-${ARCH}.tar.gz"
TMP_DIR="$(mktemp -d)"
trap 'rm -rf "$TMP_DIR"' EXIT

echo "Downloading ${TAR_URL}..."
curl -fsSL "$TAR_URL" -o "${TMP_DIR}/velocitty.tar.gz"
tar -xzf "${TMP_DIR}/velocitty.tar.gz" -C "$TMP_DIR"
INSTALL_SCRIPT="$(find "$TMP_DIR" -maxdepth 2 -name install.sh | head -n 1)"
if [[ -z "$INSTALL_SCRIPT" ]]; then
	echo "Error: install.sh not found in tarball" >&2
	exit 1
fi
bash "$INSTALL_SCRIPT"
echo "Make sure ${PREFIX:-$HOME/.local}/bin is in your PATH."
