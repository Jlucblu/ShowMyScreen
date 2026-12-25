#!/bin/sh
# Builds the Windows host on a Mac: host/windows/build.sh [cargo arguments, default: build --release --locked]
# On Windows itself plain `cargo build --release` does. The compilers live in toolchain/windows (not in git):
#   llvm-mingw   github.com/mstorsjo/llvm-mingw, the "ucrt-macos-universal" archive, unpacked there
#   rustup       RUSTUP_HOME=toolchain/windows/rustup CARGO_HOME=toolchain/windows/cargo,
#                rustup-init --no-modify-path --profile minimal -t x86_64-pc-windows-gnullvm
set -e
cd "$(dirname "$0")/.."
tools="$(cd ../toolchain/windows && pwd)"
mingw="$(ls -d "$tools"/llvm-mingw-*/bin | tail -1)"
target=x86_64-pc-windows-gnullvm
export RUSTUP_HOME="$tools/rustup" CARGO_HOME="$tools/cargo" CARGO_TARGET_DIR="$tools/target"
export PATH="$tools/cargo/bin:$mingw:$PATH"
export CC_x86_64_pc_windows_gnullvm=x86_64-w64-mingw32-clang AR_x86_64_pc_windows_gnullvm=llvm-ar
export CARGO_TARGET_X86_64_PC_WINDOWS_GNULLVM_LINKER=x86_64-w64-mingw32-clang
[ $# -gt 0 ] || set -- build --release --locked
cargo "$@" --target $target
echo "in $tools/target/$target"
