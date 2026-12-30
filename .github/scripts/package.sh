#!/usr/bin/env bash
# Puts the built programs in one archive in dist/, for the release workflow.
# Usage: package.sh <version> <system> <Rust target>...
set -euo pipefail

version=$1
system=$2
shift 2

name=taffy-$version-$system
out=dist/$name
mkdir -p "$out"
cp LICENSE README.md "$out/"
cp crates/studio-app/fonts/Inter-LICENSE.txt "$out/"

case $system in
windows-*)
    cp "target/$1/release/taffy.exe" "target/$1/release/taffy-cli.exe" "$out/"
    cli=$out/taffy-cli.exe
    ;;
linux-*)
    cp "target/$1/release/taffy" "target/$1/release/taffy-cli" "$out/"
    cli=$out/taffy-cli
    ;;
macos-*)
    app=$out/Taffy.app/Contents
    mkdir -p "$app/MacOS" "$app/Resources"
    # One program for Apple and Intel processors.
    programs=() clis=()
    for target; do
        programs+=("target/$target/release/taffy")
        clis+=("target/$target/release/taffy-cli")
    done
    lipo -create -output "$app/MacOS/taffy" "${programs[@]}"
    lipo -create -output "$out/taffy-cli" "${clis[@]}"
    cli=$out/taffy-cli

    icons=$(mktemp -d)/icon.iconset
    mkdir "$icons"
    for size in 16 32 128 256; do
        sips -z $size $size crates/studio-app/assets/icon.png --out "$icons/icon_${size}x$size.png" >/dev/null
    done
    iconutil -c icns "$icons" -o "$app/Resources/icon.icns"

    cat > "$app/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleName</key><string>Taffy</string>
    <key>CFBundleIdentifier</key><string>io.github.sirhatsley.taffy</string>
    <key>CFBundleExecutable</key><string>taffy</string>
    <key>CFBundleIconFile</key><string>icon</string>
    <key>CFBundlePackageType</key><string>APPL</string>
    <key>CFBundleShortVersionString</key><string>${version%%-*}</string>
    <key>CFBundleVersion</key><string>${version%%-*}</string>
    <key>LSMinimumSystemVersion</key><string>${MACOSX_DEPLOYMENT_TARGET:-11.0}</string>
    <key>NSHighResolutionCapable</key><true/>
</dict>
</plist>
PLIST
    plutil -lint "$app/Info.plist"
    # Not a real signature, but Apple processors run nothing without one.
    codesign --force --sign - "$out/taffy-cli"
    codesign --force --deep --sign - "$out/Taffy.app"
    ;;
*)
    echo "Unknown system: $system" >&2
    exit 1
    ;;
esac

# The programs must at least start, and read what they write.
demo=$(mktemp -d)/demo
"$cli" demo "$demo"
"$cli" check "$demo"

case $system in
windows-*) (cd dist && 7z a -tzip "$name.zip" "$name" >/dev/null) ;;
macos-*) ditto -c -k --keepParent "$out" "dist/$name.zip" ;;
*) tar -C dist -czf "dist/$name.tar.gz" "$name" ;;
esac
rm -r "$out"
ls -l dist
