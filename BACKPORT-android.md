# Backport hosts/android

Work order. Everything below describes what is missing from this repository; nothing here has been applied yet.

Changes move one way, from `https://github.com/paritytech/polkadot-android-community` into `hosts/android`. Nothing in this repository is sent back the other way.

| | |
| --- | --- |
| source | https://github.com/paritytech/polkadot-android-community (`main`) |
| from | `5e97219493e6d13ea38c086ea502b067d53f37ed` |
| to | `20e4071a1dd027b0a6299dcaea573929f0fbc34f` |
| commits | 12 |

## Pull requests in the range

Taken from the commit subjects, so a commit that landed without a number is not listed here. The full list is below it.

- [#367](https://github.com/paritytech/polkadot-android-community/pull/367)
- [#406](https://github.com/paritytech/polkadot-android-community/pull/406)
- [#414](https://github.com/paritytech/polkadot-android-community/pull/414)
- [#421](https://github.com/paritytech/polkadot-android-community/pull/421)

<details>
<summary>All 12 commits</summary>

```
b2eb1812c	Match bottom sheet corners to the chat input bar
909afe27e	Rewrite the theme picker copy
a64449c10	Frame wallet backup as account recovery
6a184d904	Go over app copy for plain American English
7404f5114	Drop the Google account mention from the passkey intro
7aa1af369	Name the scan button in the empty chats message
6de50bd08	Drop the ripple from the tab bar items
ca48b5cff	Merge pull request #421 from paritytech/fix/docklet-no-ripple
f5ae2c990	Merge pull request #406 from paritytech/fix/bottom-sheet-corner-radius
6034efa5e	Merge branch 'main' into fix/copy-updates
03723feea	Merge pull request #414 from paritytech/fix/copy-updates
20e4071a1	Device transfer 2/6: resume, message pages, contact devices and file sync (#367)
```

</details>

## How to finish this

You are completing this pull request. Work on its branch and push to it.

1. Run the refresh. Do not merge the trees by hand:

   ```bash
   scripts/refresh-host-import.sh refresh android
   ```

   It replaces `hosts/android` with the source's tree, re-applies this repository's adaptations as a three-way patch, and compares every path against the source by blob hash in both directions. That comparison is the point: it is what catches upstream work silently dropped and adaptations that no longer apply. A hand-merge produces a plausible tree and none of those checks.

2. Read what it reports before committing.

   - A conflict is left unmerged on purpose, so git refuses to commit it. Resolve each one, keeping this repository's adaptation unless the source has clearly superseded it.
   - `adaptation left no difference` means either the source adopted that change or it did not apply. Check which, and say so in the pull request.
   - If the script refuses the result outright, do not force it. Recover with `git reset --hard HEAD` and say what happened.

3. Build what the change touches. An upstream change that adds a requirement to a protocol will not show up as a conflict, because the comparison reads content and not types; it shows up as a conformer in this repository that no longer compiles.

4. Decide whether this backport is a breaking change. Read the pull requests listed above against `.claude/skills/semver-pr-title/SKILL.md`. If any of them makes a tester lose data or a session, reinstall, or find a feature gone, or makes a product change its code, retitle this pull request with `!`, for example `chore(hosts)!: backport 12 commits into hosts/android`, and name what breaks in its description. The nightly announcement lists `!` titles first.

5. Delete this file. It is the work order, not part of the tree:

   ```bash
   git rm BACKPORT-android.md
   ```

6. Commit the refreshed tree, `hosts/imports.json` with its new ref, and the deletion together, then push. That push is what starts CI on this pull request.
