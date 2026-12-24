#!/usr/bin/env bash
# Restore the given paths to HEAD when the first one already has a commit on $GITHUB_SHA this week,
# which starts on Monday 00:00 UTC. The refresh workflows call it for a refresh that only moves a
# light spec checkpoint, so such a refresh reaches each path once a week. They check out one commit
# without history, so the commit date comes from the GitHub API; fails when the API does not answer.
# Usage: GH_TOKEN=<token> GITHUB_REPOSITORY=<owner/repo> GITHUB_SHA=<commit> \
#   bash scripts/defer-checkpoint-refresh.sh <path>...

set -euo pipefail

path="${1:?usage: defer-checkpoint-refresh.sh <path>...}"
now="$(date -u +%s)"
week_start=$((now - now % 86400 - ($(date -u +%u) - 1) * 86400))
last_commit="$(gh api "repos/$GITHUB_REPOSITORY/commits?sha=$GITHUB_SHA&path=$path&per_page=1" \
    --jq '.[0].commit.committer.date | fromdateiso8601')"
if [ "$last_commit" -ge "$week_start" ]; then
    git checkout -- "$@"
    echo "$path already changed this week; restored $*"
fi
