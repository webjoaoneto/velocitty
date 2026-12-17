#!/usr/bin/env bash
set -euo pipefail
umask 022

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
cd "$ROOT_DIR"

APP_NAME="Velocitty"
EXEC_NAME="velocitty"
MAINTAINER="João Neto <joao.gsneto@gmail.com>"
DIST_DIR="${ROOT_DIR}/dist"

BUILD_DEB=true
BUILD_RPM=true
BUILD_TAR=true
LOCAL_INSTALL=false
TARGET_TRIPLE=""

usage() {
	cat <<EOF
Usage: ./build_linux.sh [options]

Options:
  --target <triple>   Build for a specific Rust target triple
  --no-deb            Skip .deb package creation
  --no-rpm            Skip .rpm package creation
  --no-tar            Skip .tar.gz archive creation
  --install           Install into ~/.local (bin, desktop entry, icon)
  -h, --help          Show this help message
EOF
}

while [[ $# -gt 0 ]]; do
	case "$1" in
		--target)
			if [[ $# -lt 2 ]]; then
				echo "❌ Error: --target requires a Rust target triple" >&2
				exit 1
			fi
			TARGET_TRIPLE="$2"
			shift 2
			;;
		--no-deb)
			BUILD_DEB=false
			shift
			;;
		--no-rpm)
			BUILD_RPM=false
			shift
			;;
		--no-tar)
			BUILD_TAR=false
			shift
			;;
		--install)
			LOCAL_INSTALL=true
			shift
			;;
		-h|--help)
			usage
			exit 0
			;;
		*)
			echo "❌ Error: unknown option '$1'" >&2
			usage >&2
			exit 1
			;;
	esac
done

if [[ "$(uname -s)" != "Linux" ]]; then
	echo "❌ Error: build_linux.sh must be run on Linux" >&2
	exit 1
fi

read_version() {
	local v
	v="$(sed -n 's/^version = "\([^"]*\)"/\1/p' Cargo.toml | head -n 1)"
	if [[ -z "$v" ]]; then
		echo "❌ Error: failed to read package version from Cargo.toml" >&2
		exit 1
	fi
	echo "$v"
}

map_arch() {
	local raw="$1"
	case "$raw" in
		x86_64|amd64)
			ARCH="x86_64"
			DEB_ARCH="amd64"
			RPM_ARCH="x86_64"
			;;
		aarch64|arm64)
			ARCH="aarch64"
			DEB_ARCH="arm64"
			RPM_ARCH="aarch64"
			;;
		armv7l|armhf)
			ARCH="armv7"
			DEB_ARCH="armhf"
			RPM_ARCH="armv7hl"
			;;
		*)
			ARCH="$raw"
			DEB_ARCH="$raw"
			RPM_ARCH="$raw"
			;;
	esac
}

rasterize_svg() {
	local svg_path="$1"
	local out_path="$2"
	local size="$3"

	if command -v rsvg-convert >/dev/null 2>&1; then
		rsvg-convert -w "$size" -h "$size" "$svg_path" -o "$out_path"
		return 0
	fi

	if command -v resvg >/dev/null 2>&1; then
		resvg -w "$size" -h "$size" "$svg_path" "$out_path"
		return 0
	fi

	return 1
}

write_desktop_entry() {
	local dst="$1"
	cat > "$dst" <<'EOF'
[Desktop Entry]
Name=Velocitty
Comment=GPU-accelerated terminal & AI Context Manager in Rust & GPUI
Exec=velocitty
Icon=velocitty
Terminal=false
Type=Application
Categories=System;TerminalEmulator;
Keywords=terminal;shell;prompt;command;pty;ai;agent;
StartupWMClass=velocitty
EOF
	if command -v desktop-file-validate >/dev/null 2>&1; then
		desktop-file-validate "$dst"
	fi
}

VERSION="$(read_version)"

TARGET_BASE="${CARGO_TARGET_DIR:-target}"

if [[ -n "$TARGET_TRIPLE" ]]; then
	echo "🦀 Compiling Rust release binary for ${TARGET_TRIPLE}..."
	cargo build --release --target "$TARGET_TRIPLE"
	BIN_SRC="${TARGET_BASE}/${TARGET_TRIPLE}/release/${EXEC_NAME}"
	map_arch "${TARGET_TRIPLE%%-*}"
else
	echo "🦀 Compiling Rust release binary..."
	cargo build --release
	BIN_SRC="${TARGET_BASE}/release/${EXEC_NAME}"
	map_arch "$(uname -m)"
fi

