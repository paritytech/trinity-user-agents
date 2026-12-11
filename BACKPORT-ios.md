# Backport hosts/ios

Work order. Everything below describes what is missing from this repository; nothing here has been applied yet.

Changes move one way, from `https://github.com/paritytech/polkadot-ios-community` into `hosts/ios`. Nothing in this repository is sent back the other way.

| | |
| --- | --- |
| source | https://github.com/paritytech/polkadot-ios-community (`develop`) |
| from | `5725e4369b503e968a2c6515249373e3a7e9e7d4` |
| to | `cef560d331663753d76e0dafb2e1dd54a991fcfa` |
| commits | 17 |

## Pull requests in the range

Taken from the commit subjects, so a commit that landed without a number is not listed here. The full list is below it.

- [#533](https://github.com/paritytech/polkadot-ios-community/pull/533)
- [#535](https://github.com/paritytech/polkadot-ios-community/pull/535)

<details>
<summary>All 17 commits</summary>

```
92d3e2ba6	[wip] improve voucher subscription logic
2921c1093	fix conflicts
17d766e7a	fix reactions
8e0bd0dba	drop extension
9b5a7d4dd	add tests
ef874b719	drop repository and mapper
b16d0b8f0	fix toggles serialization
48b71fdb8	refactor tests
f4752986f	docs add
0c7af7e0e	optimize voucher subscription
a45aa5aa2	refactoring
04af01173	Merge pull request #533 from paritytech/chore/fix-emoji-support
6def3c33f	patch docs
75502862b	refactor alias eligibility
1c5dcc9ce	fix locked state
bc1b5133c	refactor mapper
cef560d33	Merge pull request #535 from paritytech/fix/voucher-tracking
```

</details>

## How to finish this

You are completing this pull request. Work on its branch and push to it.

1. Run the refresh. Do not merge the trees by hand:

   ```bash
   scripts/refresh-host-import.sh refresh ios
   ```

   It replaces `hosts/ios` with the source's tree, re-applies this repository's adaptations as a three-way patch, and compares every path against the source by blob hash in both directions. That comparison is the point: it is what catches upstream work silently dropped and adaptations that no longer apply. A hand-merge produces a plausible tree and none of those checks.

2. Read what it reports before committing.

   - A conflict is left unmerged on purpose, so git refuses to commit it. Resolve each one, keeping this repository's adaptation unless the source has clearly superseded it.
   - `adaptation left no difference` means either the source adopted that change or it did not apply. Check which, and say so in the pull request.
   - If the script refuses the result outright, do not force it. Recover with `git reset --hard HEAD` and say what happened.

3. Build what the change touches. An upstream change that adds a requirement to a protocol will not show up as a conflict, because the comparison reads content and not types; it shows up as a conformer in this repository that no longer compiles.

4. Decide whether this backport is a breaking change. Read the pull requests listed above against `.claude/skills/semver-pr-title/SKILL.md`. If any of them makes a tester lose data or a session, reinstall, or find a feature gone, or makes a product change its code, retitle this pull request with `!`, for example `chore(hosts)!: backport 17 commits into hosts/ios`, and name what breaks in its description. The nightly announcement lists `!` titles first.

5. Delete this file. It is the work order, not part of the tree:

   ```bash
   git rm BACKPORT-ios.md
   ```

6. Commit the refreshed tree, `hosts/imports.json` with its new ref, and the deletion together, then push. That push is what starts CI on this pull request.
