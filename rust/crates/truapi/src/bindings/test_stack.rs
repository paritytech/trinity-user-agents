//! Explicit stack configuration for test hosts without a bundled descriptor.

use crate::{
	ProductId,
	platform::{ReservedValuesPolicy, Stack, StackChains, StackIdentity},
};

use super::NativeRuntimeConfigError;

/// A test host's stack, validated by the same rules as a bundled stack.
///
/// Test hosts supply chain identities directly instead of loading a descriptor.
#[derive(Clone, uniffi::Record)]
pub struct TestStackConfig {
	/// Identity and generation of the test stack.
	pub identity: StackIdentity,
	/// Network the stack reports to products.
	pub network: String,
	/// dotNS suffix under which the stack serves products.
	pub tld: String,
	/// Genesis hashes of the stack's chains.
	pub chains: StackChains,
	/// HOP nodes from which product media may be read.
	pub hop_nodes: Vec<String>,
	/// Reserved values this stack may use or reserve in addition.
	pub reserved_values: ReservedValuesPolicy,
}

impl TestStackConfig {
	/// Validate the test stack's identities, chains and reserved values.
	///
	/// Rejects the same invalid configurations as [`Stack::new`].
	pub fn try_stack(self) -> Result<Stack, NativeRuntimeConfigError> {
		Ok(Stack::new(
			self.identity,
			self.network,
			self.tld,
			self.chains,
			self.hop_nodes,
			&self.reserved_values,
		)?)
	}
}

/// Resolve the identity a test stack serves a product under.
///
/// Rejects invalid stack configuration and products the stack does not serve.
#[uniffi::export]
pub fn test_stack_served_product_id(
	test_stack: TestStackConfig,
	product_id: ProductId,
) -> Result<ProductId, NativeRuntimeConfigError> {
	test_stack
		.try_stack()?
		.served_id(&product_id)
		.map_err(|error| NativeRuntimeConfigError::Invalid { reason: error.to_string() })
}
