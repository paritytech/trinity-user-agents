# Backport hosts/ios

Work order. Everything below describes what is missing from this repository; nothing here has been applied yet.

Changes move one way, from `https://github.com/paritytech/polkadot-ios-community` into `hosts/ios`. Nothing in this repository is sent back the other way.

| | |
| --- | --- |
| source | https://github.com/paritytech/polkadot-ios-community (`develop`) |
| from | `c570fe398533f0d90b5dd85081b42503e13f0c18` |
| to | `09ffa0b4528f20038355aae5a138438ac5356a98` |
| commits | 27 |

## Pull requests in the range

Taken from the commit subjects, so a commit that landed without a number is not listed here. The full list is below it.

- [#501](https://github.com/paritytech/polkadot-ios-community/pull/501)
- [#504](https://github.com/paritytech/polkadot-ios-community/pull/504)

<details>
<summary>All 27 commits</summary>

```
73d15663e	Lock the chat when the peer leaves
230aa7174	Hide edit and call-back in chats without input or calls
c1ed21e5b	Refuse wallet sends to contacts whose peer left the chat
1b7f4f62b	Mark chats the peer left before the update
cc214f4b2	Warn on the leave sheet that unclaimed payments cannot be reclaimed after leaving
7b89ab7bf	Turn PresentedPageDismissal into a ModalPresenting extension
ea6cbeb0a	Refuse sends into a left chat and close the screens the chat opened
85eed5c20	End the call when the peer leaves the chat
be14f4765	End the call with a peer before leaving their chat
a174a2778	Ignore a left-chat message sent before the chat was rejoined
ed80e2e0c	Fix SwiftLint warnings in the left-chat presenter and wireframe
96508c70e	Merge remote-tracking branch 'origin/develop' into feature/left-chat
82861fdfa	Use the shared call coordinator spy in leave chat tests
4157e2757	Insert chat request entities through the context's own model
cead722ba	Note why recent peer-left lookups run one per row
bf5275639	PR comments: Refuse sends into a left chat in the interactor instead of the engine
7ec5f71f1	PR comments: Drop the left chat backfill
fc5f4a0e5	PR comments: Make the leave chat call coordinator non-optional
f79cc71f6	PR comments: Set peer left only from messages received on this device
9b383e053	PR comments: Test left chat through the inbox and move test doubles to Mocks
7e09e05e6	PR comments: Stamp contact modifiedAt when the peer leaves
37f84d855	refactor config parsing
1745e7fad	fix comments
e5f34d6eb	refactor tests
b23105c90	PR comments: Look up recent contacts in one query
8e8231c77	Merge pull request #504 from paritytech/fix/config-parsing
09ffa0b45	Merge pull request #501 from paritytech/feature/left-chat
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

4. Decide whether this backport is a breaking change. Read the pull requests listed above against `.claude/skills/semver-pr-title/SKILL.md`. If any of them makes a tester lose data or a session, reinstall, or find a feature gone, or makes a product change its code, retitle this pull request with `!`, for example `chore(hosts)!: backport 27 commits into hosts/ios`, and name what breaks in its description. The nightly announcement lists `!` titles first.

5. Delete this file. It is the work order, not part of the tree:

   ```bash
   git rm BACKPORT-ios.md
   ```

6. Commit the refreshed tree, `hosts/imports.json` with its new ref, and the deletion together, then push. That push is what starts CI on this pull request.
