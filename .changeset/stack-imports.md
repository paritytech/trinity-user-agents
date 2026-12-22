---
"@parity/truapi": minor
"@parity/truapi-host": major
---

A host build config can carry an optional `imports`, false when absent: whether the build runs a stack a person imports
from a link. Parity's nightly and preview configs set it, and the release config does not. Safetynet builds use the
nightly config until #2442 lands, so they accept imports too.

`BundledStack` takes an optional `imported` link, and the runtime, `launchServices`, `chainId`, `Stack.openBundled` and
`checkStackDubForClaim` then run that stack. `Stack.openBundled` also takes the stack's database directory. A host first
imports the stack with the native `importStack`, which fetches through a `NativeStackFetcher`, or the browser bundle's
`importStack`, which `/web` does not expose yet. The import stores the first copy in that stack's storage and returns a
`StackImport`: the bundled stack for a link to the build's own stack, and otherwise a `StackImportPrompt` to show the
person. A refusal stores no record and is a `StackImportError`, which on the web is an `Error` with a `kind`. Importing
again refetches the descriptor only when it would refuse the stored copy, such as an expired one. When the person
declines a stack they never confirmed, the host deletes its storage, which `BundledStack.storageName` names on native.

Starting an imported stack on native can fail with two new `NativeRuntimeConfigError` cases, so an exhaustive match
needs two more arms: `NotImported` when no copy is stored, and `ImportsNotAccepted` when the build does not accept
imports. An imported stack's chains get file-safe ids, and `StackServices.paymentAsset` is `nil`, since no build config
lists the ids an app keeps that stack's payment asset under.
