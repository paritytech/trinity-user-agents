//! Normalized product identifiers.

use core::str::FromStr;

use parity_scale_codec::{Decode, Encode};

use crate::{
	CallError, PrivilegedProduct,
	dotns_name::{is_dns_label, normalize_host},
};

/// Largest accepted product identifier, in bytes. Manifest lookups are cached
/// per id and never evicted, so this keeps each cache entry small. Matches the
/// cap on chat identifiers.
pub const PRODUCT_ID_MAX_BYTES: usize = 256;

/// The label a development product identifier is served under.
const LOCALHOST_PRODUCT_LABEL: &str = "localhost";

/// The start of a development product identifier that names a port.
const LOCALHOST_PORT_PREFIX: &str = "localhost:";

/// Public share hosts append this suffix to a complete dotNS identity.
pub const PRODUCT_SHARE_SUFFIX: &str = ".li";

/// A product identifier in normalized form: trimmed, lowercased, and either a
/// name of DNS labels ending in a TLD, such as `app.dot` or `example.com`, or a
/// localhost development identifier.
///
/// Only [`FromStr`] builds one, so two values are equal exactly when they name
/// the same product executable. Encodes as the identifier string.
///
/// Parsing checks syntax only, so any DNS label is accepted as a TLD. The
/// host's stack decides which names it serves.
///
/// Accepted forms are defined in host-spec C.7:
/// <https://github.com/paritytech/host-spec/blob/adb3989208ae1c2107dbf0159611353e6989422c/spec/C-account-derivation.md?plain=1#L109-L128>
#[derive(
	Debug,
	Clone,
	PartialEq,
	Eq,
	Hash,
	PartialOrd,
	Ord,
	Encode,
	derive_more::Display,
	serde::Serialize,
)]
#[serde(transparent)]
pub struct ProductId(String);

/// Validate and normalize a product identifier before the host stores it.
///
/// Checks syntax without resolving the identifier against a host's stack. Fails when
/// the input is empty, malformed or longer than [`PRODUCT_ID_MAX_BYTES`] after normalization.
#[uniffi::export]
pub fn parse_product_id(input: String) -> Result<ProductId, ProductIdError> {
	input.parse()
}

/// Why a string is not a product identifier.
#[derive(Debug, Clone, PartialEq, Eq, derive_more::Display, derive_more::Error, uniffi::Error)]
#[uniffi(flat_error)]
pub enum ProductIdError {
	/// The identifier was empty or whitespace-only.
	#[display("product_id must not be empty")]
	Empty,
	/// The identifier was neither a name of DNS labels ending in a TLD nor a
	/// localhost development identifier.
	#[display(
		"product_id must be a name of DNS labels ending in a TLD, or a localhost identifier, got \
		 {input:?}"
	)]
	Invalid {
		/// The identifier as received.
		input: String,
	},
	/// The identifier was longer than [`PRODUCT_ID_MAX_BYTES`] after normalization.
	///
	/// Holds the lengths rather than the id, since the id can be huge.
	#[display("product_id must be at most {limit} bytes, got {actual}")]
	TooLong {
		/// Accepted maximum, in bytes.
		limit: usize,
		/// Normalized length, in bytes.
		actual: usize,
	},
}

/// Trusted kind of product executable attached to a TrUAPI connection.
///
/// Mirrors the executable kinds a product manifest declares. The variants are
/// capability classes: a connection reaches an execution-gated service only
/// when its kind matches exactly, so `App` and `Widget` carry the same
/// capability and differ only in how the host presents them, and `Worker` is
/// the only kind that may serve the Chat modality. Its `&'static str` form is
/// the dotNS prefix of the kind's executable records.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Encode, Decode, strum::IntoStaticStr)]
#[strum(serialize_all = "lowercase")]
#[cfg_attr(not(target_arch = "wasm32"), derive(uniffi::Enum))]
pub enum ExecutableKind {
	/// Visible full-page entrypoint such as `app/index.html`.
	#[default]
	App,
	/// Visible embedded surface such as a dashboard card.
	Widget,
	/// Headless executable the host runs while a modality holds a reference
	/// to it; the only kind that may serve the Chat modality.
	Worker,
}

/// A product-supplied id that does not parse is a malformed request, not a
/// host failure.
impl<D> From<ProductIdError> for CallError<D> {
	fn from(error: ProductIdError) -> Self {
		CallError::MalformedFrame { reason: error.to_string() }
	}
}

/// Normalizes a product identifier received in any accepted spelling.
impl FromStr for ProductId {
	type Err = ProductIdError;

