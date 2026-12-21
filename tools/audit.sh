#!/usr/bin/env bash
# SPDX-License-Identifier: MIT
#
# Repository audit, run by the pre-commit hook and by CI.
#   tools/audit.sh            check all tracked files
#   tools/audit.sh --staged   check the files staged for commit (pre-commit hook)
#
# Checks: no game files or generated code, no large files, no C or C++ sources (the project
# is Rust only), SPDX headers on sources, no absolute home paths, no personal names.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"

mode=${1:-all}
case "$mode" in
  all) mapfile -t files < <(git ls-files) ;;
  --staged) mapfile -t files < <(git diff --cached --name-only --diff-filter=ACMR) ;;
  *) echo "usage: $0 [--staged]" >&2; exit 2 ;;
esac

fail=0
err() { echo "audit: $*" >&2; fail=1; }

# Whoever commits must not leave their own name in the tree: the system's user, and the name and
# address git has for them, where these are not the project's. Asked for here, not listed, or
# this file would hold them. Short names would be found in ordinary words.
personal=()
if [[ -z "${CI:-}" ]]; then
  email=$(git config --global user.email || true)
  for name in "$(id -un)" "$(git config --global user.name || true)" "$email" "${email%%@*}"; do
    if ((${#name} >= 5)) && [[ "$name" != *TerminShock* ]]; then personal+=("$name"); fi
  done
fi

# Game file types that must never be committed, whatever their path.
forbidden_ext='iso|gcm|gcz|rvz|wia|ciso|wbfs|dol|rel|elf|bin|dat|pkc|bmg|rgb|tpl|tzm|samp|sdir|pool|proj|h4m|g4m|bnr|thp|gci|gcp|raw|sav|min|exe|dll|so|zip|7z|rar|wav|mp3|ppm|blob'
max_size=$((512 * 1024))

for f in "${files[@]}"; do
  [[ -f "$f" ]] || continue
  case "$f" in
    orig/*|generated/*|build/*|*/target/*) err "$f: inside a git-ignored area (game files / build output)"; continue ;;
  esac
  ext=${f##*.}
  ext=${ext,,}
  if [[ "$f" == *.* && "$ext" =~ ^($forbidden_ext)$ ]]; then
    err "$f: file type .$ext is not allowed (game data or binaries)"
  fi
  if [[ "$ext" =~ ^(c|h|cc|cpp|cxx|hpp|hh|m|mm|s|asm)$ ]]; then
    err "$f: C, C++ or assembly source (the project is Rust only, docs/PLAN.md decision log)"
  fi
  size=$(wc -c < "$f")
  if (( size > max_size )); then
    err "$f: $size bytes (limit $max_size)"
  fi

  needs_spdx=0
  case "$f" in
    *.rs|*.toml|*.sh|*.py|*.yml|*.yaml) needs_spdx=1 ;;
    tools/hooks/*) needs_spdx=1 ;;
  esac
  # Vendored code keeps its own licence header (third_party/README.md lists each).
  case "$f" in
    third_party/*) needs_spdx=0 ;;
  esac
  if (( needs_spdx )) && ! head -n 5 "$f" | grep -q 'SPDX-License-Identifier: MIT'; then
    err "$f: missing 'SPDX-License-Identifier: MIT' in the first 5 lines"
  fi

  if ((${#personal[@]})) && { grep -IqiFf <(printf '%s\n' "${personal[@]}") "$f" ||
    grep -qiFf <(printf '%s\n' "${personal[@]}") <<<"$f"; }; then
    err "$f: contains your user name or git identity (personal data)"
  fi

  # (The pattern is written so that it does not find itself.)
  if grep -IqiE 'pok(e|é)mon' "$f" || grep -qiE 'pok(e|é)mon' <<<"$f"; then
    err "$f: the game and its series are called Pkmn here (CONTRIBUTING.md)"
  fi
  # A few names of the series' creatures and other trademarks that came up (CONTRIBUTING.md): no list of all.
  if grep -IqiE 'pik(a)chu|pic(h)u|pok(e)_?(pad|ball|block|chan)|nic(e)_? ?cards?|dol(b)y|mus(y)x|professor (o)ak' "$f"; then
    err "$f: names of the series' creatures, characters or other trademarks (CONTRIBUTING.md)"
  fi

  # Absolute paths of a developer machine. This script is exempt (it contains the patterns).
  if [[ "$f" != tools/audit.sh ]] && grep -IqE '/home/[a-z][a-z0-9_-]*/|/Users/[A-Za-z][A-Za-z0-9_-]*/|[Cc]:\\Users\\' "$f"; then
    err "$f: contains an absolute home directory path"
  fi
done

if (( fail )); then
  echo "audit: FAILED (see CONTRIBUTING.md)" >&2
  exit 1
fi
echo "audit: ${#files[@]} files ok"
