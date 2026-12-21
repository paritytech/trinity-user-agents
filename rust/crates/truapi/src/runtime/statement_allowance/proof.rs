//! Why a ring-VRF personhood proof or alias could not be made.

use thiserror::Error;

/// Error while making a ring-VRF personhood proof or alias.
#[derive(Debug, Error)]
pub enum ProofError {
	/// The ring-VRF operation failed, or its module did not load.
	#[error("ring-VRF failed: {0}")]
	Vrf(String),
}
