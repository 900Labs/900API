#!/usr/bin/env bash
# The locked Tauri CLI reads these scripts from its linuxdeploy cache.
set -euo pipefail

cache="${XDG_CACHE_HOME:-$HOME/.cache}/tauri"
mkdir -p "$cache"
scratch="$(mktemp -d "$cache/900api-tools.XXXXXXXX")"
trap 'rm -f "$scratch"/linuxdeploy-plugin-*.sh; rmdir "$scratch"' EXIT

prepare_plugin() {
  local name="$1" revision="$2" digest="$3"
  local repo="linuxdeploy-plugin-$name"
  local file="$repo.sh"
  local api="repos/tauri-apps/$repo/contents/$file?ref=$revision"
  local delay
  for delay in 1 4 9; do
    if gh api -H 'Accept: application/vnd.github.raw+json' "$api" > "$scratch/$file"; then
      break
    fi
    sleep "$delay"
  done
  (cd "$scratch" && printf '%s  %s\n' "$digest" "$file" | shasum -a 256 -c -)
  chmod 755 "$scratch/$file"
  mv -f "$scratch/$file" "$cache/$file"
}

prepare_plugin gtk dda522bce37387f1b853d9095713bfaa924c8423 \
  7804c9eef13e59bf2783aad9882ef9db8f3f3f9e8d631874b1d348d550a3693f
prepare_plugin gstreamer 2a2e67491c32995a3f279ad0ecbe77abd512b42a \
  c107b49d84edbffc6ab226ed1007e0626a4f7aa2c3a36b7782bef62351d49e94
