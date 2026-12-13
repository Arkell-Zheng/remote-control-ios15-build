#!/usr/bin/env bash
# Package a trusted, native Linux build. This does not publish or sign updates.
set -euo pipefail
export LC_ALL=C

if [[ $# != 5 ]]; then
    echo 'usage: package-linux.sh BINARY headless|desktop amd64|arm64 VERSION OUT_DIR' >&2
    exit 2
fi
bin=$(realpath -- "$1")
kind=$2 arch=$3 version=$4 out=$5
[[ -f "$bin" && -x "$bin" ]] || { echo 'Executable required' >&2; exit 1; }
[[ "$version" =~ ^[0-9][0-9a-zA-Z.+~-]*$ ]] && dpkg --validate-version "$version" || { echo 'Invalid package version' >&2; exit 1; }
case "$arch" in
    amd64) machine='Advanced Micro Devices X86-64' ;;
    arm64) machine='AArch64' ;;
    *) echo 'Architecture must be amd64 or arm64' >&2; exit 1 ;;
esac
header=$(readelf -h -- "$bin")
grep -Eq '^ *Class: *ELF64$' <<<"$header" &&
grep -Eq '^ *Data: .*little endian$' <<<"$header" &&
grep -Eq '^ *Machine: *'"$machine"'$' <<<"$header" ||
    { echo 'ELF does not match requested Linux architecture' >&2; exit 1; }
readelf -l -- "$bin" | grep -E 'Requesting program interpreter: .*ld-linux' >/dev/null ||
    { echo 'Expected a Linux glibc executable' >&2; exit 1; }
if readelf -S -W -- "$bin" | grep -Eq '[[:space:]](\.symtab|\.debug_info)[[:space:]]'; then
    echo 'Expected a stripped release executable (found .symtab or .debug_info)' >&2; exit 1
fi
[[ $(dpkg --print-architecture) == "$arch" ]] ||
    { echo 'Run native packaging for the requested architecture' >&2; exit 1; }
[[ $("$bin" --version) == "remote-control $version" ]] ||
    { echo 'Binary version differs from package version' >&2; exit 1; }

needed=$(readelf -d -- "$bin")
help=$("$bin" --help)
glibc=$(readelf -V -- "$bin" | grep -oE 'GLIBC_[0-9]+(\.[0-9]+)+' | sed 's/^GLIBC_//' | sort -Vu | tail -n 1)
[[ -n "$glibc" ]] || { echo 'Could not determine glibc ABI' >&2; exit 1; }
depends="libc6 (>= $glibc)"
if grep -Fq '[libgcc_s.so.1]' <<<"$needed"; then depends+=', libgcc-s1'; fi
case "$kind" in
    headless)
        if grep -Eq '(^[[:space:]]+(lobby|view)[[:space:]]|\[lib(avcodec|avutil|swscale|pipewire|pulse|asound|X11|wayland|vulkan|EGL))' <<<"$help"$'\n'"$needed"; then
            echo 'Desktop binary cannot be packed as headless' >&2; exit 1
        fi
        other=desktop
        ;;
    desktop)
        grep -Eq '^[[:space:]]+lobby[[:space:]]' <<<"$help" &&
        grep -Eq '^[[:space:]]+view[[:space:]]' <<<"$help" ||
            { echo 'Expected the Linux desktop command set' >&2; exit 1; }
        for lib in libavcodec.so.60 libavutil.so.58 libswscale.so.7 libpipewire-0.3.so.0; do
            grep -Fq "[$lib]" <<<"$needed" || { echo "Missing expected desktop ABI: $lib" >&2; exit 1; }
        done
        depends+=', libavcodec60, libavutil58, libswscale7, libpipewire-0.3-0t64, libpulse0, libxkbcommon0, libxkbcommon-x11-0, libxcb-xkb1, libx11-6, libwayland-client0, libegl1, libvulkan1'
        if grep -Fq '[libasound.so.2]' <<<"$needed"; then depends+=', libasound2t64'; fi
        other=headless
        ;;
    *) echo 'Package type must be headless or desktop' >&2; exit 1 ;;
esac

repo=$(cd "$(dirname "$0")/../.." && pwd)
pkg=remote-control-$kind
name="${pkg}_${version}_${arch}"
mkdir -p -- "$out"
out=$(realpath -- "$out")
work=$(mktemp -d)
trap 'rm -rf -- "$work"' EXIT
root="$work/deb"
mkdir -p "$root/DEBIAN" "$root/usr/bin" "$root/usr/share/doc/$pkg" "$work/$name"
install -m 0755 "$bin" "$root/usr/bin/remote-control"
install -m 0755 "$bin" "$work/$name/remote-control"
install -m 0644 "$repo/LICENSE" "$root/usr/share/doc/$pkg/copyright"
install -m 0644 "$repo/LICENSE" "$work/$name/LICENSE"
printf 'Package: %s\nVersion: %s\nArchitecture: %s\nMaintainer: Remote Control project\nDepends: %s\nConflicts: remote-control-%s\nDescription: Remote Control Linux (%s)\n' \
    "$pkg" "$version" "$arch" "$depends" "$other" "$kind" > "$root/DEBIAN/control"
if [[ "$kind" == desktop ]]; then
    printf ' .\n Uses the Ubuntu 24.04 GPL-enabled system FFmpeg shared libraries.\nRecommends: xdg-desktop-portal, zenity, mesa-vulkan-drivers\n' >> "$root/DEBIAN/control"
    {
        printf 'Remote Control: AGPL-3.0-only (complete license below).\n\n'
        printf '%s\n' 'This package uses the Ubuntu 24.04 system FFmpeg shared libraries.' \
            'The validated Noble build is GPL-2.0-or-later (configured with --enable-gpl);' \
            'the FFmpeg libraries are distribution dependencies and are not bundled.' \
            'See the FFmpeg packages in /usr/share/doc/ for their notices and source information.'
        printf '\n'
        cat "$repo/LICENSE"
    } > "$root/usr/share/doc/$pkg/copyright"
    mkdir -p "$root/usr/share/applications"
    cat > "$root/usr/share/applications/remote-control.desktop" <<'DESKTOP'
[Desktop Entry]
Type=Application
Name=Remote Control
Comment=Open the remote desktop lobby
Exec=remote-control lobby
Icon=network-server
Terminal=false
Categories=Network;RemoteAccess;
DESKTOP
    install -m 0644 "$root/usr/share/applications/remote-control.desktop" "$work/$name/remote-control.desktop"
fi

export SOURCE_DATE_EPOCH=${SOURCE_DATE_EPOCH:-0}
dpkg-deb --root-owner-group --build "$root" "$out/$name.deb"
tar --sort=name --mtime="@$SOURCE_DATE_EPOCH" --owner=0 --group=0 --numeric-owner -C "$work" -cf - "$name" | gzip -n > "$out/$name.tar.gz"
[[ $(dpkg-deb -f "$out/$name.deb" Architecture) == "$arch" ]]
[[ $(dpkg-deb -f "$out/$name.deb" Package) == "$pkg" ]]
