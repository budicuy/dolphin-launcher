#!/usr/bin/env sh
set -eu

CHANNEL="${DOLPHIN_CHANNEL:-stable}"
REPO="${DOLPHIN_REPO:-budicuy/dolphin-launcher}"
MANIFEST_URL="${DOLPHIN_MANIFEST_URL:-}"
BUNDLE_PATH="${DOLPHIN_BUNDLE_PATH:-}"
UNINSTALL=0
PURGE_DATA=0

usage() {
    cat <<'EOF'
Dolphin Launcher Installer

Usage:
  install.sh [--channel stable|rolling] [--repo owner/repo] [--manifest-url url]
  install.sh --uninstall [--purge-data]

Environment variables:
  DOLPHIN_CHANNEL       Release channel: stable (default) or rolling
  DOLPHIN_REPO          GitHub repository (default: budicuy/dolphin-launcher)
  DOLPHIN_MANIFEST_URL  Override manifest JSON URL
  DOLPHIN_BUNDLE_PATH   Install directly from a local .tar.gz bundle
EOF
}

while [ "$#" -gt 0 ]; do
    case "$1" in
        --channel)
            [ "$#" -ge 2 ] && [ -n "$2" ] || { printf 'Error: --channel requires a non-empty value.\n' >&2; exit 1; }
            CHANNEL="$2"
            shift 2
            ;;
        --repo)
            [ "$#" -ge 2 ] && [ -n "$2" ] || { printf 'Error: --repo requires a non-empty value.\n' >&2; exit 1; }
            REPO="$2"
            shift 2
            ;;
        --manifest-url)
            [ "$#" -ge 2 ] && [ -n "$2" ] || { printf 'Error: --manifest-url requires a non-empty value.\n' >&2; exit 1; }
            MANIFEST_URL="$2"
            shift 2
            ;;
        --uninstall)
            UNINSTALL=1
            shift
            ;;
        --purge-data)
            PURGE_DATA=1
            shift
            ;;
        -h|--help)
            usage
            exit 0
            ;;
        *)
            printf 'Error: unknown argument: %s\n' "$1" >&2
            usage >&2
            exit 1
            ;;
    esac
done

XDG_DATA_HOME="${XDG_DATA_HOME:-$HOME/.local/share}"
XDG_CONFIG_HOME="${XDG_CONFIG_HOME:-$HOME/.config}"
XDG_CACHE_HOME="${XDG_CACHE_HOME:-$HOME/.cache}"
XDG_STATE_HOME="${XDG_STATE_HOME:-$HOME/.local/state}"

INSTALL_ROOT="$XDG_DATA_HOME/dolphin-launcher"
BIN_DIR="$INSTALL_ROOT/bin"
INSTALLED_BIN="$BIN_DIR/dolphin-launcher"
SYMLINK_DIR="$HOME/.local/bin"
SYMLINK_PATH="$SYMLINK_DIR/dolphin-launcher"
APPLICATIONS_DIR="$XDG_DATA_HOME/applications"
DESKTOP_FILE="$APPLICATIONS_DIR/dolphin-launcher.desktop"
ICONS_HICOLOR_DIR="$XDG_DATA_HOME/icons/hicolor"

refresh_desktop_caches() {
    if command -v update-desktop-database >/dev/null 2>&1 && [ -d "$APPLICATIONS_DIR" ]; then
        update-desktop-database "$APPLICATIONS_DIR" >/dev/null 2>&1 || true
    fi
    if command -v gtk-update-icon-cache >/dev/null 2>&1 && [ -d "$ICONS_HICOLOR_DIR" ]; then
        gtk-update-icon-cache -f -t "$ICONS_HICOLOR_DIR" >/dev/null 2>&1 || true
    fi
}

