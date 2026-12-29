#!/bin/sh
# Xcode build phase. Each platform gets its own Rust library in DerivedData.
set -eu
cd "$SRCROOT"
export PATH="$HOME/.cargo/bin:/opt/homebrew/bin:/usr/local/bin:$PATH"
case "$PLATFORM_NAME:$ARCHS" in
  iphoneos:arm64) target=aarch64-apple-ios ;;
  iphonesimulator:arm64) target=aarch64-apple-ios-sim ;;
  iphonesimulator:x86_64) target=x86_64-apple-ios ;;
  *) echo "error: Unsupported iOS target $PLATFORM_NAME:$ARCHS"; exit 1 ;;
esac
export CARGO_TARGET_DIR="$DERIVED_FILE_DIR/Rust"
cargo build --manifest-path bridge/Cargo.toml --locked --release --target "$target"
cp "$CARGO_TARGET_DIR/$target/release/libjustmd_ios.a" "$DERIVED_FILE_DIR/libjustmd_ios.a"
node build-reader.mjs "$TARGET_BUILD_DIR/$UNLOCALIZED_RESOURCES_FOLDER_PATH/Reader"
