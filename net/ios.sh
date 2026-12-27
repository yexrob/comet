#!/bin/sh
# Builds the phone's part of the embedded Tailscale for iPhones: net/out/libcometnet.a
set -e
cd "$(dirname "$0")"
sdk=$(xcrun --sdk iphoneos --show-sdk-path)
export GOOS=ios GOARCH=arm64 CGO_ENABLED=1
export CC="$(xcrun --sdk iphoneos --find clang) -isysroot $sdk -arch arm64 -miphoneos-version-min=15.0"
exec go build -trimpath -ldflags "-s -w" -tags ts_omit_aws,ts_omit_kube,ts_omit_ssh,ts_omit_taildrop,ts_omit_tailnetlock,ts_omit_completion -buildmode c-archive -o out/libcometnet.a ./lib
