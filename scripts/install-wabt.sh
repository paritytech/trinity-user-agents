#!/bin/sh
# Download the WABT release `make worker-module` translates with, check it against the
# checksum pinned here, and unpack it under the given directory as wabt-<version>.
# Usage: scripts/install-wabt.sh <version> <directory>
set -eu

version="$1"
directory="$2"

case "$(uname -s)-$(uname -m)" in
	Linux-x86_64) platform=linux-x64 ;;
	Linux-aarch64) platform=linux-arm64 ;;
	Darwin-arm64) platform=macos-arm64 ;;
	*)
		echo "WABT publishes no build for $(uname -s) $(uname -m): install WABT $version and set WABT_PREFIX" >&2
		exit 1
		;;
esac

# Checksums of wabt-<version>-<platform>.tar.gz. Moving WABT_VERSION in the Makefile
# means replacing these with the ones the new release publishes.
case "$version-$platform" in
	1.0.42-linux-x64) sha256=84895407a6bbb80e918f33b16b2fb2206021c150b6bc9ff6f761263a745ab131 ;;
	1.0.42-linux-arm64) sha256=a7632c1cc66f70886441842ecf5a2ffa91a98c79e026059458451234ad013ea8 ;;
	1.0.42-macos-arm64) sha256=3f654779b436c628db3ca4323c51538815f5fbc887a6d5f3bb1c18d36281e240 ;;
	*)
		echo "no checksum is pinned for WABT $version on $platform: add it to $0" >&2
		exit 1
		;;
esac

mkdir -p "$directory"
archive="$directory/wabt-$version-$platform.tar.gz"
curl --fail --silent --show-error --location --output "$archive" \
	"https://github.com/WebAssembly/wabt/releases/download/$version/wabt-$version-$platform.tar.gz"
echo "$sha256  $archive" | shasum -a 256 -c -
tar -xzf "$archive" -C "$directory"
rm "$archive"

# The macOS build links Homebrew's OpenSSL, so it does not run on every Mac.
if ! "$directory/wabt-$version/bin/wasm2c" --version >/dev/null 2>&1; then
	rm -rf "$directory/wabt-$version"
	echo "the downloaded wasm2c does not run here. On macOS run \`brew install openssl@3\` and retry," >&2
	echo "or install WABT $version yourself and set WABT_PREFIX to where it is." >&2
	exit 1
fi
