#!/bin/sh
# Usage: sh test-playlists.sh /path/to/skins/*.wal
# Uses the preview binary and Qt offscreen. Does not install or copy skins.
set -eu
if [ "$#" -eq 0 ]; then
    echo "Pass one or more WAL files" >&2
    exit 2
fi
root=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
tmp=$(mktemp -d)
trap 'rm -rf -- "$tmp"' EXIT
export PATH="$HOME/.cargo/bin:$PATH"
export PKG_CONFIG_PATH="/usr/lib/qmmp/pkgconfig:${PKG_CONFIG_PATH:-}"
cargo test --manifest-path "$root/walkit/Cargo.toml" -p walkit --lib playlist_
cargo build --locked --manifest-path "$root/engine/Cargo.toml" --bin qmmp-wal
bin="${CARGO_TARGET_DIR:-$root/engine/target}/debug/qmmp-wal"
export QT_QPA_PLATFORM=offscreen QT_QPA_PLATFORMTHEME=none QT_STYLE_OVERRIDE=Fusion WAL_TEST=1
failed=0
for skin do
    printf '%s: ' "$skin"
    if [ ! -f "$skin" ]; then echo "missing"; failed=1; continue; fi
    profile=$(mktemp -d "$tmp/profile.XXXXXX")
    if HOME="$profile" XDG_CONFIG_HOME="$profile/config" XDG_DATA_HOME="$profile/data" \
       XDG_CACHE_HOME="$profile/cache" XDG_RUNTIME_DIR="$profile" \
       timeout 35 "$bin" "$skin" >"$profile/log" 2>&1 &&
       grep -q 'playlist cycle OK' "$profile/log"; then
        grep -E 'Playlist pane|playlist cycle OK' "$profile/log"
    else
        tail -n 15 "$profile/log" >&2
        failed=1
    fi
done
exit "$failed"
