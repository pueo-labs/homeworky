#!/bin/sh
# One-line SHA-256-verified installer for homeworky on macOS (ARM64) and Linux (x64, ARM64).
# Usage:
#   curl -fsSL https://raw.githubusercontent.com/pueo-labs/homeworky/main/install.sh | sh
# Optional environment variables:
#   HOMEWORKY_VERSION      Release tag to install (default: latest, e.g. v0.2.0)
#   HOMEWORKY_INSTALL_DIR  Destination directory (default: $HOME/.local/bin)

set -eu

REPO="pueo-labs/homeworky"
VERSION="${HOMEWORKY_VERSION:-latest}"
INSTALL_DIR="${HOMEWORKY_INSTALL_DIR:-$HOME/.local/bin}"

log() {
    printf 'homeworky-install: %s\n' "$*"
}

fail() {
    printf 'homeworky-install: error: %s\n' "$*" >&2
    exit 1
}

need_cmd() {
    command -v "$1" >/dev/null 2>&1 || fail "required command not found: $1"
}

validate_version() {
    ver="$1"
    if [ "$ver" = "latest" ]; then
        return 0
    fi
    case "$ver" in
        v*) ;;
        *) fail "HOMEWORKY_VERSION must be latest or a release tag like v0.2.0" ;;
    esac
    rest="${ver#v}"
    [ -n "$rest" ] || fail "HOMEWORKY_VERSION must be latest or a release tag like v0.2.0"
    cleaned="$(printf '%s' "$rest" | tr -d '0-9A-Za-z._+-')"
    [ -z "$cleaned" ] || fail "HOMEWORKY_VERSION must be latest or a release tag like v0.2.0"
}

detect_target() {
    os="$(uname -s)"
    arch="$(uname -m)"
    case "$os/$arch" in
        Linux/x86_64|Linux/amd64)
            printf 'linux-x64\n'
            ;;
        Linux/aarch64|Linux/arm64)
            printf 'linux-arm64\n'
            ;;
        Darwin/arm64|Darwin/aarch64)
            printf 'macos-arm64\n'
            ;;
        *)
            fail "no prebuilt release archive for $os/$arch yet; install from source with: cargo install --git https://github.com/$REPO homeworky"
            ;;
    esac
}

verify_sha256() {
    archive_file="$1"
    checksum_file="$2"
    expected="$(awk '{print $1}' "$checksum_file" | tr '[:upper:]' '[:lower:]')"
    [ -n "$expected" ] || fail "checksum file is empty or malformed"

    if command -v sha256sum >/dev/null 2>&1; then
        actual="$(sha256sum "$archive_file" | awk '{print $1}' | tr '[:upper:]' '[:lower:]')"
    elif command -v shasum >/dev/null 2>&1; then
        actual="$(shasum -a 256 "$archive_file" | awk '{print $1}' | tr '[:upper:]' '[:lower:]')"
    else
        fail "neither sha256sum nor shasum is available to verify download integrity"
    fi

    if [ "$actual" != "$expected" ]; then
        fail "SHA-256 verification failed (expected $expected, got $actual)"
    fi
    log "SHA-256 verified ($actual)"
}

download_file() {
    url="$1"
    out="$2"
    if [ -n "${GH_TOKEN:-}" ]; then
        curl -fsSL --proto '=https' --tlsv1.2 -H "Authorization: Bearer $GH_TOKEN" "$url" -o "$out"
    elif [ -n "${GITHUB_TOKEN:-}" ]; then
        curl -fsSL --proto '=https' --tlsv1.2 -H "Authorization: Bearer $GITHUB_TOKEN" "$url" -o "$out"
    else
        curl -fsSL --proto '=https' --tlsv1.2 "$url" -o "$out"
    fi
}

main() {
    need_cmd curl
    need_cmd tar
    need_cmd awk
    need_cmd tr
    validate_version "$VERSION"

    target="$(detect_target)"
    base="homeworky-$target"
    archive="$base.tar.gz"
    checksum="$base.sha256"

    if [ "$VERSION" = "latest" ]; then
        base_url="https://github.com/$REPO/releases/latest/download"
    else
        base_url="https://github.com/$REPO/releases/download/$VERSION"
    fi

    tmp_dir="$(mktemp -d)"
    trap 'rm -rf "$tmp_dir"' EXIT INT TERM

    log "Downloading $archive ($VERSION)..."
    download_file "$base_url/$archive" "$tmp_dir/$archive"
    download_file "$base_url/$checksum" "$tmp_dir/$checksum"

    verify_sha256 "$tmp_dir/$archive" "$tmp_dir/$checksum"
    if command -v gh >/dev/null 2>&1; then
        if [ -n "${GH_TOKEN:-}" ] || [ -n "${GITHUB_TOKEN:-}" ] || gh auth status >/dev/null 2>&1; then
            if [ -z "${GH_TOKEN:-}" ] && [ -n "${GITHUB_TOKEN:-}" ]; then
                GH_TOKEN="$GITHUB_TOKEN" gh attestation verify "$tmp_dir/$archive" \
                    --repo "$REPO" \
                    --signer-workflow "pueo-labs/homeworky/.github/workflows/release.yml" >/dev/null
            else
                gh attestation verify "$tmp_dir/$archive" \
                    --repo "$REPO" \
                    --signer-workflow "pueo-labs/homeworky/.github/workflows/release.yml" >/dev/null
            fi
            log "GitHub build provenance attestation verified"
        else
            log "Note: gh CLI is not authenticated (set GH_TOKEN or run gh auth login); verified SHA-256 checksum only (GitHub build provenance attestation was not checked)"
        fi
    else
        log "Note: gh CLI not found; verified SHA-256 checksum only (GitHub build provenance attestation was not checked)"
    fi

    tar -xzf "$tmp_dir/$archive" -C "$tmp_dir"
    extracted="$tmp_dir/$base"
    [ -d "$extracted" ] || fail "unexpected archive layout (missing $base/)"

    mkdir -p "$INSTALL_DIR"
    for bin in homeworky homeworky-gui homeworky-tui homeworky-mcp; do
        if [ -f "$extracted/$bin" ]; then
            cp "$extracted/$bin" "$INSTALL_DIR/$bin"
            chmod 755 "$INSTALL_DIR/$bin"
        fi
    done

    if [ "${target%%-*}" = "linux" ] && [ -d "$extracted/assets" ]; then
        apps_dir="${XDG_DATA_HOME:-$HOME/.local/share}/applications"
        icons_dir="${XDG_DATA_HOME:-$HOME/.local/share}/icons/hicolor/256x256/apps"
        mkdir -p "$apps_dir" "$icons_dir"
        if [ -f "$extracted/assets/homeworky.desktop" ]; then
            cp "$extracted/assets/homeworky.desktop" "$apps_dir/homeworky.desktop"
        fi
        if [ -f "$extracted/assets/icon.png" ]; then
            cp "$extracted/assets/icon.png" "$icons_dir/homeworky.png"
        fi
    fi

    log "Installed homeworky, homeworky-gui, homeworky-tui, and homeworky-mcp into $INSTALL_DIR"
    case ":$PATH:" in
        *":$INSTALL_DIR:"*) ;;
        *)
            log "Add $INSTALL_DIR to your PATH to run homeworky from any shell:"
            printf '  export PATH="%s:$PATH"\n' "$INSTALL_DIR"
            ;;
    esac
    if [ -x "$INSTALL_DIR/homeworky" ]; then
        "$INSTALL_DIR/homeworky" --version || true
    fi
}

main "$@"
