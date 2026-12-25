//! UniFFI-facing native bridge. Exposes [`NativeTrUApiHostRuntime`],
//! [`NativeProductExecution`], and the [`HostCallbacks`] callback interface
//! that iOS and Android call into.
//!
//! The native side builds a `CallbackPlatform` that adapts every
//! [`crate::platform::Platform`] trait to a corresponding callback. The
//! resulting platform is fed into [`HostRuntime<SigningHost>`](crate::HostRuntime)
//! so the dispatcher pipeline behaves identically to the WS-bridge and wasm flavors.
//! A native host therefore owns the signer, so it never pairs itself with a
//! wallet and the pairing-host entry points are inert. It does answer other
//! devices pairing with it: the signing host's responder side is exposed here,
//! from the handshake answer through serving and ending the session.
//!
//! Contacts install once on the runtime rather than per execution, because the
//! book belongs to the host and not to any product: see
//! [`NativeTrUApiHostRuntime::set_contacts_callbacks`]. A host that installs
//! none leaves `contacts.pick` answering `Unsupported`.

mod callbacks;
mod config;
mod core_remote_config_store;
mod core_storage;
mod engine_follow;
mod errors;
mod events;
mod executor;
mod funding;
mod funding_feed;
mod funding_page;
mod materials;
mod media;
mod platform;
mod pocket;
mod product_archive;
mod product_source;
mod product_storage;
mod public_profile;
mod runtime;
mod sso;
mod subscribers;
mod subscription;
mod ws_bridge;

pub use crate::{
	host_logic::{
		dev_server::{DevServerError, DevServerProduct},
		dotns::{NavigateDecision, PocketDeeplinkAction, ProductLink},
		scanner::{ScanFilter, ScanVerdict},
	},
	pocket_cards::{PocketAddError, PocketCardRemoval, PocketEntry},
};
pub use callbacks::{
	ExecutionCallbacks, HostCallbacks, NativeBalanceCallbacks, NativeChatCallbacks,
	NativeCoinageCallbackResult, NativeCoinageCallbacks, NativeContactsCallbacks,
	NativeFundingCallbacks, NativeGameCallbacks, NativePaymentCallbacks, NativeScannerCallbacks,
	NativeStackCallbacks, NativeTopUpCallbacks,
};
pub use config::{
	BundledStack, HostRuntimeConfig, NativeRuntimeConfigError, ProductExecutionConfig,
};
pub use core_remote_config_store::{CoreRemoteConfigStore, NativeRemoteConfigObserver};
pub use core_storage::HostCoreStorage;
pub use errors::{
	HostRejection, NativeChatFieldError, NativeCoreDatabaseError, NativeKeepMaterialError,
	NativeRemoteConfigOverrideError, NativeRendererError,
};
pub use funding::funding_status_in_flight;
pub use funding_feed::{FundingChangeKind, funding_resume_pending};
pub use funding_page::{
	funding_page_allows_media, funding_page_allows_navigation, funding_page_matches_return,
	funding_page_origin,
};
pub use materials::{NativeMaterialsObserver, NativeMaterialsResolution};
pub use media::{NativeMediaCallbacks, NativeMediaError, NativeMediaEventSink};
pub use pocket::NativePocketObserver;
pub use product_archive::{ArchiveFile, archive_files};
pub use product_source::{ProductSource, product_source};
pub use product_storage::product_storage_key_owner;
pub use public_profile::NativePublicProfileObserver;
pub use runtime::{
	NativeAnnouncedPairing, NativePairingError, NativeProductExecution, NativeTrUApiHostRuntime,
	PermissionAuthorizationEntry,
};
pub use sso::SsoRequestOutcome;
pub use subscription::NativeSubscription;
pub use ws_bridge::{WsBridgeEndpoint, WsBridgeStartError};

use std::sync::Arc;

use parity_scale_codec::{DecodeLimit, Encode};
use serde::Deserialize;
use truapi::latest;

