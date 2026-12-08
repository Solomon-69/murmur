#!/bin/zsh
# Signs a murmur CI run (solomon-build.yml) with the Developer ID, has Apple notarize it,
# staples it, and publishes murmur.dmg + murmur-mac.zip + SHA256SUMS.txt as a
# GitHub release on Solomon-69/murmur.
# Usage: scripts/release-mac.sh <run-id> <version>
set -euo pipefail
RUN_ID=${1:?run id}; VER=${2:?version}
ID=${MURMUR_DEVELOPER_ID:?set MURMUR_DEVELOPER_ID to your Developer ID Application identity}
HERE=${0:A:h}; ENT="$HERE/../src-tauri/Entitlements.plist"
W=$(mktemp -d); cd "$W"
gh run download "$RUN_ID" -R Solomon-69/murmur -n murmur-aarch64-apple-darwin -D dl
ZIP=$(find dl -name 'murmur-macos-arm64.zip' | head -1)
ditto -x -k "$ZIP" x; APP="x/murmur.app"
xattr -cr "$APP"
codesign --force --deep --options runtime "--timestamp${TSA_URL:+=${TSA_URL}}" --entitlements "$ENT" --sign "$ID" "$APP"
codesign --verify --deep --strict "$APP"
ditto -c -k --keepParent "$APP" sub.zip
xcrun notarytool submit sub.zip --keychain-profile notary --wait
xcrun stapler staple "$APP"
ditto -c -k --keepParent "$APP" murmur-mac.zip
# Pretty install window (shared Mac-Apps tool), signed, notarized, stapled.
"${DMG_PY:-python3}" "$HOME/Code/Mac-Apps/tools/dmg/make_dmg.py" --app "$APP" --name murmur --style murmur --color "#4a4a50" --out murmur.dmg >/dev/null
codesign --force "--timestamp${TSA_URL:+=${TSA_URL}}" --sign "$ID" murmur.dmg
xcrun notarytool submit murmur.dmg --keychain-profile notary --wait
xcrun stapler staple murmur.dmg
# Update feed for the in-app "Check for updates" button: signed app bundle + latest.json.
# The updater only accepts a signature from the key whose public half is built into
# every installed copy (plugins.updater.pubkey in tauri.conf.json, key id 7CD997B9B6C0E5A5).
# That private key lives in the repo secret TAURI_SIGNING_PRIVATE_KEY, so the tarball is
# signed by .github/workflows/sign-update.yml on a DRAFT release (releases/latest skips
# drafts, so the live feed never points at a half-made release). A local key is used
# only when MURMUR_UPDATER_KEY is set, and only if it matches. Every signature is
# checked against tauri.conf.json before anything is published; a mismatch stops here.
# (0.12.10 and 0.12.12 were signed with a stray local key, so every update failed with
# "The signature was created with a different key than the one provided".)
CONF="$HERE/../src-tauri/tauri.conf.json"
PUB64=$(python3 -c 'import json,sys;print(json.load(open(sys.argv[1]))["plugins"]["updater"]["pubkey"])' "$CONF")
PUB=$(print -r -- "$PUB64" | base64 -d | sed -n 2p)
check_sig() {  # <tarball> <tauri .sig>: must verify with the pubkey in tauri.conf.json
  base64 -d -i "$2" > "$W/check.minisig"
  minisign -Vm "$1" -P "$PUB" -x "$W/check.minisig" >/dev/null \
    || { echo "STOP: $2 is not signed with the updater key in tauri.conf.json"; exit 1; }
}
# The app itself must carry the same public key, or installed copies could never verify it.
strings "$APP/Contents/MacOS/"* | grep -cF "$PUB64" >/dev/null \
  || { echo "STOP: the built app does not contain the updater pubkey from tauri.conf.json"; exit 1; }
tar -czf murmur.app.tar.gz -C x murmur.app
shasum -a 256 murmur.dmg murmur-mac.zip murmur.app.tar.gz > SHA256SUMS.txt
NOTES=${MURMUR_NOTES:-"murmur $VER"}
gh release create "v$VER" -R Solomon-69/murmur --draft --target main --title "murmur $VER" --notes "$NOTES" \
  murmur.dmg murmur-mac.zip murmur.app.tar.gz SHA256SUMS.txt
if [[ -n "${MURMUR_UPDATER_KEY:-}" ]]; then
  (cd "$HERE/.." && bunx tauri signer sign -f "$MURMUR_UPDATER_KEY" -p "" "$W/murmur.app.tar.gz" >/dev/null)
else
  T0=$(date -u +%Y-%m-%dT%H:%M:%SZ)
  gh workflow run sign-update.yml -R Solomon-69/murmur --ref main -f tag="v$VER"
  RUN=""
  for i in {1..30}; do
    RUN=$(gh run list -R Solomon-69/murmur --workflow sign-update.yml -L 5 --json databaseId,createdAt \
      -q "[.[] | select(.createdAt >= \"$T0\")][0].databaseId // empty")
    [[ -n "$RUN" ]] && break
    sleep 4
  done
  [[ -n "$RUN" ]] || { echo "STOP: sign-update run did not start"; exit 1; }
  gh run watch "$RUN" -R Solomon-69/murmur --exit-status >/dev/null
  rm -f murmur.app.tar.gz.sig
  gh release download "v$VER" -R Solomon-69/murmur -p murmur.app.tar.gz.sig
fi
check_sig murmur.app.tar.gz murmur.app.tar.gz.sig
python3 - "$VER" "$NOTES" <<'PY'
import json, sys, datetime
ver, notes = sys.argv[1], sys.argv[2]
sig = open("murmur.app.tar.gz.sig").read().strip()
url = f"https://github.com/Solomon-69/murmur/releases/download/v{ver}/murmur.app.tar.gz"
json.dump({"version": ver, "notes": notes,
           "pub_date": datetime.datetime.now(datetime.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ"),
           "platforms": {"darwin-aarch64": {"signature": sig, "url": url}}}, open("latest.json", "w"), indent=2)
PY
spctl --assess --type execute -vv "$APP" 2>&1 | head -2
gh release upload "v$VER" -R Solomon-69/murmur murmur.app.tar.gz.sig latest.json --clobber
gh release edit "v$VER" -R Solomon-69/murmur --draft=false --latest
echo "DONE $VER"; rm -rf "$W"
