#!/usr/bin/env bash
# SPDX-License-Identifier: MIT
# The Nintendo Switch program: a homebrew .nro with room for the game's translated code, which the converter
# page writes into it.
#
#   tools/build-switch.sh OUT.nro [CARGO_PROFILE]
#   tools/build-switch.sh check                     # cargo check for the Switch only
#
# Runs inside devkitPro's devkita64 image (devkitA64, libnx, switch-mesa, elf2nro, nacptool), with
# curl and a network:
#   - rustup (installed into CARGO_HOME if missing) and the nightly of switch/rust-toolchain.toml;
#   - Rust's std built for switch/aarch64-nintendo-horizon.json (-Zbuild-std), from a copy
#     of its source whose libc is patched for aarch64 Horizon (switch/libc-horizon-aarch64.patch;
#     the same libc for the workspace's crates);
#   - the program as a static library (wgpu on OpenGL ES, rc_platform::horizon), linked by
#     devkitA64's gcc with Mesa's EGL and GLES, libnx and newlib; elf2nro makes the .nro.
# No C of ours, no SDL: libnx, newlib and Mesa are the Switch's system libraries.
set -euo pipefail
cd "$(git rev-parse --show-toplevel 2>/dev/null || dirname "$(dirname "$(realpath "$0")")")"
root=$PWD
out=${1:?output .nro, or check}
profile=${2:-web}
: "${DEVKITPRO:?run inside the devkitpro/devkita64 image (docs/DEVELOPMENT.md, Nintendo Switch)}"
export PATH=$DEVKITPRO/devkitA64/bin:$DEVKITPRO/tools/bin:$PATH
export CARGO_HOME=${CARGO_HOME:-$HOME/.cargo}
export PATH=$CARGO_HOME/bin:$PATH
target=${CARGO_TARGET_DIR:-$root/target}
work=$target/switch-parts
mkdir -p "$work"

# Rust: the pinned nightly (switch/rust-toolchain.toml, chosen by running cargo from switch/).
if ! command -v rustup > /dev/null; then
    curl -fsSL https://sh.rustup.rs | sh -s -- -y --profile minimal --default-toolchain none \
        --no-modify-path > /dev/null
fi
cd "$root/switch"
rustup toolchain install "$(sed -n 's/^channel = "\(.*\)"/\1/p' rust-toolchain.toml)" \
    --profile minimal --component rust-src > /dev/null
sysroot=$(rustc --print sysroot)

# std's source with libc patched for aarch64 Horizon. Cargo builds std from the source it is
# pointed at (__CARGO_TESTS_ONLY_SRC_ROOT); [patch] in std's own workspace takes libc from here.
std=$work/std
lock=$sysroot/lib/rustlib/src/rust/library/Cargo.lock
libc_version=$(awk '/^name = "libc"$/ { getline; gsub(/[^0-9.]/, ""); print; exit }' "$lock")
libc_sum=$(awk '/^name = "libc"$/ { f = 1 } f && /^checksum/ { gsub(/[^0-9a-f]/, "", $3); print $3; exit }' "$lock")
stamp="$sysroot $libc_version $(sha256sum "$root/switch/libc-horizon-aarch64.patch" | cut -d' ' -f1)"
if [ "$(cat "$std/stamp" 2>/dev/null)" != "$stamp" ]; then
    rm -rf "$std"
    mkdir -p "$std"
    cp -r "$sysroot/lib/rustlib/src/rust/library" "$std/library"
    curl -fsSL -o "$std/libc.crate" "https://static.crates.io/crates/libc/libc-$libc_version.crate"
    echo "$libc_sum  $std/libc.crate" | sha256sum -c --quiet
    tar -xzf "$std/libc.crate" -C "$std"
    mv "$std/libc-$libc_version" "$std/libc"
    (cd "$std/libc" && patch -s -p1 < "$root/switch/libc-horizon-aarch64.patch")
    # The library workspace's [patch.crates-io] is its last table: libc joins it.
    awk '/^\[/ { t = $0 } END { exit t != "[patch.crates-io]" }' "$std/library/Cargo.toml"
    echo 'libc = { path = "../libc" }' >> "$std/library/Cargo.toml"
    echo "$stamp" > "$std/stamp"
fi

