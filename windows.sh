#!/bin/sh
# Builds the Windows program on Linux and puts it in dist/.
# Needs the MinGW-w64 compiler: `pacman -S mingw-w64-gcc` or `apt install gcc-mingw-w64-x86-64`.
set -eu
cd "$(dirname "$0")"
target=x86_64-pc-windows-gnu
tool=x86_64-w64-mingw32

command -v $tool-gcc >/dev/null || { echo "windows.sh: $tool-gcc not found" >&2; exit 1; }
export CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER=$tool-gcc

# Keeps the name of your home folder out of the program.
export RUSTFLAGS="--remap-path-prefix=$PWD=hush --remap-path-prefix=$HOME=~"
export CFLAGS_x86_64_pc_windows_gnu="-ffile-prefix-map=$HOME=~"

cargo build --release --locked --target $target "$@"
mkdir -p dist
cp target/$target/release/hush.exe dist/
ls -l dist/hush.exe
