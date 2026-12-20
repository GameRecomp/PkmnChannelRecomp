#!/usr/bin/env bash
# SPDX-License-Identifier: MIT
# The Android app: the program as libmain.so, SDL3 as libSDL3.so and SDL's Java activity, which
# loads both. SDL's parts are built from the source in the crate sdl3-src, so nothing in Java is kept here.
#
#   tools/build-android.sh OUT.apk [CARGO_PROFILE] [ABI...]
#
# CARGO_PROFILE is web (the default: small) or release; ABI arm64-v8a (the default), x86_64.
# Needs the Android SDK (ANDROID_HOME: a platform, build-tools), the NDK (ANDROID_NDK_HOME; default:
# the SDK's newest), a JDK, CMake, rustup and zip. Signed with the key of KEYSTORE (its password in
# KEYSTORE_PASS), else with one made for trials in the target folder: Android takes an update only from
# the same key.
set -euo pipefail
cd "$(git rev-parse --show-toplevel 2>/dev/null || dirname "$(dirname "$(realpath "$0")")")"
root=$PWD
out=$(realpath -m "${1:?output .apk}")
profile=${2:-web}
shift $(($# > 2 ? 2 : $#))
abis=("$@")
[ ${#abis[@]} -gt 0 ] || abis=(arm64-v8a)
sdk=${ANDROID_HOME:-${ANDROID_SDK_ROOT:?set ANDROID_HOME to the Android SDK}}
newest() { printf '%s\n' "$@" | sort -V | tail -1; }
ndk=${ANDROID_NDK_HOME:-$(newest "$sdk"/ndk/*)}
export ANDROID_NDK=$ndk ANDROID_NDK_HOME=$ndk # (for the crate cmake)
api=26
platform=$(newest "$sdk"/platforms/android-*)
tools=$(newest "$sdk"/build-tools/*)
bin=$(newest "$ndk"/toolchains/llvm/prebuilt/*/bin)
target=${CARGO_TARGET_DIR:-$root/target}
work=$target/android-parts
rm -rf "$work/apk" "$work/java"
mkdir -p "$work/apk/lib" "$work/java"

# 16 KiB pages: Android 15 devices may use them.
for abi in "${abis[@]}"; do
    case $abi in
        arm64-v8a) triple=aarch64-linux-android ;;
        x86_64) triple=x86_64-linux-android ;;
        *) echo "no such ABI: $abi" >&2; exit 2 ;;
    esac
    rustup target add "$triple" > /dev/null 2>&1
    small=${triple//-/_}
    large=${small^^}
    env "CARGO_TARGET_${large}_LINKER=$bin/$triple$api-clang" \
        "CARGO_TARGET_${large}_RUSTFLAGS=-C link-arg=-Wl,-z,max-page-size=16384" \
        "CC_$small=$bin/$triple$api-clang" "CXX_$small=$bin/$triple$api-clang++" "AR_$small=$bin/llvm-ar" \
        cargo rustc --profile "$profile" -p pkmnchannel --lib --crate-type cdylib \
        --target "$triple" --target-dir "$target/android" \
        --message-format json-render-diagnostics > "$work/cargo.json"
    built=$target/android/$triple/$profile
    mkdir -p "$work/apk/lib/$abi"
    "$bin/llvm-strip" --strip-unneeded -o "$work/apk/lib/$abi/libmain.so" "$built/libpkmnchannel_app.so"
    # SDL from where it was linked: its build script puts a copy beside the program only when it runs,
    # not when cargo has it from before and somebody (CI's cache) has cleared that folder.
    sdl=$(sed -n '/"reason":"build-script-executed".*#sdl3-sys@/s/.*"linked_paths":\["native=\([^"]*\)".*/\1/p' \
        "$work/cargo.json" | tail -1)
    "$bin/llvm-strip" --strip-unneeded -o "$work/apk/lib/$abi/libSDL3.so" "$sdl/libSDL3.so"
done

# SDL's activity, of the same version as the library.
sdl=$(cargo metadata --format-version 1 | grep -o '"manifest_path":"[^"]*/sdl3-src-[^"]*/Cargo.toml"' | cut -d'"' -f4)
java=$(dirname "$sdl")/SDL/android-project/app/src/main/java
find "$java" -name '*.java' > "$work/sources"
javac -nowarn -Xlint:-options -source 11 -target 11 -classpath "$platform/android.jar" -d "$work/java" \
    @"$work/sources" 2>&1 | { grep -v '^Note:' || true; }
find "$work/java" -name '*.class' > "$work/classes"
"$tools/d8" --release --min-api "$api" --lib "$platform/android.jar" --output "$work/apk" @"$work/classes"

# 0.1.0 is 100, 1.2.3 would be 10203.
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
IFS=. read -r major minor patch <<< "$version"
code=$((major * 10000 + minor * 100 + patch))
sed -e "s/versionCode=\"1\"/versionCode=\"$code\"/" -e "s/versionName=\"1\.0\"/versionName=\"$version\"/" \
    android/AndroidManifest.xml > "$work/AndroidManifest.xml"
"$tools/aapt2" compile --dir android/res -o "$work/res.zip"
"$tools/aapt2" link -o "$work/base.apk" -I "$platform/android.jar" --manifest "$work/AndroidManifest.xml" \
    --min-sdk-version "$api" --target-sdk-version 35 "$work/res.zip"
(cd "$work/apk" && zip -q -r "$work/base.apk" classes.dex lib)

if [ -z "${KEYSTORE:-}" ]; then
    KEYSTORE=$work/trial.keystore
    KEYSTORE_PASS=pkmnchannel
    [ -f "$KEYSTORE" ] || keytool -genkeypair -keystore "$KEYSTORE" -storepass "$KEYSTORE_PASS" -alias trial \
        -keyalg EC -groupname secp256r1 -validity 10000 -dname CN=PkmnChannelRecomp > /dev/null 2>&1
fi
mkdir -p "$(dirname "$out")"
"$tools/zipalign" -f -P 16 4 "$work/base.apk" "$out"
KEYSTORE_PASS=$KEYSTORE_PASS "$tools/apksigner" sign --ks "$KEYSTORE" --ks-pass env:KEYSTORE_PASS "$out"
rm -f "$out.idsig"
echo "build-android: $out ($(du -h "$out" | cut -f1))"