if [[ ! -f "$BIN_SRC" ]]; then
	echo "❌ Error: compiled binary not found at $BIN_SRC" >&2
	exit 1
fi

BUNDLE_NAME="${APP_NAME}-${VERSION}-linux-${ARCH}"
BUNDLE_DIR="${DIST_DIR}/${BUNDLE_NAME}"
mkdir -p "$DIST_DIR"
rm -rf "$BUNDLE_DIR"
mkdir -p \
	"${BUNDLE_DIR}/bin" \
	"${BUNDLE_DIR}/share/applications" \
	"${BUNDLE_DIR}/share/icons/hicolor/scalable/apps"

echo "🐧 Staging Linux package: ${BUNDLE_NAME} (v${VERSION})"
cp "$BIN_SRC" "${BUNDLE_DIR}/bin/${EXEC_NAME}"
chmod 755 "${BUNDLE_DIR}/bin/${EXEC_NAME}"

if command -v strip >/dev/null 2>&1 && [[ -z "$TARGET_TRIPLE" ]]; then
	strip --strip-unneeded "${BUNDLE_DIR}/bin/${EXEC_NAME}" 2>/dev/null || true
fi

write_desktop_entry "${BUNDLE_DIR}/share/applications/${EXEC_NAME}.desktop"

if [[ -f "data/velocitty.svg" ]]; then
	cp "data/velocitty.svg" "${BUNDLE_DIR}/share/icons/hicolor/scalable/apps/${EXEC_NAME}.svg"
	for size in 128 256; do
		icon_dir="${BUNDLE_DIR}/share/icons/hicolor/${size}x${size}/apps"
		mkdir -p "$icon_dir"
		if ! rasterize_svg "data/velocitty.svg" "${icon_dir}/${EXEC_NAME}.png" "$size"; then
			rmdir "$icon_dir" 2>/dev/null || true
			rmdir "$(dirname "$icon_dir")" 2>/dev/null || true
		fi
	done
fi

if [[ -f "LICENSES/GPL-3.0-or-later.txt" ]]; then
	cp "LICENSES/GPL-3.0-or-later.txt" "${BUNDLE_DIR}/LICENSE"
fi

FONT_LICENSES=(OFL-1.1-Geist.txt OFL-1.1-GeistMono-NerdFont.txt NerdFonts-glyphs.txt)
for license in "${FONT_LICENSES[@]}"; do
	install -Dm644 "LICENSES/${license}" "${BUNDLE_DIR}/share/doc/${EXEC_NAME}/${license}"
done

cat > "${BUNDLE_DIR}/install.sh" <<'EOF'
#!/usr/bin/env bash
set -euo pipefail
umask 022

PREFIX="${PREFIX:-$HOME/.local}"
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"

install -Dm755 "${SCRIPT_DIR}/bin/velocitty" "${PREFIX}/bin/velocitty"
install -Dm644 "${SCRIPT_DIR}/share/applications/velocitty.desktop" "${PREFIX}/share/applications/velocitty.desktop"
install -Dm644 "${SCRIPT_DIR}/share/icons/hicolor/scalable/apps/velocitty.svg" "${PREFIX}/share/icons/hicolor/scalable/apps/velocitty.svg"

for license in "${SCRIPT_DIR}"/share/doc/velocitty/*.txt; do
	install -Dm644 "$license" "${PREFIX}/share/doc/velocitty/${license##*/}"
done

for size in 128 256; do
	png="${SCRIPT_DIR}/share/icons/hicolor/${size}x${size}/apps/velocitty.png"
	if [[ -f "$png" ]]; then
		install -Dm644 "$png" "${PREFIX}/share/icons/hicolor/${size}x${size}/apps/velocitty.png"
	fi
done

if command -v update-desktop-database >/dev/null 2>&1; then
	update-desktop-database "${PREFIX}/share/applications" >/dev/null 2>&1 || true
fi
if command -v gtk-update-icon-cache >/dev/null 2>&1; then
	gtk-update-icon-cache -f -t "${PREFIX}/share/icons/hicolor" >/dev/null 2>&1 || true
fi

echo "✅ Installed Velocitty to ${PREFIX}"
EOF
chmod 755 "${BUNDLE_DIR}/install.sh"

cat > "${BUNDLE_DIR}/uninstall.sh" <<'EOF'
#!/usr/bin/env bash
set -euo pipefail
umask 022

PREFIX="${PREFIX:-$HOME/.local}"

