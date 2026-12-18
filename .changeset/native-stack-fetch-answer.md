---
"@parity/truapi-host": minor
---

A host's `fetchStackDescriptor` (`fetch_stack_descriptor` in Rust) returns a `StackFetchAnswer` on native and browser hosts: the HTTP status, the `ETag` and `Location` headers and, for a `200`, the body. The host sends the `GET` without following redirects and fails only when no answer came. The core decides what each status means. `StackFetchResponse` is removed, along with the browser's `document` and `notModified` answers. The method's docs cover the rest of what a host must do, such as `If-None-Match` and the `maxBytes` limit.
