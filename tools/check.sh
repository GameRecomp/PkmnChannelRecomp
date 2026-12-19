#!/usr/bin/env bash
# SPDX-License-Identifier: MIT
# Everything a commit needs: the format, the lints, the tests, the audit.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
cargo fmt --all
cargo clippy --workspace --all-targets --quiet -- -D warnings
cargo test --workspace --quiet 2>&1 | { grep -vE '^$|^running|^test result: ok|^[.i]+( [0-9]+/[0-9]+)?$' || true; }
tools/audit.sh
