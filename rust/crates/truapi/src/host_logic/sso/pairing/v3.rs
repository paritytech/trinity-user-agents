//! V3 pairing code wire types.
//!
//! A V3 code carries the device keys of V2. Every metadata key is a unit
//! variant, so an entry is always one key byte and one string, and a reader
//! steps over an entry whose key it does not know. A new key takes the next
//! free index without a new version.

use parity_scale_codec::{Decode, Encode, Error, Input};

use crate::platform::PairedSsoPeer;

/// Handshake proposal sent by the host.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
pub struct HandshakeProposal {
	/// Keys the pairing host advertises for the handshake.
	pub device: PairedSsoPeer,
	/// Display metadata describing the proposing host.
	pub metadata: Metadata,
}

/// Metadata entries of a V3 proposal.
///
/// Decoding keeps the entries whose key byte is a [`MetadataKey`] and drops
/// the others.
#[derive(Debug, Clone, PartialEq, Eq, Encode)]
pub struct Metadata(pub Vec<MetadataEntry>);

/// One metadata key and its value.
#[derive(Debug, Clone, PartialEq, Eq, Encode)]
pub struct MetadataEntry {
	/// What the value describes.
	pub key: MetadataKey,
	/// The value, as the pairing host wrote it.
	pub value: String,
}

/// Metadata keys of a V3 proposal.
///
/// Every variant is a unit variant: a key carries no data, and the string
/// beside it holds the value.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
pub enum MetadataKey {
	/// Human-readable host name shown on the pairing prompt.
	#[codec(index = 0)]
	HostName,
	/// Host software version.
	#[codec(index = 1)]
	HostVersion,
	/// Platform kind, such as a browser or operating system name.
	#[codec(index = 2)]
	PlatformType,
	/// Platform version.
	#[codec(index = 3)]
	PlatformVersion,
	/// Id of the Trinity stack the host runs.
	#[codec(index = 4)]
	Stack,
}

impl Decode for Metadata {
	fn decode<I: Input>(input: &mut I) -> Result<Self, Error> {
		let entries: Vec<MetadataEntry> = Vec::<(u8, String)>::decode(input)?
			.into_iter()
			.filter_map(|(key, value)| {
				let key = MetadataKey::decode(&mut &[key][..]).ok()?;
				Some(MetadataEntry { key, value })
			})
			.collect();
		Ok(Self(entries))
	}
}
