#!/bin/sh
#
# Writes Configs/stack.generated.xcconfig, which every Configs/base.*.xcconfig includes. It sets
# TRINITY_STACK_SHARE_HOST to the host of the web gateway of the stack TRINITY_STACK_BUILD_CONFIG
# names, which is where the core reads share links, and TRINITY_STACK_SHARE_HOST_BUILD_CONFIG to that
# config. The entitlements claim that host, and build settings are fixed when the build starts, so no
# build phase can set it and the app's schemes run this as a build pre-action. The "Bundle Trinity
# stacks" phase fails when the file was written for another config or names no host. The file is
# gitignored.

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
    descriptor="$(printf '%s' "${payload}" | base64 -D)"
else
    descriptor="$(cat "${copy}")"
fi

share_host=""
index=0
while kind="$(printf '%s' "${descriptor}" | plutil -extract "services.${index}.kind" raw -o - - 2>/dev/null)"; do
    if [ "${kind}" = "web-gateway" ]; then
        gateway="$(printf '%s' "${descriptor}" | plutil -extract "services.${index}.urls.0" raw -o - -)"
        share_host="$(printf '%s' "${gateway}" | sed -E 's#^[a-z]+://([^/?#:]+).*#\1#')"
        break
    fi
    index=$((index + 1))
done

cat > "${output}" <<XCCONFIG
// Written by Runscripts/generate_stack_xcconfig.sh. Do not edit or commit.
TRINITY_STACK_SHARE_HOST = ${share_host}
TRINITY_STACK_SHARE_HOST_BUILD_CONFIG = ${config}
XCCONFIG
