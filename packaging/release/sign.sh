#!/usr/bin/env bash
# Sign only an already verified, complete artifact set. Never import into a user's keyring.
set -euo pipefail
dir=$1
: "${RELEASE_GPG_KEY:?Missing signing key}" "${RELEASE_GPG_FINGERPRINT:?Missing pinned fingerprint}"
[[ $RELEASE_GPG_FINGERPRINT =~ ^[A-F0-9]{40}$ ]] || { echo 'Expected a full uppercase GPG fingerprint' >&2; exit 1; }
python3 packaging/release/artifacts.py manifest "$dir"
export GNUPGHOME
GNUPGHOME=$(mktemp -d)
trap 'gpgconf --kill gpg-agent || true; rm -rf "$GNUPGHOME"' EXIT
printf '%s' "$RELEASE_GPG_KEY" | base64 -d | gpg --batch --import
unset RELEASE_GPG_KEY
gpg --batch --list-secret-keys --with-colons | awk -F: '/^sec:/{primary=1;next} primary && /^fpr:/{print $10;primary=0}' \
    | grep -Fx "$RELEASE_GPG_FINGERPRINT"
printf '%s\n' "${RELEASE_GPG_PASSPHRASE:-}" | gpg --batch --pinentry-mode loopback --passphrase-fd 0 \
    --armor --local-user "$RELEASE_GPG_FINGERPRINT" --detach-sign "$dir/SHA256SUMS"
unset RELEASE_GPG_PASSPHRASE
gpg --batch --verify "$dir/SHA256SUMS.asc" "$dir/SHA256SUMS"
(cd "$dir" && sha256sum -c SHA256SUMS)
