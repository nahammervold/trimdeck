#!/usr/bin/env bash
set -euo pipefail

# Idempotent developer setup script for Trimdeck.
# Checks required tools, runtimes, and platform dependencies without modifying
# global system state, then fetches locked Cargo dependencies.
#
# Usage:
#   ./scripts/setup.sh

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
PROJECT_DIR="$(cd "$SCRIPT_DIR/.." && pwd)"

MISSING_REQUIRED=0
OS_NAME="$(uname -s)"

check_cmd() {
    local cmd="$1"
    local hint="$2"
    if command -v "$cmd" >/dev/null 2>&1; then
        echo "[ok] $cmd ($(command -v "$cmd"))"
    else
        echo "[missing] $cmd — $hint" >&2
        MISSING_REQUIRED=1
    fi
}

echo "==> Checking core tools..."
check_cmd "git" "Install git via your OS package manager or https://git-scm.com/downloads"
check_cmd "cargo" "Install Rust via rustup: curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh"
check_cmd "rustc" "Install Rust via rustup: curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh"

if command -v rustup >/dev/null 2>&1; then
    echo "==> Checking rustup components..."
    INSTALLED_COMPONENTS="$(rustup component list --installed)"
    for comp in rustfmt clippy; do
        if printf '%s\n' "$INSTALLED_COMPONENTS" | grep -q "^${comp}"; then
            echo "[ok] rustup component: $comp"
        else
            echo "[missing] rustup component: $comp — run: rustup component add $comp" >&2
            MISSING_REQUIRED=1
        fi
    done
fi

echo "==> Checking platform dependencies ($OS_NAME)..."
if [[ "$OS_NAME" == "Darwin" ]]; then
    if xcode-select -p >/dev/null 2>&1; then
        echo "[ok] Xcode Command Line Tools"
    else
        echo "[missing] Xcode Command Line Tools — run: xcode-select --install" >&2
        MISSING_REQUIRED=1
    fi
    for tool in sips iconutil; do
        if command -v "$tool" >/dev/null 2>&1; then
            echo "[ok] $tool"
        else
            echo "[warn] $tool not found (required only for ./scripts/bundle-macos.sh)"
        fi
    done
elif [[ "$OS_NAME" == "Linux" ]]; then
    if command -v dnf >/dev/null 2>&1; then
        FEDORA_PKGS=(
            gcc
            gcc-c++
            pkg-config
            cmake
            wayland-devel
            libxkbcommon-devel
            libxkbcommon-x11-devel
            libX11-devel
            libxcb-devel
            fontconfig-devel
            freetype-devel
            vulkan-loader-devel
            dbus-devel
            openssl-devel
            xdg-utils
        )
        MISSING_PKGS=()
        for pkg in "${FEDORA_PKGS[@]}"; do
            if ! rpm -q "$pkg" >/dev/null 2>&1; then
                MISSING_PKGS+=("$pkg")
            fi
        done
        if [[ ${#MISSING_PKGS[@]} -gt 0 ]]; then
            echo "[missing] Fedora packages: ${MISSING_PKGS[*]}" >&2
            echo "          Install with: sudo dnf install -y ${MISSING_PKGS[*]}" >&2
            echo "          (or run ./scripts/install-linux.sh to install, build, and add the desktop launcher)" >&2
            MISSING_REQUIRED=1
        else
            echo "[ok] All Fedora build dependencies are installed"
        fi
    elif command -v apt-get >/dev/null 2>&1; then
        echo "[info] Debian/Ubuntu detected. Ensure GPUI dev libraries are installed:"
        echo "       sudo apt-get install -y build-essential pkg-config cmake libwayland-dev libxkbcommon-dev libxkbcommon-x11-dev libx11-dev libxcb1-dev libfontconfig1-dev libfreetype-dev libvulkan-dev libdbus-1-dev libssl-dev xdg-utils"
    elif command -v pacman >/dev/null 2>&1; then
        echo "[info] Arch Linux detected. Ensure GPUI dev libraries are installed:"
        echo "       sudo pacman -S --needed base-devel pkgconf cmake wayland libxkbcommon libxkbcommon-x11 libx11 libxcb fontconfig freetype2 vulkan-icd-loader dbus openssl xdg-utils"
    else
        echo "[info] Unknown Linux package manager. Ensure C/C++, pkg-config, Wayland/X11, libxkbcommon, fontconfig, freetype, Vulkan, D-Bus, and OpenSSL dev headers are installed."
    fi
fi

if [[ "$MISSING_REQUIRED" -ne 0 ]]; then
    echo "" >&2
    echo "Setup incomplete: install the missing prerequisites above and re-run ./scripts/setup.sh." >&2
    exit 1
fi

cd "$PROJECT_DIR"
HOST_TARGET="$(rustc -vV | awk '/^host:/ { print $2 }')"
echo "==> Fetching locked Cargo dependencies ($HOST_TARGET)..."
cargo fetch --locked --target "$HOST_TARGET"

echo ""
echo "Setup complete. Next steps:"
echo "  ./scripts/test.sh         # Run shell syntax checks, fmt check, clippy, and unit tests"
echo "  cargo run                 # Launch Trimdeck in development mode"
if [[ "$OS_NAME" == "Darwin" ]]; then
    echo "  ./scripts/bundle-macos.sh # Build Trimdeck.app bundle"
elif [[ "$OS_NAME" == "Linux" ]]; then
    echo "  ./scripts/install-linux.sh # Build release and install binary + .desktop launcher"
fi
