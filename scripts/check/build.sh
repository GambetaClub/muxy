#!/bin/sh
set -e
root=$(cd "$(dirname "$0")/../.." && pwd)
build() {
  mkdir -p "$(dirname "$2")"
  if [ ! -x "$2" ] || [ "$1" -nt "$2" ]; then
    swiftc -O -swift-version 5 -suppress-warnings -o "$2" "$1"
  fi
}
build "$root/scripts/latency/main.swift" "$root/target/latency/latency"
build "$root/scripts/check/winid.swift" "$root/target/check/winid"
