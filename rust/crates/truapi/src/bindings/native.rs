//! Native storage, renderer and transport capabilities for shared host objects.

mod callbacks;
mod config;
mod engine_follow;
mod errors;
mod executor;
mod funding_feed;
mod io_kind;
mod materials;
mod platform;
mod pocket;
mod product_archive;
mod public_profile;
mod renderer_node;
mod ws_bridge;

pub use callbacks::{
	NativeBalanceCallbacks, NativeFundingCallbacks, NativePaymentCallbacks, NativeTopUpCallbacks,
};
#[cfg(test)]
pub use config::native_host_platform;
pub use config::{HostRuntimeConfig, NativeResolvedHostRuntimeConfig};
pub use errors::{NativeCoreDatabaseError, NativeKeepMaterialError};
pub use executor::shared_native_executor;
pub use funding_feed::{FundingChangeKind, funding_resume_pending};
pub use io_kind::io_kind_tag;
pub use materials::{
	NativeMaterialsObserver, NativeMaterialsResolution, material_language, resolve_materials,
};
pub use platform::{
	BalanceCallbackPlatform, FundingCallbackPlatform, PaymentCallbackPlatform,
	TopUpCallbackPlatform,
};
pub use pocket::{
	NativePocketObserver, PocketRendererObserver, observe_pocket_cards, pinned_pocket_cards,
};
pub use product_archive::{ArchiveFile, archive_files};
pub use public_profile::NativePublicProfileObserver;
pub use renderer_node::{MAX_FACE_DEPTH, NativeRendererError, parse_renderer_node_json};
pub use ws_bridge::{
	SharedWsBridge, WsBridgeEndpoint, WsBridgeStartError, forward_bridge_event,
	localhost_bridge_bootstrap_script,
};
