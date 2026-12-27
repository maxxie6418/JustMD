#!/bin/sh
set -eu
cd "$(dirname "$0")"
export CARGO_TARGET_DIR="${1:?Supply an absolute build directory}"
cargo build --release --locked --offline
clang -O2 -fobjc-arc -c Reader.m -o "$CARGO_TARGET_DIR/Main.o"
clang++ -std=c++17 -O2 -fobjc-arc -framework Cocoa "$CARGO_TARGET_DIR/Main.o" LabReader.mm \
    "$CARGO_TARGET_DIR/release/libinstant_reader.a" -o "$CARGO_TARGET_DIR/LabReader"
