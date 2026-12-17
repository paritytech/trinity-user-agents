#!/bin/sh
#
# Writes Configs/stack.generated.xcconfig, which every Configs/base.*.xcconfig includes. It sets
# TRINITY_STACK_TLD to the dotNS TLD of the stack TRINITY_STACK_BUILD_CONFIG names, and
# TRINITY_STACK_TLD_BUILD_CONFIG to that config. The entitlements claim <tld>.li, and build settings
# are fixed when the build starts, so no build phase can set it and the app's schemes run this as a
# build pre-action. The "Bundle Trinity stacks" phase fails when the file was written for another
# config. The file is gitignored.

set -eu

output="${SRCROOT}/Configs/stack.generated.xcconfig"
rm -f "${output}"

config="${TRINITY_STACK_BUILD_CONFIG:-}"
if [ -z "${config}" ]; then
    # The "Bundle Trinity stacks" phase reports the missing config.
    exit 0
fi
path="${config}"
case "${path}" in
    /*) ;;
    *) path="${SRCROOT}/../../${path}" ;;
esac

name="$(plutil -extract name raw -o - "${path}")"
copy="$(dirname "${path}")/${name}.json"
if payload="$(plutil -extract payload raw -o - "${copy}" 2>/dev/null)"; then
    tld="$(printf '%s' "${payload}" | base64 -D | plutil -extract tld raw -o - -)"
else
    tld="$(plutil -extract tld raw -o - "${copy}")"
fi

cat > "${output}" <<XCCONFIG
// Written by Runscripts/generate_stack_xcconfig.sh. Do not edit or commit.
TRINITY_STACK_TLD = ${tld}
TRINITY_STACK_TLD_BUILD_CONFIG = ${config}
XCCONFIG
