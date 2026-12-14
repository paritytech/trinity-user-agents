use super::*;
use crate::chain_runtime::RuntimeFailure;

/// A People connection that drops while the transaction is built is the
/// same outage as one during the earlier reads.
#[test]
fn unavailable_chain_during_build_unreachable() {
	let failure = RuntimeFailure::unavailable("chain_getHeader");
	let error = StatementAllowanceError::Extrinsic(ExtrinsicBuildError::Chain(failure));

	assert_eq!(HonourError::from(error), HonourError::Unreachable);
}
