#!/usr/bin/env bash
# Builds the iOS simulator app with app/ copied into its sources, and removes the copy however
# the build ends. Arguments go to fastlane.
set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ios="$(cd "${here}/../../../hosts/ios" && pwd)"
dest="${ios}/polkadot-app/HostPlaygroundE2E"

rm -rf "${dest}"
trap 'rm -rf "${dest}"' EXIT
mkdir -p "${dest}"
cp "${here}"/app/* "${dest}/"

cd "${ios}"
# The build number is above any nightly's on purpose. Each nightly publishes its build number to
# Remote Config, and a nightly build below it opens an "Update available" sheet over every screen
# at launch, which the flows cannot get past (docs/app-update-prompt.md). The Android build takes
# the same number in .github/workflows/host-playground-e2e.yml.
bundle exec fastlane build_app_simulator build_number:999999999 "$@"
