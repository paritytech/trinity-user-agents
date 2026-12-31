#!/bin/sh
# Download the WASI SDK release `make worker-module` compiles QuickJS with, check it
# against the checksum pinned here, and unpack it under the given directory as
# wasi-sdk-<version>.
# Usage: scripts/install-wasi-sdk.sh <version> <directory>
set -eu

version="$1"
directory="$2"

case "$(uname -s)-$(uname -m)" in
	Linux-x86_64) platform=x86_64-linux ;;
	Linux-aarch64) platform=arm64-linux ;;
	Darwin-arm64) platform=arm64-macos ;;
	*)
		echo "no WASI SDK is pinned for $(uname -s) $(uname -m): install WASI SDK $version and set WASI_SDK" >&2
		exit 1
		;;
esac

# Checksums of wasi-sdk-<version>-<platform>.tar.gz. The project publishes none, so these
# were computed from the release's archives. Moving WASI_SDK_VERSION in the Makefile means
# replacing them with those of the new release's archives.
case "$version-$platform" in
	24.0-x86_64-linux) sha256=c6c38aab56e5de88adf6c1ebc9c3ae8da72f88ec2b656fb024eda8d4167a0bc5 ;;
	24.0-arm64-linux) sha256=ae6c1417ea161e54bc54c0a168976af57a0c6e53078857886057a71a0d928646 ;;
	24.0-arm64-macos) sha256=aeae999396d5f5caa5ce419f52e83c35869d5fd21d40af80acba2c80f51b0b3a ;;
	*)
		echo "no checksum is pinned for WASI SDK $version on $platform: add it to $0" >&2
		exit 1
		;;
esac

mkdir -p "$directory"
archive="$directory/wasi-sdk-$version-$platform.tar.gz"
curl --fail --silent --show-error --location --output "$archive" \
	"https://github.com/WebAssembly/wasi-sdk/releases/download/wasi-sdk-${version%%.*}/wasi-sdk-$version-$platform.tar.gz"
echo "$sha256  $archive" | shasum -a 256 -c -
rm -rf "$directory/wasi-sdk-$version-$platform" "$directory/wasi-sdk-$version"
tar -xzf "$archive" -C "$directory"
rm "$archive"
mv "$directory/wasi-sdk-$version-$platform" "$directory/wasi-sdk-$version"
