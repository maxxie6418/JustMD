#!/bin/sh
set -eu
cd "$(dirname "$0")/../.."
export CARGO_TARGET_DIR="$PWD/target"
cargo build -p justmd-native --lib --release --locked
out="$CARGO_TARGET_DIR/native"
bundle="$out/JustMD Native.app"
content="$bundle/Contents"
mkdir -p "$content/MacOS" "$content/Resources"
cp native/macos/Info.plist "$content/Info.plist"
cp src-tauri/icons/icon.icns "$content/Resources/icon.icns"
compile_reader() {
    clang -Wall -O2 -fobjc-arc -framework Cocoa -framework CoreText -framework UniformTypeIdentifiers -framework ImageIO -framework CoreGraphics \
        native/macos/Reader.m native/macos/Application.m native/macos/Style.m native/macos/Chrome.m \
        native/macos/Editing.m native/macos/Instant.m native/macos/Commands.m native/macos/CellPicker.m native/macos/Recovery.m native/macos/Properties.m native/macos/FindBar.m native/macos/FileChanges.m \
        native/macos/Welcome.m native/macos/AppearancePanel.m \
        native/macos/Markup.m native/macos/CodeStyle.m native/macos/Tables.m native/macos/TableViewer.m \
        native/macos/Figures.m native/macos/Images.m \
        native/macos/Menus.m native/macos/OutlineRail.m native/macos/Workspace.m "native/macos/$1.m" "$CARGO_TARGET_DIR/release/libjustmd_native.a" -o "$2"
}
compile_reader main "$content/MacOS/JustMDNative"
codesign --force --sign - "$bundle"
codesign --verify --strict "$bundle"
if [ "${1:-}" = "--check" ]; then
    compile_reader check "$out/check-native"
    JMD_INSTANT_SAMPLE="$PWD/native/examples/instant.md" JMD_TABLE_SAMPLE="$PWD/native/examples/tables.md" "$out/check-native"
fi
echo "$bundle"
