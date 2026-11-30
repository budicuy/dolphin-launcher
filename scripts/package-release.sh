#!/usr/bin/env sh
set -eu

SCRIPT_DIR=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
REPO_ROOT=$(CDPATH= cd -- "$SCRIPT_DIR/.." && pwd)

BINARY=""
CHANNEL="${DOLPHIN_CHANNEL:-}"
VERSION=""
TAG=""
COMMIT=""
RELEASE_DATE=""
PUBLISHED_AT=""
REPO="${DOLPHIN_REPO:-budicuy/dolphin-launcher}"
NOTES=""
OUT_DIR=""

usage() {
    cat <<'EOF'
Usage: package-release.sh --binary <path> --channel <beta|stable> --version <ver> --tag <tag> --commit <sha> --out-dir <dir> [--date <YYYYMMDD>] [--published-at <ISO8601>] [--repo <owner/repo>] [--notes <text>]
EOF
}

while [ "$#" -gt 0 ]; do
    case "$1" in
        --binary)
            BINARY="${2:-}"
            shift 2
            ;;
        --channel)
            CHANNEL="${2:-}"
            shift 2
            ;;
        --version)
            VERSION="${2:-}"
            shift 2
            ;;
        --tag)
            TAG="${2:-}"
            shift 2
            ;;
        --commit)
            COMMIT="${2:-}"
            shift 2
            ;;
        --date)
            RELEASE_DATE="${2:-}"
            shift 2
            ;;
        --published-at)
            PUBLISHED_AT="${2:-}"
            shift 2
            ;;
        --repo)
            REPO="${2:-}"
            shift 2
            ;;
        --notes)
            NOTES="${2:-}"
            shift 2
            ;;
        --out-dir)
            OUT_DIR="${2:-}"
            shift 2
            ;;
        -h|--help)
            usage
            exit 0
            ;;
        *)
            printf 'Unknown option: %s\n' "$1" >&2
            usage >&2
            exit 1
            ;;
    esac
done

[ -n "$BINARY" ] || { printf 'Missing --binary\n' >&2; exit 1; }
[ -f "$BINARY" ] || { printf 'Binary not found: %s\n' "$BINARY" >&2; exit 1; }
[ -n "$CHANNEL" ] || { printf 'Missing --channel\n' >&2; exit 1; }
[ -n "$VERSION" ] || { printf 'Missing --version\n' >&2; exit 1; }
[ -n "$TAG" ] || { printf 'Missing --tag\n' >&2; exit 1; }
[ -n "$COMMIT" ] || { printf 'Missing --commit\n' >&2; exit 1; }
[ -n "$OUT_DIR" ] || { printf 'Missing --out-dir\n' >&2; exit 1; }

case "$CHANNEL" in
    stable) MANIFEST_NAME="latest.json" ;;
    beta) MANIFEST_NAME="beta.json" ;;
    *)
        printf 'Invalid --channel: %s (expected beta or stable)\n' "$CHANNEL" >&2
        exit 1
        ;;
esac

if [ -z "$RELEASE_DATE" ]; then
    RELEASE_DATE=$(date -u +%Y%m%d)
fi
case "$RELEASE_DATE" in
    [0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9]) ;;
    *)
        printf 'Invalid --date: %s (expected 8-digit YYYYMMDD)\n' "$RELEASE_DATE" >&2
        exit 1
        ;;
esac

if [ -z "$PUBLISHED_AT" ]; then
    PUBLISHED_AT=$(date -u +"%Y-%m-%dT%H:%M:%SZ")
fi

compute_sha256() {
    file="$1"
    if command -v sha256sum >/dev/null 2>&1; then
        sha256sum "$file" | awk '{print $1}'
    elif command -v shasum >/dev/null 2>&1; then
        shasum -a 256 "$file" | awk '{print $1}'
    else
        printf 'Error: neither sha256sum nor shasum is available.\n' >&2
        exit 1
    fi
}

json_escape() {
    printf '%s' "$1" | awk '
        BEGIN { ORS = "" }
        {
            gsub(/\\/, "\\\\")
            gsub(/"/, "\\\"")
            gsub(/\t/, "\\t")
            gsub(/\r/, "\\r")
            if (NR > 1) printf "\\n"
            printf "%s", $0
        }
    '
}

