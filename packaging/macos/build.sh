#!/bin/bash
# Compile before importing the Developer ID identity and notary key on CI.
set -euo pipefail
test "$(uname)" = Darwin
unset NOTARY_KEY_BASE64
cargo build --release --locked --workspace --features tunnelx-daemon/desktop-keyring
(
    cd apps/desktop
    pnpm install --frozen-lockfile
    pnpm tauri build --ci --no-sign --bundles app --config '{"bundle":{"active":true}}' -- --locked
)
