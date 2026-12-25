#!/bin/sh
# The program that runs the small Linux, compiled and signed:
#
#   helper.sh OUT IDENTITY [codesign's own options…]
#
# `-` signs ad hoc. Apple silicon alone: an Intel Mac runs no apps
# (src/os/macos/linux.rs says so before it is asked for).
set -eu
out="$1" identity="$2"
shift 2
here="$(cd "$(dirname "$0")" && pwd)"
service="$(plutil -extract macService raw "$here/../../names/names.json")"
xcrun swiftc -O -swift-version 5 -target arm64-apple-macos14 -warnings-as-errors "$here/helper.swift" -o "$out"
codesign --force --options runtime "$@" --identifier "$service-linux" \
  --entitlements "$here/entitlements.plist" --sign "$identity" "$out"
