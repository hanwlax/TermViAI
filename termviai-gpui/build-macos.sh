#!/bin/bash
# Build a native, locally signed app for the current Mac.
set -euo pipefail
cd "$(dirname "$0")"

# Also support a project-local rustup installation without changing the user's PATH.
if ! command -v cargo >/dev/null && [[ -x target/cargo-home/bin/cargo ]]; then
    export CARGO_HOME="$PWD/target/cargo-home"
    export RUSTUP_HOME="$PWD/target/rustup"
    export PATH="$CARGO_HOME/bin:$PATH"
fi

# Compile Metal shaders at launch so the optional Metal Toolchain isn't needed.
cargo build --locked --release --features gpui/runtime_shaders --target-dir target

out=target/release
app="$out/TermViAI.app"
contents="$app/Contents"
version=$("$out/TermViAI" --version)
version=${version#TermViAI }
mkdir -p "$contents/MacOS" "$contents/Resources"
install -m 755 "$out/TermViAI" "$contents/MacOS/TermViAI"

icons="$out/TermViAI.iconset"
mkdir -p "$icons"
for size in 16 32 128 256 512; do
    base="$icons/icon_${size}x${size}"
    sips -z "$size" "$size" ../assets/icon/termviai-icon.png --out "$base.png" >/dev/null
    sips -z "$((size * 2))" "$((size * 2))" ../assets/icon/termviai-icon.png --out "$base@2x.png" >/dev/null
done
iconutil -c icns "$icons" -o "$contents/Resources/TermViAI.icns"

cat >"$contents/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleIdentifier</key><string>com.github.hanwlax.TermViAI</string>
    <key>CFBundleName</key><string>TermViAI</string>
    <key>CFBundleExecutable</key><string>TermViAI</string>
    <key>CFBundleIconFile</key><string>TermViAI.icns</string>
    <key>CFBundlePackageType</key><string>APPL</string>
    <key>CFBundleShortVersionString</key><string>${version%%-*}</string>
    <key>CFBundleVersion</key><string>${version##*.}</string>
    <key>NSHighResolutionCapable</key><true/>
</dict>
</plist>
EOF
plutil -lint "$contents/Info.plist"
codesign --force --sign - "$app"
codesign --verify --strict "$app"
echo "Built $PWD/$app ($version)"
