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

echo "[1/6] Packaging dummy beta and stable release bundles..."
DUMMY_BIN_OLD="$WORK_DIR/dolphin-launcher-old"
cat >"$DUMMY_BIN_OLD" <<'EOF'
#!/usr/bin/env sh
echo "Dolphin Launcher 0.1.0 (aaaa11111111, channel: beta, date: 20261130)"
EOF
chmod 0755 "$DUMMY_BIN_OLD"

DUMMY_BIN_NEW="$WORK_DIR/dolphin-launcher-new"
cat >"$DUMMY_BIN_NEW" <<'EOF'
#!/usr/bin/env sh
echo "Dolphin Launcher 0.1.0 (bbbb22222222, channel: beta, date: 20261201)"
EOF
chmod 0755 "$DUMMY_BIN_NEW"

DUMMY_BIN_STABLE="$WORK_DIR/dolphin-launcher-stable"
cat >"$DUMMY_BIN_STABLE" <<'EOF'
#!/usr/bin/env sh
echo "Dolphin Launcher 1.0.0 (cccc33333333, channel: stable, date: 20261130)"
EOF
chmod 0755 "$DUMMY_BIN_STABLE"

PKG_OLD_DIR="$WORK_DIR/pkg-old"
PKG_NEW_DIR="$WORK_DIR/pkg-new"
PKG_STABLE_DIR="$WORK_DIR/pkg-stable"
mkdir -p "$PKG_OLD_DIR" "$PKG_NEW_DIR" "$PKG_STABLE_DIR"

sh "$PACKAGE_SCRIPT" \
    --binary "$DUMMY_BIN_OLD" \
    --channel beta \
    --version "0.1.0" \
    --tag "v0.1.0" \
    --commit "aaaa11111111" \
    --date "20261130" \
    --published-at "2026-11-30T01:00:00Z" \
    --repo "budicuy/dolphin-launcher" \
    --notes 'Test "quoted" beta release notes (20261130)' \
    --out-dir "$PKG_OLD_DIR"

BETA_ASSET_OLD="Dolphin-Launcher-x86_64-v0.1.0-20261130.tar.gz"
TARBALL_OLD="$PKG_OLD_DIR/$BETA_ASSET_OLD"
assert_file "$TARBALL_OLD"
assert_file "$PKG_OLD_DIR/${BETA_ASSET_OLD}.sha256"
assert_file "$PKG_OLD_DIR/beta.json"

(cd "$PKG_OLD_DIR" && sha256sum -c "${BETA_ASSET_OLD}.sha256" >/dev/null) || fail "Beta old .sha256 verification failed"

TAR_LIST=$(tar -tzf "$TARBALL_OLD")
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

VERSION_TXT=$(tar -xOzf "$TARBALL_OLD" "dolphin-launcher/VERSION.txt")
printf '%s\n' "$VERSION_TXT" | grep -Fx -- "release_date=20261130" >/dev/null 2>&1 || fail "Missing release_date=20261130 in VERSION.txt"
printf '%s\n' "$VERSION_TXT" | grep -Fx -- "published_at=2026-11-30T01:00:00Z" >/dev/null 2>&1 || fail "Missing published_at in VERSION.txt"

python3 - "$PKG_OLD_DIR/beta.json" <<'PY' || fail "beta.json validation failed"
import json, re, sys
with open(sys.argv[1], "r", encoding="utf-8") as f:
    data = json.load(f)
assert data["schema_version"] == 1
assert data["channel"] == "beta"
assert data["version"] == "0.1.0"
assert data["tag"] == "v0.1.0"
assert data["commit_sha"] == "aaaa11111111"
assert data["release_date"] == "20261130"
assert data["asset_name"] == "Dolphin-Launcher-x86_64-v0.1.0-20261130.tar.gz"
assert data["download_url"].startswith("https://github.com/budicuy/dolphin-launcher/")
assert re.fullmatch(r"[0-9a-f]{64}", data["sha256"])
assert isinstance(data["size_bytes"], int) and data["size_bytes"] > 0
assert data["min_glibc"] == "2.35"
assert data["published_at"] == "2026-11-30T01:00:00Z"
assert 'quoted' in data["release_notes"]
PY

