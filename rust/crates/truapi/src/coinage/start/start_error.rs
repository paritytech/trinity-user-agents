//! [`StartError`]: why an operation did not start.

use crate::{
	coinage::{
		Asset, ledger::MarkError, namespace::InvalidEntropy, operation::OperationError,
		registration::RegisterError, selection::SelectError,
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
	/// The purse covers the request only with held-back value. The spend may take it once
	/// the user has confirmed that.
	#[display("the user has to confirm that the spend takes held-back value")]
	NeedsConfirmation,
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
	/// This input is in use by another transaction that has not failed.
	#[display("the input is already in use: {_0:?}")]
	#[from(skip)]
	InputTaken(#[error(not(source))] Asset),
	/// The secret of this input was handed out, and only a reclaim may take it back.
	#[display("the secret of the input was handed out: {_0:?}")]
	#[from(skip)]
	InputDisclosed(#[error(not(source))] Asset),
	/// This output exists already, although it was just allocated.
	#[display("the output exists already: {_0:?}")]
	#[from(skip)]
	OutputNotFresh(#[error(not(source))] Asset),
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
	/// Something happened to the operation since this step was planned. Another run
	/// registered transactions, or the operation was cancelled or ended.
	#[display("the operation went on since this step was planned")]
	StepOutdated,
	/// The recovery phrase's entropy gives no key for an exported coin.
	#[from]
	InvalidEntropy(InvalidEntropy),
	/// The store failed.
	#[from]
	Db(DbError),
}

impl StartError {
	/// Why [`operation::begin`](crate::coinage::operation::begin) refused an operation with
	/// `error`.
	pub fn from_refused_begin(error: OperationError) -> Self {
		match error {
			OperationError::KeyReused => Self::KeyReused,
			OperationError::Db(error) => Self::Db(error),
			error @ (OperationError::NotCancellable | OperationError::UnknownOperation) => {
				unreachable!("beginning an operation cancels and reads none: {error}")
			},
		}
	}

	/// Whether more free unload tokens could make the start succeed.
	pub fn is_for_too_few_tokens(&self) -> bool {
		matches!(self, Self::NoUnloadToken)
	}

	/// Whether more value could make the start succeed.
	///
	/// Fewer free tokens can mean more value. For example, the only coin of the user is
	/// due for recycling, so a payment may not take it. The recycling stops while few
	/// tokens are free, and then the payment may take the coin.
	pub fn is_for_too_little_value(&self) -> bool {
		matches!(self, Self::InsufficientFunds { .. } | Self::NeedsConfirmation)
	}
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
			RegisterError::InputTaken(input) => Self::InputTaken(input),
			RegisterError::Disclosed(input) => Self::InputDisclosed(input),
			RegisterError::OutputNotFresh(output) => Self::OutputNotFresh(output),
			RegisterError::Db(error) => Self::Db(error),
		}
	}
}

impl From<MarkError> for StartError {
	fn from(error: MarkError) -> Self {
		match error {
			MarkError::AssetTaken(asset) => Self::InputTaken(asset),
			MarkError::Db(error) => Self::Db(error),
		}
	}
}

/// Why the store transaction of a start is rolled back.
#[derive(Debug, derive_more::From)]
pub enum Rollback {
	/// The key names an operation with the same kind and arguments, which is no
	/// error for the caller.
	OperationExists,
	/// The start failed.
	#[from(StartError, InvalidEntropy, DbError)]
	Failed(StartError),
}

impl From<RegistrationError<Rollback>> for Rollback {
	fn from(error: RegistrationError<Rollback>) -> Self {
		match error {
			RegistrationError::Hook(rollback) => rollback,
			RegistrationError::Db(error) => error.into(),
			RegistrationError::UnknownDomain(_) => StartError::NotServed.into(),
			RegistrationError::UnknownDependency(_) |
			RegistrationError::DependencyOnOtherChain { .. } |
			RegistrationError::DependencyInUnservedDomain { .. } => {
				unreachable!("the transactions of a start depend on no other one")
			},
		}
	}
}