	fn from_str(product_id: &str) -> Result<Self, Self::Err> {
		let trimmed = product_id.trim();
		if trimmed.is_empty() {
			return Err(ProductIdError::Empty);
		}
		let normalized = trimmed.to_ascii_lowercase();
		// Don't echo the id back: it can be any size.
		if normalized.len() > PRODUCT_ID_MAX_BYTES {
			return Err(ProductIdError::TooLong {
				limit: PRODUCT_ID_MAX_BYTES,
				actual: normalized.len(),
			});
		}
		if !has_well_formed_labels(&normalized) {
			return Err(ProductIdError::Invalid { input: product_id.to_string() });
		}
		if is_localhost_form(&normalized) {
			return Ok(Self(normalized));
		}
		// `localhost` is reserved as a label too, so a published
		// `localhost.<tld>` cannot pass for a development id.
		match normalized.rsplit_once('.') {
			Some((name, _tld)) if name != LOCALHOST_PRODUCT_LABEL => Ok(Self(normalized)),
			_ => Err(ProductIdError::Invalid { input: product_id.to_string() }),
		}
	}
}

impl ProductId {
	/// Construct a dotNS identity from its full name and explicit network suffix.
	///
	/// `network_suffix` is one TLD, so a dotted suffix is refused rather than
	/// read as more of the name.
	pub fn from_name(name: &str, network_suffix: &str) -> Result<Self, ProductIdError> {
		let input = format!("{name}.{network_suffix}");
		if !is_dns_label(network_suffix) {
			return Err(ProductIdError::Invalid { input });
		}
		input.parse()
	}

	/// A product id for a test fixture. Panics when `product_id` does not parse.
	#[cfg(any(test, feature = "mock"))]
	pub fn for_test(product_id: &str) -> Self {
		product_id.parse().expect("test product id is valid")
	}

	/// The normalized identifier.
	pub fn as_str(&self) -> &str {
		&self.0
	}

	/// The label just above the TLD, which is how `trustedProducts` names a
	/// product.
	///
	/// Executables are published under their product's name, so `app.dim2.dot`
	/// and `worker.dim2.dot` both yield `dim2` and get its grants. A subname of
	/// another domain yields that domain: `dim2.attacker.dot` yields `attacker`.
	/// A localhost identifier has no TLD and is returned unchanged.
	pub fn bare_label(&self) -> &str {
		self.0.rsplit_once('.').map_or(&self.0, |(above_tld, _tld)| {
			above_tld.rsplit_once('.').map_or(above_tld, |(_prefix, label)| label)
		})
	}

	/// Whether `other` is the same product on the same network. Unlike `==`,
	/// `app.dim2.dot` matches `dim2.dot`. `dim2.paseo` does not.
	pub fn same_product_on_one_network(&self, other: &Self) -> bool {
		self.bare_label() == other.bare_label() && self.on_one_network(other)
	}

	/// Whether `other` carries the same TLD. Two localhost identifiers carry
	/// none, so they share a network.
	pub fn on_one_network(&self, other: &Self) -> bool {
		self.network_suffix() == other.network_suffix()
	}

	/// The network suffix, or `None` for a localhost development identity.
	pub fn network_suffix(&self) -> Option<&str> {
		self.0.rsplit_once('.').map(|(_, tld)| tld)
	}

	/// Everything before the TLD: `app.dim2` for `app.dim2.dot`. `None` for a
	/// localhost identifier.
	pub fn dotns_name(&self) -> Option<&str> {
		self.0.rsplit_once('.').map(|(name, _tld)| name)
	}

	/// The same name under `tld`: `app.dim2.dot` under `paseo` is
	/// `app.dim2.paseo`. A localhost identifier has no TLD and is returned
	/// unchanged.
	///
	/// Fails when `tld` is not one DNS label, or when the name under it is
	/// longer than [`PRODUCT_ID_MAX_BYTES`].
	pub fn under_tld(&self, tld: &str) -> Result<Self, ProductIdError> {
		match self.dotns_name() {
			Some(name) => Self::from_name(name, tld),
			None => Ok(self.clone()),
		}
	}

	/// Whether this dotNS identity belongs to the explicitly configured network.
	pub fn matches_network(&self, network_suffix: &str) -> bool {
		self.network_suffix() == Some(network_suffix)
	}

	/// Whether this is a development localhost identifier: exactly
	/// `localhost`, or `localhost:` followed by a port.
	pub fn is_localhost(&self) -> bool {
		is_localhost_form(&self.0)
	}

	/// The privileged product this id names, on any network.
	///
	/// Matches the whole name: `peopl.dot` and `peopl.paseo` are Humanity,
	/// `app.peopl.dot` and localhost ids are no privileged product. The TLD is
	/// not checked here: `Stack::trusts` checks that the stack serves the id.
	pub fn privileged_product(&self) -> Option<PrivilegedProduct> {
		self.dotns_name()?.parse().ok()
	}