sh "$PACKAGE_SCRIPT" \
    --binary "$DUMMY_BIN_NEW" \
    --channel beta \
    --version "0.1.0" \
    --tag "v0.1.0" \
    --commit "bbbb22222222" \
    --date "20261201" \
    --published-at "2026-12-01T01:00:00Z" \
    --repo "budicuy/dolphin-launcher" \
    --notes "Newer beta release (20261201)" \
    --out-dir "$PKG_NEW_DIR"

BETA_ASSET_NEW="Dolphin-Launcher-x86_64-v0.1.0-20261201.tar.gz"
assert_file "$PKG_NEW_DIR/$BETA_ASSET_NEW"
assert_file "$PKG_NEW_DIR/${BETA_ASSET_NEW}.sha256"
assert_file "$PKG_NEW_DIR/beta.json"

sh "$PACKAGE_SCRIPT" \
    --binary "$DUMMY_BIN_STABLE" \
    --channel stable \
    --version "1.0.0" \
    --tag "v1.0.0" \
    --commit "cccc33333333" \
    --date "20261130" \
    --published-at "2026-11-30T10:00:00Z" \
    --repo "budicuy/dolphin-launcher" \
    --notes "Stable release" \
    --out-dir "$PKG_STABLE_DIR"

STABLE_ASSET="Dolphin-Launcher-x86_64-v1.0.0-20261130.tar.gz"
assert_file "$PKG_STABLE_DIR/$STABLE_ASSET"
assert_file "$PKG_STABLE_DIR/${STABLE_ASSET}.sha256"
assert_file "$PKG_STABLE_DIR/latest.json"

echo "[2/6] Starting local HTTP server for manifest & GitHub Releases API mock..."
HTTP_ROOT="$WORK_DIR/http"
mkdir -p "$HTTP_ROOT/old" "$HTTP_ROOT/new" "$HTTP_ROOT/stable"
cp "$PKG_OLD_DIR/$BETA_ASSET_OLD" "$PKG_OLD_DIR/beta.json" "$HTTP_ROOT/old/"
cp "$PKG_NEW_DIR/$BETA_ASSET_NEW" "$PKG_NEW_DIR/beta.json" "$HTTP_ROOT/new/"
cp "$PKG_STABLE_DIR/$STABLE_ASSET" "$PKG_STABLE_DIR/latest.json" "$HTTP_ROOT/stable/"

PORT_FILE="$WORK_DIR/http_port"

python3 - "$HTTP_ROOT" "$PORT_FILE" >"$WORK_DIR/http.log" 2>&1 <<'PY' &
import functools, http.server, sys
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

python3 - "$HTTP_ROOT" "$PORT" "$BETA_ASSET_OLD" "$BETA_ASSET_NEW" "$STABLE_ASSET" <<'PY'
import json, os, sys
root, port, old_asset, new_asset, stable_asset = sys.argv[1:6]

def patch_manifest(path, url):
    with open(path, "r", encoding="utf-8") as f:
        data = json.load(f)
    data["download_url"] = url
    with open(path, "w", encoding="utf-8") as f:
        json.dump(data, f, indent=2)
    return data

patch_manifest(os.path.join(root, "old", "beta.json"), f"http://127.0.0.1:{port}/old/{old_asset}")
patch_manifest(os.path.join(root, "new", "beta.json"), f"http://127.0.0.1:{port}/new/{new_asset}")
stable_data = patch_manifest(os.path.join(root, "stable", "latest.json"), f"http://127.0.0.1:{port}/stable/{stable_asset}")

bad_data = dict(stable_data)
bad_data["sha256"] = "0" * 64
with open(os.path.join(root, "stable", "bad-latest.json"), "w", encoding="utf-8") as f:
    json.dump(bad_data, f, indent=2)

