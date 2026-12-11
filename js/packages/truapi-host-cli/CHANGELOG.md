<!--
Copyright 2026 Parity Technologies (UK) Ltd.
SPDX-License-Identifier: MIT
-->

# Changelog

All notable changes to `@parity/truapi-host-cli` (see README, "Versioning
and releases").

## 0.1.0 (unreleased)

Initial release: a terminal host for `@parity/truapi-host`.

- The full required typed callback surface plus the optional
  permission-status probe, bridged through the package's own generated
  adapter (no hand-written SCALE). The optional `chat`, `contacts`, `game`,
  `pocket` and `scanner` groups are deliberately absent, since a terminal
  host holds no chat lists, contacts, game reminders, cards or camera.
- Runs the Trinity stack the embedding app bundles (link and signed
  descriptor), serves the chains it has endpoints for, and builds the V5
  transactions the embedder lists in `extensionVersions`. Optional
  `fetchStackDescriptor` and `stackChanged` go to the core, so it can take
  a newer descriptor and report the stack's status.
- Locale subscription (BCP 47), defaulting to the process locale.
- Confirm prompts for every review the core can raise, including the
  RFC-0023 `SignVrf`, the requesting product on every signing review that
  names one, the `StatementStoreProductSign` statement payload
  (signed as-is, never presented with the raw-message convention) and the
  `ProductSubtree` account-key resolution.
- In-process wasm boot (`initSync`) and an in-process loopback wire for
  same-process products.
- Terminal presenter: pairing QR (offline, instant), progress through the
  silent `Authenticating` window, deliberately modest confirm prompts that
  defer content verification to the paired wallet. On a non-TTY, reviews
  are denied and permission prompts are left unanswered.
- Permission prompts offer once, always and never. A yes and a bare Enter
  under `defaultYes` allow once, any other answer stores nothing, and a
  presenter that answers only yes/no never stores a decision.
- Prompt routing for embedded contexts: `input: "tty"` asks on the
  controlling terminal when the standard streams belong to a parent process
  (git remote helpers), and approves nothing when no terminal exists.
- Batch context on prompts: when confirms queue up, each prompt states how
  many approvals wait behind it.
- Owner-only (0600) JSON file storage for core and product state. Product
  storage cleared on logout and on identity change.
- Chain-connection pool keyed by genesis hash: per-lease request-id
  rewriting, subscription routing, capped leases per socket,
  order-preserving delivery.
- `serializeOperationStarts`: the load-bearing product-side shim for the
  chain-head operation-ordering hazard.
- `explainProductError` / `isProbableSsoTimeout`: translate the untyped 180s
  SSO timeout into actionable guidance.
