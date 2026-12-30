---
"@parity/truapi-host": minor
---

`BundledStack.descriptorUrl()` gives the URL the core fetches a stack's descriptor from. A signed stack stays the same
stack when its publisher moves it to another URL, and its storage name stays the same too. A native app given a link to
the stack it runs compares the URLs, and imports the stack from the new link if they differ.

`StackHTTPClient` in the Swift package is public, so an app can pass one to
`BundledStack.importStack(databaseDirectory:fetcher:)` to fetch the descriptor.