use crate::{
	PairingProposal, PrivilegedProductEntry, ProductId, ProductIdError,
	host_logic::dotns,
	platform::{CoreStorageKeyDescription, UserConfirmationReview},
	stack::{BuildConfig, Stack},
};

/// The stack a host build bundles, opened before the runtime starts.
///
/// A host opens it from the same [`BundledStack`] it passes in
/// [`HostRuntimeConfig`], so its link and trust checks judge product ids by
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

	/// The network suffix that personhood proof contexts are built from: the
	/// bytes of this stack's TLD, `paseo` on Paseo.
	///
	/// The core refuses any later copy of the stack that changes its TLD, so
	/// every runtime built on this stack has the same suffix.
	pub fn network_suffix(&self) -> Vec<u8> {
		self.tld().as_bytes().to_vec()
	}

	/// A product link under a TLD this stack accepts, naming its product by the
	/// id the stack serves it under: `game.dot.li` on a `paseo` stack links to
	/// `game.paseo`.
	///
	/// `None` when `input` is not one: a scheme other than `http`, `https`,
	/// `polkadot` or `polkadotapp`, a port or user info, or a host that names
	/// no product under those TLDs.
	pub fn parse_product_link(&self, input: String) -> Option<ProductLink> {
		ProductLink::parse_served(&input, self)
	}

	/// The id of the product called `name` under this stack's TLD.
	///
	/// Fails when `name` is not dot-separated DNS labels, is `localhost`, or
	/// makes an id longer than [`crate::PRODUCT_ID_MAX_BYTES`].
	pub fn product_id_from_name(&self, name: String) -> Result<ProductId, ProductIdError> {
		ProductId::from_name(&name, self.tld())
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

	/// Every privileged product on this stack, with what a host uses it for:
	/// the chat it places, the Pocket card it pins and the Collectibles slot it
	/// fills.
	pub fn privileged_products(&self) -> Vec<PrivilegedProductEntry> {
		PrivilegedProductEntry::all(self.tld())
			.expect("reserved labels under a validated stack TLD form valid product ids; qed")
	}

	/// The personhood product's id on this stack: `peopl.dot` on Polkadot.
	///
	/// Its ring-VRF domain holds the person keys and its account 0 is the
	/// RFC-0028 identity account, so a host that derives either itself derives
	/// under this id.
	pub fn personhood_product_id(&self) -> ProductId {
		crate::host_logic::product_account::personhood_product_id(self.tld())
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

/// Validate and normalize an identifier before storing it in a native value.
#[uniffi::export]
pub fn parse_product_id(input: String) -> Result<ProductId, ProductIdError> {
	input.parse()
}

/// Construct a product name on an explicitly supplied network.
#[uniffi::export]
pub fn product_id_from_name(
	name: String,
	network_suffix: String,
) -> Result<ProductId, ProductIdError> {
	ProductId::from_name(&name, &network_suffix)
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

/// Describe exactly one encoded storage key without duplicating SCALE in hosts.
#[uniffi::export]
pub fn native_describe_core_storage_key(
	encoded: Vec<u8>,
) -> Result<CoreStorageKeyDescription, HostRejection> {
	crate::platform::describe_core_storage_key(&encoded)
		.map_err(|error| HostRejection::Rejected { reason: error.to_string() })
}

/// Flat ownership metadata used by the Epoca 0.26 migration API.
#[derive(Debug, Clone, uniffi::Record)]
pub struct NativeCoreStorageKeyDescription {
	/// Stable storage slot kind.
	pub kind: String,
	/// Exact product owning this slot, absent for shared or wallet-owned state.
	pub product_id: Option<String>,
	/// Bare product label owning a slot shared by its executable subnames.
	pub product_label: Option<String>,
}

impl From<CoreStorageKeyDescription> for NativeCoreStorageKeyDescription {
	fn from(description: CoreStorageKeyDescription) -> Self {
		use crate::platform::CoreStorageKeyOwner;
		let (product_id, product_label) = match description.owner {
			Some(CoreStorageKeyOwner::Product(product)) => (Some(product.to_string()), None),
			Some(CoreStorageKeyOwner::ProductLabel(label)) => (None, Some(label)),
			None => (None, None),
		};
		Self { kind: description.kind, product_id, product_label }
	}
}

/// A strictly decoded historical key and its current storage destination.
#[derive(Debug, Clone, uniffi::Record)]
pub struct NativeEpoca026CoreStorageKeyMigration {
	/// Canonical current SCALE key.
	pub key: Vec<u8>,
	/// Frozen historical ownership metadata, for reading the old namespace only.
	pub legacy_description: NativeCoreStorageKeyDescription,
	/// Current ownership metadata, for writing the new namespace.
	pub description: NativeCoreStorageKeyDescription,
}

/// Read historical ownership metadata without treating it as current authority.
#[uniffi::export]
pub fn describe_epoca026_core_storage_key(
	encoded: Vec<u8>,
) -> Result<NativeCoreStorageKeyDescription, HostRejection> {
	let description = crate::platform::epoca026::describe_epoca026_core_storage_key(&encoded)
		.map_err(|error| HostRejection::Rejected { reason: error.to_string() })?;
	Ok(NativeCoreStorageKeyDescription {
		kind: description.kind.to_owned(),
		product_id: description.product_id,
		product_label: None,
	})
}

/// Migrate a pinned feature key; retired permission authorizations always fail.
#[uniffi::export]
pub fn migrate_epoca026_core_storage_key(
	encoded: Vec<u8>,
) -> Result<NativeEpoca026CoreStorageKeyMigration, HostRejection> {
	let migrated = crate::platform::epoca026::migrate_epoca026_core_storage_key(&encoded)
		.map_err(|error| HostRejection::Rejected { reason: error.to_string() })?;
	Ok(NativeEpoca026CoreStorageKeyMigration {
		key: migrated.current_encoded_key,
		legacy_description: NativeCoreStorageKeyDescription {
			kind: migrated.legacy_description.kind.to_owned(),
			product_id: migrated.legacy_description.product_id,
			product_label: None,
		},
		description: migrated.current_description.into(),
	})
}

/// The bridge script a host injects into a product's web view, for the `port`
/// and `token` a `WsBridgeEndpoint` carries.
///
/// Inject it at document start, before the product's own scripts and before the
/// lockdown container, which reads the endpoint this publishes.
#[uniffi::export]
pub fn localhost_bridge_bootstrap_script(port: u16, token: String) -> String {
	crate::bootstrap::script(&format!("ws://127.0.0.1:{port}/?t={token}"))
}

/// Read what a pairing deeplink offers: the peer it advertises, and how that
/// peer describes itself.
///
/// A host needs the peer's `statement_account_id` before it answers: the
/// peer's device statement account has to be a tracked renewal target by the
/// time the session opens, or the peer has no allowance to author its own
/// session statements under. It is also what a failed pairing untracks again,
/// unless the device was already paired. Neither the notice, the answer, nor
/// [`HostCallbacks::device_paired`] yields it in time for that, so the host
/// reads it here first.
///
/// The core prompts for nothing here, so the pairing prompt is the host's, and
/// [`crate::PairingProposalMetadata`] is what it names the peer by. It arrives
/// sanitized for rendering but unverified: nothing signs it, so it says what
/// the peer calls itself and not who it is.
///
/// Pure and stateless, and the same decoder the responder itself runs, so a
/// deeplink this rejects is one no pairing call would have accepted either.
#[uniffi::export]
pub fn parse_pairing_deeplink(deeplink: String) -> Result<PairingProposal, NativePairingError> {
	PairingProposal::from_deeplink(&deeplink)
		.map_err(|error| NativePairingError::UndecodableDeeplink { reason: error.to_string() })
}

/// Refuse a deeplink the core's decoder would refuse anyway, so the caller
/// hears [`NativePairingError::UndecodableDeeplink`] rather than the
/// [`NativePairingError::Rejected`] every later failure shares.
fn reject_undecodable_deeplink(deeplink: &str) -> Result<(), NativePairingError> {
	PairingProposal::from_deeplink(deeplink)
		.map(|_| ())
		.map_err(|error| NativePairingError::UndecodableDeeplink { reason: error.to_string() })
}

/// Largest nesting a face may carry, counted as the core's decoder counts it:
/// each list of children, layers or arguments is one level. It matches the
/// renderer subscription. A host with a shallower bound would draw a live face
/// it could not read back.
pub(crate) const MAX_FACE_DEPTH: u32 = 64;

/// Bracket nesting a face of [`MAX_FACE_DEPTH`] levels can reach. One
/// level spends a few brackets on its object, its value and its children, so
/// this is generous on purpose: it bounds how far the reader recurses, while
/// `MAX_FACE_DEPTH` is what actually decides whether a face is drawable.
const MAX_FACE_JSON_NESTING: u32 = MAX_FACE_DEPTH * 8;

/// Stack the face reader runs on. A face at [`MAX_FACE_JSON_NESTING`] needs
/// more than the threads hosts read previews on carry, 512 KiB on an iOS
/// secondary thread and about 1 MiB on Android, so the reader brings its own.
const FACE_READER_STACK_BYTES: usize = 8 * 1024 * 1024;

/// Read a product-declared card face: a `RendererNode` tree in the JSON shape
/// the generated TypeScript client describes.
///
/// Hosts call this rather than parsing the shape themselves. It is a protocol
/// format, so a host that reads it its own way disagrees with the other hosts
/// about which faces are drawable, and about how deep one may nest.
#[uniffi::export]
pub fn parse_renderer_node_json(json: String) -> Result<latest::RendererNode, NativeRendererError> {
	read_face_on_stack(json, FACE_READER_STACK_BYTES)
}

/// [`parse_renderer_node_json`] on a thread of its own carrying `stack_bytes`.
fn read_face_on_stack(
	json: String,
	stack_bytes: usize,
) -> Result<latest::RendererNode, NativeRendererError> {
	std::thread::Builder::new()
		.name("truapi-face-reader".to_string())
		.stack_size(stack_bytes)
		.spawn(move || read_renderer_node_json(&json))
		.map_err(|error| NativeRendererError::ReaderUnavailable { reason: error.to_string() })?
		.join()
		.unwrap_or_else(|panic| std::panic::resume_unwind(panic))
}

/// [`parse_renderer_node_json`] on the calling thread, which must carry
/// [`FACE_READER_STACK_BYTES`].
fn read_renderer_node_json(json: &str) -> Result<latest::RendererNode, NativeRendererError> {
	// Bounded before it is parsed, not after: serde_json recurses as it reads,
	// so a tree built to exhaust the stack would do so before any check on the
	// value it produced. Counting brackets needs no recursion at all.
	if json_nesting_exceeds(json, MAX_FACE_JSON_NESTING) {
		return Err(NativeRendererError::TooDeep { limit: MAX_FACE_DEPTH });
	}

	// With the text bounded above, the reader's own limit would only impose a
	// second, stricter bound in JSON levels rather than in decoder levels.
	let mut reader = serde_json::Deserializer::from_str(json);
	reader.disable_recursion_limit();
	let node = latest::RendererNode::deserialize(&mut reader)
		.map_err(|error| NativeRendererError::Malformed { reason: error.to_string() })?;

	// Read back the way a kept face is, so the reader accepts exactly what the
	// store and the renderer subscription accept.
	let mut node = latest::RendererNode::decode_all_with_depth_limit(
		MAX_FACE_DEPTH,
		&mut node.encode().as_slice(),
	)
	.map_err(|_| NativeRendererError::TooDeep { limit: MAX_FACE_DEPTH })?;
	node.clear_refused_inline_images();
	Ok(node)
}

/// Whether `json` nests deeper than `limit` braces or brackets, ignoring the
/// ones inside strings. Iterative, so measuring a hostile tree costs no stack.
fn json_nesting_exceeds(json: &str, limit: u32) -> bool {
	let (mut depth, mut in_string, mut escaped) = (0u32, false, false);

	for byte in json.bytes() {
		if in_string {
			match byte {
				_ if escaped => escaped = false,
				b'\\' => escaped = true,
				b'"' => in_string = false,
				_ => {},
			}
			continue;
		}

		match byte {
			b'"' => in_string = true,
			b'{' | b'[' => {
				depth += 1;
				if depth > limit {
					return true;
				}
			},
			b'}' | b']' => depth = depth.saturating_sub(1),
			_ => {},
		}
	}

	false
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

/// An `io::ErrorKind` in the name a marker carries it under.
///
/// The kind is a closed set, so naming each one here keeps it a label: the
/// value is written in this source rather than taken from the error, and the
/// error's own `Display`, which is the operating system's sentence and can
/// carry a path or an address, never travels.
///
/// Every kind the standard library has stabilized is named, so the arm below
/// them is reached only by one stabilized after this was written. `ErrorKind`
/// is `#[non_exhaustive]`, so such a kind cannot be a compile error the way a
/// closed enum's new variant is. It arrives as `unnamed`, kept apart from the
/// `Other` the standard library itself defines, so the two are
/// distinguishable in a query and adding a name here is a visible decision
/// rather than a silent one.
pub(crate) fn io_kind_tag(kind: std::io::ErrorKind) -> &'static str {
	use std::io::ErrorKind;

	match kind {
		ErrorKind::NotFound => "not_found",
		ErrorKind::PermissionDenied => "permission_denied",
		ErrorKind::ConnectionRefused => "connection_refused",
		ErrorKind::ConnectionReset => "connection_reset",
		ErrorKind::HostUnreachable => "host_unreachable",
		ErrorKind::NetworkUnreachable => "network_unreachable",
		ErrorKind::ConnectionAborted => "connection_aborted",
		ErrorKind::NotConnected => "not_connected",
		ErrorKind::AddrInUse => "addr_in_use",
		ErrorKind::AddrNotAvailable => "addr_not_available",
		ErrorKind::NetworkDown => "network_down",
		ErrorKind::BrokenPipe => "broken_pipe",
		ErrorKind::AlreadyExists => "already_exists",
		ErrorKind::WouldBlock => "would_block",
		ErrorKind::NotADirectory => "not_a_directory",
		ErrorKind::IsADirectory => "is_a_directory",
		ErrorKind::DirectoryNotEmpty => "directory_not_empty",
		ErrorKind::ReadOnlyFilesystem => "read_only_filesystem",
		ErrorKind::StaleNetworkFileHandle => "stale_network_file_handle",
		ErrorKind::InvalidInput => "invalid_input",
		ErrorKind::InvalidData => "invalid_data",
		ErrorKind::TimedOut => "timed_out",
		ErrorKind::WriteZero => "write_zero",
		ErrorKind::StorageFull => "storage_full",
		ErrorKind::NotSeekable => "not_seekable",
		ErrorKind::QuotaExceeded => "quota_exceeded",
		ErrorKind::FileTooLarge => "file_too_large",
		ErrorKind::ResourceBusy => "resource_busy",
		ErrorKind::ExecutableFileBusy => "executable_file_busy",
		ErrorKind::Deadlock => "deadlock",
		ErrorKind::CrossesDevices => "crosses_devices",
		ErrorKind::TooManyLinks => "too_many_links",
		ErrorKind::InvalidFilename => "invalid_filename",
		ErrorKind::ArgumentListTooLong => "argument_list_too_long",
		ErrorKind::Interrupted => "interrupted",
		ErrorKind::Unsupported => "unsupported",
		ErrorKind::UnexpectedEof => "unexpected_eof",
		ErrorKind::OutOfMemory => "out_of_memory",
		ErrorKind::Other => "other",
		_ => "unnamed",
	}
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

#[cfg(test)]
mod tests;
