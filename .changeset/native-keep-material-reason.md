---
"@parity/truapi-host": patch
---

`keep_material` on native hosts fails with `NativeKeepMaterialError`: a refusal carries its `MaterialFailure` reason as a value, and a database failure carries its message.
