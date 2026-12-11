use std::sync::Arc;

use super::{
	BundledStack, DevServerError, DevServerProduct, NativeChatFieldError, NativeRuntimeConfigError,
	NavigateDecision, ProductLink,
};

use truapi::latest;

use crate::{
	BulletinCid, BulletinCidError, Bytes32, ImageError, PrivilegedProduct, ProductId, ProductIdError,
	host_logic::dotns,
	platform::UserConfirmationReview,
	stack::{BuildConfig, Stack},
};

/// The stack a host build bundles, opened before the runtime starts.
///
/// A host opens it from the same [`BundledStack`] it passes in
/// `HostRuntimeConfig`, so its link and trust checks judge product ids by
/// the build's stack even before the runtime is built. The runtime starts
/// from that copy or from a newer one it stored, which
/// [`StackStatus`](crate::platform::StackStatus) reports.
#[uniffi::export]
impl Stack {
	/// Open the bundled copy alone, under the same checks the runtime applies
	/// to it. Fails `Invalid` when the config is not a build config, when it
	/// allows reserved values but its link carries no key, or when the
	/// descriptor does not verify under the link's key or breaks the build's
	/// reserved-value rule.
	#[uniffi::constructor]
	pub fn open_bundled(stack: BundledStack) -> Result<Arc<Self>, NativeRuntimeConfigError> {
		let config = BuildConfig::parse(&stack.config)?;
		Ok(Arc::new(Self::bundled(config.pointer(), &stack.descriptor, config.reserved_values())?))
	}

	/// Classify a navigation input exactly like the core's internal navigate
	/// host call: the Pocket deeplink first, then dotNS, then `localhost`, then
	/// normalized external, with everything else rejected. A name is dotNS only
	/// under a TLD this stack accepts, and the decision names its product by
	/// the id the stack serves it under. Hosts call it on every
	/// webview-internal navigation.
	pub fn parse_navigate(&self, input: String) -> NavigateDecision {
		dotns::parse_navigate(&input, self)
	}

	/// The id this stack serves the product a share host names under, when it
	/// serves it: `game.paseo` on a `paseo` stack for `game.dot.li`.
	pub fn parse_product_share_host(&self, input: String) -> Option<ProductId> {
		ProductId::from_share_host(&input).and_then(|product_id| self.served_id(&product_id).ok())
	}

	/// Share domains of the TLDs this stack accepts product names under.
	pub fn product_share_hosts(&self) -> Vec<String> {
		dotns::product_share_hosts(self)
	}

	/// Whether `product_id` is a first-party product the host grants every
	/// [`truapi::latest::RemotePermission`] without prompting: a trusted label
	/// under an id this stack serves.
	///
	/// Trusted products bypass recorded permissions and permission prompts.
	/// Device permissions still need the OS grant. Hosts mediating product
	/// network access can use this check before storage.
	pub fn has_trusted_remote_permissions(&self, product_id: ProductId) -> bool {
		self.trusts(&product_id)
	}
}

/// The canonical app scheme used for deeplinks and native handoffs.
#[uniffi::export]
pub fn app_deeplink_scheme() -> String {
	dotns::APP_SCHEME.to_owned()
}

/// The link `navigate_to` hands the host for the notification settings of
/// the application.
#[uniffi::export]
pub fn notification_settings_url() -> String {
	dotns::NOTIFICATION_SETTINGS_URL.to_owned()
}

/// The internal scheme under which native hosts serve product content.
#[uniffi::export]
pub fn product_content_scheme() -> String {
	dotns::PRODUCT_SCHEME.to_owned()
}

/// The digest of a canonical Bulletin CID. Invalid text returns [`ImageError::Unsupported`].
#[uniffi::export]
pub fn bulletin_cid_digest(cid: String) -> Result<Bytes32, ImageError> {
	let cid = cid.parse::<BulletinCid>().map_err(|rejection| ImageError::Unsupported {
		reason: rejection.to_string(),
	})?;
	Ok(cid.digest)
}

/// The canonical Bulletin CID of a 32-byte digest.
///
/// Returns [`ImageError::Unsupported`] when the digest is not 32 bytes long.
#[uniffi::export]
pub fn bulletin_cid_from_digest(digest: Vec<u8>) -> Result<BulletinCid, ImageError> {
	let digest: Bytes32 = digest.try_into().map_err(|_| ImageError::Unsupported {
		reason: BulletinCidError::Length.to_string(),
	})?;
	Ok(BulletinCid::from(digest))
}

/// The product a confirmation of `review` names as asking.
///
/// Every host titles its prompt by this one rule. See
/// [`UserConfirmationReview::asking_product`].
#[uniffi::export]
pub fn confirmation_asking_product(review: UserConfirmationReview) -> Option<ProductId> {
	review.asking_product()
}

