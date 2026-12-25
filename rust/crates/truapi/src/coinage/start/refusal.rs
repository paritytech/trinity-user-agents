//! Why an operation did not start.

use crate::{
	coinage::{
		namespace::InvalidEntropy, operation::OperationError, registration::RegisterError,
		selection::SelectError,
	},
	durable::RegistrationError,
	store::DbError,
};

/// Why nothing was started. Nothing was written.
#[must_use]
#[derive(Debug, derive_more::Display, derive_more::Error, derive_more::From)]
pub enum StartError {
	/// The purse does not cover the request (B3 invariant 4).
	#[display("insufficient funds: {available} cents available")]
	InsufficientFunds {
		/// What the purse may take now or later.
		available: u64,
	},
	/// The free tokens that no waiting unload needs do not reach the plan's
	/// unloads (D1 invariant 1).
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
	/// C1 refused the rows: another registration took an input the caller
	/// chose first, or an input is disclosed (C1).
	#[display("the registration was refused: {_0}")]
	#[from]
	Refused(#[error(not(source))] RegisterError),
	/// The request has nothing to do.
	#[display("the request has nothing to do")]
	Nothing,
	/// The durability layer does not serve the coinage domains (§1).
	#[display("the durability layer does not serve the coinage domains")]
	NotServed,
	/// The key names an operation with a different kind or arguments (B4).
	#[display("the key names an operation with different arguments")]
	KeyReused,
	/// The operation went on since this step was planned. Another step registered
	/// transactions, or the operation was cancelled or ended.
	#[display("the operation went on since this step was planned")]
	StepOutdated,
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
			SelectError::InsufficientFunds { available } => Self::InsufficientFunds { available },
			SelectError::NoUnloadToken => Self::NoUnloadToken,
		}
	}
}

/// Why an operation that [`operation::begin`](crate::coinage::operation::begin) refused
/// did not start.
pub fn refuse_operation(error: OperationError) -> StartError {
	match error {
		OperationError::KeyReused => StartError::KeyReused,
		OperationError::NotCancellable | OperationError::UnknownOperation => {
			unreachable!("beginning an operation cancels and reads none: {error}")
		},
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
