//! Statement Store messages v0.2 redefines: a submission answers with how far
//! the statement got.

use parity_scale_codec::{Decode, Encode};

/// How far a submitted statement got.
///
/// A host connected to a Statement Store node answers `Stored`. A host on a
/// light client hands the statement to its peers and hears no store's verdict,
/// so it answers `Broadcast`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Encode, Decode)]
pub enum RemoteStatementStoreSubmitResponse {
	/// A Statement Store node accepted the statement or already held it.
	Stored,
	/// The statement was handed to the network and no Statement Store confirmed
	/// holding it. A store can still drop it, for instance when the signer's
	/// account is full, and the product is not told. The product's own
	/// subscriptions show the statement until it expires, whether or not a
	/// store holds it. Another product receives it once a store serves it.
	Broadcast,
}
