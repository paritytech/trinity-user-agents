//! The transactions of a round that can be built.

use std::sync::Arc;

use super::WaitLimit;
use crate::{
	coinage::{
		CoinSecret,
		assembly::{TokenHolder, TopUpSigner, Transaction},
		chain::RecyclerRing,
		record_params::{RecordParams, UnloadToken},
		tokens::TokenId,
	},
	durable::DurableTxId,
};

/// A transaction that has everything it needs.
pub struct PlannedBuild {
	/// Its record.
	pub record: DurableTxId,
	/// What it does.
	pub tx: Transaction,
	/// The parameters that are stored with the attempt.
	pub params: RecordParams,
	/// What authorizes it.
	pub authorization: Authorization,
}

/// What authorizes a transaction.
pub enum Authorization {
	/// The coin that signs it.
	Coin(CoinSecret),
	/// The account that pays for a load.
	Payer {
		/// Signs for the account.
		signer: Arc<dyn TopUpSigner>,
		/// The account's next nonce.
		nonce: u32,
		/// When the top-up ends, in Unix seconds. The load must not land later.
		deadline: Option<u64>,
	},
	/// A free token, which pays for an unload.
	Token {
		/// The ring that holds the entries of the unload.
		ring: RecyclerRing,
		/// The person whose token it is.
		holder: TokenHolder,
		/// The token.
		token: TokenId,
	},
}

/// An unload whose entries can all be spent. It still needs a free token.
pub struct PlannedUnload {
	/// Its record.
	pub record: DurableTxId,
	/// What it does.
	pub tx: Transaction,
	/// The parameters that are stored with the attempt, once the token is added.
	pub params: RecordParams,
	/// The ring that holds its entries.
	pub ring: RecyclerRing,
	/// How long it may wait for a token.
	pub wait_limit: WaitLimit,
}

impl PlannedUnload {
	/// The build of the unload with `token` of `holder`. The attempt is stored with the
	/// token.
	pub fn pay_with_token(self, holder: TokenHolder, token: TokenId) -> PlannedBuild {
		let Self { record, tx, params, ring, .. } = self;
		let params = params.with_token(UnloadToken::Picked(token));
		let authorization = Authorization::Token { ring, holder, token };
		PlannedBuild { record, tx, params, authorization }
	}
}
