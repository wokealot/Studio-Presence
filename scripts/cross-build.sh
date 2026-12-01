#!/usr/bin/env bash
# Builds the Windows executable from Linux with the MinGW toolchain.
# Release builds for distribution are made on Windows by CI (MSVC); this is for development.
#
# Requires: rustup target x86_64-pc-windows-gnu and gcc-mingw-w64-x86-64.
set -euo pipefail
cd "$(dirname "$0")/../desktop"
export CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER="${CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER:-x86_64-w64-mingw32-gcc}"
exec cargo "${1:-build}" --target x86_64-pc-windows-gnu "${@:2}"
