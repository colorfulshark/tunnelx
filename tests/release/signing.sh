#!/usr/bin/env bash
# Exercise the release gate with a one-use test identity and synthetic payloads only.
set -euo pipefail
tmp=$(mktemp -d)
export GNUPGHOME="$tmp/keys"
mkdir -m 700 "$GNUPGHOME" "$tmp/files"
trap 'gpgconf --kill gpg-agent || true; rm -rf "$tmp"' EXIT
python3 packaging/release/artifacts.py list | while read -r file; do printf '%s\n' "$file" >"$tmp/files/$file"; done
python3 packaging/release/artifacts.py checksums "$tmp/files"
gpg --batch --pinentry-mode loopback --passphrase '' --quick-generate-key 'TunnelX packaging test' ed25519 sign 1d
export RELEASE_GPG_KEY RELEASE_GPG_FINGERPRINT
RELEASE_GPG_FINGERPRINT=$(gpg --batch --with-colons --list-secret-keys | awk -F: '/^fpr:/{print $10; exit}')
RELEASE_GPG_KEY=$(gpg --batch --export-secret-keys | base64 -w0)
packaging/release/sign.sh "$tmp/files"
echo tampered >>"$tmp/files/SHA256SUMS"
if gpg --verify "$tmp/files/SHA256SUMS.asc" "$tmp/files/SHA256SUMS" 2>/dev/null; then
    echo 'Modified manifest passed verification' >&2
    exit 1
fi
echo 'PASS signing, verification and tamper rejection'
