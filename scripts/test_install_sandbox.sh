#!/usr/bin/env sh
set -eu

REPO_ROOT=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
PACKAGE_SCRIPT="$REPO_ROOT/scripts/package-release.sh"
INSTALL_SCRIPT="$REPO_ROOT/scripts/install.sh"

WORK_DIR=$(mktemp -d "${TMPDIR:-/tmp}/dolphin-sandbox-test.XXXXXX")
HTTP_PID=""

cleanup() {
    if [ -n "$HTTP_PID" ]; then
        kill "$HTTP_PID" 2>/dev/null || true
        wait "$HTTP_PID" 2>/dev/null || true
    fi
    rm -rf "$WORK_DIR"
}
trap cleanup EXIT INT TERM

fail() {
    printf 'FAIL: %s\n' "$1" >&2
    exit 1
}

assert_file() {
    [ -f "$1" ] || fail "Expected file to exist: $1"
}

assert_not_exists() {
    [ ! -e "$1" ] && [ ! -L "$1" ] || fail "Expected path not to exist: $1"
}

assert_contains() {
    file="$1"
    pattern="$2"
    grep -F -- "$pattern" "$file" >/dev/null 2>&1 || fail "Expected '$pattern' in $file"
}

echo "[1/5] Packaging dummy release bundle..."
DUMMY_BIN="$WORK_DIR/hyperx-launcher"
cat >"$DUMMY_BIN" <<'EOF'
#!/usr/bin/env sh
echo "Dolphin Launcher 0.2.0 (abcdef123456, channel: stable)"
EOF
chmod 0755 "$DUMMY_BIN"

PKG_DIR="$WORK_DIR/pkg"
mkdir -p "$PKG_DIR"

sh "$PACKAGE_SCRIPT" \
    --binary "$DUMMY_BIN" \
    --channel stable \
    --version "0.2.0" \
    --tag "v0.2.0" \
    --commit "abcdef123456" \
    --repo "budicuy/hyperx-launcher" \
    --notes 'Test "quoted" release notes' \
    --out-dir "$PKG_DIR"

TARBALL="$PKG_DIR/dolphin-launcher-linux-x86_64.tar.gz"
assert_file "$TARBALL"
assert_file "$PKG_DIR/SHA256SUMS"
assert_file "$PKG_DIR/latest.json"

(cd "$PKG_DIR" && sha256sum -c SHA256SUMS >/dev/null) || fail "SHA256SUMS verification failed"

TAR_LIST=$(tar -tzf "$TARBALL")
for expected in \
    "dolphin-launcher/bin/dolphin-launcher" \
    "dolphin-launcher/share/applications/dolphin-launcher.desktop.in" \
    "dolphin-launcher/VERSION.txt" \
    "dolphin-launcher/share/icons/hicolor/16x16/apps/dolphin-launcher.png" \
    "dolphin-launcher/share/icons/hicolor/24x24/apps/dolphin-launcher.png" \
    "dolphin-launcher/share/icons/hicolor/32x32/apps/dolphin-launcher.png" \
    "dolphin-launcher/share/icons/hicolor/48x48/apps/dolphin-launcher.png" \
    "dolphin-launcher/share/icons/hicolor/64x64/apps/dolphin-launcher.png" \
    "dolphin-launcher/share/icons/hicolor/128x128/apps/dolphin-launcher.png" \
    "dolphin-launcher/share/icons/hicolor/256x256/apps/dolphin-launcher.png" \
    "dolphin-launcher/share/icons/hicolor/512x512/apps/dolphin-launcher.png"
do
    printf '%s\n' "$TAR_LIST" | grep -Fx -- "$expected" >/dev/null 2>&1 || fail "Missing $expected in tarball"
done

python3 - "$PKG_DIR/latest.json" <<'PY' || fail "latest.json validation failed"
import json, re, sys
with open(sys.argv[1], "r", encoding="utf-8") as f:
    data = json.load(f)
assert data["schema_version"] == 1
assert data["channel"] == "stable"
assert data["version"] == "0.2.0"
assert data["tag"] == "v0.2.0"
assert data["commit_sha"] == "abcdef123456"
assert data["asset_name"] == "dolphin-launcher-linux-x86_64.tar.gz"
assert data["download_url"].startswith("https://github.com/budicuy/hyperx-launcher/")
assert re.fullmatch(r"[0-9a-f]{64}", data["sha256"])
assert isinstance(data["size_bytes"], int) and data["size_bytes"] > 0
assert data["min_glibc"] == "2.35"
assert data["published_at"]
assert 'quoted' in data["release_notes"]
PY