do_uninstall() {
    printf 'Uninstalling Dolphin Launcher...\n'

    if [ -L "$SYMLINK_PATH" ]; then
        target=""
        if command -v readlink >/dev/null 2>&1; then
            target=$(readlink "$SYMLINK_PATH" 2>/dev/null || true)
        fi
        case "$target" in
            "$INSTALL_ROOT"*|"")
                rm -f "$SYMLINK_PATH"
                ;;
        esac
    fi

    rm -rf \
        "$INSTALL_ROOT/bin" \
        "$INSTALL_ROOT/meta.json" \
        "$INSTALL_ROOT"/.staging-*
    rmdir "$INSTALL_ROOT" 2>/dev/null || true
    rm -f "$DESKTOP_FILE"

    for size in 16x16 24x24 32x32 48x48 64x64 128x128 256x256 512x512; do
        rm -f "$ICONS_HICOLOR_DIR/$size/apps/dolphin-launcher.png"
    done

    refresh_desktop_caches

    if [ "$PURGE_DATA" -eq 1 ]; then
        DOLPHIN_DATA="$XDG_DATA_HOME/dolphin-launcher"
        rm -rf \
            "$XDG_CONFIG_HOME/dolphin-launcher" \
            "$XDG_CACHE_HOME/dolphin-launcher" \
            "$XDG_STATE_HOME/dolphin-launcher" \
            "$DOLPHIN_DATA/runners" \
            "$DOLPHIN_DATA/runtime" \
            "$DOLPHIN_DATA/downloads" \
            "$DOLPHIN_DATA/active-session.json"

        if [ -d "$DOLPHIN_DATA/games" ]; then
            printf 'Preserved games directory (not deleted): %s\n' "$DOLPHIN_DATA/games"
        fi
        if [ -d "$DOLPHIN_DATA/prefixes" ]; then
            printf 'Preserved prefixes directory (not deleted): %s\n' "$DOLPHIN_DATA/prefixes"
        fi
        rmdir "$DOLPHIN_DATA" 2>/dev/null || true
    fi

    printf 'Dolphin Launcher has been uninstalled.\n'
}

if [ "$UNINSTALL" -eq 1 ]; then
    do_uninstall
    exit 0
fi

OS_NAME=$(uname -s)
ARCH_NAME=$(uname -m)

if [ "$OS_NAME" != "Linux" ]; then
    printf 'Error: Dolphin Launcher only supports Linux (detected: %s).\n' "$OS_NAME" >&2
    exit 1
fi

if [ "$ARCH_NAME" != "x86_64" ]; then
    printf 'Error: Dolphin Launcher only supports x86_64 architecture (detected: %s).\n' "$ARCH_NAME" >&2
    exit 1
fi

case "$CHANNEL" in
    stable|rolling) ;;
    *)
        printf 'Error: invalid channel "%s" (expected "stable" or "rolling").\n' "$CHANNEL" >&2
        exit 1
        ;;
esac

if ! command -v tar >/dev/null 2>&1; then
    printf 'Error: "tar" is required to extract the release archive.\n' >&2
    exit 1
fi

download_file() {
    url="$1"
    dest="$2"
    if command -v curl >/dev/null 2>&1; then
        curl -fsSL --retry 3 "$url" -o "$dest"
    elif command -v wget >/dev/null 2>&1; then
        wget -qO "$dest" "$url"
    else
        printf 'Error: either "curl" or "wget" is required.\n' >&2
        exit 1
    fi
}

compute_sha256() {
    file="$1"
    if command -v sha256sum >/dev/null 2>&1; then
        sha256sum "$file" | awk '{print $1}'
    elif command -v shasum >/dev/null 2>&1; then
        shasum -a 256 "$file" | awk '{print $1}'
    else
        printf 'Error: either "sha256sum" or "shasum" is required.\n' >&2
        exit 1
    fi
}

# POSIX-compliant JSON string field extractor (supports whitespace/newlines).
extract_json_string() {
    file="$1"
    key="$2"
    awk -v k="$key" '
        BEGIN { RS = ""; content = "" }
        { content = content $0 }
        END {
            pat = "\"" k "\"[[:space:]]*:[[:space:]]*\""
            if (match(content, pat)) {
                rest = substr(content, RSTART + RLENGTH)
                val = ""
                escaped = 0
                for (i = 1; i <= length(rest); i++) {
                    c = substr(rest, i, 1)
                    if (escaped) {
                        val = val c
                        escaped = 0
                    } else if (c == "\\") {
                        escaped = 1
                    } else if (c == "\"") {
                        print val
                        exit 0
                    } else {
                        val = val c
                    }
                }
            }
        }
    ' "$file"
}

