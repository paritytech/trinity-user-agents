//! Why an operation did not start.

use super::Launched;
use crate::{
	coinage::{registration::RegisterError, selection::SelectError},
	durable::RegistrationError,
	store::DbError,
};

/// Why nothing was started. Nothing was written.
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
	/// C1 refused the rows: another registration took an input the caller
	/// chose first, or an input is disclosed (C1).
	#[display("the registration was refused: {_0}")]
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
	/// The store failed.
	Db(DbError),
}

/// Why the registration was refused inside its store transaction.
#[derive(Debug, derive_more::From)]
pub enum Refusal {
	/// Selection failed.
	Select(SelectError),
	/// Too few tokens are free for the plan.
	NoUnloadToken,
	/// C1 refused the rows.
	Register(RegisterError),
	/// The plan is empty.
	Nothing,
	/// The key names an operation with the same kind and arguments.
	Existing,
	/// The key names an operation with a different kind or arguments.
	KeyReused,
	/// The durability layer does not serve the domain.
	NotServed,
	/// The store failed.
	Db(DbError),
}

impl Refusal {
	/// What the start answers: an operation that is known already is no error.
	pub fn into_launched(self) -> Result<Launched, StartError> {
		match self {
			Self::Existing => Ok(Launched::Existing),
			refusal => Err(refusal.into()),
		}
	}
}

impl From<rusqlite::Error> for Refusal {
	fn from(error: rusqlite::Error) -> Self {
		Self::Db(error.into())
	}
}

impl From<RegistrationError<Refusal>> for Refusal {
	fn from(error: RegistrationError<Refusal>) -> Self {
		match error {
			RegistrationError::Hook(refusal) => refusal,
			RegistrationError::Db(error) => Self::Db(error),
			RegistrationError::UnknownDomain(_) |
			RegistrationError::UnknownDependency(_) |
			RegistrationError::DependencyOnOtherChain { .. } |
			RegistrationError::DependencyInUnservedDomain { .. } => Self::NotServed,
		}
	}
}

impl From<Refusal> for StartError {
	fn from(refusal: Refusal) -> Self {
		match refusal {
			Refusal::Select(SelectError::InsufficientFunds { available }) => {
				Self::InsufficientFunds { available }
			},
			Refusal::Select(SelectError::NoUnloadToken) | Refusal::NoUnloadToken => {
				Self::NoUnloadToken
			},
			Refusal::Register(error) => Self::Refused(error),
			Refusal::Nothing | Refusal::Existing => Self::Nothing,
			Refusal::KeyReused => Self::KeyReused,
			Refusal::NotServed => Self::NotServed,
			Refusal::Db(error) => Self::Db(error),
		}
	}
}
