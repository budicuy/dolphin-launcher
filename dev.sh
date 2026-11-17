#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
cd "$ROOT_DIR"

usage() {
  cat <<'EOF'
Usage: ./dev.sh [watch] [--real] [--fresh] [hyperx-launcher args...]

Modes:
  ./dev.sh [args...]          Jalankan mode mock debug (default: --mock-preset populated, --features dev-mock)
  ./dev.sh --real [args...]   Jalankan backend Linux nyata tanpa mock (tanpa --features dev-mock)
  ./dev.sh --fresh [args...]  Reset bersih sebelum menjalankan launcher: hapus Proton, Steam RT,
                              prefix, cache, log, dan semua settingan (kembali ke Setup Screen)
                              TANPA menghapus data file game.
  ./dev.sh watch [args...]    Auto-rebuild & auto-restart saat file berubah
                              (watchexec -> cargo-watch -> fallback watcher bawaan)
  ./dev.sh --help             Tampilkan bantuan ini

Contoh:
  ./dev.sh
  ./dev.sh --real
  ./dev.sh --watch --real --fresh
  ./dev.sh --mock-preset downloading
  ./dev.sh watch
  ./dev.sh watch --real
  ./dev.sh watch --mock-preset populated
EOF
}

WATCH_MODE=0
REAL_MODE=0
FRESH_MODE=0
APP_ARGS=()

for arg in "$@"; do
  case "$arg" in
    -h|--help)
      usage
      exit 0
      ;;
    watch|--watch)
      WATCH_MODE=1
      ;;
    --real|real)
      REAL_MODE=1
      ;;
    --fresh|fresh)
      FRESH_MODE=1
      ;;
    *)
      APP_ARGS+=("$arg")
      ;;
  esac
done

if [[ "$FRESH_MODE" -eq 1 ]]; then
  HX_CONFIG_DIR="${XDG_CONFIG_HOME:-$HOME/.config}/hyperx-launcher"
  HX_DATA_DIR="${XDG_DATA_HOME:-$HOME/.local/share}/hyperx-launcher"
  HX_CACHE_DIR="${XDG_CACHE_HOME:-$HOME/.cache}/hyperx-launcher"
  HX_STATE_DIR="${XDG_STATE_HOME:-$HOME/.local/state}/hyperx-launcher"
  HX_UMU_DIR="${XDG_DATA_HOME:-$HOME/.local/share}/umu"

  echo "[dev.sh --fresh] Membersihkan state launcher (data game TIDAK disentuh)..."
  rm -rf \
    "$HX_CONFIG_DIR" \
    "$HX_DATA_DIR/runners" \
    "$HX_DATA_DIR/prefixes" \
    "$HX_DATA_DIR/runtime" \
    "$HX_DATA_DIR/active-session.json" \
    "$HX_UMU_DIR/steamrt3" \
    "$HX_UMU_DIR/steamrt4" \
    "$HX_CACHE_DIR" \
    "$HX_STATE_DIR"
  echo "[dev.sh --fresh] Selesai: Proton, Steam Runtime, prefix, daftar game, dan settingan direset ke Setup Screen."
fi

if [[ "$REAL_MODE" -eq 1 ]]; then
  CARGO_FEATURE_FLAGS=()
  FEATURE_STR=""
else
  CARGO_FEATURE_FLAGS=(--features dev-mock)
  FEATURE_STR="--features dev-mock"
  HAS_PRESET=0
  for a in "${APP_ARGS[@]}"; do
    if [[ "$a" == "--mock-preset" || "$a" == --mock-preset=* ]]; then
      HAS_PRESET=1
      break
    fi
  done
  if [[ "$HAS_PRESET" -eq 0 ]]; then
    APP_ARGS=(--mock-preset populated "${APP_ARGS[@]}")
  fi
fi

if [[ "$WATCH_MODE" -eq 0 ]]; then
  exec cargo run -p hyperx-launcher "${CARGO_FEATURE_FLAGS[@]}" -- "${APP_ARGS[@]}"
fi

if command -v watchexec >/dev/null 2>&1; then
  exec watchexec -r \
    -w frontend -w backend -w shared -w assets -w Cargo.toml \
    -- cargo run -p hyperx-launcher "${CARGO_FEATURE_FLAGS[@]}" -- "${APP_ARGS[@]}"
fi

if command -v cargo-watch >/dev/null 2>&1; then
  printf -v ESCAPED_ARGS '%q ' "${APP_ARGS[@]}"
  if [[ -n "$FEATURE_STR" ]]; then
    exec cargo watch \
      -w frontend -w backend -w shared -w assets -w Cargo.toml \
      -x "run -p hyperx-launcher ${FEATURE_STR} -- ${ESCAPED_ARGS}"
  else
    exec cargo watch \
      -w frontend -w backend -w shared -w assets -w Cargo.toml \
      -x "run -p hyperx-launcher -- ${ESCAPED_ARGS}"
  fi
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
  cargo build -p hyperx-launcher "${CARGO_FEATURE_FLAGS[@]}" &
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
