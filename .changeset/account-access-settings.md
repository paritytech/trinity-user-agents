---
"@parity/truapi-host": patch
---

When a product asks to use another product's accounts, the host prompts the user. The host settings API now reads and writes the decision that prompt stores, so a decision made at the prompt shows in settings, and a change in settings applies to the prompt and to the publisher's manifest grant.

A refusal stored under the old per-executable key still reads as `Denied`. Changing the decision in settings or answering the prompt deletes it.
