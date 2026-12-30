---
"@parity/truapi-host": patch
---

A `chain.getHeadStorage` read answers every item it asks for. A node starts only as many items as the follow has free operation slots and leaves out the rest. The host starts the items left out as slots free up, reports their results under the operation id the product was given, and ends the read with one `OperationStorageDone`. When a part fails, the read ends with `OperationError` or `OperationInaccessible` under the same operation id. Products used to read the items left out as having no value.
