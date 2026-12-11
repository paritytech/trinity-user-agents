---
"@parity/truapi": patch
---

A materials resolution joins the fetches it needs before it sends its first update. An app that replaces a resolution as soon as it sees that update keeps the fetch the old one started instead of fetching the material a second time.
