#!/usr/bin/env bash
# SPDX-License-Identifier: MIT
# The program without the game, as the converter page takes it (web/site/worker.js) and as it is given out alone.
#
#   tools/template.sh PROGRAM SYSTEM OUT_DIR
#
# SYSTEM: windows, windows-arm64: the program, for a ZIP. linux, linux-arm64: an AppImage (RUNTIME: the AppImage project's
# runtime for that machine, else it is downloaded for this one). macos: the program, for an app in a ZIP. android: the .apk of
# tools/build-android.sh. ios: the program built with code-in-program, for an IPA (ICONS: a folder with AppIcon*.png).
# switch: the .nro of tools/build-switch.sh, for a ZIP to be unpacked on the SD card.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
if [[ "${2:-}" == linux* ]]; then
  runtime=${RUNTIME:-}
  if [[ -z "$runtime" ]]; then
    runtime=${CARGO_TARGET_DIR:-target}/appimage-runtime-$(uname -m)
    [[ -f "$runtime" ]] || curl -fsSL -o "$runtime" \
      "https://github.com/AppImage/type2-runtime/releases/download/continuous/runtime-$(uname -m)"
  fi
  mkdir -p "${3:?folder}"
  out=$3/PkmnChannelRecomp-$2.AppImage
  cargo run --quiet --locked -p pkmnchannel-web --bin appimage -- "$runtime" "$1" tools/icons/pkmnchannel.svg "$out"
  chmod +x "$out"
  echo "template: $out"
  exit
fi
"$(command -v python3 || command -v python)" - "${1:?the program}" "${2:?the system}" "${3:?folder}" <<'PY'
import os, plistlib, re, shutil, sys, zipfile
from pathlib import Path

program, system, out = Path(sys.argv[1]), sys.argv[2], Path(sys.argv[3])
out.mkdir(parents=True, exist_ok=True)
end = {'android': 'apk', 'ios': 'ipa'}.get(system, 'zip')
out = out / f'PkmnChannelRecomp-{system}.{end}'
if system == 'android':
    shutil.copy(program, out)
    sys.exit(print(f'template: {out}'))

version = re.search(r'^version = "(.*)"', Path('Cargo.toml').read_text(), re.M)[1]
sides = ['UIInterfaceOrientationLandscapeLeft', 'UIInterfaceOrientationLandscapeRight']
both = {
    'CFBundleExecutable': 'pkmnchannel',
    'CFBundleIdentifier': 'io.github.gamerecomp.pkmnchannelrecomp',
    'CFBundleName': 'PkmnChannelRecomp',
    'CFBundleDisplayName': 'PkmnChannel',
    'CFBundleDevelopmentRegion': 'en',
    'CFBundlePackageType': 'APPL',
    'CFBundleShortVersionString': version,
    'CFBundleVersion': version,
    'CFBundleInfoDictionaryVersion': '6.0',
}
about = both | {
    'CFBundleSupportedPlatforms': ['iPhoneOS'],
    'LSRequiresIPhoneOS': True,
    'MinimumOSVersion': '14.0',
    'UIDeviceFamily': [1, 2],
    'UIRequiredDeviceCapabilities': ['arm64'],
    'UILaunchScreen': {},
    'UIRequiresFullScreen': True,
    'UIStatusBarHidden': True,
    'UISupportedInterfaceOrientations': sides,
    'UISupportedInterfaceOrientations~ipad': sides,
    'GCSupportsControllerUserInteraction': True,
    'GCSupportedGameControllers': [{'ProfileName': 'ExtendedGamepad'}],
    'UIFileSharingEnabled': True,
    'LSSupportsOpeningDocumentsInPlace': True,
    'LSApplicationCategoryType': 'public.app-category.games',
}
files, packed = [], zipfile.ZIP_DEFLATED
if system == 'ios':
    folder = 'Payload/PkmnChannel.app'
    icons = sorted(Path(os.environ.get('ICONS', '/nonexistent')).glob('AppIcon*.png'))
    if icons:
        small = {'CFBundlePrimaryIcon': {'CFBundleIconFiles': ['AppIcon60x60']}}
        large = {'CFBundlePrimaryIcon': {'CFBundleIconFiles': ['AppIcon60x60', 'AppIcon76x76', 'AppIcon83.5x83.5']}}
        about |= {'CFBundleIcons': small, 'CFBundleIcons~ipad': large}
    files = [('Info.plist', plistlib.dumps(about)), ('PkgInfo', b'APPL????')]
    files += [(i.name, i.read_bytes()) for i in icons]
    name = 'pkmnchannel'
elif system == 'macos':
    # (The icon: a picture in Apple's wrapping.)
    icon = Path('tools/icons/pkmnchannel.png').read_bytes()
    part = b'ic08' + (len(icon) + 8).to_bytes(4, 'big') + icon
    icon = b'icns' + (len(part) + 8).to_bytes(4, 'big') + part
    folder, name = 'PkmnChannel.app/Contents', 'MacOS/pkmnchannel'
    about = both | {'CFBundleIconFile': 'icon', 'LSMinimumSystemVersion': '11.0', 'NSHighResolutionCapable': True}
    files = [('Info.plist', plistlib.dumps(about)), ('Resources/icon.icns', icon)]
elif system == 'switch':
    folder, name = 'switch/pkmnchannelrecomp', 'pkmnchannelrecomp.nro'
else:
    folder, name = 'PkmnChannelRecomp', program.name
    files = [(f, Path(f).read_bytes()) for f in ('README.md', 'LICENSE')]
# (The page writes the translated code into these two: they stand there as they are.)
if system in ('ios', 'switch'):
    packed = zipfile.ZIP_STORED
with zipfile.ZipFile(out, 'w', compresslevel=9) as z:
    for path, data, rights, how in [(name, program.read_bytes(), 0o755, packed),
                                    *((n, d, 0o644, zipfile.ZIP_DEFLATED) for n, d in files)]:
        info = zipfile.ZipInfo(f'{folder}/{path}')
        # (Unix, on whatever system this runs: the program is to be one that can be started.)
        info.create_system = 3
        info.external_attr = (0o100000 | rights) << 16
        info.compress_type = how
        z.writestr(info, data)
print(f'template: {out} ({out.stat().st_size >> 20} MiB)')
PY