releases = [
    {
        "tag_name": "v9.9.9",
        "draft": True,
        "prerelease": True,
        "published_at": "2026-12-31T00:00:00Z",
        "assets": [
            {
                "name": "beta.json",
                "browser_download_url": f"http://127.0.0.1:{port}/old/beta.json",
            }
        ],
    },
    {
        "tag_name": "v1.0.0",
        "draft": False,
        "prerelease": False,
        "published_at": "2026-12-15T00:00:00Z",
        "assets": [
            {
                "name": "beta.json",
                "browser_download_url": f"http://127.0.0.1:{port}/old/beta.json",
            }
        ],
    },
    {
        "tag_name": "v0.1.0",
        "draft": False,
        "prerelease": True,
        "published_at": "2026-11-30T01:00:00Z",
        "assets": [
            {
                "name": "beta.json",
                "browser_download_url": f"http://127.0.0.1:{port}/old/beta.json",
            }
        ],
    },
    {
        "tag_name": "v0.1.0",
        "draft": False,
        "prerelease": True,
        "published_at": "2026-12-01T01:00:00Z",
        "assets": [
            {
                "name": "beta.json",
                "browser_download_url": f"http://127.0.0.1:{port}/new/beta.json",
            }
        ],
    },
]
with open(os.path.join(root, "releases.json"), "w", encoding="utf-8") as f:
    json.dump(releases, f, indent=2)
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

INSTALLED_BIN="$XDG_DATA_HOME/dolphin-launcher/bin/dolphin-launcher"
SYMLINK_BIN="$SANDBOX_HOME/.local/bin/dolphin-launcher"
DESKTOP_FILE="$XDG_DATA_HOME/applications/dolphin-launcher.desktop"
META_FILE="$XDG_DATA_HOME/dolphin-launcher/meta.json"

echo "[3/6] Verifying GitHub Releases API beta selection (python3 + DOLPHIN_INSTALLER_FORCE_AWK=1)..."
DOLPHIN_RELEASES_API_URL="http://127.0.0.1:$PORT/releases.json" \
    sh "$INSTALL_SCRIPT" --channel beta

[ -x "$INSTALLED_BIN" ] || fail "Installed binary is not executable: $INSTALLED_BIN"
BIN_OUT=$("$INSTALLED_BIN")
printf '%s\n' "$BIN_OUT" | grep -F -- "20261201" >/dev/null 2>&1 || fail "python3 path did not select newest 20261201 beta release (got: $BIN_OUT)"
assert_contains "$META_FILE" '"channel": "beta"'
assert_contains "$META_FILE" '"commit_sha": "bbbb22222222"'
[ -z "$(ls -A "$SANDBOX_TMP")" ] || fail "Temp dir not cleaned after python3 beta install: $SANDBOX_TMP"

rm -f "$INSTALLED_BIN" "$META_FILE"
DOLPHIN_RELEASES_API_URL="http://127.0.0.1:$PORT/releases.json" \
DOLPHIN_INSTALLER_FORCE_AWK=1 \
    sh "$INSTALL_SCRIPT" --channel beta

[ -x "$INSTALLED_BIN" ] || fail "Installed binary is not executable after awk install"
BIN_OUT_AWK=$("$INSTALLED_BIN")
printf '%s\n' "$BIN_OUT_AWK" | grep -F -- "20261201" >/dev/null 2>&1 || fail "awk fallback path did not select newest 20261201 beta release (got: $BIN_OUT_AWK)"
assert_contains "$META_FILE" '"channel": "beta"'
assert_contains "$META_FILE" '"commit_sha": "bbbb22222222"'
[ -z "$(ls -A "$SANDBOX_TMP")" ] || fail "Temp dir not cleaned after awk beta install: $SANDBOX_TMP"

echo "[4/6] Verifying --manifest-url stable install and SHA-256 mismatch rejection..."
sh "$INSTALL_SCRIPT" --channel stable --manifest-url "http://127.0.0.1:$PORT/stable/latest.json"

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

if sh "$INSTALL_SCRIPT" --channel stable --manifest-url "http://127.0.0.1:$PORT/stable/bad-latest.json" 2>/dev/null; then
    fail "Expected install.sh to fail on SHA-256 mismatch"
fi
[ -x "$INSTALLED_BIN" ] || fail "Existing binary was removed after failed SHA-256 check"
[ -z "$(ls -A "$SANDBOX_TMP")" ] || fail "Temp dir not cleaned after failed install: $SANDBOX_TMP"

