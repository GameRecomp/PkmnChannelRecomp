#!/usr/bin/env bash
# SPDX-License-Identifier: MIT
# The converter page: the site (web/site) and its module (web/src), into a folder to be served.
#
#   tools/build-web.sh SITE_DIR [TEMPLATE_DIR]
#
# TEMPLATE_DIR holds PkmnChannelRecomp-<system>.zip (linux: .AppImage, android: .apk, ios: .ipa), the program without the game, for the systems of platforms.json
# (tools/template.sh, .github/workflows/pages.yml). A system without one is off on the site.
#
# Needs the target wasm32-unknown-unknown and the wasm-bindgen-cli of the version in Cargo.lock.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
site=${1:?site directory}
templates=${2:-}
want=$(awk '/^name = "wasm-bindgen"$/ { getline; gsub(/[^0-9.]/, ""); print; exit }' Cargo.lock)
have=$(wasm-bindgen --version | awk '{ print $2 }')
if [[ "$want" != "$have" ]]; then
  echo "build-web: wasm-bindgen $have, Cargo.lock has $want (cargo install wasm-bindgen-cli --version $want --locked)" >&2
  exit 1
fi
cargo build --locked --profile web --target wasm32-unknown-unknown -p pkmnchannel-web --lib
rm -rf "$site"
mkdir -p "$site/templates"
# (--keep-lld-exports: the page puts the game's code into the table of functions.)
wasm-bindgen --target web --no-typescript --keep-lld-exports --out-dir "$site" \
  "${CARGO_TARGET_DIR:-target}/wasm32-unknown-unknown/web/pkmnchannel_web.wasm"
cp web/site/* tools/icons/pkmnchannel.svg "$site/"
# Each file by this build's version: a browser keeps them a while, and would mix old and new ones after an update.
version=$(git describe --tags --always --dirty 2>/dev/null || echo dev)
v=${version//[^A-Za-z0-9._-]/_}
perl -pi -e "s{(from\s+'\./\w+\.js)'}{\$1?v=$v'}g; s{(new URL\('[\w./]+\.(?:js|wasm))'}{\$1?v=$v'}g; s{((?:src|href)=\"\w+\.(?:js|css))\"}{\$1?v=$v\"}g; s{\@VERSION\@}{$version}g" \
  "$site"/index.html "$site"/*.js
python3 - "$site" "$templates" <<'PY'
import json, shutil, sys
from pathlib import Path
site, templates = Path(sys.argv[1]), Path(sys.argv[2] or '/nonexistent')
on = json.loads(Path('platforms.json').read_text())
for system in [s for s in on if s != 'web']:
    end = {'android': 'apk', 'ios': 'ipa', 'linux': 'AppImage', 'linux-arm64': 'AppImage', 'switch': 'nro'}.get(system, 'zip')
    template = templates / f'PkmnChannelRecomp-{system}.{end}'
    if on[system] and template.is_file():
        shutil.copy(template, site / 'templates')
    elif on[system]:
        print(f'build-web: no program for {system}: off on this site', file=sys.stderr)
        on[system] = False
(site / 'platforms.json').write_text(json.dumps(on, indent=2) + '\n')
PY
echo "build-web: $site ($(du -sh "$site" | cut -f1))"
