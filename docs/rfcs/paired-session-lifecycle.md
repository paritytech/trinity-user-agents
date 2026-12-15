---
title: "Paired session expiry, key rotation and revocation"
owner: "@bee344"
status: draft
---

# RFC — Paired session expiry, key rotation and revocation

## Summary

The signing host decides how long a paired session lives. It moves a session to new keys when the pairing host asks,
refuses keys it has replaced, disconnected or expired, ends a pairing when it sees two holders of it, and ends every
pairing 30 days after it began, however often its keys changed. The core enforces these rules for every signing host,
including the Polkadot App on iOS and Android, which carry SSO messages over their own transport. Secrets derived from
the user's seed cannot be revoked this way and are left to a follow-up issue.

## Motivation

A pairing host's `AuthSession` holds the session keys `ss_secret` and `enc_secret`, plus `root_entropy_source` and
`identity_chat_private_key`. The dot.li audit found that script on any `*.dot.li` page can read the stored session and
send it off. dot.li now encrypts it with a random key per install, but script running on the page reads whatever the
page reads. The attacker loads the copy in their own browser and is signed in as the user for as long as the user stays
signed in, and nothing tells the user the copy exists ([#2124][issue]).

A pairing host built on the core records when the session was paired and asks for new keys once a day
(`RotateSessionRequest`, SSO message 25, answered by message 26). Neither stops a copy: whoever copies the session can
drop the record and never ask. Only the signing host can end a session, and every signing host answers a key change
with `Unsupported`, so the keys never change and nothing expires.

## Requirements

- **Enforced**: nothing the pairing host stores decides whether the signing host serves a session.
- **Bounded**: the session keys in a one-time copy stop working at most 30 days after the original was paired.
- **Silent**: keeping a session alive needs nothing from the user until it expires.
- **Fail-safe**: when the signing host cannot tell the real holder from a copy, the session ends.

## Approach

The design has four parts:

- the signing host serves key changes and ends a pairing it sees held twice
- the signing host keeps each pairing's age and refuses stale keys
- hosts that run their own SSO transport ask the core before serving a peer
- enforcement ships after pairing hosts change keys

![The pairing host stores session keys and seed-derived secrets that script on the page can copy. The real host and a copy both reach the signing side through the statement store. The Polkadot App asks the core whether a peer is still served before serving it, the browser signing host hands every message to the core, and the core keeps each pairing's record and the refused list.](assets/paired-session-lifecycle/enforcement.svg)

### Serving a key change

`RotateSessionRequest` carries the new statement account id and encryption public key. It is signed by the new
statement key over the account id it replaces, so it cannot move another session.

- The signing host saves the new peer before it answers. After answering it sends `Disconnected` on the old keys, and
  keeps telling them so while the pairing could still be served, so a device that comes back online learns it was cut
  off.
- A resend of the same request on the old keys gets the same answer again. This is how a lost answer is recovered.
- Anything else on replaced keys, a different key change or any other request, means two devices hold the pairing.
  The signing host ends the pairing on its current keys and tells the user on the phone.
- A change of keys that a change made less than 12 hours before is answered `Rejected`. Each change registers a
  statement allowance for the new keys, so this bounds what a copy can spend by changing keys. The first change after
  pairing is not limited.
- A change is answered `Rejected` when its new statement account is the old keys' account, or already belongs to a
  pairing, live or ended. The signing host tells keys apart by their statement account.

If a thief changes keys first, the real pairing host's next message arrives on replaced keys, and the pairing ends for
both.

![The pairing host asks to move from keys A to B. The signing host checks the change, saves B before answering and refuses A. A lost answer is recovered by resending the same request on keys A. The signing host keeps sending Disconnected on keys A. If the copy then sends anything on keys A, the signing host sees two holders, ends the pairing and tells the user. If it stays silent, keys A stay refused. Either way the pairing ends 30 days after it began.](assets/paired-session-lifecycle/key-change.svg)

### Age and refused keys

For each wallet, the signing host keeps a record of its pairings: when each began, which a key change never resets,
and which keys replaced which. A pairing ends 30 days after it began. A pairing the record does not know counts as
beginning when the record began.

Replaced, expired, disconnected and revoked keys go on a refused list. The core checks it on every path that serves or
resumes a peer, so no app can skip it. A `Disconnected` from the peer adds its keys to the list.

![A message on the current keys of a pairing under 30 days old is served, unless it is a key change, which is accepted only when the new account is unused, 12 hours have passed since the last change and the host can register allowances. A message on keys a key change replaced gets the same answer again if it resends that change, and otherwise ends the pairing as held twice. Any other keys are refused.](assets/paired-session-lifecycle/message-checks.svg)

The app learns when a peer moved to new keys, so it replaces its stored peer and can show when the device last changed
keys in its list of paired devices. That notice, and the new ways a served pairing can end, are breaking changes to the
Swift and Kotlin bindings. Both apps adopt them in the release that turns enforcement on.

### Hosts that run their own transport

The Polkadot App on iOS and Android keeps its own SSO transport and hands each message to the core. The core can only
refuse what reaches it, so it also tells such a host whether a peer is still served. The host asks before serving a
peer, stops when told to, and does not serve a peer whose standing it cannot learn. The core's entry point that answers
a request without checking standing refuses paired peers before enforcement ships.

The browser signing host cannot register statement allowances, so it rejects every key change. Its pairings end at the
30-day limit.

### Order of release

Enforcement ships once key changes are in the deployed pairing hosts and both apps serve through the standing check.
A pairing host that cannot change keys, such as host-papp or an older dot.li or CLI build, keeps working until the
30-day limit and then has to pair again.

### What a copy can still do

![A copy taken on day 10 stops working at the pairing host's next key change, within a day. Where keys never change, it works until the pairing ends at day 30. Without enforcement it works until the user signs out.](assets/paired-session-lifecycle/copy-window.svg)

What a copied session still gives, per secret.

| Secret | A copy can, without the phone | Cut off |
| --- | --- | --- |
| `ss_secret`, `enc_secret` | Read responses and send requests the phone attributes to the real host | Yes, at the next key change or at expiry |
| `root_entropy_source` | Work out each product's entropy, offline | No |
| `identity_chat_private_key` | Read the user's chat | No |
| Automatic-signing product keys | Sign that product's transactions | No |

The last three need the pairing host to stop holding seed-derived secrets, for example by asking the signing host for
per-product entropy over the session. That is a protocol change of its own and goes to a follow-up issue, starting with
the automatic-signing keys.

Key changes bound a one-time copy. Script that runs on every visit reads each new set of keys too, since they are
stored beside the session. Stopping that needs dot.li to keep the session under a key the page cannot export, which is
dot.li's change.

## Trade-offs

- Responses sent before a key change stay readable to a copy for as long as the statement store keeps them.
- Every pairing that exists when enforcement ships ends on the same day, 30 days later, and its user pairs again.
- A pairing host must send nothing on its old keys once it has asked to change them, or the pairing ends. Two tabs of
  one pairing host racing a change can end it too.
- Anyone holding the keys can send `Disconnected` and make the user pair again. This fails safe. The pairing host
  checks the signer of a `Disconnected`, so it cannot be forged in the other direction.
- Users scan a QR code again every 30 days.
- The pairing host's own record of when it paired stays, but it only stops an honest host.

## Open questions

- Should the signing host also end a session after 7 days without a key change? It shortens how long a thief holds the
  session of a device that went offline, at the cost of a QR scan after a week away.

[issue]: https://github.com/paritytech/trinity-user-agents/issues/2124
