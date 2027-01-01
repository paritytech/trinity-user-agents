#!/usr/bin/env bash
set -euo pipefail
umask 077

if (( $# < 5 || $# > 6 )); then
    printf 'Usage: bash %s MNEMONIC_FILE NONCE EXPIRES_AT CSR_DIGEST RESULT_DIR [LITE_USERNAME]\n' "$0" >&2
    exit 2
fi
mnemonic_file=$1
nonce=$2
expires_at=$3
csr_digest=$4
output=$5
username=${6-}
if [[ ! -f $mnemonic_file || ! $nonce =~ ^0x[0-9a-fA-F]{64}$ || ! $expires_at =~ ^[0-9]+$ || ! $csr_digest =~ ^0x[0-9a-fA-F]{64}$ || ( -n $username && ! $username =~ ^[a-zA-Z0-9._-]+$ ) ]]; then
    printf 'Expected a private Lite fixture and valid public challenge fields.\n' >&2
    exit 2
fi

package=io.parity.truapi.test
fixture=files/zroute-personhood
mkdir -p -- "$output"
rm -f -- "$output/proof.json" "$output/foreign-product-proof.json"

cleanup() {
    adb shell -T "run-as $package rm -f $fixture/lite.mnemonic" >/dev/null 2>&1 || true
}
trap cleanup EXIT
# Only file contents on stdin: no phrase in an adb argument, logs or a world-readable file.
adb shell -T "run-as $package sh -c 'umask 077; mkdir -p $fixture && cat > $fixture/lite.mnemonic'" < "$mnemonic_file"

args=()
if [[ -n $username ]]; then
    args=(-e liteUsername "$username")
fi
instrumentation=$(adb shell -T am instrument -w -r \
    -e class io.parity.truapi.ServicePersonhoodProbeTest \
    -e nonce "$nonce" -e expiresAt "$expires_at" -e certificateRequestDigest "$csr_digest" \
    "${args[@]}" "$package/androidx.test.runner.AndroidJUnitRunner")
printf '%s\n' "$instrumentation"
# `am instrument` can return zero even when the JUnit test fails.
grep -Fxq 'INSTRUMENTATION_STATUS_CODE: 0' <<< "$instrumentation"
grep -Fxq 'INSTRUMENTATION_CODE: -1' <<< "$instrumentation"

for name in proof.json foreign-product-proof.json; do
    adb exec-out run-as "$package" cat "$fixture/$name" > "$output/$name"
    test -s "$output/$name"
done
