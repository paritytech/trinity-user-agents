---
"@parity/truapi-host": patch
---

A material resolution joins the Bulletin fetches it needs before it sends its first update. A host that re-renders a card and cancels the old resolution as soon as the new one has answered keeps the one fetch both share, so Bulletin is asked for the material once. Cancelling in the moment between that first update and the join used to stop the shared fetch, and the new resolution then started a second lookup.
