#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
cd "$ROOT_DIR"

usage() {
  cat <<'EOF'
Usage: ./dev.sh [watch] [hyperx-launcher args...]

Modes:
  ./dev.sh [args...]          Jalankan mode debug sekali (default: --mock-preset populated)
  ./dev.sh watch [args...]    Auto-rebuild & auto-restart saat file berubah
                              (watchexec -> cargo-watch -> fallback watcher bawaan)
  ./dev.sh --help             Tampilkan bantuan ini

Contoh:
  ./dev.sh
  ./dev.sh --mock-preset downloading
  ./dev.sh watch --mock-preset populated
EOF
}

if [[ "${1:-}" == "-h" || "${1:-}" == "--help" ]]; then
  usage
  exit 0
fi

WATCH_MODE=0
if [[ "${1:-}" == "watch" || "${1:-}" == "--watch" ]]; then
  WATCH_MODE=1
  shift
fi

if [[ $# -eq 0 ]]; then
  APP_ARGS=(--mock-preset populated)
else
  APP_ARGS=("$@")
fi

if [[ "$WATCH_MODE" -eq 0 ]]; then
  exec cargo run -p hyperx-launcher -- "${APP_ARGS[@]}"
fi

if command -v watchexec >/dev/null 2>&1; then
  exec watchexec -r \
    -w frontend -w backend -w shared -w assets -w Cargo.toml \
    -- cargo run -p hyperx-launcher -- "${APP_ARGS[@]}"
fi

if command -v cargo-watch >/dev/null 2>&1; then
  printf -v ESCAPED_ARGS '%q ' "${APP_ARGS[@]}"
  exec cargo watch \
    -w frontend -w backend -w shared -w assets -w Cargo.toml \
    -x "run -p hyperx-launcher -- ${ESCAPED_ARGS}"
fi

echo "[dev.sh] watchexec / cargo-watch tidak ditemukan; memakai watcher bawaan (interval 1s)."
echo "[dev.sh] Tip: pasang 'cargo install watchexec-cli' atau 'cargo install cargo-watch' untuk deteksi instan."

APP_PID=""
BUILD_PID=""
cleanup() {
  if [[ -n "$BUILD_PID" ]] && kill -0 "$BUILD_PID" 2>/dev/null; then
    kill "$BUILD_PID" 2>/dev/null || true
    wait "$BUILD_PID" 2>/dev/null || true
  fi
  BUILD_PID=""
  if [[ -n "$APP_PID" ]] && kill -0 "$APP_PID" 2>/dev/null; then
    kill "$APP_PID" 2>/dev/null || true
    wait "$APP_PID" 2>/dev/null || true
  fi
  APP_PID=""
}
trap cleanup EXIT
trap 'cleanup; exit 130' INT
trap 'cleanup; exit 143' TERM

snapshot_mtimes() {
  find frontend backend shared assets Cargo.toml \
    -type f \( -name '*.rs' -o -name '*.toml' -o -name '*.svg' -o -name '*.webp' -o -name '*.ttf' \) \
    -printf '%T@ %p\n' 2>/dev/null | sort
}

LAST_SNAP="$(snapshot_mtimes)"
launch_app() {
  cleanup
  cargo build -p hyperx-launcher &
  BUILD_PID=$!
  if wait "$BUILD_PID"; then
    BUILD_PID=""
    "$ROOT_DIR/target/debug/hyperx-launcher" "${APP_ARGS[@]}" &
    APP_PID=$!
  else
    BUILD_PID=""
    echo "[dev.sh] Build gagal. Menunggu perubahan file berikutnya..."
  fi
}

launch_app
while true; do
  sleep 1
  CUR_SNAP="$(snapshot_mtimes)"
  if [[ "$CUR_SNAP" != "$LAST_SNAP" ]]; then
    LAST_SNAP="$CUR_SNAP"
    echo "[dev.sh] Perubahan terdeteksi, membangun ulang & me-restart hyperx-launcher..."
    launch_app
  fi
done
