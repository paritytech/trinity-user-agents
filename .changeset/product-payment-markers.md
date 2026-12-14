---
"@parity/truapi": minor
"@parity/truapi-host": minor
---

The table names the payment signals a host raises, so a payment problem reaches Sentry as a marker with declared fields rather than as a log line a host wrote for itself.

A payment that ended in a failed status is `truapi.product_payment.failed` at warn, carrying the product and which of the host's own failure constants it stopped on. A payment or a top up that could not be started for a reason the host has no case for is `truapi.product_payment.request_failed` at error, carrying the product, which of the two was asked for, and what the host named the failure. A stream a product reads payment state from is `truapi.product_payment.stream_failed` at warn, carrying which stream it was, what the host named the failure, and the product where the stream was scoped to one.

Every key either names is text or a count, since a label is a standing claim the core wrote the value in its own source and these arrive from a host. An amount, a destination and a provider's own words are named by none of them, so what leaves is the condition rather than the payment.
