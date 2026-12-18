//! People's storage as a runtime reads it, for the stack refresh's check of
//! the DUB.

use truapi::latest::GenericError;

use super::statement_store_rpc::StatementStoreRpc;
use crate::stack::PeopleStorage;

/// Reads People's storage over a runtime's People client, whose connections
/// pass the stack's genesis check.
pub struct PeopleChainStorage {
	people: StatementStoreRpc,
}

impl PeopleChainStorage {
	/// Reads over the People client of `people`, the runtime's statement
	/// store.
	pub fn new(people: StatementStoreRpc) -> Self {
		Self { people }
	}
}

#[async_trait::async_trait]
impl PeopleStorage for PeopleChainStorage {
	async fn storage(&self, key: Vec<u8>) -> Result<Option<Vec<u8>>, GenericError> {
		let people = self
			.people
			.chain_client("DUB attester check")
			.await
			.map_err(|error| GenericError::from(error.to_string()))?;
		people
			.rpc()
			.get_storage(&key)
			.await
			.map_err(|error| GenericError::from(error.to_string()))
	}
}
