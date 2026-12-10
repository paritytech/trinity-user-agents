use std::sync::Arc;

use crate::{
	HostRuntime, PairingHost, Spawner,
	platform::{
		BuildConfig, ChatPlatform, ContactsPlatform, CoreStorageRecords, HostInfo,
		PairingHostConfig, PlatformInfo, Stack, StackRefresh,
	},
	time::{RealTimer, SystemClock},
};
#[cfg(any(not(target_arch = "wasm32"), feature = "wasm-signing-host"))]
use crate::{SigningHost, platform::SigningHostConfig};

use super::{
	BundledStack, HostCallbacks, NativeChatCallbacks, NativeContactsCallbacks, NativeGameCallbacks,
	NativeRuntimeConfigError, NativeScannerCallbacks, NativeStackCallbacks,
	host_events::HostEvents,
	platform::{
		CallbackPlatform, ChatCallbackPlatform, ContactsCallbackPlatform, GameCallbackPlatform,
		ScannerCallbackPlatform, StackCallbackHost,
	},
	pocket_callbacks::{PocketCallbackPlatform, PocketCallbacks},
};

/// The verified stack supplied by a host build.
///
/// Production hosts supply the build configuration and its bundled descriptor.
#[derive(uniffi::Enum)]
pub enum HostStack {
	/// A descriptor checked against the build's link and reserved-value policy.
	Bundled {
		/// Build configuration and descriptor bytes.
		stack: BundledStack,
	},
	/// Explicit chain configuration available only to test hosts.
	#[cfg(feature = "test-host")]
	Test {
		/// Explicit test stack identities and policies.
		stack: Box<super::test_stack::TestStackConfig>,
	},
}

/// Host metadata and stack shared by all product executions.
///
/// The pairing scheme is required for pairing hosts and ignored by signing hosts.
#[derive(uniffi::Record)]
pub struct HostConfiguration {
	/// Metadata presented to products and paired wallets.
	pub host: HostInfo,
	/// Platform metadata presented to products.
	pub platform: PlatformInfo,
	/// Stack bundled by the host build.
	pub stack: HostStack,
	/// URI scheme used to initiate wallet pairing, without `://`.
	pub pairing_deeplink_scheme: String,
}

/// Optional services supplied by the embedding host.
///
/// An absent capability remains unsupported by the runtime.
#[derive(uniffi::Record)]
pub struct HostCapabilities {
	/// Host-owned chat storage and presentation.
	pub chat: Option<Arc<dyn NativeChatCallbacks>>,
	/// Contact picker and address book.
	pub contacts: Option<Arc<dyn NativeContactsCallbacks>>,
	/// Game presentation and input.
	pub game: Option<Arc<dyn NativeGameCallbacks>>,
	/// Camera and code scanning.
	pub scanner: Option<Arc<dyn NativeScannerCallbacks>>,
	/// Stack descriptor fetching and status reporting.
	pub stack: Option<Arc<dyn NativeStackCallbacks>>,
	/// Whether the stack callbacks can fetch a descriptor, rather than only report status.
	pub stack_fetch: bool,
	/// Host-owned Pocket cards.
	pub pocket: Option<Arc<dyn PocketCallbacks>>,
}

/// Validated host configuration and callback state used to construct either role.
///
/// Each setup belongs to one runtime and starts its stack observer once.
pub struct HostRuntimeSetup {
	/// Host callbacks and their shared event routing.
	pub platform: Arc<CallbackPlatform>,
	/// Executor for this runtime's background tasks.
	pub spawner: Spawner,
	/// Stack accepted from the bundled descriptor or explicit test configuration.
	pub stack: Stack,
	/// Descriptor refresh state when the host uses a bundled stack.
	pub stack_refresh: Option<StackRefresh>,
	/// Host metadata supplied at construction.
	pub config: HostConfiguration,
	capabilities: HostCapabilities,
}