echo "[2/5] Starting local HTTP server and running install.sh..."
PORT_FILE="$WORK_DIR/http_port"
python3 - "$PKG_DIR" "$PORT_FILE" >"$WORK_DIR/http.log" 2>&1 &
HTTP_PID=$!
# Wait: python3 -m http.server doesn't write PORT_FILE; let's use a tiny inline HTTP server script!
kill "$HTTP_PID" 2>/dev/null || true
wait "$HTTP_PID" 2>/dev/null || true

python3 - "$PKG_DIR" "$PORT_FILE" >"$WORK_DIR/http.log" 2>&1 <<'PY' &
import functools, http.server, os, sys
directory = sys.argv[1]
port_file = sys.argv[2]
handler = functools.partial(http.server.SimpleHTTPRequestHandler, directory=directory)
httpd = http.server.ThreadingHTTPServer(("127.0.0.1", 0), handler)
with open(port_file, "w", encoding="utf-8") as f:
    f.write(str(httpd.server_address[1]))
httpd.serve_forever()
PY
HTTP_PID=$!

i=0
while [ ! -s "$PORT_FILE" ]; do
    i=$((i + 1))
    [ "$i" -lt 50 ] || fail "Mock HTTP server failed to start"
    sleep 0.1
done
PORT=$(cat "$PORT_FILE")

python3 - "$PKG_DIR/latest.json" "$PORT" <<'PY'
import json, sys
path, port = sys.argv[1], sys.argv[2]
with open(path, "r", encoding="utf-8") as f:
    data = json.load(f)
data["download_url"] = f"http://127.0.0.1:{port}/dolphin-launcher-linux-x86_64.tar.gz"
with open(path, "w", encoding="utf-8") as f:
    json.dump(data, f, indent=2)
data_bad = dict(data)
data_bad["sha256"] = "0" * 64
with open(path.replace("latest.json", "bad-latest.json"), "w", encoding="utf-8") as f:
    json.dump(data_bad, f, indent=2)
PY

SANDBOX_HOME="$WORK_DIR/home"
SANDBOX_TMP="$WORK_DIR/tmp"
mkdir -p "$SANDBOX_HOME" "$SANDBOX_TMP"

export HOME="$SANDBOX_HOME"
export TMPDIR="$SANDBOX_TMP"
export XDG_DATA_HOME="$SANDBOX_HOME/.local/share"
export XDG_CONFIG_HOME="$SANDBOX_HOME/.config"
export XDG_CACHE_HOME="$SANDBOX_HOME/.cache"
export XDG_STATE_HOME="$SANDBOX_HOME/.local/state"
export SHELL="/bin/zsh"

sh "$INSTALL_SCRIPT" --manifest-url "http://127.0.0.1:$PORT/latest.json"

INSTALLED_BIN="$XDG_DATA_HOME/dolphin-launcher/bin/dolphin-launcher"
SYMLINK_BIN="$SANDBOX_HOME/.local/bin/dolphin-launcher"
DESKTOP_FILE="$XDG_DATA_HOME/applications/dolphin-launcher.desktop"
META_FILE="$XDG_DATA_HOME/dolphin-launcher/meta.json"

[ -x "$INSTALLED_BIN" ] || fail "Installed binary is not executable: $INSTALLED_BIN"
[ -L "$SYMLINK_BIN" ] || fail "Symlink missing: $SYMLINK_BIN"
[ "$(readlink "$SYMLINK_BIN")" = "$INSTALLED_BIN" ] || fail "Symlink target mismatch"

assert_file "$DESKTOP_FILE"
assert_contains "$DESKTOP_FILE" "Exec=$INSTALLED_BIN %u"
assert_contains "$DESKTOP_FILE" "Icon=$XDG_DATA_HOME/icons/hicolor/512x512/apps/dolphin-launcher.png"
assert_contains "$DESKTOP_FILE" "StartupWMClass=dolphin-launcher"

for sz in 16x16 24x24 32x32 48x48 64x64 128x128 256x256 512x512; do
    assert_file "$XDG_DATA_HOME/icons/hicolor/$sz/apps/dolphin-launcher.png"
done

assert_file "$META_FILE"
assert_contains "$META_FILE" '"channel": "stable"'
[ -z "$(ls -A "$SANDBOX_TMP")" ] || fail "Temp dir not cleaned after install: $SANDBOX_TMP"

