#!/bin/sh
# Local development bundle, useful for Finder and native accessibility tooling.
set -eu
lab_dir=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
cargo build --locked --manifest-path "$lab_dir/Cargo.toml" --bin raytrace
bundle="$lab_dir/target/Raytrace.app"
mkdir -p "$bundle/Contents/MacOS"
cp "$lab_dir/target/debug/raytrace" "$bundle/Contents/MacOS/raytrace.new"
mv -f "$bundle/Contents/MacOS/raytrace.new" "$bundle/Contents/MacOS/raytrace"
cat > "$bundle/Contents/Info.plist" <<'PLIST'
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleExecutable</key><string>raytrace</string>
<key>CFBundleIdentifier</key><string>dev.cell.raytrace</string>
<key>CFBundleName</key><string>Raytrace</string>
<key>CFBundleDisplayName</key><string>Cell Raytrace</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleVersion</key><string>1</string>
<key>NSHighResolutionCapable</key><true/>
<key>NSPrincipalClass</key><string>NSApplication</string>
</dict></plist>
PLIST
printf '%s\n' "$bundle"
