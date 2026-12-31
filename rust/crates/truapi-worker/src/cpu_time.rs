//! The CPU time the calling thread has used.

// The thread's CPU clock is read through libc.
#![allow(unsafe_code)]

use core::time::Duration;

/// CPU time the calling thread has used since it started.
///
/// Time the thread spends blocked or the process spends suspended does not count.
///
/// # Panics
///
/// Panics if the system has no CPU clock for a thread, which no supported target lacks.
/// A worker without it would have no turn budget.
pub fn thread_cpu_time() -> Duration {
	let mut time = libc::timespec { tv_sec: 0, tv_nsec: 0 };
	// SAFETY: `time` is a valid `timespec` for the call to fill.
	let read = unsafe { libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &raw mut time) };
	assert_eq!(read, 0, "the system has a CPU clock for the thread");
	let seconds = u64::try_from(time.tv_sec).unwrap_or(0);
	let nanoseconds = u32::try_from(time.tv_nsec).unwrap_or(0);
	Duration::new(seconds, nanoseconds)
}
