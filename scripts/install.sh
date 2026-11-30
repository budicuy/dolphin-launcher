#!/usr/bin/env sh
set -eu

CHANNEL="${DOLPHIN_CHANNEL:-beta}"
REPO="${DOLPHIN_REPO:-budicuy/dolphin-launcher}"
MANIFEST_URL="${DOLPHIN_MANIFEST_URL:-}"
RELEASES_API_URL="${DOLPHIN_RELEASES_API_URL:-}"
BUNDLE_PATH="${DOLPHIN_BUNDLE_PATH:-}"
UNINSTALL=0
PURGE_DATA=0

usage() {
    cat <<'EOF'
Dolphin Launcher Installer

Usage:
  install.sh [--channel beta|stable] [--repo owner/repo] [--manifest-url url]
  install.sh --uninstall [--purge-data]

Environment variables:
  DOLPHIN_CHANNEL           Release channel: beta (default) or stable (rolling aliases to beta)
  DOLPHIN_REPO              GitHub repository (default: budicuy/dolphin-launcher)
  DOLPHIN_MANIFEST_URL      Override manifest JSON URL
  DOLPHIN_RELEASES_API_URL  Override GitHub Releases API URL
  DOLPHIN_BUNDLE_PATH       Install directly from a local .tar.gz bundle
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
    rolling)
        printf 'Note: channel "rolling" is now "beta".\n'
        CHANNEL="beta"
        ;;
    beta|stable) ;;
    *)
        printf 'Error: invalid channel "%s" (expected "beta" or "stable").\n' "$CHANNEL" >&2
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

download_github_api() {
    url="$1"
    dest="$2"
    if command -v curl >/dev/null 2>&1; then
        curl -fsSL --retry 3 \
            -H "User-Agent: dolphin-launcher-installer" \
            -H "Accept: application/vnd.github+json" \
            "$url" -o "$dest"
    elif command -v wget >/dev/null 2>&1; then
        wget -q \
            --header="User-Agent: dolphin-launcher-installer" \
            --header="Accept: application/vnd.github+json" \
            -O "$dest" "$url"
    else
        printf 'Error: either "curl" or "wget" is required.\n' >&2
        exit 1
    fi
}

