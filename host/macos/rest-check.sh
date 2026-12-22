#!/bin/sh
# Builds and runs rest_check.m (R4 029): sharpness and size of the frames after the screen stops moving.
# Usage: host/macos/rest-check.sh [kbit/s] [WxH] [cap QP for the first still frame, 0 = none]
set -e
cd "$(dirname "$0")"
mkdir -p ../target
xcrun clang -fobjc-arc -O2 -Wall rest_check.m -framework Foundation -framework VideoToolbox -framework CoreMedia -framework CoreVideo -framework CoreGraphics -framework CoreText -o ../target/rest_check
../target/rest_check "$@"
