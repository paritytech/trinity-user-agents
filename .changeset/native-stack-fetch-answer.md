---
"@parity/truapi-host": minor
---

A native host's `fetch_stack_descriptor` (`fetchStackDescriptor` in Swift and Kotlin) returns a `StackFetchAnswer` instead of a `StackFetchResponse`. The answer carries the HTTP status, the `ETag` and `Location` headers and the body. The host sends the `GET` without following redirects, sends `If-None-Match` when the request carries an `ETag`, stops reading once the body passes `maxBytes`, and fails only when no answer came. The core decides what the answer serves: a `200` within the limit is the descriptor, a `304` counts only when an `ETag` was sent, and a redirect or any other status is a failed fetch whose reason names the status. `StackFetchResponse` is no longer in the bindings. The browser's `fetchStackDescriptor` callback still answers `document` or `notModified`, and `notModified` to a request without `ifNoneMatch` now fails the fetch.
