#!/bin/bash
set -euo pipefail

# Hosted GitHub macOS runners only: this test creates and moves application data.
[[ ${GITHUB_ACTIONS:-} == true && ${RUNNER_ENVIRONMENT:-} == github-hosted ]] || { echo 'Requires a GitHub-hosted Actions runner' >&2; exit 1; }
[[ $# == 3 && $1 == /* && $2 == /* && ( $3 == arm64 || $3 == x86_64 ) ]] || { echo 'Usage: macos-smoke.sh CANDIDATE.dmg BASELINE.dmg arm64|x86_64' >&2; exit 2; }
candidate=$1 baseline=$2 expected_arch=$3
[[ -f $candidate && -f $baseline ]] || exit 1
profile=$(python3 -c 'import os,pwd; print(pwd.getpwuid(os.getuid()).pw_dir)')
[[ $(id -un) == runner && $profile == /Users/runner ]] || { echo 'Refusing a non-runner profile' >&2; exit 1; }
data="$profile/Library/Application Support/com.ninelabs.api900"
db="$data/900api.db"
[[ ! -e $data ]] || { echo "Refusing existing application data: $data" >&2; exit 1; }
work=$(mktemp -d "${RUNNER_TEMP:?}/900api-smoke.XXXXXXXX")
mountpoint="$work/mount"
mkdir -p "$mountpoint" "$work/install"
pid=''
mounted=false
cleanup() {
  if [[ -n $pid ]]; then kill "$pid" 2>/dev/null || true; wait "$pid" 2>/dev/null || true; fi
  if [[ $mounted == true ]]; then hdiutil detach "$mountpoint" -quiet || true; fi
}
trap cleanup EXIT

extract_app() {
  local dmg=$1 destination=$2 version=$3 app exe archs
  hdiutil attach "$dmg" -readonly -nobrowse -mountpoint "$mountpoint" -quiet
  mounted=true
  shopt -s nullglob
  local apps=("$mountpoint"/*.app)
  shopt -u nullglob
  [[ ${#apps[@]} == 1 ]] || { echo 'Expected exactly one app in DMG' >&2; exit 1; }
  ditto "${apps[0]}" "$destination"
  hdiutil detach "$mountpoint" -quiet
  mounted=false
  app=$destination
  [[ $(/usr/libexec/PlistBuddy -c 'Print :CFBundleShortVersionString' "$app/Contents/Info.plist") == "$version" ]]
  exe=$(/usr/libexec/PlistBuddy -c 'Print :CFBundleExecutable' "$app/Contents/Info.plist")
  archs=$(lipo -archs "$app/Contents/MacOS/$exe")
  [[ " $archs " == *" $expected_arch "* ]] || { echo "Wrong architecture: $archs" >&2; exit 1; }
  codesign --verify --deep --strict --verbose=2 "$app"
}
start_app() {
  local app=$1 phase=$2 exe attempt
  exe=$(/usr/libexec/PlistBuddy -c 'Print :CFBundleExecutable' "$app/Contents/Info.plist")
  "$app/Contents/MacOS/$exe" >"$work/$phase.log" 2>&1 &
  pid=$!
  for attempt in {1..60}; do
    if ! kill -0 "$pid" 2>/dev/null; then cat "$work/$phase.log" >&2; echo "$phase exited early" >&2; exit 1; fi
    if [[ -s $db ]] && lsof -p "$pid" 2>/dev/null | grep -F -- "$db" >/dev/null; then return; fi
    sleep 1
  done
  cat "$work/$phase.log" >&2
  echo "$phase did not open the database within 60 seconds" >&2
  exit 1
}
stop_app() { kill "$pid"; wait "$pid" || true; pid=''; }
rows() {
  sqlite3 -batch -bail -tabs "$db" <<'SQL'
SELECT id, name, description, parent_id FROM collections ORDER BY id;
SELECT id, collection_id, name, method, url, headers, body, settings FROM requests ORDER BY id;
SELECT id, name, variables FROM environments ORDER BY id;
SQL
}
check_db() {
  [[ $(sqlite3 -batch -bail "$db" 'PRAGMA integrity_check;') == ok ]]
  [[ -z $(sqlite3 -batch -bail "$db" 'PRAGMA foreign_key_check;') ]]
}

extract_app "$baseline" "$work/install/900API.app" 0.2.1
extract_app "$candidate" "$work/candidate.app" 0.2.2
start_app "$work/install/900API.app" baseline
sqlite3 -batch -bail "$db" <<'SQL'
PRAGMA foreign_keys=ON;
BEGIN IMMEDIATE;
INSERT INTO collections (id, name, description, created_at, updated_at) VALUES ('fixture-collection', 'Upgrade Collection', 'Disposable workspace', '2026-12-02T00:00:00Z', '2026-12-02T00:00:00Z');
INSERT INTO requests (id, collection_id, name, method, url, headers, body, created_at, updated_at) VALUES ('fixture-request', 'fixture-collection', 'Saved Request', 'POST', 'http://127.0.0.1:8080/smoke', '[{"key":"X-Smoke","value":"upgrade","enabled":true}]', 'upgrade fixture', '2026-12-02T00:00:00Z', '2026-12-02T00:00:00Z');
INSERT INTO environments (id, name, variables, created_at, updated_at) VALUES ('fixture-environment', 'Saved Environment', '[{"key":"smoke","value":"v021","enabled":true}]', '2026-12-02T00:00:00Z', '2026-12-02T00:00:00Z');
COMMIT;
SQL
rows > "$work/before.tsv"
[[ $(wc -l < "$work/before.tsv" | tr -d ' ') == 3 ]]
stop_app
rm -rf "$work/install/900API.app"
ditto "$work/candidate.app" "$work/install/900API.app"
start_app "$work/install/900API.app" upgraded
rows > "$work/after.tsv"
diff -u "$work/before.tsv" "$work/after.tsv"
check_db
stop_app
# Preserve the upgraded database and all sidecars before the empty-profile test.
mv "$data" "$work/preserved-upgrade-data"
start_app "$work/install/900API.app" fresh
[[ -z $(rows) ]]
check_db
stop_app
mv "$data" "$work/preserved-fresh-data"
printf 'PASS: %s baseline upgrade and fresh launch; artifacts: %s\n' "$expected_arch" "$work"
