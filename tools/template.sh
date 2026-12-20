#!/usr/bin/env bash
# SPDX-License-Identifier: MIT
# The program without the game, as the converter page takes it and as it is given out alone.
#
#   tools/template.sh PROGRAM SYSTEM OUT_DIR
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
program=${1:?the program}
system=${2:?the system}
out=${3:?folder}
"$(command -v python3 || command -v python)" - "$program" "$out/PkmnChannelRecomp-$system.zip" <<'PY'
import sys, zipfile
from pathlib import Path
program, out = map(Path, sys.argv[1:])
out.parent.mkdir(parents=True, exist_ok=True)
with zipfile.ZipFile(out, 'w', zipfile.ZIP_DEFLATED, compresslevel=9) as z:
    for path, rights in [(program, 0o755), (Path('README.md'), 0o644), (Path('LICENSE'), 0o644)]:
        info = zipfile.ZipInfo(f'PkmnChannelRecomp/{path.name}')
        # (Unix, on whatever system this runs: the program is to be one that can be started.)
        info.create_system = 3
        info.external_attr = (0o100000 | rights) << 16
        info.compress_type = zipfile.ZIP_DEFLATED
        z.writestr(info, path.read_bytes())
print(f'template: {out} ({out.stat().st_size >> 20} MiB)')
PY
