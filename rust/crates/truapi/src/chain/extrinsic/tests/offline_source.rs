//! [`OfflineSource`]: a build source that answers from fixtures.

use std::sync::atomic::{AtomicUsize, Ordering};

use subxt::utils::{AccountId32, H256};

use crate::chain::extrinsic::{
	ExtrinsicBuildError, ExtrinsicBuilder,
	builder::{BuildSource, RuntimeAtBirth, start_build},
};

/// Answers a build from a fixture runtime and a fixed account nonce, and
/// counts how often the nonce was read.
pub struct OfflineSource {
	genesis: H256,
	runtime: RuntimeAtBirth,
	account_nonce: u64,
	nonce_reads: AtomicUsize,
}

impl OfflineSource {
	/// A source for the chain `genesis` whose finalized head runs `runtime`,
	/// and whose accounts are all at nonce 0.
	pub fn new(genesis: H256, runtime: RuntimeAtBirth) -> Self {
		Self { genesis, runtime, account_nonce: 0, nonce_reads: AtomicUsize::new(0) }
	}

	/// Every account's next nonce is `nonce`.
	pub fn with_account_nonce(mut self, nonce: u64) -> Self {
		self.account_nonce = nonce;
		self
	}

	/// A builder for an extrinsic on this source's chain.
	pub fn start_build(&self) -> ExtrinsicBuilder<'_> {
		start_build(self, self.genesis)
	}

	/// How many times a build asked for an account nonce.
	pub fn nonce_reads(&self) -> usize {
		self.nonce_reads.load(Ordering::SeqCst)
	}
}

#[async_trait::async_trait]
impl BuildSource for OfflineSource {
	async fn runtime_at_birth(
		&self,
		_genesis: H256,
	) -> Result<RuntimeAtBirth, ExtrinsicBuildError> {
		Ok(self.runtime.clone())
	}

	async fn account_nonce(
		&self,
		_genesis: H256,
		_account: AccountId32,
	) -> Result<u64, ExtrinsicBuildError> {
		self.nonce_reads.fetch_add(1, Ordering::SeqCst);
		Ok(self.account_nonce)
	}
}