impl HostRuntimeSetup {
	/// Validate the host stack and prepare its callback platform.
	///
	/// Returns an error when the executor or bundled stack cannot be initialized.
	pub async fn new(
		callbacks: Arc<dyn HostCallbacks>,
		events: Arc<HostEvents>,
		capabilities: HostCapabilities,
		config: HostConfiguration,
	) -> Result<Self, NativeRuntimeConfigError> {
		crate::logging::init();
		#[cfg(target_arch = "wasm32")]
		let spawner = Spawner::default();
		#[cfg(not(target_arch = "wasm32"))]
		let spawner = super::executor::shared_native_executor()
			.map_err(|error| NativeRuntimeConfigError::RuntimeUnavailable {
				reason: error.to_string(),
			})?
			.spawner();
		let platform = Arc::new(CallbackPlatform {
			callbacks,
			events: events.bus.clone(),
			storage_events: events.bus.clone(),
		});
		let (stack, stack_refresh) = match &config.stack {
			HostStack::Bundled { stack } => {
				let config = BuildConfig::parse(&stack.config)?;
				let refresh = StackRefresh::load(
					config.pointer().clone(),
					&stack.descriptor,
					config.reserved_values().clone(),
					Box::new(CoreStorageRecords::new(platform.clone())),
					Arc::new(RealTimer),
					Box::new(SystemClock),
				)
				.await?;
				(refresh.stack(), Some(refresh))
			},
			#[cfg(feature = "test-host")]
			HostStack::Test { stack } => (stack.as_ref().clone().try_stack()?, None),
		};
		Ok(Self { platform, spawner, stack, stack_refresh, config, capabilities })
	}

	fn chat(&self) -> Option<Arc<dyn ChatPlatform>> {
		self.capabilities.chat.as_ref().map(|chat| {
			Arc::new(ChatCallbackPlatform {
				chat: chat.clone(),
				events: self.platform.events.clone(),
			}) as Arc<dyn ChatPlatform>
		})
	}

	fn contacts(&self) -> Option<Arc<dyn ContactsPlatform>> {
		self.capabilities.contacts.as_ref().map(|contacts| {
			Arc::new(ContactsCallbackPlatform { contacts: contacts.clone() })
				as Arc<dyn ContactsPlatform>
		})
	}

	/// Construct a pairing runtime with the host's supported capabilities.
	///
	/// Rejects invalid host metadata and pairing schemes.
	pub fn pairing_runtime(&self) -> Result<HostRuntime<PairingHost>, NativeRuntimeConfigError> {
		let config = PairingHostConfig::new(
			self.config.host.clone(),
			self.config.platform.clone(),
			self.stack.clone(),
			self.config.pairing_deeplink_scheme.clone(),
		)?;
		let runtime = HostRuntime::<PairingHost>::with_platforms(
			self.platform.clone(),
			config,
			self.spawner.clone(),
			self.chat(),
			self.contacts(),
		);
		self.install(&runtime);
		Ok(runtime)
	}

	#[cfg(any(not(target_arch = "wasm32"), feature = "wasm-signing-host"))]
	/// Construct a signing runtime with the host's supported capabilities.
	///
	/// Rejects invalid host metadata.
	pub fn signing_runtime(&self) -> Result<HostRuntime<SigningHost>, NativeRuntimeConfigError> {
		let config = SigningHostConfig::new(
			self.config.host.clone(),
			self.config.platform.clone(),
			self.stack.clone(),
		)?;
		let runtime = HostRuntime::<SigningHost>::with_platforms(
			self.platform.clone(),
			config,
			self.spawner.clone(),
			self.chat(),
			self.contacts(),
		);
		self.install(&runtime);
		Ok(runtime)
	}

	fn install<Role>(&self, runtime: &HostRuntime<Role>) {
		runtime.set_permission_status_host(self.platform.clone());
		if let Some(game) = &self.capabilities.game {
			runtime.set_game_platform(Arc::new(GameCallbackPlatform { game: game.clone() }));
		}
		if let Some(scanner) = &self.capabilities.scanner {
			runtime.set_scanner_platform(Arc::new(ScannerCallbackPlatform {
				scanner: scanner.clone(),
			}));
		}
		if let Some(pocket) = &self.capabilities.pocket {
			runtime
				.set_pocket_platform(Arc::new(PocketCallbackPlatform { pocket: pocket.clone() }));
		}
		assert!(
			runtime.worker_ledger().install_worker_controller(self.platform.clone()),
			"a new host installs its worker controller once"
		);
	}

	/// Start descriptor updates or status observation when the host provides them.
	///
	/// Call once after constructing the runtime.
	pub fn start_refresh(&self) {
		if let (Some(refresh), Some(stack)) = (&self.stack_refresh, &self.capabilities.stack) {
			let started = if self.capabilities.stack_fetch {
				refresh.start(Box::new(StackCallbackHost { stack: stack.clone() }), &self.spawner)
			} else {
				let stack = stack.clone();
				refresh.start_reporting(
					Box::new(move |status| stack.stack_changed(status.clone())),
					&self.spawner,
				)
			};
			debug_assert!(started, "a new host starts its stack observer once");
		}
	}
}
