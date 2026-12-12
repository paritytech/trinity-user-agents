# Backport hosts/android

Work order. Everything below describes what is missing from this repository; nothing here has been applied yet.

Changes move one way, from `https://github.com/paritytech/polkadot-android-community` into `hosts/android`. Nothing in this repository is sent back the other way.

| | |
| --- | --- |
| source | https://github.com/paritytech/polkadot-android-community (`main`) |
| from | `008b411444a07aa244744351d7d67cd0ea1acd42` |
| to | `e2e8a34dc770515f4e7cf7d448ec4793771ed028` |
| commits | 8 |

## Pull requests in the range

Taken from the commit subjects, so a commit that landed without a number is not listed here. The full list is below it.

- [#405](https://github.com/paritytech/polkadot-android-community/pull/405)
- [#413](https://github.com/paritytech/polkadot-android-community/pull/413)
- [#420](https://github.com/paritytech/polkadot-android-community/pull/420)
- [#429](https://github.com/paritytech/polkadot-android-community/pull/429)
- [#430](https://github.com/paritytech/polkadot-android-community/pull/430)

<details>
<summary>All 8 commits</summary>

```
603d854a5	Show menu row labels in the primary text color
643d0025e	Point phones without Google Play to the downloads page
11af69b79	Pick up the readability fixes to the color palette
daa087667	Subscribe to recycler alias states and drop the lock payload (#429)
e359af409	Merge pull request #405 from paritytech/fix/menu-row-label-color
f6a45b2dc	Send chat request content and order in device sync (#430)
bc6076b4a	Merge pull request #413 from paritytech/fix/username-downloads-link
e2e8a34dc	Merge pull request #420 from paritytech/chore/design-system-palette-contrast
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

4. Decide whether this backport is a breaking change. Read the pull requests listed above against `.claude/skills/semver-pr-title/SKILL.md`. If any of them makes a tester lose data or a session, reinstall, or find a feature gone, or makes a product change its code, retitle this pull request with `!`, for example `chore(hosts)!: backport 8 commits into hosts/android`, and name what breaks in its description. The nightly announcement lists `!` titles first.

5. Delete this file. It is the work order, not part of the tree:

   ```bash
   git rm BACKPORT-android.md
   ```

6. Commit the refreshed tree, `hosts/imports.json` with its new ref, and the deletion together, then push. That push is what starts CI on this pull request.