temp=$(mktemp -d "${TMPDIR:-/tmp}/dolphin-installer.XXXXXX")
trap 'rm -rf "$temp"' EXIT INT TERM

STAGING_DIR="$temp/staging"
mkdir -p "$STAGING_DIR"

VERSION="unknown"
COMMIT_SHA="unknown"

if [ -n "$BUNDLE_PATH" ]; then
    [ -f "$BUNDLE_PATH" ] || { printf 'Error: bundle not found at %s\n' "$BUNDLE_PATH" >&2; exit 1; }
    printf 'Installing from local bundle: %s\n' "$BUNDLE_PATH"
    tar -xzf "$BUNDLE_PATH" -C "$STAGING_DIR"
else
    if [ -z "$MANIFEST_URL" ]; then
        if [ "$CHANNEL" = "stable" ]; then
            MANIFEST_URL="https://github.com/${REPO}/releases/latest/download/latest.json"
        else
            MANIFEST_URL="https://github.com/${REPO}/releases/download/rolling/rolling.json"
        fi
    fi

    printf 'Fetching manifest from %s...\n' "$MANIFEST_URL"
    MANIFEST_FILE="$temp/manifest.json"
    download_file "$MANIFEST_URL" "$MANIFEST_FILE"

    DOWNLOAD_URL=$(extract_json_string "$MANIFEST_FILE" "download_url")
    EXPECTED_SHA=$(extract_json_string "$MANIFEST_FILE" "sha256" | tr '[:upper:]' '[:lower:]')
    VERSION=$(extract_json_string "$MANIFEST_FILE" "version")
    COMMIT_SHA=$(extract_json_string "$MANIFEST_FILE" "commit_sha")

    [ -n "$DOWNLOAD_URL" ] || { printf 'Error: manifest missing download_url.\n' >&2; exit 1; }
    [ -n "$EXPECTED_SHA" ] || { printf 'Error: manifest missing sha256.\n' >&2; exit 1; }

    TARBALL="$temp/dolphin-launcher.tar.gz"
    printf 'Downloading Dolphin Launcher %s...\n' "${VERSION:-release}"
    download_file "$DOWNLOAD_URL" "$TARBALL"

    ACTUAL_SHA=$(compute_sha256 "$TARBALL" | tr '[:upper:]' '[:lower:]')
    if [ "$ACTUAL_SHA" != "$EXPECTED_SHA" ]; then
        printf 'Error: SHA-256 verification failed!\n  Expected: %s\n  Actual:   %s\n' "$EXPECTED_SHA" "$ACTUAL_SHA" >&2
        exit 1
    fi

    tar -xzf "$TARBALL" -C "$STAGING_DIR"
fi

BUNDLE_EXTRACTED="$STAGING_DIR/dolphin-launcher"
STAGED_BIN="$BUNDLE_EXTRACTED/bin/dolphin-launcher"
if [ ! -s "$STAGED_BIN" ]; then
    printf 'Error: extracted archive is missing bin/dolphin-launcher.\n' >&2
    exit 1
fi

if [ "$VERSION" = "unknown" ] && [ -f "$BUNDLE_EXTRACTED/VERSION.txt" ]; then
    v=$(awk -F= '$1=="version"{print $2}' "$BUNDLE_EXTRACTED/VERSION.txt" | head -n 1)
    c=$(awk -F= '$1=="commit"{print $2}' "$BUNDLE_EXTRACTED/VERSION.txt" | head -n 1)
    [ -n "$v" ] && VERSION="$v"
    [ -n "$c" ] && COMMIT_SHA="$c"
fi

mkdir -p "$BIN_DIR" "$SYMLINK_DIR" "$APPLICATIONS_DIR"

cp "$STAGED_BIN" "$INSTALLED_BIN.new"
chmod 0755 "$INSTALLED_BIN.new"
mv -f "$INSTALLED_BIN.new" "$INSTALLED_BIN"

