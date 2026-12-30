#!/bin/sh
# Install the matching GitHub Release binary. No Rust toolchain or sudo needed.
set -eu

fail() { printf 'ji: %s\n' "$*" >&2; exit 1; }

fetch() {
    if [ -n "${JI_ASSET_DIR:-}" ]; then
        cp "$JI_ASSET_DIR/$1" "$tmp/$1"
    else
        curl -fsSL --proto '=https' --proto-redir '=https' --retry 3 "$url/$1" -o "$tmp/$1"
    fi
}

main() {
    case $(uname -s) in
        Linux) os=linux ;;
        Darwin) os=macos ;;
        *) fail 'Unsupported OS. On Windows use install.ps1.' ;;
    esac
    case $(uname -m) in
        x86_64|amd64) arch=x86_64 ;;
        arm64|aarch64) arch=aarch64 ;;
        *) fail "Unsupported architecture: $(uname -m)" ;;
    esac
    asset=ji-$os-$arch
    url=https://github.com/ashawkey/ji/releases
    if [ -n "${JI_VERSION:-}" ]; then
        printf '%s\n' "$JI_VERSION" | grep -Eq '^v[0-9]+\.[0-9]+\.[0-9]+$' || fail 'Expected JI_VERSION=vX.Y.Z'
        url=$url/download/$JI_VERSION
    else
        url=$url/latest/download
    fi

    dir=${JI_INSTALL_DIR:-"$HOME/.local/bin"}
    mkdir -p "$dir"
    [ ! -d "$dir/ji" ] || fail "$dir/ji is a directory"
    tmp=$(mktemp -d "$dir/.ji.XXXXXXXX")
    trap 'rm -rf "$tmp"' EXIT
    trap 'exit 1' HUP INT TERM
    fetch SHA256SUMS
    fetch "$asset"
    expected=$(awk -v name="$asset" '$2 == name {print $1}' "$tmp/SHA256SUMS")
    if command -v sha256sum >/dev/null 2>&1; then
        digest=$(sha256sum < "$tmp/$asset")
    elif command -v shasum >/dev/null 2>&1; then
        digest=$(shasum -a 256 < "$tmp/$asset")
    else
        fail 'Install sha256sum or shasum to verify the download.'
    fi
    [ "${digest%% *}" = "$expected" ] || fail "SHA-256 mismatch for $asset"
    chmod 755 "$tmp/$asset"
    mv -f "$tmp/$asset" "$dir/ji"
    printf 'Installed %s/ji\n' "$dir"
    case :$PATH: in
        *:"$dir":*) ;;
        *) printf 'Add %s to PATH or run "%s/ji" directly.\n' "$dir" "$dir" ;;
    esac
}

main