echo "[5/6] Verifying --uninstall preserves dolphin-launcher user data..."
mkdir -p \
    "$XDG_CONFIG_HOME/dolphin-launcher" \
    "$XDG_CACHE_HOME/dolphin-launcher" \
    "$XDG_STATE_HOME/dolphin-launcher" \
    "$XDG_DATA_HOME/dolphin-launcher/runners" \
    "$XDG_DATA_HOME/dolphin-launcher/runtime" \
    "$XDG_DATA_HOME/dolphin-launcher/downloads" \
    "$XDG_DATA_HOME/dolphin-launcher/games" \
    "$XDG_DATA_HOME/dolphin-launcher/prefixes/P1"

printf '{"keep":true}\n' >"$XDG_CONFIG_HOME/dolphin-launcher/config.json"
printf 'cache\n' >"$XDG_CACHE_HOME/dolphin-launcher/cache.bin"
printf 'state\n' >"$XDG_STATE_HOME/dolphin-launcher/state.log"
printf 'runner\n' >"$XDG_DATA_HOME/dolphin-launcher/runners/proton.bin"
printf 'runtime\n' >"$XDG_DATA_HOME/dolphin-launcher/runtime/rt.bin"
printf 'dl\n' >"$XDG_DATA_HOME/dolphin-launcher/downloads/dl.part"
printf '{"active":false}\n' >"$XDG_DATA_HOME/dolphin-launcher/active-session.json"
printf 'game-data\n' >"$XDG_DATA_HOME/dolphin-launcher/games/test.bin"
printf 'save-data\n' >"$XDG_DATA_HOME/dolphin-launcher/prefixes/P1/save.dat"

sh "$INSTALL_SCRIPT" --uninstall

assert_not_exists "$XDG_DATA_HOME/dolphin-launcher/bin"
assert_not_exists "$XDG_DATA_HOME/dolphin-launcher/meta.json"
assert_not_exists "$SYMLINK_BIN"
assert_not_exists "$DESKTOP_FILE"
for sz in 16x16 24x24 32x32 48x48 64x64 128x128 256x256 512x512; do
    assert_not_exists "$XDG_DATA_HOME/icons/hicolor/$sz/apps/dolphin-launcher.png"
done

assert_file "$XDG_CONFIG_HOME/dolphin-launcher/config.json"
assert_file "$XDG_DATA_HOME/dolphin-launcher/games/test.bin"
assert_file "$XDG_DATA_HOME/dolphin-launcher/prefixes/P1/save.dat"

echo "[6/6] Verifying DOLPHIN_BUNDLE_PATH + rolling->beta alias + --uninstall --purge-data..."
ALIAS_OUT="$WORK_DIR/alias.out"
DOLPHIN_BUNDLE_PATH="$TARBALL_OLD" DOLPHIN_CHANNEL="rolling" sh "$INSTALL_SCRIPT" >"$ALIAS_OUT"
assert_file "$META_FILE"
assert_contains "$META_FILE" '"channel": "beta"'
assert_contains "$ALIAS_OUT" 'Note: channel "rolling" is now "beta".'

PURGE_OUT="$WORK_DIR/purge.out"
sh "$INSTALL_SCRIPT" --uninstall --purge-data >"$PURGE_OUT"

assert_not_exists "$XDG_DATA_HOME/dolphin-launcher/bin"
assert_not_exists "$XDG_DATA_HOME/dolphin-launcher/meta.json"
assert_not_exists "$XDG_CONFIG_HOME/dolphin-launcher"
assert_not_exists "$XDG_CACHE_HOME/dolphin-launcher"
assert_not_exists "$XDG_STATE_HOME/dolphin-launcher"
assert_not_exists "$XDG_DATA_HOME/dolphin-launcher/runners"
assert_not_exists "$XDG_DATA_HOME/dolphin-launcher/runtime"
assert_not_exists "$XDG_DATA_HOME/dolphin-launcher/downloads"
assert_not_exists "$XDG_DATA_HOME/dolphin-launcher/active-session.json"

assert_file "$XDG_DATA_HOME/dolphin-launcher/games/test.bin"
assert_file "$XDG_DATA_HOME/dolphin-launcher/prefixes/P1/save.dat"
assert_contains "$PURGE_OUT" "$XDG_DATA_HOME/dolphin-launcher/games"
assert_contains "$PURGE_OUT" "$XDG_DATA_HOME/dolphin-launcher/prefixes"

echo "PASS: All sandbox install/uninstall tests passed."