resolve_beta_manifest_url() {
    releases_file="$1"
    force_awk="${DOLPHIN_INSTALLER_FORCE_AWK:-0}"

    if [ "$force_awk" != "1" ] && command -v python3 >/dev/null 2>&1; then
        python3 - "$releases_file" <<'PY'
import json, sys

with open(sys.argv[1], "r", encoding="utf-8") as f:
    releases = json.load(f)

if not isinstance(releases, list):
    sys.exit(1)

def semver_key(tag):
    raw = (tag or "").lstrip("vV")
    base, sep, pre = raw.partition("-")
    parts = base.split(".")
    if len(parts) != 3 or not all(p.isdigit() for p in parts):
        return (0, 0, 0, 0, 0, "")
    maj, min_, pat = (int(p) for p in parts)
    return (1, maj, min_, pat, 1 if not sep else 0, pre)

best_key = None
best_url = ""
for rel in releases:
    if not isinstance(rel, dict):
        continue
    if rel.get("draft") is True or rel.get("prerelease") is not True:
        continue
    beta_url = ""
    for asset in rel.get("assets") or []:
        if isinstance(asset, dict) and asset.get("name") == "beta.json":
            url = asset.get("browser_download_url") or ""
            if url:
                beta_url = url
                break
    if not beta_url:
        continue
    key = (semver_key(rel.get("tag_name") or ""), rel.get("published_at") or "")
    if best_key is None or key > best_key:
        best_key = key
        best_url = beta_url

if best_url:
    print(best_url)
PY
        return 0
    fi

    if [ "$force_awk" != "1" ] && command -v jq >/dev/null 2>&1; then
        jq -r '
            def semver_pad:
                (.tag_name // "" | ltrimstr("v") | ltrimstr("V")) as $raw
                | ($raw | split("-")) as $sp
                | ($sp[0] | split(".")) as $nums
                | if ($nums | length) == 3 and ($nums | all(test("^[0-9]+$"))) then
                    [1, ($nums[0] | tonumber), ($nums[1] | tonumber), ($nums[2] | tonumber), (if ($sp | length) == 1 then 1 else 0 end), ($sp[1:] | join("-"))]
                  else
                    [0, 0, 0, 0, 0, ""]
                  end;
            [
                .[]
                | select(.draft == false and .prerelease == true)
                | . as $rel
                | (.assets // [] | map(select(.name == "beta.json" and (.browser_download_url // "") != "")) | .[0].browser_download_url) as $url
                | select($url != null)
                | { key: [semver_pad, ($rel.published_at // "")], url: $url }
            ]
            | sort_by(.key)
            | last
            | .url // empty
        ' "$releases_file"
        return 0
    fi

    # POSIX awk fallback for GitHub Releases API JSON array
    awk '
        function parse_semver(tag, out,    raw, dash, base, pre, parts) {
            raw = tag
            sub(/^[vV]/, "", raw)
            dash = index(raw, "-")
            if (dash > 0) {
                base = substr(raw, 1, dash - 1)
                pre = substr(raw, dash + 1)
            } else {
                base = raw
                pre = ""
            }
            if (split(base, parts, ".") == 3 && parts[1] ~ /^[0-9]+$/ && parts[2] ~ /^[0-9]+$/ && parts[3] ~ /^[0-9]+$/) {
                out["valid"] = 1
                out["maj"] = parts[1] + 0
                out["min"] = parts[2] + 0
                out["pat"] = parts[3] + 0
                out["clean"] = (dash == 0 ? 1 : 0)
                out["pre"] = pre
            } else {
                out["valid"] = 0
                out["maj"] = 0
                out["min"] = 0
                out["pat"] = 0
                out["clean"] = 0
                out["pre"] = ""
            }
        }
        function is_better(tag, pub, btag, bpub,    a, b) {
            if (btag == "" && bpub == "") return 1
            parse_semver(tag, a)
            parse_semver(btag, b)
            if (a["valid"] != b["valid"]) return a["valid"] > b["valid"]
            if (a["maj"] != b["maj"]) return a["maj"] > b["maj"]
            if (a["min"] != b["min"]) return a["min"] > b["min"]
            if (a["pat"] != b["pat"]) return a["pat"] > b["pat"]
            if (a["clean"] != b["clean"]) return a["clean"] > b["clean"]
            if (a["pre"] != b["pre"]) return a["pre"] > b["pre"]
            return pub > bpub
        }
        function finish_release() {
            if (cur_draft == "false" && cur_prerelease == "true" && cur_beta_url != "") {
                if (best_url == "" || is_better(cur_tag, cur_pub, best_tag, best_pub)) {
                    best_tag = cur_tag
                    best_pub = cur_pub
                    best_url = cur_beta_url
                }
            }
        }
        BEGIN {
            RS = ""
            content = ""
            best_tag = ""
            best_pub = ""
            best_url = ""
        }
        { content = content "\n" $0 }
        END {
            n = length(content)
            bdepth = 0
            adepth = 0
            in_str = 0
            esc = 0
            expect_val = 0
            cur_key = ""
            in_assets = 0
            assets_adepth = 0
            tok = ""
            in_tok = 0

            for (i = 1; i <= n; i++) {
                c = substr(content, i, 1)
                if (in_str) {
                    if (esc) {
                        str_val = str_val c
                        esc = 0
                    } else if (c == "\\") {
                        esc = 1
                    } else if (c == "\"") {
                        in_str = 0
                        if (!expect_val) {
                            cur_key = str_val
                        } else {
                            if (bdepth == 1 && !in_assets) {
                                if (cur_key == "tag_name") cur_tag = str_val
                                else if (cur_key == "published_at") cur_pub = str_val
                            } else if (in_assets && bdepth == 2) {
                                if (cur_key == "name") asset_name = str_val
                                else if (cur_key == "browser_download_url") asset_url = str_val
                            }
                            expect_val = 0
                            cur_key = ""
                        }
                    } else {
                        str_val = str_val c
                    }
                    continue
                }

                if (in_tok) {
                    if (c ~ /[a-zA-Z0-9_.-]/) {
                        tok = tok c
                        continue
                    } else {
                        if (expect_val && bdepth == 1 && !in_assets) {
                            if (cur_key == "draft") cur_draft = tok
                            else if (cur_key == "prerelease") cur_prerelease = tok
                        }
                        in_tok = 0
                        tok = ""
                        expect_val = 0
                        cur_key = ""
                    }
                }

                if (c == "\"") {
                    in_str = 1
                    str_val = ""
                } else if (c == ":") {
                    expect_val = 1
                } else if (c == ",") {
                    expect_val = 0
                    cur_key = ""
                } else if (c == "{") {
                    bdepth++
                    if (bdepth == 1) {
                        cur_tag = ""
                        cur_draft = ""
                        cur_prerelease = ""
                        cur_pub = ""
                        cur_beta_url = ""
                        in_assets = 0
                    } else if (in_assets && bdepth == 2) {
                        asset_name = ""
                        asset_url = ""
                    }
                    expect_val = 0
                    cur_key = ""
                } else if (c == "}") {
                    if (in_assets && bdepth == 2) {
                        if (asset_name == "beta.json" && asset_url != "" && cur_beta_url == "") {
                            cur_beta_url = asset_url
                        }
                    } else if (bdepth == 1) {
                        finish_release()
                    }
                    bdepth--
                    expect_val = 0
                    cur_key = ""
                } else if (c == "[") {
                    adepth++
                    if (bdepth == 1 && expect_val && cur_key == "assets") {
                        in_assets = 1
                        assets_adepth = adepth
                    }
                    expect_val = 0
                    cur_key = ""
                } else if (c == "]") {
                    if (in_assets && adepth == assets_adepth) {
                        in_assets = 0
                        assets_adepth = 0
                    }
                    adepth--
                    expect_val = 0
                    cur_key = ""
                } else if (c ~ /[a-zA-Z0-9_-]/ && expect_val) {
                    in_tok = 1
                    tok = c
                }
            }

            if (best_url != "") print best_url
        }
    ' "$releases_file"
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

validate_url() {
    url="$1"
    label="$2"
    override_active="$3"
    case "$url" in
        https://*)
            return 0
            ;;
        http://127.0.0.1*|http://localhost*)
            if [ "$override_active" -eq 1 ]; then
                return 0
            fi
            ;;
    esac
    printf 'Error: %s must use https:// (got: %s)\n' "$label" "$url" >&2
    exit 1
}

if [ -n "$BUNDLE_PATH" ]; then
    [ -f "$BUNDLE_PATH" ] || { printf 'Error: bundle not found at %s\n' "$BUNDLE_PATH" >&2; exit 1; }
    printf 'Installing from local bundle: %s\n' "$BUNDLE_PATH"
    tar -xzf "$BUNDLE_PATH" -C "$STAGING_DIR"
else
    LOCAL_OVERRIDE=0
    if [ -n "$MANIFEST_URL" ] || [ -n "$RELEASES_API_URL" ]; then
        LOCAL_OVERRIDE=1
    fi

    if [ -z "$MANIFEST_URL" ]; then
        if [ "$CHANNEL" = "stable" ]; then
            MANIFEST_URL="https://github.com/${REPO}/releases/latest/download/latest.json"
        else
            API_URL="${RELEASES_API_URL:-https://api.github.com/repos/${REPO}/releases?per_page=20}"
            validate_url "$API_URL" "Releases API URL" "$LOCAL_OVERRIDE"
            printf 'Querying beta releases from %s...\n' "$API_URL"
            RELEASES_FILE="$temp/releases.json"
            download_github_api "$API_URL" "$RELEASES_FILE"
            MANIFEST_URL=$(resolve_beta_manifest_url "$RELEASES_FILE")
            if [ -z "$MANIFEST_URL" ]; then
                printf 'Error: no beta release manifest (beta.json) found at %s\n' "$API_URL" >&2
                exit 1
            fi
        fi
    fi

    validate_url "$MANIFEST_URL" "Manifest URL" "$LOCAL_OVERRIDE"
    printf 'Fetching manifest from %s...\n' "$MANIFEST_URL"
    MANIFEST_FILE="$temp/manifest.json"
    download_file "$MANIFEST_URL" "$MANIFEST_FILE"

    DOWNLOAD_URL=$(extract_json_string "$MANIFEST_FILE" "download_url")
    EXPECTED_SHA=$(extract_json_string "$MANIFEST_FILE" "sha256" | tr '[:upper:]' '[:lower:]')
    VERSION=$(extract_json_string "$MANIFEST_FILE" "version")
    COMMIT_SHA=$(extract_json_string "$MANIFEST_FILE" "commit_sha")

    [ -n "$DOWNLOAD_URL" ] || { printf 'Error: manifest missing download_url.\n' >&2; exit 1; }
    [ -n "$EXPECTED_SHA" ] || { printf 'Error: manifest missing sha256.\n' >&2; exit 1; }
    validate_url "$DOWNLOAD_URL" "Download URL" "$LOCAL_OVERRIDE"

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
