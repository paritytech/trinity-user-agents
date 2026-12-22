#!/usr/bin/env bash
# Write stacks/<name>.link and refresh stacks/<name>.json, the copies host builds bundle, for each
# known stack in rust/crates/trinity-stack/known-stacks.json whose link carries a key, skipping
# unsigned ones since Parity's builds ship only signed stacks, and delete the copies of any other stack.
# A stack with a stacks/light-specs/<name>.json gets its light specs refreshed too; truapi-host ships
# them so its light client starts without the spec servers.
# A refreshed copy that fails a host build config in stacks/ naming its stack is replaced by the
# previous copy and light specs, and the stack counts as not refreshed.
# A stack such a config names also gets stacks/chain-facts/<name>.json, what its chains say of
# themselves, which the apps ship beside the copy. When the chains cannot be read the previous file
# stays, and the stack counts as not refreshed.
# Fails when any stack was not refreshed; how the CLI uses the copies is in
# rust/crates/truapi-host-cli/SPEC.md §14.1.
# Usage: TRUAPI_HOST=<truapi-host binary, default `truapi-host` on PATH> bash scripts/update-stacks.sh

set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
REPO_DIR="$(dirname "$SCRIPT_DIR")"
STACKS_DIR="$REPO_DIR/stacks"
KNOWN_STACKS="$REPO_DIR/rust/crates/trinity-stack/known-stacks.json"
HOST="${TRUAPI_HOST:-truapi-host}"

for tool in "$HOST" jq; do
    command -v "$tool" >/dev/null || {
        echo "error: $tool is required but not on PATH" >&2
        exit 1
    }
done

bundle_help="$("$HOST" stack bundle --help)"

# A released truapi-host older than the flag rewrites every accepted copy.
skip_flag=()
if grep -q -- --skip-same-projection <<<"$bundle_help"; then
    skip_flag=(--skip-same-projection)
fi
has_light_specs_flag=false
if grep -q -- --light-specs <<<"$bundle_help"; then
    has_light_specs_flag=true
fi
# A released truapi-host older than the command leaves every facts file as it is.
has_chain_facts_command=false
if grep -q -- chain-facts <<<"$("$HOST" stack --help)"; then
    has_chain_facts_command=true
fi
# The configs a refreshed copy is checked against. One the installed truapi-host already refuses
# with the committed copy, for instance because it predates a field the config uses, is left to
# test_stacks_build_configs, and so is every config when it has no stack verify --config.
configs=()
if grep -q -- --config <<<"$("$HOST" stack verify --help)"; then
    for config in "$STACKS_DIR"/*.build.json; do
        if "$HOST" stack verify --config "$config" >/dev/null 2>&1; then
            configs+=("$config")
        else
            echo "warning: $HOST refuses $(basename "$config") before the refresh, so no refreshed copy is checked against it" >&2
        fi
    done
fi

previous="$(mktemp -d)"
trap 'rm -rf "$previous"' EXIT

signed_stacks="$(jq -r 'to_entries[] | select(.value | test("[?&]key=")) | "\(.key)\t\(.value)"' "$KNOWN_STACKS")"
for link_file in "$STACKS_DIR"/*.link; do
    name="$(basename "$link_file" .link)"
    if ! cut -f1 <<<"$signed_stacks" | grep -qxF "$name"; then
        rm -f "$link_file" "$STACKS_DIR/$name.json" "$STACKS_DIR/chain-facts/$name.json"
    fi
done

failed=()
while IFS=$'\t' read -r name link; do
    echo "=== $name ==="
    printf '%s\n' "$link" >"$STACKS_DIR/$name.link"
    light_specs_flag=()
    light_specs_file="$STACKS_DIR/light-specs/$name.json"
    if [ -f "$light_specs_file" ]; then
        # Refreshing the copy without its light specs would ship specs it no longer names.
        if [ "$has_light_specs_flag" = false ]; then
            echo "error: $HOST has no stack bundle --light-specs, which $name needs" >&2
            failed+=("$name")
            continue
        fi
        light_specs_flag=(--light-specs "$light_specs_file")
    fi
    copy="$STACKS_DIR/$name.json"
    rm -f "$previous/copy.json" "$previous/light-specs.json"
    [ -f "$copy" ] && cp "$copy" "$previous/copy.json"
    [ -f "$light_specs_file" ] && cp "$light_specs_file" "$previous/light-specs.json"
    if ! "$HOST" stack bundle "$link" \
        --out "$copy" ${skip_flag[@]+"${skip_flag[@]}"} \
        ${light_specs_flag[@]+"${light_specs_flag[@]}"}; then
        failed+=("$name")
        continue
    fi
    for config in ${configs[@]+"${configs[@]}"}; do
        [ "$(jq -r .name "$config")" = "$name" ] || continue
        if ! "$HOST" stack verify --config "$config" >/dev/null; then
            echo "error: the refreshed $name fails $(basename "$config"), so its previous copy stays" >&2
            cp "$previous/copy.json" "$copy"
            [ -f "$previous/light-specs.json" ] && cp "$previous/light-specs.json" "$light_specs_file"
            failed+=("$name")
            break
        fi
        if [ "$has_chain_facts_command" = true ] &&
            ! "$HOST" stack chain-facts --config "$config" --out "$STACKS_DIR/chain-facts/$name.json"; then
            failed+=("$name")
            break
        fi
    done
done <<<"$signed_stacks"

if [ "${#failed[@]}" -gt 0 ]; then
    echo "error: not refreshed: ${failed[*]}" >&2
    exit 1
fi
