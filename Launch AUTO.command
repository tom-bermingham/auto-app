#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")"
export PATH="$HOME/.cargo/bin:/opt/homebrew/bin:/usr/local/bin:$PATH"
case "$(uname -s)-$(uname -m)" in
    Darwin-arm64) platform=macos-arm64 ;;
    Linux-x86_64) platform=linux-x64 ;;
    Linux-aarch64) platform=linux-arm64 ;;
    *) platform=other ;;
esac
if [[ -x "bin/$platform/auto" ]]; then exec "bin/$platform/auto" "$@"; fi
if [[ ! -x target/release/auto ]]; then
    if [[ $platform == macos-arm64 ]] && ! xcode-select -p >/dev/null 2>&1; then
        echo "Run xcode-select --install in Terminal to install Apple’s command line tools, then open this file again." >&2
        exit 1
    fi
    if command -v rustup >/dev/null; then
        version="$(cat scripts/rust-version)"
        if ! rustup run "$version" rustc --version 2>/dev/null; then
            echo "Preparing Rust $version for this project. Your default toolchain stays unchanged."
            if ! rustup toolchain install "$version" --profile minimal; then
                echo "The pinned compiler is unavailable. Checking the stable Rust toolchain."
                version=stable
                if ! rustup run stable rustc --version 2>/dev/null | awk -F'[ .]' '$2>1 || ($2==1 && $3>=91) {ok=1} END {exit !ok}'; then
                    rustup toolchain install stable --profile minimal
                fi
            fi
        fi
        export RUSTUP_TOOLCHAIN="$version"
    fi
    if ! command -v cargo >/dev/null || ! rustc --version | awk -F'[ .]' '$2>1 || ($2==1 && $3>=91) {ok=1} END {exit !ok}'; then
        echo "This source build needs Rust 1.91 or newer. Install rustup from https://rustup.rs/ and open this file again." >&2
        exit 1
    fi
    if [[ ! -s web/dist/index.html || ! -d web/dist/assets ]]; then
        npm --prefix web ci --no-audit --no-fund
        npm --prefix web run build
    fi
    echo "Building AUTO 2.5. The first build downloads dependencies and can take several minutes."
    cargo build --locked --release -p auto-server --target-dir target
fi
echo "Opening AUTO. Keep this window open while you work. Press Control-C here to stop the host."
exec ./target/release/auto "$@"
