#!/usr/bin/env bash
# Build dist/Pouch-<version>-x86_64.exe with MinGW-w64 inside Docker.
set -euo pipefail
cd "$(dirname "$0")/.."

VERSION=$(grep -m1 '^version' Cargo.toml | cut -d'"' -f2)
IMAGE=pouch-win-builder

if ! docker image inspect "$IMAGE" >/dev/null 2>&1; then
    docker build -t "$IMAGE" packaging/windows
fi
mkdir -p target/docker-cargo dist
docker run --rm -u "$(id -u):$(id -g)" \
    -e CARGO_HOME=/cargo -e CARGO_TARGET_DIR=/src/target/windows \
    -v "$PWD/target/docker-cargo:/cargo" -v "$PWD:/src" -w /src \
    "$IMAGE" cargo build --release --target x86_64-pc-windows-gnu

cp target/windows/x86_64-pc-windows-gnu/release/pouch.exe "dist/Pouch-$VERSION-x86_64.exe"
echo "Built dist/Pouch-$VERSION-x86_64.exe"
