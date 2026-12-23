#!/bin/sh
# Builds the Windows program and an installer for it, on Linux. The result is in dist/.
# Needs what windows.sh needs, and NSIS: `pacman -S nsis` (AUR) or `apt install nsis`.
set -eu
cd "$(dirname "$0")/.."
target=x86_64-pc-windows-gnu
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n 1)

command -v makensis >/dev/null || { echo "packaging/windows.sh: makensis not found" >&2; exit 1; }
./windows.sh

# These come with the compiler and not with Windows, so the program must not need them.
if x86_64-w64-mingw32-objdump -p dist/hush.exe | grep -iE 'DLL Name: (libgcc|libwinpthread|libstdc)'; then
    echo "packaging/windows.sh: hush.exe needs a file that Windows doesn't have" >&2
    exit 1
fi

# build.rs drew it for the program.
icon=$(ls -t $(find target/$target/release/build -name hush.ico) | head -n 1)
makensis -V2 -DVERSION="$version" -DICON="$PWD/$icon" -DPROGRAM="$PWD/dist/hush.exe" \
    -DOUT="$PWD/dist/Hush-$version-Setup.exe" packaging/windows.nsi
ls -l "dist/Hush-$version-Setup.exe"
