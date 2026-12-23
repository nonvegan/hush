#!/bin/sh
# Builds the part that the app shares with the desktop program, and writes the Kotlin side of it.
# Gradle runs this. Needs the Rust target (`rustup target add aarch64-linux-android`) and the NDK in
# ANDROID_NDK_HOME. With "mock" it builds for this computer, with made-up music, for the tests.
set -eu
cd "$(dirname "$0")/.."
out=android/app/build/core

# Keeps the name of your home folder out of the app.
export RUSTFLAGS="--remap-path-prefix=$PWD=hush --remap-path-prefix=$HOME=~"
if [ "${1-}" = mock ]; then
    cargo build --locked -p hush-android --features mock,bindgen
    mkdir -p $out/mock
    cp target/debug/libhush_android.so $out/mock/
    target/debug/bindgen generate --library target/debug/libhush_android.so --language kotlin \
        --no-format --out-dir $out/kotlin
    exit
fi
target=aarch64-linux-android
tools=$(echo "${ANDROID_NDK_HOME:?}"/toolchains/llvm/prebuilt/*/bin)
export CC_aarch64_linux_android="$tools/${target}26-clang"
export AR_aarch64_linux_android="$tools/llvm-ar"
export CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER="$CC_aarch64_linux_android"
export CFLAGS_aarch64_linux_android="-ffile-prefix-map=$HOME=~"
# Newer phones load programs in pieces of 16 kB.
export RUSTFLAGS="$RUSTFLAGS -Clink-arg=-Wl,-z,max-page-size=16384"
cargo build --release --locked -p hush-android --target $target
mkdir -p $out/jni/arm64-v8a
cp target/$target/release/libhush_android.so $out/jni/arm64-v8a/
