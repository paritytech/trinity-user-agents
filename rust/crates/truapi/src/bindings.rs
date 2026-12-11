//! Shared UniFFI host callbacks, lifecycle handles and canonical host helpers.
//!
//! Hosts provide [`HostCallbacks`] to adapt platform services to the core.
//! Native hosts install persistent storage and WebSocket transport capabilities
//! on the shared signing runtime and product executions.

mod callback_stream;
mod callbacks;
mod config;
mod errors;
mod events;
mod funding;
mod funding_page;
mod host_events;
mod host_helpers;
mod host_placed_chat;
mod host_runtime;
#[cfg(not(target_arch = "wasm32"))]
mod native;
mod pairing_host_runtime;
mod platform;
mod pocket_callbacks;
mod product_execution;
mod product_source;
mod renderer;
#[cfg(any(not(target_arch = "wasm32"), feature = "wasm-signing-host"))]
mod signing_host_runtime;
mod sso;
mod subscribers;
#[cfg(feature = "test-host")]
mod test_stack;
mod worker_claim;

pub use crate::host_logic::{
	dev_server::{DevServerError, DevServerProduct},
	dotns::{NavigateDecision, PocketDeeplinkAction, ProductLink},
	scanner::{ScanFilter, ScanVerdict},
};
#[cfg(not(target_arch = "wasm32"))]
pub use crate::pocket_cards::{PinnedPocketCard, PocketAddError, PocketCardRemoval, PocketEntry};
pub use callback_stream::{BytesObserver, ChatRoomsObserver, HostSubscription};
pub use callbacks::{
	HostCallbacks, NativeChatCallbacks, NativeContactsCallbacks, NativeGameCallbacks,
	NativeScannerCallbacks, NativeStackCallbacks,
};
pub use config::{BundledStack, NativeRuntimeConfigError, ProductContext};
pub use errors::{HostRejection, NativeChatFieldError};
pub use funding::funding_status_in_flight;
pub use funding_page::{
	funding_page_allows_media, funding_page_allows_navigation, funding_page_matches_return,
	funding_page_origin,
};
pub use host_events::HostEvents;
pub use host_helpers::{
	HostEventRecord, app_deeplink_scheme, bulletin_cid_digest, bulletin_cid_from_digest,
	chat_room_icon_text, confirmation_asking_product,
	core_markers, executable_kind_label, export_host_event, notification_settings_url,
	parse_dev_server, parse_product_link, privileged_product_id, privileged_product_label,
	product_content_scheme, product_id_executable, product_id_from_name,
	product_id_matches_network, product_id_name, product_id_owner, product_id_share_host,
	screen_chat_icon, screen_pocket_card_id, screen_pocket_card_title, set_log_level,
	truapi_host_version,
};
pub use host_placed_chat::{HostPlacedChat, host_placed_chats};
pub use host_runtime::{HostCapabilities, HostConfiguration, HostStack};
#[cfg(not(target_arch = "wasm32"))]
pub use native::{
	ArchiveFile, FundingChangeKind, HostRuntimeConfig, MAX_FACE_DEPTH, NativeBalanceCallbacks,
	NativeCoreDatabaseError, NativeFundingCallbacks, NativeKeepMaterialError,
	NativeMaterialsObserver, NativeMaterialsResolution, NativePaymentCallbacks,
	NativePocketObserver, NativePublicProfileObserver, NativeRendererError, NativeTopUpCallbacks,
	SharedWsBridge, WsBridgeEndpoint, WsBridgeStartError, archive_files, funding_resume_pending,
	io_kind_tag, localhost_bridge_bootstrap_script, parse_renderer_node_json, pinned_pocket_cards,
};
pub use pairing_host_runtime::PairingHostRuntime;
pub use pocket_callbacks::{PocketCallbacks, PocketCardsObserver};
pub use product_execution::{ProductCallbacks, ProductDebugObserver, ProductExecution};
pub use product_source::{ProductSource, product_source};
pub use renderer::NativeRendererObserver;
#[cfg(any(not(target_arch = "wasm32"), feature = "wasm-signing-host"))]
pub use signing_host_runtime::SigningHostRuntime;
#[cfg(not(target_arch = "wasm32"))]
pub use signing_host_runtime::{
	BalanceFeed, HostStorage, NativeAnnouncedPairing, NativePairingError, PaymentFeed,
	PersistentHost, TopUpFeed, open_persistent_host, parse_pairing_deeplink,
};
pub use sso::SsoRequestOutcome;
#[cfg(feature = "test-host")]
pub use test_stack::{TestStackConfig, test_stack_served_product_id};
pub use worker_claim::NativeWorkerClaim;

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests;
