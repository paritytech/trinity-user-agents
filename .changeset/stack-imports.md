---
"@parity/truapi": minor
"@parity/truapi-host": major
---

A host can run a stack that a person imports from a link, in a build whose config sets the new optional `imports`.
Parity's nightly and preview configs set it, and the release config does not.

The host first calls `importStack`, which fetches the descriptor, checks it and stores it in that stack's own storage.
It returns what to show the person before the first start, or fails with a `StackImportError` that says why. A native
host passes it a `NativeStackFetcher`. On the web it is in the browser bundle but not in `/web`. With the link in
`BundledStack.imported`, the runtime, `launchServices`, `chainId` and `Stack.openBundled` then run that stack.
`Stack.openBundled` takes the stack's database directory, and `BundledStack.storageName` names that directory.

Breaking: `NativeRuntimeConfigError` has two more cases, so a native host that matches every case has to add them. It
gets `NotImported` when no copy of the stack is stored, and `ImportsNotAccepted` when the build does not accept imports.
