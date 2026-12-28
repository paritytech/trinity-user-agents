//! The policy parameters of a record: what the durability layer stores with it,
//! so that this release and every later one can build its transaction.
//!
//! They hold the call, the retry policy and the unload token of the last
//! attempt. The inputs and outputs are stored by
//! [`registration`](super::registration).

use parity_scale_codec::{Decode, Encode};
use subxt::utils::AccountId32;

use super::{operation::Retry, tokens::TokenId};
use crate::durable::PolicyParams;

/// The version of the policy-parameter layout this release writes.
pub const PARAMS_VERSION: u8 = 1;

/// The call a transaction makes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Encode, Decode)]
pub enum Call {
	/// Split a coin.
	Split,
	/// Transfer a coin.
	Transfer,
	/// Recycle a coin into an entry.
	Recycle,
	/// Unload entries into coins.
	UnloadToCoins,
	/// Unload entries into the external asset, at this account.
	UnloadToExternal(AccountId32),
	/// Load entries from the external asset, paid by this account.
	Load(AccountId32),
}

impl Call {
	/// Whether it unloads entries, which costs one unload token.
	pub fn is_unload(self) -> bool {
		matches!(self, Self::UnloadToCoins | Self::UnloadToExternal(_))
	}
}

/// The free unload token of a record's last attempt.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Encode, Decode)]
pub enum UnloadToken {
	/// No attempt was built yet, or the call needs no token.
	NotPicked,
	/// The last attempt presents this token.
	Picked(TokenId),
	/// An imported unload, whose token the wallet it comes from did not store.
	Unknown,
}

/// A record's policy parameters.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Encode, Decode)]
pub struct RecordParams {
	call: Call,
	retry: Retry,
	token: UnloadToken,
}

impl RecordParams {
	/// The parameters of a record that no attempt was built for.
	pub fn unbuilt(call: Call, retry: Retry) -> Self {
		Self { call, retry, token: UnloadToken::NotPicked }
	}

	/// The same parameters with another retry rule.
	pub fn with_retry(self, retry: Retry) -> Self {
		Self { retry, ..self }
	}

	/// The same parameters with the token that an attempt presents.
	pub fn with_token(self, token: UnloadToken) -> Self {
		Self { token, ..self }
	}

	/// The call the record makes.
	pub fn call(&self) -> Call {
		self.call
	}

	/// When a failed attempt is built again.
	pub fn retry(&self) -> Retry {
		self.retry
	}

	/// The token that the last attempt presents.
	pub fn token(&self) -> UnloadToken {
		self.token
	}

	/// The SCALE encoding, after the version byte of the layout.
	pub fn to_params(self) -> PolicyParams {
		PolicyParams((PARAMS_VERSION, self).encode())
	}

	/// The parameters `params` holds, or none when they do not decode.
	pub fn from_params(params: &PolicyParams) -> Option<Self> {
		let (version, decoded) = <(u8, Self)>::decode(&mut params.0.as_slice()).ok()?;
		(version == PARAMS_VERSION).then_some(decoded)
	}
}

#[cfg(test)]
mod tests;
