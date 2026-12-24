//! Schema version 22: a held NFT's revision is tracked, and a handoff records
//! the instance its key held and the revision it held it at.

use rusqlite_migration::M;

/// Adds `nft_holding.state_nonce`, which the tracker fills on its next
/// watch, and `nft_consumption.instance` and `nft_consumption.state_nonce`,
/// which a handoff copies from the key's holding. Handoffs recorded before
/// version 22 have neither, so their reclaims do not know which instance to expect.
pub fn track_nft_revisions() -> M<'static> {
	M::up(
		"ALTER TABLE nft_holding ADD COLUMN state_nonce INTEGER;
		ALTER TABLE nft_consumption ADD COLUMN instance INTEGER;
		ALTER TABLE nft_consumption ADD COLUMN state_nonce INTEGER;",
	)
}

#[cfg(test)]
mod tests;
