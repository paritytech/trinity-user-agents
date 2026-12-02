---
"@parity/truapi": patch
---

No runtime behaviour changes. Rust sources use the standard library idioms stabilized between 1.64 and 1.98: `core::future` instead of the `futures` equivalents, `array_windows`, `LazyLock`, `let ... else`, `is_some_and`/`is_none_or`, `Duration::from_mins`/`from_hours`, `Waker::noop`, `std::assert_matches!`, and the standard file-lock methods in place of `fs2`. CI denies warnings through `CARGO_BUILD_WARNINGS=deny`.