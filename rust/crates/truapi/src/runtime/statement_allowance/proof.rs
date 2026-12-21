//! Why a ring-VRF personhood proof or alias could not be made.

use thiserror::Error;

/// Error while making a ring-VRF personhood proof or alias.
#[derive(Debug, Error)]
pub enum ProofError {
	/// The ring-VRF operation failed, or its module did not load.
	#[error("ring-VRF failed: {0}")]
	Vrf(String),
	/// The proof is not as long as a proof over its contexts.
	#[error("ring-VRF proof is {actual} bytes, expected {expected}")]
	InvalidProofLength {
		/// The proof's length in bytes.
		actual: usize,
		/// The length a proof over its contexts has.
		expected: usize,
	},
}
