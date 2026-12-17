#!/bin/sh
# Compiles worki and starts it in development mode, with hot reload for the UI.
set -eu
cd "$(dirname "$0")"

export COREPACK_ENABLE_DOWNLOAD_PROMPT=0

if [ ! -d node_modules ] || [ pnpm-lock.yaml -nt node_modules/.modules.yaml ]; then
  pnpm install --frozen-lockfile
fi

TARGET_LIMIT_GB=${WORKI_TARGET_LIMIT_GB:-20}
if [ -d target ]; then
  target_gb=$(( $(du -sk target | cut -f1) / 1024 / 1024 ))
  if [ "$target_gb" -ge "$TARGET_LIMIT_GB" ]; then
    echo "target is ${target_gb} GB (limit ${TARGET_LIMIT_GB} GB): running cargo clean"
    cargo clean
  fi
fi

# Browser access serves ui/dist, not Vite's dev server: keep it built while worki runs.
pnpm exec vite build --watch --minify false --logLevel warn &
ui_watch=$!
trap 'kill "$ui_watch" 2>/dev/null' EXIT INT TERM

pnpm tauri dev "$@"
