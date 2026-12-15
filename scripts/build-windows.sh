#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/.."
VERSION=$(grep -m1 '^version' Cargo.toml | cut -d'"' -f2)
docker run --rm -v "$PWD":/src -v komtrz-cargo-registry:/usr/local/cargo/registry -w /src \
  -e CARGO_TARGET_DIR=/src/target/docker-windows rust:latest bash -ec '
    apt-get update -qq && apt-get install -y -qq mingw-w64 >/dev/null
    rustup target add x86_64-pc-windows-gnu >/dev/null
    cargo build --release --target x86_64-pc-windows-gnu'
mkdir -p dist/windows
cp target/docker-windows/x86_64-pc-windows-gnu/release/komtrz.exe dist/windows/KomtrZ.exe
(cd dist/windows && rm -f "KomtrZ-$VERSION-windows-x64.zip" && zip -q "KomtrZ-$VERSION-windows-x64.zip" KomtrZ.exe)
echo dist/windows/KomtrZ.exe
