//! Why a product's transaction is not registered, and how each call reports
//! it.

use rusqlite::Connection;
use truapi::latest::{
	DurableTransactionName, HostCreateAndSubmitTransactionError, HostSubmitTransactionError,
};

use super::{dao, limits::MAX_LIVE_TRANSACTIONS};
use crate::{
	ProductId, chain::IntoMortalError, durable::RegistrationError, store::DbError,
};

/// Why a product may not register a transaction under a name.
#[derive(Debug, thiserror::Error)]
#[must_use]
pub enum RegistrationRefusal {
	/// The product already used this group and key.
	#[error("the product already used group {:?} and key {:?}, expected an unused pair", .0.group, .0.key)]
	AlreadySubmitted(DurableTransactionName),
	/// The product has as many live transactions as it may.
	#[error("the product has {MAX_LIVE_TRANSACTIONS} live transactions, the most it may have")]
	TooManyLive,
	/// The ledger could not be read or written.
	#[error(transparent)]
	Db(#[from] DbError),
}

/// Checks that `product` has not used `name` and has room for another live
/// transaction.
pub fn check_registrable(
	conn: &Connection,
	product: &ProductId,
	name: &DurableTransactionName,
) -> Result<(), RegistrationRefusal> {
	if dao::name_taken(conn, product, name)? {
		return Err(RegistrationRefusal::AlreadySubmitted(name.clone()));
	}
	if dao::live_count(conn, product)? >= MAX_LIVE_TRANSACTIONS {
		return Err(RegistrationRefusal::TooManyLive);
	}
	Ok(())
}

/// How both registering calls report a refusal: they answer with errors of
/// different types that share these variants.
macro_rules! report_refusal_as {
	($($error:ty),+) => {$(
		impl From<RegistrationRefusal> for $error {
			fn from(refusal: RegistrationRefusal) -> Self {
				match refusal {
					RegistrationRefusal::AlreadySubmitted(_) => Self::AlreadySubmitted,
					RegistrationRefusal::TooManyLive => {
						Self::TooManyLiveTransactions { limit: MAX_LIVE_TRANSACTIONS }
					},
					RegistrationRefusal::Db(error) => Self::Unknown { reason: error.to_string() },
				}
			}
		}

		impl From<RegistrationError<RegistrationRefusal>> for $error {
			fn from(error: RegistrationError<RegistrationRefusal>) -> Self {
				match error {
					RegistrationError::Hook(refusal) => refusal.into(),
					error => Self::Unknown { reason: error.to_string() },
				}
			}
		}
	)+};
}

report_refusal_as!(HostCreateAndSubmitTransactionError, HostSubmitTransactionError);

/// How `submit_transaction` reports a transaction that is not a mortal
/// transaction of the chain.
pub fn signed_transaction_error(error: IntoMortalError) -> HostSubmitTransactionError {
	match error {
		IntoMortalError::Malformed(_) |
		IntoMortalError::LeftoverBytes(_) |
		IntoMortalError::MalformedEra(_) |
		IntoMortalError::Mortality(_) => HostSubmitTransactionError::FailedToDecode,
		IntoMortalError::Immortal => HostSubmitTransactionError::ImmortalTransaction,
		IntoMortalError::Chain(_) | IntoMortalError::UnknownBirth(_) => {
			HostSubmitTransactionError::Unknown { reason: error.to_string() }
		},
	}
}
