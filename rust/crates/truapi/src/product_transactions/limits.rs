//! The limits every host applies to a product's durable transactions, so a
//! product can rely on them.

use truapi::latest::{
	DurableTransactionName, HostCreateAndSubmitTransactionError, HostSubmitTransactionError,
	RetryRules,
};

/// Attempts after the first one a call may ask for.
const MAX_RETRIES: u8 = 4;

/// How far ahead of now a call's deadline may be, which is 6 hours.
const MAX_DEADLINE_AHEAD_MS: u64 = 6 * 60 * 60 * 1000;

/// Transactions a product may have that are not terminal yet.
pub const MAX_LIVE_TRANSACTIONS: u32 = 16;

/// The longest group or key, in bytes of UTF-8.
const MAX_NAME_BYTES: usize = 64;

/// A field of a request that is out of range.
#[derive(Debug, PartialEq, thiserror::Error)]
#[must_use]
pub enum InvalidField {
	/// A group or key is too long.
	#[error("{field} is {bytes} bytes, expected at most {MAX_NAME_BYTES} bytes of UTF-8")]
	NameTooLong {
		/// `group` or `key`.
		field: &'static str,
		/// Its length in bytes.
		bytes: usize,
	},
	/// A group or key contains "/".
	#[error("{field} {value:?} contains \"/\", expected a name without it")]
	NameWithSlash {
		/// `group` or `key`.
		field: &'static str,
		/// The name.
		value: String,
	},
	/// `max_retries` is out of range.
	#[error("max_retries is {0}, expected 1 to {MAX_RETRIES}")]
	MaxRetries(u8),
	/// The deadline has passed.
	#[error(
		"deadline {deadline} is not after now, {now}, expected a later Unix time in milliseconds"
	)]
	PastDeadline {
		/// The deadline, in Unix milliseconds.
		deadline: u64,
		/// The host's time, in Unix milliseconds.
		now: u64,
	},
	/// The deadline is too far ahead.
	#[error(
		"deadline {deadline} is more than 6 hours after now, {now}, expected at most {MAX_DEADLINE_AHEAD_MS} milliseconds ahead"
	)]
	DistantDeadline {
		/// The deadline, in Unix milliseconds.
		deadline: u64,
		/// The host's time, in Unix milliseconds.
		now: u64,
	},
}

/// Checks that `name`'s group and key fit the limits.
pub fn check_name(name: &DurableTransactionName) -> Result<(), InvalidField> {
	check_name_part("group", &name.group)?;
	check_name_part("key", &name.key)
}

fn check_name_part(field: &'static str, value: &str) -> Result<(), InvalidField> {
	if value.len() > MAX_NAME_BYTES {
		return Err(InvalidField::NameTooLong { field, bytes: value.len() });
	}
	if value.contains('/') {
		return Err(InvalidField::NameWithSlash { field, value: value.to_owned() });
	}
	Ok(())
}

/// Checks that `rules` fit the limits at `now`, in Unix milliseconds.
pub fn check_retry_rules(rules: &RetryRules, now: u64) -> Result<(), InvalidField> {
	if !(1..=MAX_RETRIES).contains(&rules.max_retries) {
		return Err(InvalidField::MaxRetries(rules.max_retries));
	}
	let Some(deadline) = rules.deadline else { return Ok(()) };
	if deadline <= now {
		return Err(InvalidField::PastDeadline { deadline, now });
	}
	if deadline - now > MAX_DEADLINE_AHEAD_MS {
		return Err(InvalidField::DistantDeadline { deadline, now });
	}
	Ok(())
}

impl From<InvalidField> for HostCreateAndSubmitTransactionError {
	fn from(field: InvalidField) -> Self {
		Self::InvalidRequest { reason: field.to_string() }
	}
}

impl From<InvalidField> for HostSubmitTransactionError {
	fn from(field: InvalidField) -> Self {
		Self::InvalidRequest { reason: field.to_string() }
	}
}

#[cfg(test)]
mod tests;
