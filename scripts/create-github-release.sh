#!/usr/bin/env bash
# Creates the GitHub release of a published npm package version, with the
# package's changelog entry for the version as its notes. The newest
# @parity/truapi release is the repository's latest release, since GitHub's
# generated notes and latest pick would follow the nightly tags.
#
# Usage: scripts/create-github-release.sh <name> <package-dir> <version> [gh release create arguments...]
set -euo pipefail

name="$1"
package_dir="$2"
version="$3"
shift 3
tag="${name}@${version}"

notes="$(mktemp)"
trap 'rm -f "${notes}"' EXIT
awk -v heading="## ${version}" '$0 == heading { found = 1; next } found && /^## / { exit } found' \
  "${package_dir}/CHANGELOG.md" >"${notes}"
if [ ! -s "${notes}" ]; then
  echo "::warning::${package_dir}/CHANGELOG.md has no entry for ${version}, so the ${tag} release has no notes."
fi

latest=false
if [ "${name}" = "@parity/truapi" ] \
  && [ "$({ git tag --list "${name}@*"; echo "${tag}"; } | sort -V | tail -n 1)" = "${tag}" ]; then
  latest=true
fi

gh release create "${tag}" \
  --title "${name} ${version}" \
  --notes-file "${notes}" \
  --latest="${latest}" \
  "$@"
