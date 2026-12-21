//! The numbers and the bytes the module and its host exchange.

pub mod http;

/// What `guest_start` returns when the entry module and its promise jobs have run.
pub const STARTED: u32 = 0;
/// What `guest_start` returns when the entry is not a path inside the worker's folder.
pub const START_INVALID_ENTRY: u32 = 1;
/// What `guest_start` returns when QuickJS or the worker environment could not be set
/// up. The module passed QuickJS's error to `start_error` first.
pub const START_ENGINE: u32 = 2;
/// What `guest_start` returns when the entry module could not be loaded or threw. The
/// module passed the script's error to `start_error` first.
pub const START_ENTRY: u32 = 3;

/// What `module_len` returns for a module the host cannot supply.
pub const NO_MODULE: u32 = u32::MAX;

/// `console.debug`, as `log` receives it.
pub const LOG_DEBUG: u32 = 0;
/// `console.log` and `console.info`, as `log` receives them.
pub const LOG_INFO: u32 = 1;
/// `console.warn`, as `log` receives it.
pub const LOG_WARN: u32 = 2;
/// `console.error` and errors the guest caught from the script, as `log` receives them.
pub const LOG_ERROR: u32 = 3;
