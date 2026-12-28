//! Why an operation did not start.

use crate::{
	coinage::{
		ledger::MarkError, namespace::InvalidEntropy, registration::RegisterError,
		selection::SelectError,
	},
	durable::RegistrationError,
	store::DbError,
};

/// Why nothing was started. Nothing was written.
#[must_use]
#[derive(Debug, derive_more::Display, derive_more::Error, derive_more::From)]
pub enum StartError {
	/// The purse does not cover the request, or covers it only with held-back value that
	/// the spend may not take.
	#[display("insufficient funds: {available} cents available")]
	InsufficientFunds {
		/// What the purse may take now or later.
		available: u64,
	},
	/// The unloads of the plan need more tokens than are free. A token that another
	/// waiting unload needs is not free.
	#[display("no unload token is free")]
	NoUnloadToken,
	/// The amount of a top-up is too large to be split into transactions.
	#[display("a top-up of {amount} cents is above the largest one of {largest} cents")]
	AmountTooLarge {
		/// The requested amount, in cents.
		amount: u64,
		/// The largest amount one top-up may have, in cents.
		largest: u64,
	},
	/// An input that the caller chose is in use by now, or its secret was handed out. A
	/// failure of the store is [`Self::Db`] instead.
	#[display("the registration was refused: {_0}")]
	Refused(#[error(not(source))] RegisterError),
	/// The request has nothing to do, such as a spend of zero cents or an import of no
	/// coins.
	#[display("the request has nothing to do")]
	EmptyRequest,
	/// The durability layer does not serve the coinage domain.
	#[display("the durability layer does not serve the coinage domain")]
	NotServed,
	/// The key names an operation with a different kind or arguments.
	#[display("the key names an operation with different arguments")]
	KeyReused,
	/// The recovery phrase's entropy gives no key for an exported coin.
	#[from]
	InvalidEntropy(InvalidEntropy),
	/// The store failed.
	#[from]
	Db(DbError),
}

impl From<SelectError> for StartError {
	fn from(error: SelectError) -> Self {
		match error {
			SelectError::ZeroAmount => Self::EmptyRequest,
			SelectError::InsufficientFunds { available } => Self::InsufficientFunds { available },
			SelectError::NoUnloadToken => Self::NoUnloadToken,
		}
	}
}

impl From<RegisterError> for StartError {
	fn from(error: RegisterError) -> Self {
		match error {
			RegisterError::Db(error) => Self::Db(error),
			RegisterError::InputTaken(_) |
			RegisterError::OutputNotFresh(_) |
			RegisterError::Disclosed(_) => Self::Refused(error),
		}
	}
}

impl From<MarkError> for StartError {
	fn from(error: MarkError) -> Self {
		match error {
			MarkError::AssetTaken(asset) => Self::Refused(RegisterError::InputTaken(asset)),
			MarkError::Db(error) => Self::Db(error),
		}
	}
}

/// What ends a start inside its store transaction, which is then rolled back.
#[derive(Debug, derive_more::From)]
pub enum Refusal {
	/// The key names an operation with the same kind and arguments, which is no
	/// error for the caller.
	Existing,
	/// The start failed.
	#[from(StartError, RegisterError, InvalidEntropy, DbError)]
	Failed(StartError),
}

impl From<RegistrationError<Refusal>> for Refusal {
	fn from(error: RegistrationError<Refusal>) -> Self {
		match error {
			RegistrationError::Hook(refusal) => refusal,
			RegistrationError::Db(error) => error.into(),
			RegistrationError::UnknownDomain(_) |
			RegistrationError::UnknownDependency(_) |
			RegistrationError::DependencyOnOtherChain { .. } |
			RegistrationError::DependencyInUnservedDomain { .. } => StartError::NotServed.into(),
		}
	}
}
