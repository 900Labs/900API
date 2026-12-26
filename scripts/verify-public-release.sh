#!/usr/bin/env bash
set -euo pipefail

echo "900API public release privacy gate"

# Enumerate once and preserve failures from Git, file classification, and ripgrep.
file_list=$(mktemp)
text_list=$(mktemp)
trap 'rm -f "$file_list" "$text_list"' EXIT
git ls-files -z --cached --others --exclude-standard > "$file_list" 2>/dev/null || { echo "FAIL: file enumeration error" >&2; exit 1; }
while IFS= read -r -d '' file; do
  [[ -f "$file" ]] || continue
  if [[ ! -s "$file" ]]; then
    printf '%s\0' "$file" >> "$text_list"
  else
    status=0
    LC_ALL=C grep -Iq . "$file" 2>/dev/null || status=$?
    case "$status" in
      0) printf '%s\0' "$file" >> "$text_list" ;;
      1) ;; # Binary files are deliberately excluded from text scans.
      *) echo "FAIL: could not classify a file" >&2; exit 1 ;;
    esac
  fi
done < "$file_list"

scan_matches() {
  local pattern="$1"
  # rg exits 1 for no matches; all other errors must fail the gate.
  xargs -0 bash -c '
    pattern=$1; shift
    (($#)) || exit 0
    status=0
    rg --no-config -o --no-filename --color never -e "$pattern" -- "$@" 2>/dev/null || status=$?
    [[ $status -eq 0 || $status -eq 1 ]]
  ' _ "$pattern" < "$text_list" 2>/dev/null
}

scan_pattern() {
  local label="$1" pattern="$2" matches
  matches=$(scan_matches "$pattern") || { echo "FAIL: scanner error: $label" >&2; exit 1; }
  if [[ -n "$matches" ]]; then
    echo "FAIL: $label"
    exit 1
  fi
}

scan_pattern "private key material or known credential formats found" \
  '-----BEGIN (RSA |EC |OPENSSH )?PRIVATE KEY-----|AKIA[0-9A-Z]{16}|ASIA[0-9A-Z]{16}|gh[pousr]_[A-Za-z0-9]{20,}|sk-[A-Za-z0-9_-]{20,}|xox[baprs]-[A-Za-z0-9-]{10,}|eyJ[A-Za-z0-9_-]{10,}\.[A-Za-z0-9_-]{10,}\.[A-Za-z0-9_-]{10,}'

scan_pattern "personal local filesystem path found" \
  '/Users/[A-Za-z0-9._-]+/|/home/[A-Za-z0-9._-]+/|[A-Za-z]:\\Users\\[A-Za-z0-9._-]+\\'

EMAILS=$(scan_matches '\b[A-Za-z][A-Za-z0-9._%+-]*@[A-Za-z0-9.-]+\.[A-Za-z]{2,}') || { echo "FAIL: scanner error: email" >&2; exit 1; }
while IFS= read -r email; do
  [[ -n "$email" ]] || continue
  case "$email" in
    security@900labs.com) continue ;;
  esac
  if [[ "$email" =~ ^[A-Za-z][A-Za-z0-9._%+-]*@(example\.(com|org|net)|test\.com)$ ]]; then
    continue
  fi
  echo "FAIL: unintended email address found"
  exit 1
done <<< "$EMAILS"

credential_matches=$(scan_matches '(?i:(?:api[_-]?key|access[_-]?token|refresh[_-]?token|auth[_-]?token|client[_-]?secret|secret[_-]?key|password|passwd|credential|private[_-]?key)[\x22\x27]?\s*[:=]\s*[\x22\x27][^\x22\x27\r\n]{12,}[\x22\x27]|[\x22\x27](?:token|secret)[\x22\x27]\s*:\s*[\x22\x27][^\x22\x27\r\n]{12,}[\x22\x27])|^[ \t]*(?:export[ \t]+)?(?:API[_-]?KEY|ACCESS[_-]?TOKEN|REFRESH[_-]?TOKEN|AUTH[_-]?TOKEN|CLIENT[_-]?SECRET|SECRET[_-]?KEY|PASSWORD|PASSWD|CREDENTIAL)[ \t]*=[ \t]*[A-Za-z0-9_+./-]{12,}') || { echo "FAIL: scanner error: credential" >&2; exit 1; }
if [[ -n "$credential_matches" ]]; then
  status=0
  remaining=$(printf '%s\n' "$credential_matches" | rg --no-config -v -e '[:=]\s*[\x22\x27]\{\{[^{}]+\}\}[\x22\x27]$' 2>/dev/null) || status=$?
  [[ $status -eq 0 || $status -eq 1 ]] || { echo "FAIL: scanner error: credential filter" >&2; exit 1; }
  if [[ -n "$remaining" ]]; then echo "FAIL: possible hardcoded credential found"; exit 1; fi
fi
scan_pattern "telemetry dependency or endpoint found" \
  '(?i)post''hog|amp''litude|mix''panel|seg''ment\.com|sentry_''sdk|sentry-''browser'
scan_pattern "em dash found in public documentation or GitHub template" $'\342\200\224'

echo "900API public release privacy gate passed"