rm -f "${PREFIX}/bin/velocitty"
rm -f "${PREFIX}/share/applications/velocitty.desktop"
rm -f "${PREFIX}/share/icons/hicolor/scalable/apps/velocitty.svg"
rm -f "${PREFIX}/share/icons/hicolor/128x128/apps/velocitty.png"
rm -f "${PREFIX}/share/icons/hicolor/256x256/apps/velocitty.png"
rm -rf "${PREFIX}/share/doc/velocitty"

if command -v update-desktop-database >/dev/null 2>&1; then
	update-desktop-database "${PREFIX}/share/applications" >/dev/null 2>&1 || true
fi

echo "✅ Uninstalled Velocitty from ${PREFIX}"
EOF
chmod 755 "${BUNDLE_DIR}/uninstall.sh"

echo "✅ Successfully staged: dist/${BUNDLE_NAME}"

if [[ "$BUILD_TAR" == true ]]; then
	TAR_NAME="${BUNDLE_NAME}.tar.gz"
	STABLE_TAR_NAME="velocitty-linux-${ARCH}.tar.gz"
	rm -f "${DIST_DIR}/${TAR_NAME}" "${DIST_DIR}/${STABLE_TAR_NAME}"
	echo "📦 Creating tarball: dist/${TAR_NAME}"
	tar -C "$DIST_DIR" -czf "${DIST_DIR}/${TAR_NAME}" "$BUNDLE_NAME"
	cp -f "${DIST_DIR}/${TAR_NAME}" "${DIST_DIR}/${STABLE_TAR_NAME}"
	echo "✅ Successfully packaged: dist/${TAR_NAME} and dist/${STABLE_TAR_NAME}"
fi

if [[ "$BUILD_RPM" == true ]]; then
	if command -v rpmbuild >/dev/null 2>&1; then
		RPM_TOPDIR="$(mktemp -d)"
		RPM_SRC_ROOT="${RPM_TOPDIR}/SOURCES/${EXEC_NAME}-${VERSION}"
		mkdir -p \
			"${RPM_TOPDIR}/BUILD" \
			"${RPM_TOPDIR}/BUILDROOT" \
			"${RPM_TOPDIR}/RPMS" \
			"${RPM_TOPDIR}/SOURCES" \
			"${RPM_TOPDIR}/SPECS" \
			"${RPM_TOPDIR}/SRPMS" \
			"$RPM_SRC_ROOT"

		cp -a "${BUNDLE_DIR}/bin" "${RPM_SRC_ROOT}/"
		cp -a "${BUNDLE_DIR}/share" "${RPM_SRC_ROOT}/"
		if [[ -f "${BUNDLE_DIR}/LICENSE" ]]; then
			cp -a "${BUNDLE_DIR}/LICENSE" "${RPM_SRC_ROOT}/LICENSE"
		fi
		tar -C "${RPM_TOPDIR}/SOURCES" -czf "${RPM_TOPDIR}/SOURCES/${EXEC_NAME}-${VERSION}.tar.gz" "${EXEC_NAME}-${VERSION}"

		SPEC_FILE="${RPM_TOPDIR}/SPECS/${EXEC_NAME}.spec"
		cat > "$SPEC_FILE" <<EOF
%global debug_package %{nil}

Name:           ${EXEC_NAME}
Version:        ${VERSION}
Release:        1%{?dist}
Summary:        GPU-accelerated terminal emulator and AI Context Manager in Rust & GPUI
License:        GPL-3.0-or-later
URL:            https://github.com/webjoaoneto/velocitty
Source0:        %{name}-%{version}.tar.gz

Requires:       libxkbcommon
Requires:       libxkbcommon-x11
Requires:       libxcb
Requires:       libwayland-client
Requires:       freetype
Requires:       fontconfig
Requires:       openssl-libs
Requires:       vulkan-loader
Recommends:     mesa-vulkan-drivers

%description
Velocitty is a GPU-accelerated terminal emulator and AI Context / Agent Session
Manager built in Rust using GPUI, alacritty_terminal, and portable-pty.

%prep
%setup -q

%build
# Prebuilt release binary staged by build_linux.sh

%install
rm -rf %{buildroot}
install -Dm755 bin/velocitty %{buildroot}%{_bindir}/velocitty
install -Dm644 share/applications/velocitty.desktop %{buildroot}%{_datadir}/applications/velocitty.desktop
install -Dm644 share/icons/hicolor/scalable/apps/velocitty.svg %{buildroot}%{_datadir}/icons/hicolor/scalable/apps/velocitty.svg
rm -f files.list
echo "%{_bindir}/velocitty" >> files.list
echo "%{_datadir}/applications/velocitty.desktop" >> files.list
echo "%{_datadir}/icons/hicolor/scalable/apps/velocitty.svg" >> files.list
for size in 128 256; do
  if [ -f "share/icons/hicolor/\${size}x\${size}/apps/velocitty.png" ]; then
    install -Dm644 "share/icons/hicolor/\${size}x\${size}/apps/velocitty.png" "%{buildroot}%{_datadir}/icons/hicolor/\${size}x\${size}/apps/velocitty.png"
    echo "%{_datadir}/icons/hicolor/\${size}x\${size}/apps/velocitty.png" >> files.list
  fi