/// The `@parity/truapi-host` release this core was built from, which the
/// native host packages share.
#[uniffi::export]
pub fn truapi_host_version() -> String {
	env!("CARGO_PKG_VERSION").to_string()
}

/// Construct a product name on an explicitly supplied network.
#[uniffi::export]
pub fn product_id_from_name(
	name: String,
	network_suffix: String,
) -> Result<ProductId, ProductIdError> {
	ProductId::from_name(&name, &network_suffix)
}

/// The id of `product` on the network with `network_suffix`.
///
/// Fails when `network_suffix` is not a dotNS TLD.
#[uniffi::export]
pub fn privileged_product_id(
	product: PrivilegedProduct,
	network_suffix: String,
) -> Result<ProductId, ProductIdError> {
	product.product_id(&network_suffix)
}

/// The dotNS label reserved for `product` on every network, without a TLD.
#[uniffi::export]
pub fn privileged_product_label(product: PrivilegedProduct) -> String {
	product.label().to_owned()
}

/// The complete dotNS name above the network suffix, including nested labels.
#[uniffi::export]
pub fn product_id_name(product_id: ProductId) -> Option<String> {
	product_id.dotns_name().map(str::to_owned)
}

/// Check a product against an explicitly supplied network suffix.
#[uniffi::export]
pub fn product_id_matches_network(product_id: ProductId, network_suffix: String) -> bool {
	product_id.matches_network(&network_suffix)
}

/// Name an executable under its product's full dotNS namespace.
#[uniffi::export]
pub fn product_id_executable(
	product_id: ProductId,
	kind: crate::platform::ExecutableKind,
) -> Result<ProductId, ProductIdError> {
	product_id.executable(kind)
}

/// The manifest discriminator and dotNS prefix for an executable kind.
#[uniffi::export]
pub fn executable_kind_label(kind: crate::platform::ExecutableKind) -> String {
	<&str>::from(kind).to_owned()
}

/// Resolve an executable identity to its owning product without losing nested labels.
#[uniffi::export]
pub fn product_id_owner(product_id: ProductId) -> Result<ProductId, ProductIdError> {
	product_id.executable_owner()
}

/// Normalize a product link only when its network matches the supplied suffix.
#[uniffi::export]
pub fn parse_product_link(input: String, network_suffix: String) -> Option<ProductLink> {
	ProductLink::parse(&input, &network_suffix)
}

/// The public share host for this identity, excluding local development.
#[uniffi::export]
pub fn product_id_share_host(product_id: ProductId) -> Option<String> {
	product_id.to_share_host()
}

/// The development product a debug build opens for an address the developer
/// typed. Hosts call it only in development builds, since the product it
/// returns runs with the core's development wildcard or as a named product.
#[uniffi::export]
pub fn parse_dev_server(input: String) -> Result<DevServerProduct, DevServerError> {
	input.parse()
}

/// Screen a product-supplied Pocket card id with the rules every Pocket call
/// already applies, so a card declared in a manifest is refused where it is
/// declared rather than at its first wire call.
///
/// Hosts call this instead of screening ids themselves: the rules are the
/// core's, and a host that guesses at them refuses links the core accepted.
#[uniffi::export]
pub fn screen_pocket_card_id(id: String) -> Result<String, NativeChatFieldError> {
	crate::platform::normalize_chat_identifier("cardId", &id).map_err(Into::into)
}

/// Screen the display title a product gives one of its cards.
///
/// A title is drawn, not addressed, so it carries the display rules rather than
/// the stricter identifier ones. Emoji and Persian need the joiners and
/// variation selectors an identifier refuses, and a title screened as an id
/// would cost a product every card it publishes.
#[uniffi::export]
pub fn screen_pocket_card_title(title: String) -> Result<String, NativeChatFieldError> {
	crate::platform::validate_chat_name("title", &title).map_err(Into::into)
}

/// Screen a product-supplied chat icon with the rules `register_bot` and the
/// `create_room` of the earlier client apply.
///
/// Hosts call this wherever they take a room icon from a product instead of
/// screening it themselves: the rules are the core's, and a host that guesses
/// at them draws icons the core refused. An absent icon screens to the empty
/// string.
#[uniffi::export]
pub fn screen_chat_icon(icon: String) -> Result<String, NativeChatFieldError> {
	crate::platform::validate_chat_icon("icon", &icon).map_err(Into::into)
}

/// The text form of the room icon that `create_room` carries, for a host that
/// takes the icon as text.
///
/// An inline PNG, JPEG or WebP image becomes a `data:` URL with a Base64
/// payload, and a Bulletin image its CID. The answer is empty for no icon, for
/// an archive image, which has no text form, and for inline bytes that are not
/// PNG, JPEG or WebP.
#[uniffi::export]
pub fn chat_room_icon_text(icon: Option<latest::ImageSource>) -> String {
	crate::platform::chat_room_icon_text(icon.as_ref())
}

