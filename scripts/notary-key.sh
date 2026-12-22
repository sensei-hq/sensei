#!/usr/bin/env bash
# Write the App Store Connect .p8 key to $1 for notarytool.
#
#   scripts/notary-key.sh <dest>
#
# Reads $APPLE_API_KEY_P8. The secret shows up in several shapes depending on
# how it was pasted into GitHub: raw PEM text, `\n`-escaped PEM on one line,
# base64-encoded PEM, or a bare base64 DER body without headers. Writing any
# of them verbatim is what notarytool rejects with `invalidPEMDocument`, so
# normalize to PEM here and fail loudly if the result does not parse.
set -euo pipefail

dest="${1:?usage: notary-key.sh <dest>}"
key_material="${APPLE_API_KEY_P8:?APPLE_API_KEY_P8 is not set}"
# Escaped shape: literal `\n`s and no real newline. Unescape only that —
# real PEM and base64 never contain a backslash, so nothing else is touched.
if [[ "$key_material" == *'\n'* && "$key_material" != *$'\n'* ]]; then
  key_material=$(printf '%b' "$key_material")
fi
tmp="${dest}.tmp.$$"
trap 'rm -f "$tmp"' EXIT

if [[ "$key_material" == *"-----BEGIN"* ]]; then
  (umask 077 && printf '%s\n' "$key_material" > "$dest")
elif printf '%s\n' "$key_material" | openssl enc -base64 -d -out "$tmp" 2>/dev/null \
  && grep -q "BEGIN" "$tmp"; then
  (umask 077 && cat "$tmp" > "$dest")
elif printf '%s\n' "$key_material" | openssl enc -base64 -d -out "$tmp" 2>/dev/null; then
  body=$(printf '%s' "$key_material" | tr -d '[:space:]')
  (umask 077 && {
    echo "-----BEGIN PRIVATE KEY-----"
    printf '%s\n' "$body" | fold -w 64
    echo "-----END PRIVATE KEY-----"
  } > "$dest")
else
  echo "notary-key: APPLE_API_KEY_P8 is not PEM, base64 PEM, or base64 DER" >&2
  exit 1
fi

openssl pkey -in "$dest" -noout 2>/dev/null \
  || { echo "notary-key: APPLE_API_KEY_P8 does not parse as a private key" >&2; exit 1; }
