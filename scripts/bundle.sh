#!/bin/bash
# Builds the installers (Windows: NSIS setup, Linux: .deb and AppImage) with
# the framewave CLI inside, plus a CLI-only archive, into dist-release/.
# Needs: Rust, Node with `npm ci` done in app/, the Tauri system libraries.
set -euo pipefail
root=$(cd "$(dirname "$0")/.." && pwd)
target=${CARGO_TARGET_DIR:-$root/target}
triple=$(rustc -vV | sed -n 's/host: //p')
version=$(sed -n 's/^version = "\(.*\)"/\1/p' "$root/Cargo.toml" | head -1)
ext=""
[[ $triple == *windows* ]] && ext=".exe"

cargo build --release -p framewave --manifest-path "$root/Cargo.toml"
bin="$root/crates/framewave-app/binaries"
mkdir -p "$bin"
cp "$target/release/framewave$ext" "$bin/framewave-$triple$ext"

# The app with the CLI next to it (Tauri's externalBin).
(cd "$root/crates/framewave-app" &&
  node "$root/app/node_modules/@tauri-apps/cli/tauri.js" build \
    --config '{"bundle":{"externalBin":["binaries/framewave"]}}')

out="$root/dist-release"
rm -rf "$out" && mkdir -p "$out"
shopt -s nullglob
for f in "$target"/release/bundle/nsis/*.exe "$target"/release/bundle/deb/*.deb "$target"/release/bundle/appimage/*.AppImage; do
  cp "$f" "$out/"
done
os=linux
[[ $triple == *windows* ]] && os=windows
[[ $triple == *apple* ]] && os=macos
arch=${triple%%-*}
stage=$(mktemp -d)
cp "$target/release/framewave$ext" "$root/README.md" "$root/LICENSE-MIT" "$root/LICENSE-APACHE" "$stage/"
python -c "import shutil,sys; shutil.make_archive(sys.argv[1], 'zip', sys.argv[2])" \
  "$out/framewave-cli-$version-$os-$arch" "$stage"
rm -rf "$stage"
ls -la "$out"