echo "[3/5] Verifying SHA-256 mismatch rejection preserves existing install..."
if sh "$INSTALL_SCRIPT" --manifest-url "http://127.0.0.1:$PORT/bad-latest.json" 2>/dev/null; then
    fail "Expected install.sh to fail on SHA-256 mismatch"
fi
[ -x "$INSTALLED_BIN" ] || fail "Existing binary was removed after failed SHA-256 check"
[ -z "$(ls -A "$SANDBOX_TMP")" ] || fail "Temp dir not cleaned after failed install: $SANDBOX_TMP"

echo "[4/5] Verifying --uninstall preserves hyperx-launcher user data..."
mkdir -p \
    "$XDG_CONFIG_HOME/hyperx-launcher" \
    "$XDG_CACHE_HOME/hyperx-launcher" \
    "$XDG_STATE_HOME/hyperx-launcher" \
    "$XDG_DATA_HOME/hyperx-launcher/runners" \
    "$XDG_DATA_HOME/hyperx-launcher/runtime" \
    "$XDG_DATA_HOME/hyperx-launcher/downloads" \
    "$XDG_DATA_HOME/hyperx-launcher/games" \
    "$XDG_DATA_HOME/hyperx-launcher/prefixes/P1"

printf '{"keep":true}\n' >"$XDG_CONFIG_HOME/hyperx-launcher/config.json"
printf 'cache\n' >"$XDG_CACHE_HOME/hyperx-launcher/cache.bin"
printf 'state\n' >"$XDG_STATE_HOME/hyperx-launcher/state.log"
printf 'runner\n' >"$XDG_DATA_HOME/hyperx-launcher/runners/proton.bin"
printf 'runtime\n' >"$XDG_DATA_HOME/hyperx-launcher/runtime/rt.bin"
printf 'dl\n' >"$XDG_DATA_HOME/hyperx-launcher/downloads/dl.part"
printf '{"active":false}\n' >"$XDG_DATA_HOME/hyperx-launcher/active-session.json"
printf 'game-data\n' >"$XDG_DATA_HOME/hyperx-launcher/games/test.bin"
printf 'save-data\n' >"$XDG_DATA_HOME/hyperx-launcher/prefixes/P1/save.dat"

sh "$INSTALL_SCRIPT" --uninstall

assert_not_exists "$XDG_DATA_HOME/dolphin-launcher"
assert_not_exists "$SYMLINK_BIN"
assert_not_exists "$DESKTOP_FILE"
for sz in 16x16 24x24 32x32 48x48 64x64 128x128 256x256 512x512; do
    assert_not_exists "$XDG_DATA_HOME/icons/hicolor/$sz/apps/dolphin-launcher.png"
done

assert_file "$XDG_CONFIG_HOME/hyperx-launcher/config.json"
assert_file "$XDG_DATA_HOME/hyperx-launcher/games/test.bin"
assert_file "$XDG_DATA_HOME/hyperx-launcher/prefixes/P1/save.dat"

echo "[5/5] Verifying DOLPHIN_BUNDLE_PATH + --uninstall --purge-data spares games/ and prefixes/..."
DOLPHIN_BUNDLE_PATH="$TARBALL" DOLPHIN_CHANNEL="rolling" sh "$INSTALL_SCRIPT"
assert_file "$META_FILE"
assert_contains "$META_FILE" '"channel": "rolling"'

PURGE_OUT="$WORK_DIR/purge.out"
sh "$INSTALL_SCRIPT" --uninstall --purge-data >"$PURGE_OUT"

assert_not_exists "$XDG_DATA_HOME/dolphin-launcher"
assert_not_exists "$XDG_CONFIG_HOME/hyperx-launcher"
assert_not_exists "$XDG_CACHE_HOME/hyperx-launcher"
assert_not_exists "$XDG_STATE_HOME/hyperx-launcher"
assert_not_exists "$XDG_DATA_HOME/hyperx-launcher/runners"
assert_not_exists "$XDG_DATA_HOME/hyperx-launcher/runtime"
assert_not_exists "$XDG_DATA_HOME/hyperx-launcher/downloads"
assert_not_exists "$XDG_DATA_HOME/hyperx-launcher/active-session.json"

assert_file "$XDG_DATA_HOME/hyperx-launcher/games/test.bin"
assert_file "$XDG_DATA_HOME/hyperx-launcher/prefixes/P1/save.dat"
assert_contains "$PURGE_OUT" "$XDG_DATA_HOME/hyperx-launcher/games"
assert_contains "$PURGE_OUT" "$XDG_DATA_HOME/hyperx-launcher/prefixes"

echo "PASS: All sandbox install/uninstall tests passed."
