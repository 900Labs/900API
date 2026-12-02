#!/usr/bin/env bash
set -euo pipefail
phase=$1
app=$2
profile=$3
mkdir -p "$profile/data" "$profile/config" "$profile/cache"
export XDG_DATA_HOME="$profile/data" XDG_CONFIG_HOME="$profile/config" XDG_CACHE_HOME="$profile/cache"
export GDK_BACKEND=x11 LIBGL_ALWAYS_SOFTWARE=1
DB="$XDG_DATA_HOME/com.ninelabs.api900/900api.db"
"$app" >"$profile/$phase.log" 2>&1 &
launcher=$!
trap 'kill "$launcher" 2>/dev/null || true; wait "$launcher" 2>/dev/null || true' EXIT
ready=false
for attempt in $(seq 1 40); do
  kill -0 "$launcher" 2>/dev/null || { cat "$profile/$phase.log" >&2; exit 1; }
  window=$(xwininfo -root -tree | awk '/"900API/ {print $1; exit}')
  if [[ -n "$window" && -s "$DB" ]] && xwininfo -id "$window" | grep -q 'Map State: IsViewable'; then
    pid=$(xprop -id "$window" _NET_WM_PID | awk '{print $NF}')
    if [[ "$pid" =~ ^[0-9]+$ ]] && kill -0 "$pid" 2>/dev/null; then
      for fd in /proc/"$pid"/fd/*; do
        if [[ "$(readlink "$fd" 2>/dev/null || true)" == "$DB" ]]; then ready=true; break; fi
      done
    fi
  fi
  [[ "$ready" == true ]] && break
  sleep 1
done
if [[ "$ready" != true ]]; then xwininfo -root -tree >&2; cat "$profile/$phase.log" >&2; exit 1; fi
capture() {
 sqlite3 -batch -bail -tabs "$DB" <<'SQL'
SELECT id, name, description, parent_id FROM collections ORDER BY id;
SELECT id, collection_id, name, method, url, headers, body, settings FROM requests ORDER BY id;
SELECT id, name, variables FROM environments ORDER BY id;
SQL
}
case "$phase" in
 baseline)
 sqlite3 -batch -bail "$DB" <<'SQL'
PRAGMA foreign_keys=ON;
BEGIN IMMEDIATE;
INSERT INTO collections (id, name, description, created_at, updated_at) VALUES ('fixture-collection', 'Upgrade Collection', 'Disposable workspace', '2026-12-02T00:00:00Z', '2026-12-02T00:00:00Z');
INSERT INTO requests (id, collection_id, name, method, url, headers, body, created_at, updated_at) VALUES ('fixture-request', 'fixture-collection', 'Saved Request', 'POST', 'http://127.0.0.1:8080/smoke', '[{"key":"X-Smoke","value":"upgrade","enabled":true}]', 'upgrade fixture', '2026-12-02T00:00:00Z', '2026-12-02T00:00:00Z');
INSERT INTO environments (id, name, variables, created_at, updated_at) VALUES ('fixture-environment', 'Saved Environment', '[{"key":"smoke","value":"v021","enabled":true}]', '2026-12-02T00:00:00Z', '2026-12-02T00:00:00Z');
COMMIT;
SQL
 capture > "$profile/before.tsv"; test "$(wc -l < "$profile/before.tsv")" -eq 3 ;;
 upgraded) capture > "$profile/after.tsv"; diff -u "$profile/before.tsv" "$profile/after.tsv" ;;
 clean) test -z "$(capture)" ;;
 *) exit 2 ;;
esac
test "$(sqlite3 "$DB" 'PRAGMA integrity_check;')" = ok
test -z "$(sqlite3 "$DB" 'PRAGMA foreign_key_check;')"
kill -0 "$pid"
printf 'PASS %s: visible window, database held by window PID, workspace verified\n' "$phase"
