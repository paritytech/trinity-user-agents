---
title: "Honour vote"
owner: "@mordamax"
status: draft
---

# RFC: Honour vote

## Summary

Add `honour.vote`, `honour.clear` and `honour.statusSubscribe`. The Host shows the user what they vote on, proves with the personhood key, submits the transaction through the transaction durability engine and reports only its status. The product never receives a proof or an alias, and the Host doesn't tell it anything about the user's votes on other subjects. Trade-offs lists what a product can still link on chain. Reading scores doesn't need a new TrUAPI call.

This replaces the per-product proof designs discussed in [PR 1206](https://github.com/paritytech/trinity-user-agents/pull/1206).

## Motivation

Honour (pallet `Honour` on People) gives every subject one public score that all products read. Browse needs a vote button on apps, and other products need one on what they list, such as the items a market sells or the articles a blog publishes. The pallet's rules, with [individuality-community PR 257](https://github.com/paritytech/individuality-community/pull/257):

- Only full people vote. A vote is a `bestow` transaction without a signer, authorized by one ring proof from the personhood key over two contexts: the subject context and the point context.
- A person has one vote per subject. `Votes` is keyed by the person's subject alias.
- A person has 256 points, so at most 256 active votes.
- A person changes the direction of a vote by voting again through the point that contains it.
- A person withdraws a vote with `clear`, authorized by a ring proof over the point context only.
- Every `bestow` or `clear` freezes its point for 24 hours.
- `Points` is keyed by the person's point alias and stores the subject and the direction of the vote that uses it, in clear.

Aliases depend only on the person's key and the context. Honour's contexts are the same for every product: that is how the chain allows one vote per subject across all of them. So the Host derives every alias and builds every proof, and never gives either to a product: with a point alias, a product could read `Points` and see each vote the user cast with that point.

## Approach

```rust
/// What a vote is about. The Host shows it on the sheet.
enum HonourSubject {
    /// A word that anyone can vote on, shared by every product, such as `rust`.
    Tag(String),
    /// Something `owner` publishes, by the owner's own `id`: a product in browse.dot's listing, an item market.dot sells, an article on blog.dot, a video by alice.dot.
    /// Any product can vote on any owner's item, so products can share a subject.
    Item { owner: DotNsName, id: String },
    /// A person, by their dotNS username, such as `alice`.
    Person(String),
}

enum HonourDirection {
    Up,
    Down,
}

trait Honour {
    /// Asks the user to vote on `subject` and submits the vote once they confirm.
    /// Returns once the transaction is registered. `status_subscribe` follows it.
    /// One vote or clear per subject runs at a time: while one doesn't have a final status yet, this call fails with `InProgress`.
    /// A cancel stops the call only until the user confirms. After that the Host still submits the vote, and `status_subscribe` reports it.
    fn vote(subject: HonourSubject, direction: HonourDirection) -> Result<(), CallError<HonourVoteError>>;

    /// Asks the user to withdraw their vote on `subject` and submits the clear once they confirm.
    /// The same rules as `vote` apply.
    fn clear(subject: HonourSubject) -> Result<(), CallError<HonourClearError>>;

    /// Streams the status of the latest vote or clear on `subject` that this product started with the user's personhood key, on this device or on a Host paired with it.
    /// A new vote or clear on `subject` replaces the one it reports. Each status carries the operation's action.
    fn status_subscribe(subject: HonourSubject) -> Subscription<HonourStatus, CallError<HonourStatusError>>;
}

enum HonourVoteError {
    /// The subject is outside its format (see "Subject id"), `owner` is a development `localhost` id, or dotNS doesn't have the person's username.
    InvalidSubject,
    /// A vote or clear on `subject`, or on the point that contains its vote, doesn't have a final status yet.
    InProgress,
    /// The user declined.
    Declined,
    /// The user has a vote on `subject` in this direction.
    AlreadyVoted,
    /// The user's vote on `subject` is in the other direction, and its point is frozen until `available_at`.
    ChangeTooSoon { available_at: u64 },
    /// Every point is frozen or used by a vote in progress. The first one is free at `available_at`.
    NoPointAvailable { available_at: u64 },
    /// The user isn't a full person.
    NotEligible,
    /// The Host can't read the People chain, or can't register the transaction within 2 minutes of the user's confirmation.
    Unreachable,
}

enum HonourClearError {
    InvalidSubject,
    InProgress,
    Declined,
    /// The user doesn't have a vote on `subject`.
    NotVoted,
    /// The point that contains the vote is frozen until `available_at`.
    ClearTooSoon { available_at: u64 },
    NotEligible,
    Unreachable,
}

enum HonourStatusError {
    InvalidSubject,
}

enum HonourStatus {
    /// There is no vote or clear on `subject` from this product.
    None,
    /// Submitted and not in a block.
    Pending { action: HonourAction },
    /// In a block that isn't finalized. A reorg moves it back to `Pending`.
    InBlock { action: HonourAction },
    /// In a finalized block. Final.
    Done { action: HonourAction },
    /// Can't take effect anymore. Final.
    Failed { action: HonourAction, reason: HonourFailure },
}

enum HonourAction {
    Vote(HonourDirection),
    Clear,
}

enum HonourFailure {
    /// No block included it within the 5 minutes the call is valid.
    Expired,
    /// The node rejected it, for example because the ring changed.
    Rejected,
    /// A block included it and its dispatch failed.
    DispatchFailed,
}
```

Products call them through the SDK. The examples below use these products:

- browse.dot lists products, and people vote on the products they like.
- market.dot sells items, and people vote on the items they bought and on the people who sold them.
- blog.dot publishes articles, and people vote on the articles they read.
- tube.dot shows videos that people publish under their own dotNS names.

```ts
// browse.dot: its listing of the product chess.dot
await truapi.honour.vote({ subject: { tag: "Item", value: { owner: "browse.dot", id: "chess.dot" } }, direction: "Up" });

// chess.dot asks the user to rate it in browse.dot's listing. This is browse.dot's subject, so the vote adds to the same score.
await truapi.honour.vote({ subject: { tag: "Item", value: { owner: "browse.dot", id: "chess.dot" } }, direction: "Up" });

// market.dot: item 8f3a, which the user bought
await truapi.honour.vote({ subject: { tag: "Item", value: { owner: "market.dot", id: "item-8f3a" } }, direction: "Up" });

// market.dot: alice, who sold item 8f3a
await truapi.honour.vote({ subject: { tag: "Person", value: "alice" }, direction: "Up" });

// blog.dot: the article my-first-post
await truapi.honour.vote({ subject: { tag: "Item", value: { owner: "blog.dot", id: "my-first-post" } }, direction: "Down" });

// tube.dot: alice's video my-video. The video belongs to alice, so its score follows it to every product that shows it.
await truapi.honour.vote({ subject: { tag: "Item", value: { owner: "alice.dot", id: "my-video" } }, direction: "Up" });

// blog.dot: the tag rust, which every product that uses it shares
await truapi.honour.vote({ subject: { tag: "Tag", value: "rust" }, direction: "Up" });

// market.dot follows its vote on item 8f3a
from(truapi.honour.statusSubscribe({ request: { subject: { tag: "Item", value: { owner: "market.dot", id: "item-8f3a" } } } })).subscribe(render);
```

### Subject id

Each type of subject hashes with its own prefix, so a subject of one type never shares an id with a subject of another:

```
Tag:    blake2_256("honour/subject/tag:" ++ tag)
Item:   blake2_256("honour/subject/item:" ++ owner ++ "/" ++ id)
Person: blake2_256("honour/subject/person:" ++ username ++ "." ++ network_suffix)
```

| Product | Votes on | Subject | Hashed text | Sheet |
|---|---|---|---|---|
| browse.dot | its listing of chess.dot | `Item { owner: browse.dot, id: "chess.dot" }` | `honour/subject/item:browse.dot/chess.dot` | Up on browse.dot/chess.dot |
| chess.dot | itself, in browse.dot's listing | `Item { owner: browse.dot, id: "chess.dot" }` | `honour/subject/item:browse.dot/chess.dot` | Up on browse.dot/chess.dot |
| market.dot | item 8f3a | `Item { owner: market.dot, id: "item-8f3a" }` | `honour/subject/item:market.dot/item-8f3a` | Up on market.dot/item-8f3a |
| market.dot | the seller alice | `Person("alice")` | `honour/subject/person:alice.dot` | Up on alice |
| blog.dot | the article my-first-post | `Item { owner: blog.dot, id: "my-first-post" }` | `honour/subject/item:blog.dot/my-first-post` | Down on blog.dot/my-first-post |
| tube.dot | alice's video my-video | `Item { owner: alice.dot, id: "my-video" }` | `honour/subject/item:alice.dot/my-video` | Up on alice.dot/my-video |
| blog.dot | the tag rust | `Tag("rust")` | `honour/subject/tag:rust` | Up on #rust |

- `Tag` is 1 to 128 bytes of `a-z`, `0-9`, `-` and `_`. It can't contain `.` or `/`, so it never reads like an item, and the sheet shows it with a `#`. Products that pick the same tag share its score: that is what a tag is for.
- `Item.owner` is a product's or a person's dotNS name, parsed and normalized like a `ProductId`. A name that doesn't parse fails with `MalformedFrame`, as for any other request field that contains a product id, and a development `localhost` owner fails with `InvalidSubject`. The Host doesn't check that dotNS serves the owner.
- `Item.id` is the owner's own id for the item, 1 to 128 bytes of `a-z`, `0-9`, `-`, `.`, `_` and `/`. A dotNS name doesn't contain `/`, so the first `/` in the hashed text always ends the owner.
- `Item` contains the owner, not the product that calls `vote`. Votes on the same owner and id add to one score whichever product they come from, and two owners never share a score by accident.
- `Person` is the bare username, such as `alice`, and the hash appends the network's suffix, as in [George's proposal](https://github.com/paritytech/trinity-user-agents/pull/1206#discussion_r4644625002). The Host checks that dotNS has the username before it shows the sheet, so a typo can't start a score that nobody collects. A person's score belongs to the person, so votes on alice from market.dot, blog.dot and tube.dot add to one score. Because `Item` always has an `id`, it can't name alice herself, and her score can't split between two types.
- The Host rejects any other spelling with `InvalidSubject` instead of normalizing it, so `Rust` can't start a second score next to `rust`.

A Down vote on a `Person` puts a public negative score on someone's identity. Whether the Host allows it, or shows a different sheet for it, is open for review. Alice can claim her score only with the pallet change in "Trade-offs".

### Vote and clear

- The Host on the device that holds the personhood key derives the subject alias and the 256 point aliases (the point aliases can be cached), and reads `Points` with them.
- `InvalidSubject`, `Unreachable` and `InProgress` for an operation of the same product can come back without a sheet. The errors that depend on the user's votes or personhood come only after the user has seen a sheet that states them, so a product can't probe the user's votes or personhood by calling repeatedly.
- A vote in the other direction moves the point that contains the user's vote, after the sheet shows the change.
- A new vote takes an unused point first. Without one, it takes the point cleared longest ago, then the point of the vote cast longest ago, and skips frozen points. Only in the last case does the sheet state the vote that the new one removes. The chain stores only the subject id of that vote, so the sheet shows its direction and time but not its subject.
- A clear proves over the context of the point that contains the vote.
- The Host doesn't pick a point that another of the user's votes or clears in progress uses, because the chain would reject the second one after the user confirmed it.
- Once the user confirms, the Host builds the call, proves it and registers the transaction with the transaction durability engine. The same database write checks that no vote or clear on the subject or on its point is in progress. Then `vote` or `clear` returns. A product that cancels the call after the user confirms gets `Cancelled`, and the Host still submits the transaction. If the Host can't register the transaction within 2 minutes of the confirmation, the call fails with `Unreachable`.

### Status

`statusSubscribe` reports the status the transaction durability engine records for the latest vote or clear on the subject from this product, and ends after `None`, `Done` or `Failed`, since only a new vote or clear changes those. The status id is the subject, which the product passed, so it finds the operation again after a crash. A vote or clear on a subject with an operation in progress fails with `InProgress`.

A forwarding Host reads each status from the paired device with one request, and sends the next request a few seconds later while the status is unchanged. The device answers with the current status instead of waiting for a change, except that a read made between a confirmation and its registration waits for the registration. A long-running request would block the device's other requests from that Host.

### Failure and recovery

- The engine follows the transaction until a finalized block includes it or its call expires. It moves `InBlock` back to `Pending` when a reorg removes the block. `Done` comes only at finalization.
- A crash before the registration write doesn't submit anything. The status stays that of this product's previous vote or clear on the subject, or `None` without one. When the previous action differs from the new one, the product can tell that the new one didn't register and call `vote` again. When they match, for example a vote up after another product cleared the user's earlier vote up, the status alone doesn't tell them apart. After the write, the engine resumes tracking on restart.
- After an account recovery on a new device, votes stay on chain and the status reports `None`. The Host doesn't read statuses back from the chain: it would have to tell a product the user's vote on any subject it asks about, which is problem 1 below.

### Permission model

- Any product can call `vote` and `clear`. Each one needs the user's confirmation on a sheet the Host renders from the call it signs. A user who doesn't confirm gives `Declined`.
- `statusSubscribe` reports only what this product started for the signed-in user, on the device with the personhood key or on a Host paired with it.
- Without a signed-in user, all three fail with `CallError::Denied`.
- A Host without the personhood key forwards all three calls to the paired device that holds it, the same way it forwards `resourceAllocation.request`. A Host without the key and without a paired device fails all three with `CallError::Unsupported`. Without Honour on the People chain, `vote` and `clear` fail with `CallError::Unsupported`, and `statusSubscribe` reports `None`.

### Scores

Scores are public chain state. Products read `Honour.Tally` by subject id through the chain API. A missing entry means a score of -1, the pallet's default. The product SDK gains a function that computes the subject id from a subject, and a reader that fetches a page of subjects in one request, instead of one request per subject.

## Why the Host casts the vote

PR 1206 has two designs in which the product gets the proof and submits the vote:

- **A.** `account_create_honour_proof`: the product passes the subject, the point and the transaction message, and receives the proof and both aliases.
- **B.** A generic multi-context `createAccountProof`, with Honour's contexts moved under a product `honor.<tld>`. A product then needs a grant from `peopl` for the key and a new grant from `honor` for its contexts.

Both give the product the proof and the aliases. That causes four problems, and none of them depends on how the call is named or permissioned.

**1. The product can read every vote the user ever cast.** To vote, the caller must choose a free point. It can only find one by deriving the user's 256 point aliases and reading `Points` with them, and each used point returns its subject and direction. A product that can vote can therefore list the user's votes from every product and keep watching them. In A, the product also receives a point alias with every proof, for any point it asks for.

**2. The product gets an identifier that is the same in every product.** Product-scoped contexts (RFC-0004, RFC-0024) give each product different aliases for the same person, so products can't match their users. Honour's contexts are shared on purpose, under `honor.<tld>` too. Every product that obtains a user's Honour aliases obtains the same 256 values and can join its records with another product's on them.

**3. The product can vote without the user.** RFC-0024 treats a proof as a bearer token over an opaque message, and forbids a user prompt for it: the allowlist is the only gate. Once a product is allowed, it can cast votes on any subject in the user's name, and use all 256 points so that the user can't vote for 24 hours. Honour's score has value only if each vote is a different person's own decision. A product with many users could produce many votes.

**4. A prompt can't fix 3 while the product supplies the message.** The direction of a vote is in the call, not in the contexts. A sheet that says "Up on chess.dot" can't check that the message it proves is not "Down on chess.dot". The Host can ask for meaningful consent only if it builds or decodes the call it proves, and design A changed to do that still has problems 1 and 2.

B also needs changes that A and this RFC don't:

- The pallet's contexts change. The chain can't map existing aliases to new ones by itself, because aliases come from the person's secret key. Each person has to re-prove their votes, or they are dropped.
- TrUAPI gains a multi-context proof call, or `createAccountProof` changes on the wire to take several contexts.
- `peopl` grants `context` to every voting product. The manifest RFC says that this grant lets the grantee sign as `peopl`, which is far wider than voting.
- The manifest gains a new scope or a public-context policy for `honor`.

When the Host casts the vote, the aliases never leave the device that holds the key. Every vote passes a sheet that the Host renders from the call it signs, and products learn only the status. The chain still enforces one vote per person per subject, and the Host doesn't add rules of its own. The manifest doesn't change.

The core proves under the contexts the pallet defines and never exposes them through TrUAPI. RFC-0024 requires product-owned contexts for proofs that products request, and doesn't cover proofs the Host makes for itself. If Honour later moves to product-owned contexts, only the core changes. The core already works this way for PGAS and statement-store allowances: it picks a slot, proves, submits a transaction without a signer and checks the result.

## Trade-offs

- The core reads Honour storage and builds Honour transactions, so a breaking pallet change needs a Host release. PGAS and statement-store allowances have the same dependency.
- Products can't build their own vote flow, such as voting on several subjects in one action. Each vote needs one confirmation.
- `AlreadyVoted` and `NotVoted` tell the product whether the user has voted on that subject, possibly in another product. The user sees this on the sheet first. Returning `Declined` instead would hide it, but then the product can't show that the user voted.
- A product that requested a vote knows its subject and its time. It can find the transaction and the point alias that the transaction wrote. When that point later moves to another subject, the product can link the two votes. Anyone watching `Points` can link the votes that reuse a point, without knowing whose they are. Closing this needs a pallet change.
- If the Host submitted votes in batches or after a random delay, the time of a vote would no longer point to its transaction. `vote` already returns before the transaction is in a block, so only the status would change. This is outside this RFC.
- Changing direction and `clear` need [individuality-community PR 257](https://github.com/paritytech/individuality-community/pull/257). On a People runtime without it, the Host returns `AlreadyVoted` for a vote in either direction and `CallError::Unsupported` for `clear`.
- A change of direction or a clear waits until the vote's point is 24 hours old, because it uses that point.
- The status is local to the device with the personhood key, and an account recovery loses it.
- The status id is the subject, and a new vote or clear reuses it once the previous one is final. The [API guide](https://github.com/paritytech/trinity-user-agents/blob/main/docs/guides/api-design.md) has the submit call reject an id already in use, but a user votes on, changes and clears the same subject over time, and a product-provided id per operation would add an argument every product stores. The cost is the crash case in "Failure and recovery", where the status alone can't tell a repeated vote from the previous one.
- A product can't show the user's current vote on a subject, only the status of the votes it started. A view that the Host renders inside the product, with the subject and up and down buttons that the product can't read, would show it and vote without a separate sheet. It needs an embedded view that TrUAPI doesn't have yet, so it is a follow-up.
- The pallet stores only the subject id, so it can't tell what a subject is, who owns it or which subjects are under a product. Honour that a subject's owner can claim and listing subjects by product need the pallet to take `HonourSubject` in `bestow` and key `Tally` by it. That is a runtime change outside this RFC. If the pallet hashes the subject the same way, subject ids from this RFC stay valid.
- Rejected: designs A and B from PR 1206, for problems 1 to 4 above.

## Alternatives

Both alternatives move Honour's logic from the core to a product `honor.<tld>`. Products call `honour.vote` in this RFC and in alternative 2, so a move between the two doesn't change the products that use it. In alternative 1, products send the user to honor instead.

The choice matters beyond Honour. Other protocols that allow one action per person, such as polls or quotas, raise the same question. Under this RFC each of them adds code to the core and needs a Host release.

### Alternative 1: Honour as a product

`honor.<tld>` casts votes in its own UI. A product opens it with `navigate_to`, for example `honor.dot/vote?subject=dotns:chess.dot&direction=up`, and the core keeps the path and query. honor opens as a separate product, not as a sheet over the one the user was in.

The product that sent the user doesn't get anything back. `navigate_to` returns once the handoff is done, and the destination isn't told which product navigated to it. honor could navigate back to a return URL from the query, but a confirmation in that URL doesn't verify anything:

- honor doesn't know which product sent the user, so it trusts whatever return URL the query contains.
- The product can't tell that honor opened the URL. Any product or link can open `browse.dot/...?voted=...`.
- The chain doesn't help, because a vote doesn't show who cast it.

A verified confirmation needs the core to open honor on behalf of a product, and to return honor's result to that product. That is the cross-product request that alternative 2 adds.

This alternative needs:

- Honour's contexts move under `honor.<tld>`. Existing votes are re-proved or dropped.
- TrUAPI gains a multi-context proof call.
- `peopl` grants `context` to `honor`.
- `honor` gets the permission to submit transactions.

What it costs in privacy:

- honor derives every user's aliases, so it can read each user's full vote history (problem 1). Other products don't get the aliases, so problem 2 is limited to honor.
- RFC-0024 doesn't allow a prompt for proofs, so honor can vote for any user without the user (problem 3). Its vote sheet is its own code.
- A product that can submit transactions can publish any data in them, including the vote history. An HTTP permission would let it send the history to a server.
- Trust moves from the Host to honor's bundle and the owner of the `honor` dotNS name. One bundle update or a name transfer changes the code that runs for every user.

What it gains:

- Honour changes ship without a Host release.
- honor can offer flows the Host sheet doesn't, such as a list of the user's votes or a vote on several subjects in one action.
- The core doesn't contain Honour code.

### Alternative 2: Honour as a provider worker

This follows the Funding modality: the core keeps what must not depend on the provider, and the provider's Worker does the steps specific to its service. The core forwards `honour.vote` to honor's Worker.

| The core | honor's Worker |
|---|---|
| Renders the sheet from the decoded call | Picks the point, or lists the votes whose points can move |
| Proves under honor's contexts, only inside this flow | Builds the `bestow` call |
| Submits only that call | Shows the user's votes |
| Returns only the status to the requesting product | Follows pallet changes |

Its privacy is the same as this RFC's only if all of these hold:

- honor doesn't get a proof grant from `peopl`. It gets proofs only through this flow, so every vote passes the core's sheet.
- honor doesn't get remote permissions, and only the core submits. The vote history the Worker reads stays on the device.
- The core decodes the call before it proves it, so the sheet shows what the core proves. The core still needs the call layout and the mapping from `subject` to the string it shows.
- The requesting product receives only the status.

If one of them doesn't hold, the privacy is that of alternative 1. When all hold, the difference from this RFC is that honor's code reads each user's vote history on that user's device. It can't send the history anywhere or cast a vote the user didn't see on the sheet.

This needs everything alternative 1 needs, except the `context` grant and the submit permission, and also:

- a new modality: a Worker trait and the core's path to invoke it;
- a grant that lets a product prove only through that modality;
- call decoding for the sheet in the core.

What it gains:

- A second protocol of this kind adds a Worker instead of core code and a Host release. This is the strongest argument for it.
- Honour changes ship without a Host release, unless they change the call layout the sheet decodes. A sheet that decodes calls from runtime metadata removes that exception and the per-protocol code in the core, but shows raw call fields to the user.

### Comparison

| | This RFC | Alternative 1 | Alternative 2 |
|---|---|---|---|
| Reads a user's votes | the core, on the device | honor, for every user, and can publish them | honor's Worker, on the device, and can't send them |
| Can vote without the user | no one | honor | no one |
| Product learns the status | yes | no, and the user leaves the product | yes |
| Changes outside the Host | none | contexts, proof call, `peopl` grant | contexts, proof call, modality, grant |
| Breaking Honour change | Host release | honor release | honor release, Host release if the call layout changes |
| Next protocol of this kind | core code and a Host release | another product with the same privacy cost | another Worker |

This RFC needs the least change and has the strongest privacy, so it is the proposal for Honour now. Alternative 2 is the option to revisit when a second protocol of this kind comes up. Products don't change if Honour moves to it later.
