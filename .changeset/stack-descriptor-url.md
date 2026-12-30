---
"@parity/truapi-host": minor
---

`BundledStack.isAt(link:)` says whether a link names the stack an app runs, at the URL the app has for it. A signed stack
stays the same stack when its publisher moves it to another URL, and its storage name stays the same too. For a link with
the new URL the answer is `false`, and the app imports the stack from that link.

`StackHTTPClient` in the Swift package is public, so an app can pass one to
`BundledStack.importStack(databaseDirectory:fetcher:)` to fetch the descriptor.
