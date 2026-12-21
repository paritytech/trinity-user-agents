---
"@parity/truapi": minor
"@parity/truapi-host": minor
---

A host build config can carry an optional `imports`, false when absent, which says whether the build runs a stack a
person imports from a link. Parity's nightly and preview configs set it, and the release config does not.

`BundledStack` takes an optional `imported` link, and every entry point that takes it runs that stack: the runtime,
`launchServices`, `chainId`, `Stack.openBundled`, which now also takes the stack's database directory, and
`checkStackDubForClaim`. A host imports the stack before it first runs it, with `importStack` on native or the browser
bundle's `importStack`. The import fetches the descriptor, stores the first copy in that stack's own storage and returns
what the confirmation prompt shows: the stack's name and whether it is unsigned, local and unencrypted, or on the
bundled stack's TLD. A link to the build's own stack runs the bundled stack with no import. The core refuses an import
in a build without `imports`, a stack that names a reserved value and, on native, one the app could not launch on, and a
refused import stores nothing. `BundledStack.storageName` gives the name a host keeps an imported stack's data under.