done

%post
update-desktop-database %{_datadir}/applications >/dev/null 2>&1 || :
gtk-update-icon-cache -f -t %{_datadir}/icons/hicolor >/dev/null 2>&1 || :

%postun
update-desktop-database %{_datadir}/applications >/dev/null 2>&1 || :
gtk-update-icon-cache -f -t %{_datadir}/icons/hicolor >/dev/null 2>&1 || :

%files -f files.list
%license LICENSE
%license share/doc/velocitty/*.txt
EOF

		echo "📦 Creating RPM package for ${RPM_ARCH}..."
		rpmbuild -bb --define "_topdir ${RPM_TOPDIR}" --target "${RPM_ARCH}" "$SPEC_FILE" >/dev/null
		BUILT_RPM="$(find "${RPM_TOPDIR}/RPMS" -name '*.rpm' -type f | head -n 1)"
		if [[ -z "$BUILT_RPM" ]]; then
			echo "❌ Error: rpmbuild did not produce an .rpm file" >&2
			rm -rf "$RPM_TOPDIR"
			exit 1
		fi
		RPM_VERSIONED="${EXEC_NAME}-${VERSION}-1.${RPM_ARCH}.rpm"
		RPM_STABLE="${EXEC_NAME}-${RPM_ARCH}.rpm"
		cp -f "$BUILT_RPM" "${DIST_DIR}/${RPM_VERSIONED}"
		cp -f "$BUILT_RPM" "${DIST_DIR}/${RPM_STABLE}"
		rm -rf "$RPM_TOPDIR"
		echo "✅ Successfully packaged: dist/${RPM_VERSIONED} and dist/${RPM_STABLE}"
	else
		echo "⚠️  Warning: rpmbuild not found, skipping .rpm package"
	fi
fi

if [[ "$BUILD_DEB" == true ]]; then
	if command -v dpkg-deb >/dev/null 2>&1; then
		DEB_NAME="${EXEC_NAME}_${VERSION}_${DEB_ARCH}.deb"
		DEB_STAGING="$(mktemp -d)"
		trap 'rm -rf "$DEB_STAGING"' EXIT

		mkdir -p "${DEB_STAGING}/DEBIAN" "${DEB_STAGING}/usr"
		chmod 0755 "$DEB_STAGING" "${DEB_STAGING}/DEBIAN" "${DEB_STAGING}/usr"
		cp -a "${BUNDLE_DIR}/bin" "${DEB_STAGING}/usr/"
		cp -a "${BUNDLE_DIR}/share" "${DEB_STAGING}/usr/"

		INSTALLED_KB="$(du -sk "${DEB_STAGING}/usr" | awk '{print $1}')"
		cat > "${DEB_STAGING}/DEBIAN/control" <<EOF
Package: ${EXEC_NAME}
Version: ${VERSION}
Section: utils
Priority: optional
Architecture: ${DEB_ARCH}
Installed-Size: ${INSTALLED_KB}
Maintainer: ${MAINTAINER}
Depends: libc6, libgcc-s1, libxcb1, libxkbcommon0, libxkbcommon-x11-0
Recommends: libwayland-client0, libvulkan1
Provides: x-terminal-emulator
Description: Fast, intuitive terminal emulator in Rust & GPUI
 Inspired by Linux Mint's Velocitty, rewritten from scratch in Rust
 using GPUI, alacritty_terminal, and portable-pty.
EOF

		chmod 0644 "${DEB_STAGING}/DEBIAN/control"

		echo "📦 Creating Debian package: dist/${DEB_NAME}"
		dpkg-deb --build --root-owner-group "$DEB_STAGING" "${DIST_DIR}/${DEB_NAME}" >/dev/null
		echo "✅ Successfully packaged: dist/${DEB_NAME}"
	else
		echo "⚠️  Warning: dpkg-deb not found, skipping .deb package"
	fi
fi

if [[ "$LOCAL_INSTALL" == true ]]; then
	PREFIX="${HOME}/.local" "${BUNDLE_DIR}/install.sh"
fi