/// Set the live log level (`off`/`error`/`warn`/`info`/`debug`/`trace`) for
/// the `tracing` output, which on native routes to stderr (system logs on
/// iOS/Android). Most native diagnostics flow through `on_core_log` instead;
/// this controls the cross-platform `tracing` events shared with wasm.
/// Warnings and errors reach `on_core_log` as well, whatever this level.
#[uniffi::export]
pub fn set_log_level(level: String) {
	crate::logging::set_level_from_str(&level);
}

/// Every marker the core may address to a host, keyed by its dotted target.
///
/// A host reads this once and looks each marker it is handed up in the result.
/// A target the map does not hold stays on the device, because nothing has
/// said what its detail carries. The core refuses such a target before a host
/// is handed it, so this is the host's backstop rather than its first line.
/// Pure and stateless, so a host may call it whenever it likes, though reading
/// it once at startup is what it is for.
#[uniffi::export]
pub fn core_markers() -> std::collections::HashMap<String, crate::markers::MarkerClass> {
	crate::markers::MARKERS
		.iter()
		.map(|marker| (marker.target.to_string(), marker.class))
		.collect()
}

/// One host signal the table admits, as the host should report it.
///
/// The marker is the event's name and its grouping key, so one marker stays
/// one group. The severity is the table's rather than the caller's, which is
/// what keeps one signal at one level on every platform.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct HostEventRecord {
	/// The dotted marker, spelled as the table spells it.
	pub marker: String,
	/// How loud it lands.
	pub severity: crate::markers::Severity,
	/// Those of the caller's attributes the table declares for the marker, in
	/// the order the caller gave them.
	pub attributes: Vec<crate::logging::CoreAttribute>,
}

/// The record to send for a host signal, or `None` where the table keeps the
/// marker on the device.
///
/// This is the only thing a host asks before it reports, so neither host keeps
/// a list of its own and one signal lands at one severity on both. The marker
/// is named rather than spelled, so a host cannot ask about a target the table
/// does not list and a misspelling is a compile error where it is written. A
/// marker the table keeps on the device answers `None` and the host reports
/// nothing.
///
/// An attribute the table does not declare for that marker is dropped rather
/// than refused, as the core's own builder drops one, so a host that adds a
/// field before the table names it loses the field and not the signal. Text is
/// escaped and bounded the way the core bounds any string a host hands it, and
/// the record is capped exactly as a core event is, because a value a host
/// built is worth no more trust than a value a product sent.
///
/// The table records what a marker carries rather than which side raises it,
/// so a host naming one the core raises is answered like any other. Which
/// markers a host raises is settled where its call is written rather than
/// here.
///
/// A key the table declares as a label is dropped too. A label is written in
/// the core's own source, and everything arriving here was handed to the core,
/// so nothing crossing this boundary can satisfy one.
#[uniffi::export]
pub fn export_host_event(
	marker: crate::markers::CoreMarker,
	attributes: Vec<crate::logging::CoreAttribute>,
) -> Option<HostEventRecord> {
	let listed = marker.marker();
	let crate::markers::MarkerClass::Export { severity } = listed.class else {
		return None;
	};
	let attributes = attributes
		.into_iter()
		.filter_map(|attribute| admitted_host_attribute(&listed, attribute))
		.take(crate::logging::CORE_EVENT_MAX_ATTRIBUTES)
		.collect();
	Some(HostEventRecord { marker: listed.target.to_string(), severity, attributes })
}

/// `attribute` as the table declares it on `listed`, or `None` where it
/// declares no such key under a kind a host can fill.
///
/// The kind is read from the value's own shape, never from what the caller
/// says it is, and text is escaped and bounded on the way through.
fn admitted_host_attribute(
	listed: &crate::markers::Marker,
	attribute: crate::logging::CoreAttribute,
) -> Option<crate::logging::CoreAttribute> {
	use crate::logging::{CoreAttribute, CoreAttributeValue, bound_host_text};

	let CoreAttribute { key, value } = attribute;
	let value = match value {
		// Bounded and escaped together. Truncating alone would leave a
		// newline, a control character or a bidirectional override in a value
		// the host goes on to send, where it can reshape what sits beside it.
		CoreAttributeValue::Text { value } => {
			CoreAttributeValue::Text { value: bound_host_text(&value) }
		},
		bounded => bounded,
	};
	let kind = match value {
		CoreAttributeValue::Text { .. } => crate::markers::AttributeKind::Text,
		CoreAttributeValue::Count { .. } => crate::markers::AttributeKind::Count,
		CoreAttributeValue::Flag { .. } => crate::markers::AttributeKind::Flag,
	};
	listed.declares(&key, kind).then_some(CoreAttribute { key, value })
}
