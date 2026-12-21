---
"@parity/truapi": minor
"@parity/truapi-host": minor
---

A host build config can carry an optional `imports`, false when absent: whether the build runs a stack a person imports
from a link. Parity's nightly and preview configs set it, and the release config does not. Safetynet builds use the
nightly config until #2442 lands, so they accept imports too.

`BundledStack` takes an optional `imported` link, and the runtime, `launchServices`, `chainId`, `Stack.openBundled` and
`checkStackDubForClaim` then run that stack. `Stack.openBundled` also takes the stack's database directory. A host
imports the stack before it first runs it, with the native `importStack`, which fetches through a `NativeStackFetcher`,
or the browser bundle's `importStack`. The import stores the first copy in that stack's own storage and returns a
`StackImport`. That is the bundled stack for a link to the build's own stack, and otherwise a `StackImportPrompt` with
the stack's name and whether it is unsigned, names a URL reached without TLS, or is on the bundled stack's TLD. A
refusal stores no record and is a `StackImportError`, which on the web is an `Error` with a `kind`. Importing a stack
again fetches its descriptor again only when it would refuse the stored copy, such as an expired one. When the person
declines, the host deletes the storage, which `BundledStack.storageName` names on native.

On native, starting an imported stack can fail with two new `NativeRuntimeConfigError` cases: `NotImported` when no copy
is stored, and `ImportsNotAccepted` when the build does not accept imports. An imported stack's chains get ids that are
safe in file names.
