#!/bin/sh
# Builds Hush.app for both kinds of Mac and puts it in a disk image in dist/. Runs on a Mac.
# Needs Xcode's command line tools and both Rust targets:
# `rustup target add aarch64-apple-darwin x86_64-apple-darwin`.
set -eu
cd "$(dirname "$0")/.."
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n 1)
work=target/mac
app=$work/image/Hush.app

export MACOSX_DEPLOYMENT_TARGET=11.0
# Keeps the name of your home folder out of the program.
export RUSTFLAGS="--remap-path-prefix=$PWD=hush --remap-path-prefix=$HOME=~"
export CFLAGS="-ffile-prefix-map=$HOME=~"
for target in aarch64-apple-darwin x86_64-apple-darwin; do
    cargo build --release --locked --target $target
done

rm -rf "$work"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources" dist
lipo -create -output "$app/Contents/MacOS/Hush" \
    target/aarch64-apple-darwin/release/hush target/x86_64-apple-darwin/release/hush

rustc -O packaging/icon.rs -o "$work/icon"
"$work/icon" "$work/hush.iconset"
for picture in "$work"/hush.iconset/*.png; do
    sips -s format png "$picture" --out "$picture" >/dev/null
done
iconutil -c icns "$work/hush.iconset" -o "$app/Contents/Resources/Hush.icns"

cat > "$app/Contents/Info.plist" <<END
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleName</key><string>Hush</string>
    <key>CFBundleDisplayName</key><string>Hush</string>
    <key>CFBundleIdentifier</key><string>io.github.nonvegan.hush</string>
    <key>CFBundleExecutable</key><string>Hush</string>
    <key>CFBundleIconFile</key><string>Hush</string>
    <key>CFBundlePackageType</key><string>APPL</string>
    <key>CFBundleInfoDictionaryVersion</key><string>6.0</string>
    <key>CFBundleShortVersionString</key><string>$version</string>
    <key>CFBundleVersion</key><string>$version</string>
    <key>LSMinimumSystemVersion</key><string>$MACOSX_DEPLOYMENT_TARGET</string>
    <key>LSApplicationCategoryType</key><string>public.app-category.music</string>
    <key>NSHighResolutionCapable</key><true/>
</dict>
</plist>
END
plutil -lint "$app/Contents/Info.plist"

# Not a signature with a name, which only Apple's paid program gives. But without any, Macs with
# Apple's own processors don't start a program at all.
codesign --force --sign - "$app"
codesign --verify --strict "$app"

ln -s /Applications "$work/image/Applications"
# Now and then the system still looks at the new files, and says that they are busy.
for wait in 5 10 stop; do
    hdiutil create -volname Hush -srcfolder "$work/image" -fs HFS+ -format UDZO -ov "dist/Hush-$version.dmg" && break
    [ $wait != stop ] || exit 1
    sleep $wait
done
ls -l "dist/Hush-$version.dmg"