STAGING=$(mktemp -d "${TMPDIR:-/tmp}/dolphin-package.XXXXXX")
trap 'rm -rf "$STAGING"' EXIT INT TERM

BUNDLE_ROOT="$STAGING/dolphin-launcher"
mkdir -p "$BUNDLE_ROOT/bin" "$BUNDLE_ROOT/share/applications" "$OUT_DIR"

cp "$BINARY" "$BUNDLE_ROOT/bin/dolphin-launcher"
chmod 0755 "$BUNDLE_ROOT/bin/dolphin-launcher"

cat >"$BUNDLE_ROOT/share/applications/dolphin-launcher.desktop.in" <<'EOF'
[Desktop Entry]
Type=Application
Version=1.5
Name=Dolphin Launcher
GenericName=Linux Game Launcher
Comment=Launch and manage PC games on Linux with Proton
Exec=@EXEC_PATH@ %u
Icon=@ICON_PATH@
Terminal=false
Categories=Game;Utility;
Keywords=game;launcher;proton;wine;dolphin;
StartupNotify=true
StartupWMClass=dolphin-launcher
EOF

ICONS_SRC="$REPO_ROOT/assets/app_icons"
for size in 16x16 24x24 32x32 48x48 64x64 128x128 256x256 512x512; do
    src_icon="$ICONS_SRC/${size}.png"
    [ -f "$src_icon" ] || { printf 'Missing icon asset: %s\n' "$src_icon" >&2; exit 1; }
    dst_dir="$BUNDLE_ROOT/share/icons/hicolor/$size/apps"
    mkdir -p "$dst_dir"
    cp "$src_icon" "$dst_dir/dolphin-launcher.png"
done

cat >"$BUNDLE_ROOT/VERSION.txt" <<EOF
version=$VERSION
channel=$CHANNEL
commit=$COMMIT
tag=$TAG
release_date=$RELEASE_DATE
published_at=$PUBLISHED_AT
EOF

ASSET_NAME="Dolphin-Launcher-x86_64-${TAG}-${RELEASE_DATE}.tar.gz"
TARBALL="$OUT_DIR/$ASSET_NAME"
tar -czf "$TARBALL" -C "$STAGING" dolphin-launcher

SHA256=$(compute_sha256 "$TARBALL" | tr '[:upper:]' '[:lower:]')
SIZE_BYTES=$(wc -c < "$TARBALL" | tr -d '[:space:]')
DOWNLOAD_URL="https://github.com/${REPO}/releases/download/${TAG}/${ASSET_NAME}"

printf '%s  %s\n' "$SHA256" "$ASSET_NAME" >"$OUT_DIR/${ASSET_NAME}.sha256"

ESC_CHANNEL=$(json_escape "$CHANNEL")
ESC_VERSION=$(json_escape "$VERSION")
ESC_TAG=$(json_escape "$TAG")
ESC_COMMIT=$(json_escape "$COMMIT")
ESC_DATE=$(json_escape "$RELEASE_DATE")
ESC_ASSET=$(json_escape "$ASSET_NAME")
ESC_URL=$(json_escape "$DOWNLOAD_URL")
ESC_SHA=$(json_escape "$SHA256")
ESC_PUBLISHED=$(json_escape "$PUBLISHED_AT")
ESC_NOTES=$(json_escape "$NOTES")

cat >"$OUT_DIR/$MANIFEST_NAME" <<EOF
{
  "schema_version": 1,
  "channel": "$ESC_CHANNEL",
  "version": "$ESC_VERSION",
  "tag": "$ESC_TAG",
  "commit_sha": "$ESC_COMMIT",
  "release_date": "$ESC_DATE",
  "asset_name": "$ESC_ASSET",
  "download_url": "$ESC_URL",
  "sha256": "$ESC_SHA",
  "size_bytes": $SIZE_BYTES,
  "min_glibc": "2.35",
  "published_at": "$ESC_PUBLISHED",
  "release_notes": "$ESC_NOTES"
}
EOF

printf 'Packaged %s (%s bytes, sha256=%s) and %s\n' "$TARBALL" "$SIZE_BYTES" "$SHA256" "$OUT_DIR/$MANIFEST_NAME"
