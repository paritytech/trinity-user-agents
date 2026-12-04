//! [`LevityStorage`]: a product's storage on Levity, and its free plan.

use truapi::{CallError, latest};

use super::BulletinAllowances;
use crate::{
	platform::{ProductContext, RemoteStorageHost, RemoteStoragePlanReview},
	runtime::remote_storage::{
		backend::BackendError,
		cipher::BlobCipher,
		levity::{FreeTerms, LevityBackend, LevityPlan, LevityRecord},
		tree::{Tree, TreeError},
	},
	unix_time::current_unix_secs,
};

/// How long a quote for a free plan holds, in seconds.
const FREE_QUOTE_VALIDITY_SECS: u64 = 60;

/// Why a free plan could not be set.
#[derive(Debug, derive_more::Display, derive_more::Error, derive_more::From)]
#[must_use]
pub enum FreePlanError {
	/// The user declined the plan.
	#[display("the user declined the plan")]
	Declined,
	/// The account holder would not hand out an authorization for the plan.
	#[display("{reason}")]
	Allowance {
		/// Why.
		#[error(not(source))]
		reason: String,
	},
	/// The host could not prompt the user.
	#[display("{reason}")]
	Prompt {
		/// Why.
		#[error(not(source))]
		reason: String,
	},
	/// The tree could not be walked.
	#[from(TreeError)]
	Tree(TreeError),
	/// Bulletin refused a renewal, or the record could not be kept.
	#[from(BackendError)]
	Backend(BackendError),
}

/// One product's storage on Levity.
pub struct LevityStorage {
	product: ProductContext,
	backend: LevityBackend,
	cipher: BlobCipher,
	allowances: Box<dyn BulletinAllowances>,
}

impl LevityStorage {
	/// The storage `backend` keeps, encrypted with `cipher`, whose writes get
	/// their Bulletin allowance from `allowances`.
	pub fn new(
		product: ProductContext,
		backend: LevityBackend,
		cipher: BlobCipher,
		allowances: Box<dyn BulletinAllowances>,
	) -> Self {
		Self { product, backend, cipher, allowances }
	}

	/// The backend, for reading.
	pub fn backend(&self) -> &LevityBackend {
		&self.backend
	}

	/// The product's cipher.
	pub fn cipher(&self) -> &BlobCipher {
		&self.cipher
	}

	/// Get an allowance whose authorization can hold `size` more bytes, and
	/// write with it from now on.
	pub async fn prepare_write(&mut self, size: u64) -> Result<(), String> {
		let allowance = self.allowances.allowance_for(size.max(1)).await?;
		self.backend.set_allowance(allowance);
		Ok(())
	}

	/// The product's record on this device.
	pub async fn record(&self) -> Result<LevityRecord, BackendError> {
		self.backend.record().await
	}

	/// Levity's terms now.
	pub fn terms(&self) -> FreeTerms {
		FreeTerms {
			now: current_unix_secs(),
			now_block: self.backend.now_block(),
			retention: self.backend.retention(),
		}
	}

	/// Whether a write of `length` bytes fits the product's plan. Without a
	/// plan, only the authorization bounds it.
	pub fn has_room(&self, record: &LevityRecord, length: u64) -> bool {
		match record.plan {
			None => true,
			Some(plan) => {
				!record.lapsed(current_unix_secs()) &&
					record
						.used_bytes(self.backend.now_block())
						.saturating_add(length) <=
						plan.bytes
			},
		}
	}

	/// The product's plan, or `None` until it sets one.
	pub async fn plan(&self) -> Result<Option<latest::RemoteStoragePlan>, TreeError> {
		let record = self.record().await?;
		let Some(plan) = record.plan else {
			return Ok(None);
		};
		let file_bytes = Tree::new(&self.backend, &self.cipher).file_bytes().await?;
		Ok(Some(self.plan_of(&record, plan, file_bytes)))
	}

	/// The quote for a free plan, which costs nothing.
	pub fn quote() -> latest::RemoteStorageQuote {
		latest::RemoteStorageQuote {
			price: 0,
			starts_at: None,
			valid_until: current_unix_secs().saturating_add(FREE_QUOTE_VALIDITY_SECS),
		}
	}

	/// Set the free plan `request` asks for, ending at `until_block`, once
	/// the user approves it: claim an authorization that holds its bytes, then
	/// renew every blob of the tree that would expire before the plan ends.
	pub async fn set_plan(
		mut self,
		host: &dyn RemoteStorageHost,
		request: &latest::RemoteStorageSetPlanRequest,
		until_block: u32,
	) -> Result<latest::RemoteStoragePlan, FreePlanError> {
		let review = RemoteStoragePlanReview {
			product: self.product.clone(),
			bytes: request.bytes,
			funded_until: request.funded_until,
			price: 0,
		};
		let approved = host
			.confirm_plan(review)
			.await
			.map_err(|error| FreePlanError::Prompt { reason: error.reason })?;
		if !approved {
			return Err(FreePlanError::Declined);
		}
		let mut record = self.record().await?;
		let used_bytes = record.used_bytes(self.backend.now_block());
		self.prepare_write(request.bytes.saturating_sub(used_bytes))
			.await
			.map_err(|reason| FreePlanError::Allowance { reason })?;
		let reachable = Tree::new(&self.backend, &self.cipher).reachable_blobs().await?;
		for id in record.due_for_renewal(&reachable, until_block) {
			self.backend.renew(id).await?;
			record.renewed(id, self.backend.retention());
		}
		let plan = LevityPlan { bytes: request.bytes, funded_until: request.funded_until };
		record.plan = Some(plan);
		self.backend.save_record(&record).await?;
		let file_bytes = Tree::new(&self.backend, &self.cipher).file_bytes().await?;
		Ok(self.plan_of(&record, plan, file_bytes))
	}

	fn plan_of(
		&self,
		record: &LevityRecord,
		plan: LevityPlan,
		file_bytes: u64,
	) -> latest::RemoteStoragePlan {
		let state = if record.lapsed(current_unix_secs()) {
			latest::RemoteStoragePlanState::Lapsed
		} else {
			latest::RemoteStoragePlanState::Funded
		};
		latest::RemoteStoragePlan {
			bytes: plan.bytes,
			used_bytes: record.used_bytes(self.backend.now_block()),
			file_bytes,
			price: 0,
			funded_until: plan.funded_until,
			renews: false,
			state,
			next: None,
		}
	}
}

impl From<FreePlanError> for CallError<latest::RemoteStorageSetPlanError> {
	fn from(error: FreePlanError) -> Self {
		use latest::RemoteStorageSetPlanError as Error;
		match error {
			FreePlanError::Declined => CallError::Domain(Error::Declined),
			FreePlanError::Prompt { reason } => CallError::HostFailure { reason },
			error => CallError::Domain(Error::Unknown { reason: error.to_string() }),
		}
	}
}