	/// Whether this product gets every [`RemotePermission`] without a prompt
	/// by its name alone: it is a [privileged product](Self::privileged_product).
	/// Stored decisions don't change this. The runtime also grants them to a
	/// funding provider the host lists, while it lists it.
	///
	/// [`RemotePermission`]: truapi::latest::RemotePermission
	pub fn has_trusted_remote_permissions(&self) -> bool {
		self.privileged_product().is_some()
	}

	/// Whether this is the game product, Jollity, on any network. `app.dim2.dot`
	/// is not.
	pub fn is_game_product(&self) -> bool {
		self.privileged_product() == Some(PrivilegedProduct::Game)
	}

	/// Parse a share host, without a URL or network lookup. Any TLD parses;
	/// the host's stack decides whether it serves the product.
	pub fn from_share_host(input: &str) -> Option<Self> {
		let hostname = normalize_host(input);
		let identifier = hostname.strip_suffix(PRODUCT_SHARE_SUFFIX)?.parse::<Self>().ok()?;
		identifier.network_suffix()?;
		Some(identifier)
	}

	/// The public share host on this identity's network, excluding local development.
	pub fn to_share_host(&self) -> Option<String> {
		self.network_suffix()?;
		Some(format!("{self}{PRODUCT_SHARE_SUFFIX}"))
	}

	/// Name an executable without changing its product's nested namespace.
	pub fn executable(&self, kind: ExecutableKind) -> Result<Self, ProductIdError> {
		format!("{}.{self}", <&str>::from(kind)).parse()
	}

	/// Remove one executable prefix while keeping a complete, valid product name.
	pub fn executable_owner(&self) -> Result<Self, ProductIdError> {
		if let Some((prefix, owner)) = self.as_str().split_once('.') {
			let is_executable =
				[ExecutableKind::App, ExecutableKind::Widget, ExecutableKind::Worker]
					.iter()
					.any(|kind| <&str>::from(kind) == prefix);
			if is_executable && owner.contains('.') {
				return owner.parse();
			}
		}
		Ok(self.clone())
	}
}

impl From<ProductId> for String {
	fn from(product_id: ProductId) -> Self {
		product_id.0
	}
}

/// Compares against the normalized id, so another spelling is not equal.
impl PartialEq<&str> for ProductId {
	fn eq(&self, other: &&str) -> bool {
		self.0 == *other
	}
}

/// Decoding goes through [`FromStr`], so ids from the wire are always
/// normalized. Otherwise `DIM2.dot` and `dim2.dot` would get separate keys and
/// storage.
impl Decode for ProductId {
	fn decode<I: parity_scale_codec::Input>(
		input: &mut I,
	) -> Result<Self, parity_scale_codec::Error> {
		String::decode(input)?
			.parse::<Self>()
			.map_err(|_| "not an accepted product identifier".into())
	}
}

/// Deserializing also goes through [`FromStr`].
impl<'de> serde::Deserialize<'de> for ProductId {
	fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
		String::deserialize(deserializer)?.parse().map_err(serde::de::Error::custom)
	}
}

impl ProductId {
	/// The id of the chat room that this product names with the normalized
	/// `room_id_source`.
	///
	/// The id is the blake2b-256 hash of the SCALE encoding of `("product",
	/// product id, source)`, in `0x` hex. The hash includes the product, so two
	/// products never share a room id. Each part has a length prefix, so two
	/// different pairs never give the same bytes.
	pub fn chat_room_id(&self, room_id_source: &str) -> String {
		let preimage = ("product", self, room_id_source).encode();
		format!("0x{}", hex::encode(sp_crypto_hashing::blake2_256(&preimage)))
	}
}

uniffi::custom_type!(ProductId, String, {
	lower: |product_id| product_id.0,
	try_lift: |product_id| Ok(product_id.parse::<ProductId>()?),
});

/// Whether `normalized` is exactly `localhost` or `localhost:<port>`.
///
/// Hosts give these a development wildcard, so the whole id must match: a
/// prefix test would admit `localhost:8080.evil`.
fn is_localhost_form(normalized: &str) -> bool {
	if normalized == LOCALHOST_PRODUCT_LABEL {
		return true;
	}
	normalized
		.strip_prefix(LOCALHOST_PORT_PREFIX)
		.is_some_and(|port| !port.is_empty() && port.chars().all(|c| c.is_ascii_digit()))
}

/// Whether every label of `normalized` is one dotNS can register, or the id is
/// the localhost form.
///
/// Anything else can never resolve, and what it excludes is what a lookalike
/// id needs: other scripts, invisible characters, whitespace, path separators.
fn has_well_formed_labels(normalized: &str) -> bool {
	// Without this, `localhost:3000.dot` would pass as a dotNS name.
	if normalized == LOCALHOST_PRODUCT_LABEL || normalized.starts_with(LOCALHOST_PORT_PREFIX) {
		return is_localhost_form(normalized);
	}
	normalized.split('.').all(is_dns_label)
}

#[cfg(test)]
mod tests;