for size in 16x16 24x24 32x32 48x48 64x64 128x128 256x256 512x512; do
    src_icon="$BUNDLE_EXTRACTED/share/icons/hicolor/$size/apps/dolphin-launcher.png"
    if [ -f "$src_icon" ]; then
        dst_icon_dir="$ICONS_HICOLOR_DIR/$size/apps"
        mkdir -p "$dst_icon_dir"
        cp "$src_icon" "$dst_icon_dir/dolphin-launcher.png"
    fi
done

ICON_512="$ICONS_HICOLOR_DIR/512x512/apps/dolphin-launcher.png"
DESKTOP_TEMPLATE="$BUNDLE_EXTRACTED/share/applications/dolphin-launcher.desktop.in"

sed_escape_replacement() {
    printf '%s' "$1" | sed -e 's/\\/\\\\/g' -e 's/[&|]/\\&/g'
}

if [ -f "$DESKTOP_TEMPLATE" ]; then
    ESC_EXEC=$(sed_escape_replacement "$INSTALLED_BIN")
    ESC_ICON=$(sed_escape_replacement "$ICON_512")
    sed \
        -e "s|@EXEC_PATH@|$ESC_EXEC|g" \
        -e "s|@ICON_PATH@|$ESC_ICON|g" \
        "$DESKTOP_TEMPLATE" >"$DESKTOP_FILE"
else
    cat >"$DESKTOP_FILE" <<EOF
[Desktop Entry]
Type=Application
Version=1.5
Name=Dolphin Launcher
GenericName=Linux Game Launcher
Comment=Launch and manage PC games on Linux with Proton
Exec=$INSTALLED_BIN %u
Icon=$ICON_512
Terminal=false
Categories=Game;Utility;
Keywords=game;launcher;proton;wine;dolphin;
StartupNotify=true
StartupWMClass=dolphin-launcher
EOF
fi
chmod 0644 "$DESKTOP_FILE"

ln -sf "$INSTALLED_BIN" "$SYMLINK_PATH"

UPDATED_AT=$(date -u +"%Y-%m-%dT%H:%M:%SZ")
cat >"$INSTALL_ROOT/meta.json" <<EOF
{
  "channel": "$CHANNEL",
  "version": "$VERSION",
  "commit_sha": "$COMMIT_SHA",
  "managed_by": "install.sh",
  "updated_at": "$UPDATED_AT"
}
EOF

if command -v ldd >/dev/null 2>&1; then
    missing_libs=$(ldd "$INSTALLED_BIN" 2>/dev/null | grep "=> not found" || true)
    if [ -n "$missing_libs" ]; then
        printf '\nWarning: missing shared libraries detected for %s:\n%s\n' "$INSTALLED_BIN" "$missing_libs" >&2
        printf 'Please install the corresponding system packages for your distribution.\n' >&2
    fi
fi

refresh_desktop_caches

printf '\nDolphin Launcher (%s, channel: %s) installed to %s\n' "$VERSION" "$CHANNEL" "$INSTALLED_BIN"
printf 'Desktop entry registered at %s\n' "$DESKTOP_FILE"

case ":${PATH:-}:" in
    *":$SYMLINK_DIR:"*)
        printf 'Run "dolphin-launcher" from your terminal or launch it from your desktop menu.\n'
        ;;
    *)
        printf '\nNote: %s is not in your PATH (your desktop menu shortcut already works!).\n' "$SYMLINK_DIR"
        shell_name=$(basename "${SHELL:-sh}")
        case "$shell_name" in
            zsh)
                printf 'To add it to PATH in zsh, run:\n  echo '\''export PATH="$HOME/.local/bin:$PATH"'\'' >> ~/.zshrc\n'
                ;;
            fish)
                printf 'To add it to PATH in fish, run:\n  fish_add_path ~/.local/bin\n'
                ;;
            bash)
                printf 'To add it to PATH in bash, run:\n  echo '\''export PATH="$HOME/.local/bin:$PATH"'\'' >> ~/.bashrc\n'
                ;;
            *)
                printf 'Add %s to your PATH in your shell profile.\n' "$SYMLINK_DIR"
                ;;
        esac
        ;;
esac