# wgpu and wgpu-core (the versions Cargo.lock pins) with their OpenGL ES backend on Horizon too
# (switch/wgpu-horizon.patch), from crates.io, checked by Cargo.lock's checksums.
crates=$work/crates
stamp="$(sha256sum "$root/Cargo.lock" "$root/switch/wgpu-horizon.patch" | cut -d' ' -f1 | tr '\n' ' ')"
if [ "$(cat "$crates/stamp" 2>/dev/null)" != "$stamp" ]; then
    rm -rf "$crates"
    mkdir -p "$crates"
    for name in wgpu wgpu-core; do
        version=$(awk -v n="$name" '$0 == "name = \"" n "\"" { getline; gsub(/[^0-9.]/, ""); print; exit }' "$root/Cargo.lock")
        sum=$(awk -v n="$name" '$0 == "name = \"" n "\"" { f = 1 } f && /^checksum/ { gsub(/[^0-9a-f]/, "", $3); print $3; exit }' "$root/Cargo.lock")
        curl -fsSL -o "$crates/$name.crate" "https://static.crates.io/crates/$name/$name-$version.crate"
        echo "$sum  $crates/$name.crate" | sha256sum -c --quiet
        tar -xzf "$crates/$name.crate" -C "$crates"
    done
    (cd "$crates" && patch -s -p1 < "$root/switch/wgpu-horizon.patch")
    echo "$stamp" > "$crates/stamp"
fi
wgpu_dir=$(ls -d "$crates"/wgpu-[0-9]*)
wgpu_core_dir=$(ls -d "$crates"/wgpu-core-[0-9]*)

# The game program as a static library (the shell without lifted code). The workspace's crates use libc too: the patched copy for them as
# well, through a lock file of its own, so the repository's Cargo.lock stays as it is.
machine=$root/switch/aarch64-nintendo-horizon.json
dir=$profile
[ "$profile" = dev ] && dir=debug
cp "$root/Cargo.lock" "$work/Cargo.lock"
# The getrandom crates (0.3, 0.4) know no Horizon: their random numbers come from libnx through
# rc_platform::horizon (`__getrandom_v03_custom`).
export RUSTFLAGS="${RUSTFLAGS:-} --cfg getrandom_backend=\"custom\""
cargo_switch() {
    __CARGO_TESTS_ONLY_SRC_ROOT=$std/library \
        cargo --config "patch.crates-io.libc.path=\"$std/libc\"" \
        --config "resolver.lockfile-path=\"$work/Cargo.lock\"" \
        --config "patch.crates-io.wgpu.path=\"$wgpu_dir\"" \
        --config "patch.crates-io.wgpu-core.path=\"$wgpu_core_dir\"" "$@" \
        --manifest-path "$root/Cargo.toml" -p pkmnchannel --lib --features code-in-program \
        --target "$machine" -Zjson-target-spec \
        -Zbuild-std=std,panic_abort --target-dir "$target/switch"
}
if [ "$out" = check ]; then
    cargo_switch check --profile "$profile"
    exit
fi
case "$out" in /*) ;; *) out=$root/$out ;; esac
cargo_switch rustc --profile "$profile" --crate-type staticlib
lib=$target/switch/aarch64-nintendo-horizon/$dir/libpkmnchannel_app.a
cd "$root"

# Linked with Mesa's EGL and GLES (over nouveau, C++ for its shader compiler), libnx and newlib;
# then the .nro with the NACP (its title) and the icon (tools/icons/pkmnchannel.svg as the JPEG
# of 256 x 256 the Switch takes).
aarch64-none-elf-gcc -specs="$DEVKITPRO/libnx/switch.specs" \
    -march=armv8-a+crc+crypto -mtune=cortex-a57 -mtp=soft -fPIE \
    -o "$work/pkmnchannel.elf" -Wl,--start-group "$lib" \
    -L"$DEVKITPRO/portlibs/switch/lib" -lEGL -lGLESv2 -lglapi -ldrm_nouveau -Wl,--end-group \
    -lstdc++ -L"$DEVKITPRO/libnx/lib" -lnx -lm
version=$(sed -n 's/^version = "\(.*\)"/\1/p' "$root/Cargo.toml" | head -1)
nacptool --create "PkmnChannelRecomp" "GameRecomp" "$version" "$work/pkmnchannel.nacp" > /dev/null
mkdir -p "$(dirname "$out")"
elf2nro "$work/pkmnchannel.elf" "$out" --nacp="$work/pkmnchannel.nacp" \
    --icon="$root/tools/icons/pkmnchannel.jpg" > /dev/null
echo "build-switch: $out ($(du -h "$out" | cut -f1))"
