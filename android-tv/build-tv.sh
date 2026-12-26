#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "$0")" && pwd)"
export JAVA_HOME="/opt/homebrew/opt/openjdk@17/libexec/openjdk.jdk/Contents/Home"
export ANDROID_HOME="${ANDROID_HOME:-$HOME/Library/Android/sdk}"
export ANDROID_NDK_HOME="${ANDROID_NDK_HOME:-$ANDROID_HOME/ndk/27.2.12479018}"
export PATH="$JAVA_HOME/bin:$ANDROID_HOME/platform-tools:/opt/homebrew/bin:$HOME/.cargo/bin:$PATH"

echo "==> 1. Building Rust muziz-core + JNI libs (arm64-v8a + armeabi-v7a)..."
cd "$ROOT/rust"
cargo test -p muziz-core
cargo ndk -t arm64-v8a -t armeabi-v7a -P 26 -o "$ROOT/app/src/main/jniLibs" build -p muziz-android-ffi --release

echo "==> 2. Building Android TV Universal APK..."
cd "$ROOT"
gradle assembleRelease

VER="1.2.0"
OUT_DIR="/Users/datnguyen/Desktop/ytm-rs-custom/AndroidTV"
mkdir -p "$OUT_DIR"
cp "$ROOT/app/build/outputs/apk/release/app-release.apk" "$OUT_DIR/Muziz-TV-${VER}-universal.apk"
cp "$ROOT/app/build/outputs/apk/release/app-release.apk" "$OUT_DIR/Muziz-TV-universal.apk"
ls -lh "$OUT_DIR/Muziz-TV-${VER}-universal.apk" "$OUT_DIR/Muziz-TV-universal.apk"
echo "DONE: $OUT_DIR/Muziz-TV-${VER}-universal.apk"
