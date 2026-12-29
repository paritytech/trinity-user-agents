//! V3 pairing code wire types.
//!
//! A V3 code carries the device keys of V2. Every metadata key is a unit
//! variant, so an entry is always one key byte and one string, and a reader
//! steps over an entry whose key it does not know. A new key takes the next
//! free index without a new version.

use parity_scale_codec::{Compact, Decode, Encode, Error, Input};

use super::v2::Device;

/// Handshake proposal sent by the host.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
pub struct Proposal {
	/// Keys the pairing host advertises for the handshake.
	pub device: Device,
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
#[derive(Debug, Clone, Copy, PartialEq, Eq, Encode, Decode)]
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
		let Compact(count) = Compact::<u32>::decode(input)?;
		let mut entries = Vec::new();
		for _ in 0..count {
			let key = input.read_byte()?;
			let value = String::decode(input)?;
			if let Ok(key) = MetadataKey::decode(&mut &[key][..]) {
				entries.push(MetadataEntry { key, value });
			}
		}
		Ok(Self(entries))
	}
}
