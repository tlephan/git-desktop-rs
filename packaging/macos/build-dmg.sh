#!/bin/bash
# Builds "Git Desktop RS.app" for Apple silicon and Intel and packs it into a
# .dmg with a link to /Applications to drag it onto.
#
#   packaging/macos/build-dmg.sh [version]
#
# The version defaults to the one in Cargo.toml. Needs the Xcode Command Line
# Tools and both Rust targets:
#
#   rustup target add aarch64-apple-darwin x86_64-apple-darwin
#
# Output: dist/git-desktop-rs-<version>-macos-universal.dmg
#
# The app is signed ad hoc, which Apple silicon requires to run it at all. It
# is not notarized (that needs a paid Apple Developer account), so macOS asks
# the user to confirm the first launch; see the README.

set -euo pipefail
cd "$(dirname "$0")/../.."

version=${1:-$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)}
# The oldest macOS that runs on Apple silicon. Cargo and the linker read it.
export MACOSX_DEPLOYMENT_TARGET=11.0

arm=aarch64-apple-darwin
intel=x86_64-apple-darwin
target_dir=${CARGO_TARGET_DIR:-target}
host=$(rustc -vV | sed -n 's/^host: //p')

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
app="$work/dmg/Git Desktop RS.app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources" dist

echo "==> Building the release binaries"
cargo build -p gd-app --release --locked --target $arm --target $intel
lipo -create -output "$app/Contents/MacOS/git-desktop-rs" \
  "$target_dir/$arm/release/git-desktop-rs" "$target_dir/$intel/release/git-desktop-rs"

echo "==> Drawing the icon"
# --target makes it reuse the dependencies built above.
cargo run -q -p gd-app --release --locked --target "$host" --example macos_iconset -- "$work/AppIcon.iconset"
iconutil -c icns -o "$app/Contents/Resources/AppIcon.icns" "$work/AppIcon.iconset"

echo "==> Bundling and signing"
sed -e "s/@VERSION@/$version/g" -e "s/@MIN_MACOS@/$MACOSX_DEPLOYMENT_TARGET/g" \
  packaging/macos/Info.plist > "$app/Contents/Info.plist"
plutil -lint -s "$app/Contents/Info.plist"
cp LICENSE "$app/Contents/Resources/"
codesign --force --sign - "$app"
codesign --verify --strict "$app"

echo "==> Creating the disk image"
ln -s /Applications "$work/dmg/Applications"
dmg="dist/git-desktop-rs-$version-macos-universal.dmg"
# hdiutil now and then fails with "Resource busy" on CI machines, so retry.
for attempt in 1 2 3; do
  hdiutil create -quiet -ov -volname "Git Desktop RS" -srcfolder "$work/dmg" -fs HFS+ -format ULMO "$dmg" && break
  [ "$attempt" -lt 3 ] || exit 1
  sleep 5
done
echo "$dmg"
