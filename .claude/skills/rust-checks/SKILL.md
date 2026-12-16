---
name: rust-checks
description: Run the full Rust workspace verification suite (build, fmt, clippy, test) for the TrUAPI workspace, and the rules for writing Rust tests that do not flake. Use after any change to rust/crates/* before declaring a Rust change done, and when writing or changing a Rust test.
---

# Rust workspace static checks

Mirrors step 1 of `docs/local-e2e-testing.md`. Run from the repo root:

```bash
cargo build --workspace --all-targets --all-features
cargo +$(cat nightly-toolchain) fmt --check
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo test --workspace --all-features
```

Each command must finish with `Finished` / `test result: ok`. Treat any
warning as a failure (clippy is `-D warnings` already; build warnings are
not, watch them).

## Iteration shortcut

If you only touched `truapi` types/traits, scoping to that crate is fine
during iteration:

```bash
cargo build -p truapi --all-features
cargo test  -p truapi --all-features
```

Always run the workspace-wide commands once before declaring done — the
codegen and macro crates depend on `truapi`.

## Failure modes

- the pinned nightly missing → install with `rustup toolchain install "$(cat nightly-toolchain)"`
  (also needed for codegen rustdoc JSON).
- rust-analyzer flags errors but `cargo build` is clean → ignore the editor
  diagnostic. The authoritative source is `cargo`.

## Writing tests that do not flake

Runtime work runs on background threads (`test_spawner()`), so a test races
whatever it has started. A test that passes locally can still fail one CI run
in ten. Before adding a test that touches spawned work, check it against
these rules.

- **An update is not a sign that the work behind it has started.** A task
  can send its first state before it registers what it watches or fetches.
  A test that acts on that state, for example by dropping a sibling
  resolution, races the registration. Wait on the effect itself through the
  mock (`open_lookups`, `sent_rpc`, a recorded frame) with
  `test_support::wait_until`. When the code is the one that reports too
  early, fix the ordering in the code.
- **Don't compare everything a background task may still be writing to.**
  Restoring a session, activating a host or connecting can start
  background work (key rotation, allowance renewal, statement renewal)
  that writes storage or emits frames later. Asserting a whole storage map,
  frame list or event log right after `block_on` races it. Either set up
  state where that work is not due (for example session times whose keys
  are not due for rotation), or assert only the keys and frames the test is
  about.
- **Fixture values near a threshold start the work behind it.** An age just
  under a lifetime is also past shorter intervals such as the 24 hour key
  rotation. Check every interval a fixture time crosses, not only the one
  the test names.
- **Don't let the result depend on scheduling.** Don't rely on
  `thread::sleep`, `now_or_never` on work another thread does, or a fixed
  order between two spawned tasks. Wait for a condition with a deadline
  (`wait_until`, `test_support::next`) and assert on its outcome.
- **Prove a new async test is not racy.** Put a short
  `std::thread::sleep` at the point where the task under test hands off
  (just after it sends an update, or just after the call the test
  `block_on`s), and run the test. It must still pass. Then remove the
  sleep. If it fails, the test or the code has a race to fix before it
  lands.

## Codegen self-tests

If you touched `truapi-codegen`:

```bash
cargo test -p truapi-codegen --all-features
```

Covers wire-table property tests and `detect_versioned_wrapper` regressions.
