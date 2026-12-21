#!/usr/bin/env bash
# Builds Words with More Than Friends for the iOS Simulator with HyperChad's
# UIKit toolkit, and with `--run` installs and launches it on a booted simulator.
#
#     packages/mobile/ios/build.sh [--release] [--run] [--server URL] [--cargo-config FILE]
#
# Needs Rust with the iOS targets and Xcode (MoosicBox's `nix develop .#ios`).
# `--server` sets the server the app talks to (default: the development server
# on this machine). `HYPERCHAD_TOOLKIT=<dir>` uses a local toolkit, and
# `--cargo-config` passes extra Cargo configuration (such as a `[patch]` for a
# local HyperChad checkout).
#
# The app is written to target/ios/Wwmtf.app.
set -euo pipefail

ios="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
repo="$(cd "$ios/../../.." && pwd)"
args=()
cargo_config=()
while [ $# -gt 0 ]; do
    case "$1" in
        --server) export WWMTF_SERVER_URL="$2"; shift 2 ;;
        --cargo-config) cargo_config=(--config "$2"); shift 2 ;;
        *) args+=("$1"); shift ;;
    esac
done

# The toolkit ships in the same git checkout as the `hyperchad_renderer_ios`
# crate this app links, so Cargo.lock pins the Swift and the Rust halves to one
# commit. Ask Cargo where that checkout is.
toolkit="${HYPERCHAD_TOOLKIT:-}"
if [ -z "$toolkit" ]; then
    manifest="$(cd "$repo" && cargo metadata --format-version 1 ${cargo_config[@]+"${cargo_config[@]}"} \
        | python3 -c 'import json, sys; print(next(p["manifest_path"] for p in json.load(sys.stdin)["packages"] if p["name"] == "hyperchad_renderer_ios"))')"
    toolkit="$(dirname "$manifest")/toolkit"
fi

cargo_args=()
if [ ${#cargo_config[@]} -gt 0 ]; then
    cargo_args=(--cargo-arg --config --cargo-arg "${cargo_config[1]}")
fi
exec "$toolkit/build-app.sh" \
    --workspace "$repo" \
    --crate wwmtf_mobile \
    --app "$ios" \
    --name Wwmtf \
    ${cargo_args[@]+"${cargo_args[@]}"} \
    ${args[@]+"${args[@]}"}
