#!/usr/bin/env bash
#
# Build Mango without Nix.
#
# Usage:
#   ./build.sh                 # build into ./build
#   ./build.sh --prefix /usr   # set the install prefix
#   ./build.sh --install       # build and install (may need sudo)
#   ./build.sh --clean         # wipe the build directory first
#
# Every dependency is resolved through pkg-config, so any distro that ships
# the development packages can build this compositor.
set -euo pipefail

# Work relative to the repository, no matter where the script is called from.
SCRIPT_DIR="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
cd "$SCRIPT_DIR"

PREFIX="/usr/local"
BUILD_DIR="build"
DO_INSTALL=0

while [ $# -gt 0 ]; do
	case "$1" in
	--prefix)
		PREFIX="${2:?--prefix needs a path}"
		shift 2
		;;
	--build-dir)
		BUILD_DIR="${2:?--build-dir needs a path}"
		shift 2
		;;
	--install)
		DO_INSTALL=1
		shift
		;;
	--clean)
		rm -rf "$BUILD_DIR"
		shift
		;;
	-h | --help)
		sed -n '2,12p' "$0"
		exit 0
		;;
	*)
		echo "Unknown option: $1" >&2
		exit 1
		;;
	esac
done

die() { echo "error: $*" >&2; exit 1; }

command -v meson >/dev/null || die "meson not found (Arch: meson, Fedora: meson, Debian/Ubuntu: meson, Void: meson)"
command -v ninja >/dev/null || die "ninja not found (Arch: ninja, Fedora: ninja-build, Debian/Ubuntu: ninja-build, Void: ninja)"
command -v pkg-config >/dev/null || die "pkg-config not found"

missing=()
check() {
	pkg-config --exists "$1" || missing+=("$2")
}

check wayland-server "wayland (wayland-devel / libwayland-dev)"
check wayland-client "wayland (wayland-devel / libwayland-dev)"
check xkbcommon "libxkbcommon"
check libinput "libinput"
check libdrm "libdrm"
check pixman-1 "pixman"
check libpcre2-8 "pcre2"
check libcjson "cjson"
check pangocairo "pango + cairo"
check glesv2 "mesa (libgles2)"
check wlroots-0.20 "wlroots 0.20"
check scenefx-0.5 "scenefx 0.5"

if [ ${#missing[@]} -gt 0 ]; then
	echo "Missing build dependencies:" >&2
	for m in "${missing[@]}"; do echo "  - $m" >&2; done
	echo >&2
	echo "wlroots 0.20 and scenefx 0.5 often are not packaged yet; build them" >&2
	echo "from source first (see docs/installation.md)." >&2
	exit 1
fi

if [ ! -f "$BUILD_DIR/build.ninja" ]; then
	meson setup "$BUILD_DIR" --prefix "$PREFIX" --buildtype release
else
	meson configure "$BUILD_DIR" --prefix "$PREFIX"
fi

ninja -C "$BUILD_DIR"

if [ "$DO_INSTALL" -eq 1 ]; then
	ninja -C "$BUILD_DIR" install
fi
