#!/bin/bash
# Construit l'appli Mac : dist/Gaudio Rack Live.app (à lancer sur un Mac, depuis n'importe où).
set -euo pipefail
cd "$(dirname "$0")/../.."
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)

# Même version minimale que dans Info.plist, et aucun dossier personnel dans l'exécutable.
export MACOSX_DEPLOYMENT_TARGET=11.0
export RUSTFLAGS="${RUSTFLAGS:---remap-path-prefix=$HOME=~ --remap-path-prefix=$PWD=.}"
cargo build --release --locked

app="dist/Gaudio Rack Live.app"
rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp target/release/racklive "$app/Contents/MacOS/Gaudio Rack Live"
strip -S -x "$app/Contents/MacOS/Gaudio Rack Live"
cp packaging/mac/gaudio.icns LICENSE "$app/Contents/Resources/"
sed "s/@VERSION@/$version/g" packaging/mac/Info.plist > "$app/Contents/Info.plist"
plutil -lint "$app/Contents/Info.plist"

# Signature locale, sans compte Apple : obligatoire sur puce M. Sans « hardened runtime », qui
# refuserait de charger les plugins des autres marques.
codesign --force --sign - "$app"
codesign --verify --strict "$app"
echo "$app, version $version"
