---
"@parity/truapi": minor
"@parity/truapi-host": major
---

A host can run a Trinity stack from a link, even if the app wasn't built with that stack. This is for testers who want
to try a test network created after their build was made. The build config has to set the new optional `imports`, as
Parity's nightly and preview configs do, and `truapi-host stack verify --config` accepts it.

The host sets the link in `BundledStack.imported` and calls `importStack` before the stack's first run. The core fetches
the stack's descriptor, checks it and saves it, then returns what to show in the confirmation prompt. If the import
fails, the `StackImportError` says why. Once the person confirms, the host starts the core with the same `BundledStack`.

On native, `importStack` is a method on `BundledStack`. It takes a database directory for that stack, which
`BundledStack.storageName()` names, and a `NativeStackFetcher` that downloads the descriptor. `Stack.openBundled` needs
the same directory to open an imported stack. On the web, `importStack` comes from `@parity/truapi-host/wasm/web`,
because the `/web` entry does not expose it yet.

The details another device sends when pairing, such as its name, now also lose zero-width spaces, line and paragraph
separators and tag characters before a host shows them. A detail with nothing visible left is dropped.

Breaking: `NativeRuntimeConfigError` has two more cases, so a native host that handles every case has to add them. The
core fails with `NotImported` when it has no stored copy of the stack it can run, and with `ImportsNotAccepted` when the
build does not accept imports.
