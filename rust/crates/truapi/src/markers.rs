//! Every marker the table admits, and whether it may leave the device.
//!
//! A marker is a dotted target such as `truapi.chain.follow_budget_reached`.
//! Most are raised by the core and handed to a host through the sink. Some a
//! host raises itself and offers back through `export_host_event`. Either
//! way a host decides what to do with one by looking it up here rather than
//! by matching a
//! prefix of its own. A host-addressed target this table does not list has no
//! class, and nothing downstream knows what its detail carries. Every call
//! site names a constant from here, so an unlisted target cannot be written by
//! accident, and the tracing layer and the bridge both refuse one they cannot
//! find in the table.
//!
//! Each entry's doc comment says what its detail may contain. That is the
//! prose a reviewer reads when deciding whether a marker may be exported, and
//! it is the reason the class is a property of the marker rather than of the
//! call site.

/// Prefix that marks an event's target as addressed to the host rather than
/// naming a module. Rust module paths separate with `::`, so a dotted target
/// cannot collide with one, and the rest of the target names the condition.
pub const HOST_MARKER_PREFIX: &str = "truapi.";

/// Whether a marker may leave the device, and at what severity if it may.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(not(target_arch = "wasm32"), derive(uniffi::Enum))]
pub enum MarkerClass {
	/// Stays on the device. Its detail may name what the person is doing.
	Local,
	/// May be shipped off-device, at the given severity.
	Export {
		/// How loud the marker is once a host's logger has it.
		severity: Severity,
	},
}

/// How loud an exported marker is once it reaches a host's logger.
///
/// The core raises most markers without a level, so this is assigned here
/// rather than read from the event, and it is what lets a core error be
/// alerted on separately from a core warning. Its `&'static str` form is the
/// lowercase name the generated marker table uses.
///
/// A marker recording that something went normally carries no severity, so it
/// cannot be declared exportable at all.
#[derive(Debug, Clone, Copy, PartialEq, Eq, strum::IntoStaticStr)]
#[strum(serialize_all = "lowercase")]
#[cfg_attr(not(target_arch = "wasm32"), derive(uniffi::Enum))]
pub enum Severity {
	/// Something degraded that was recovered from or worked around.
	Warn,
	/// Something failed that was not recovered from.
	Error,
}

/// What kind of value an attribute carries.
///
/// The kinds differ in where the value came from, not in how it is stored. A
/// `Label` is written in the core's own source, so it cannot be a string the
/// core was handed; a `Text` is built at runtime and is bounded rather than
/// closed. That distinction is the one a reviewer of an exported marker cares
/// about, so the table records it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AttributeKind {
	/// One of a closed set of names, written in the core's own source.
	Label,
	/// A string built at runtime, bounded by whichever side wrote it: the
	/// core's builder caps it at `CORE_EVENT_TEXT_MAX_CHARS`, and a host's
	/// string is escaped and bounded as any host text the core keeps is.
	Text,
	/// A number, or a duration in milliseconds.
	Count,
	/// A condition that either held or did not.
	Flag,
}

/// One attribute a marker is allowed to carry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Attribute {
	/// The key, as written at the call site.
	pub key: &'static str,
	/// What kind of value it carries.
	pub kind: AttributeKind,
}

/// One marker, and what its detail is allowed to carry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Marker {
	/// The dotted target, as raised.
	pub target: &'static str,
	/// Whether the marker may leave the device.
	pub class: MarkerClass,
	/// Every attribute it may carry, in groups: the ones declared on the entry
	/// itself, then any shared group it names. An exported marker carries
	/// nothing this does not list.
	pub carries: &'static [&'static [Attribute]],
}

impl Marker {
	/// Whether the table declares `key` on this marker, carrying `kind`.
	///
	/// A key declared under another kind is not declared, because the kind is
	/// what says whether the value could be a string the core was handed.
	#[must_use]
	pub fn declares(&self, key: &str, kind: AttributeKind) -> bool {
		self.carries
			.iter()
			.flat_map(|group| group.iter())
			.any(|attribute| attribute.key == key && attribute.kind == kind)
	}
}

/// The envelope every funding fact carries, attached once per session when
/// the fact goes out: the random id joining one session's facts, the labels
/// describing the session, and its age. A session the core no longer holds
/// carries `session` alone. Each is drawn from a closed set or from what the
/// host already lists, never from what a provider or a product wrote.
pub const FUNDING_SESSION: &[Attribute] = &[
	Attribute { key: "funding.ref", kind: AttributeKind::Text },
	Attribute { key: "session", kind: AttributeKind::Label },
	Attribute { key: "direction", kind: AttributeKind::Label },
	Attribute { key: "opener", kind: AttributeKind::Label },
	Attribute { key: "product", kind: AttributeKind::Text },
	Attribute { key: "rail", kind: AttributeKind::Label },
	Attribute { key: "provider", kind: AttributeKind::Text },
	Attribute { key: "asset", kind: AttributeKind::Label },
	Attribute { key: "network", kind: AttributeKind::Label },
	Attribute { key: "amount_bucket", kind: AttributeKind::Label },
	Attribute { key: "age_ms", kind: AttributeKind::Count },
];

/// Which host a signal came from, named by every marker a host raises: the
/// platform, which build of the app it is, its version and the system under
/// it. Each is a value the host holds about itself rather than one it was
/// handed, so what a product or a provider wrote has no route into one. The
/// host writes them, so the core cannot vouch for them the way it vouches for
/// a label, and the bound and the escaping every host string passes through
/// is the whole of what it does check.
///
/// A host sends those of these it has, and the two hosts do not hold the
/// same set. `host.app_flavor` is one Android holds and iOS has none of, and
/// `host.launch_id`, which names one run of the app so a signal can be read
/// beside the others from that run, is one iOS holds and Android has none of.
/// A field a host has no equivalent of is absent rather than empty.
///
/// Every key here is text or a count and none is a label, because a label is
/// a standing claim that the core wrote the value in its own source. These
/// arrive from a host, and `export_host_event` reads an
/// attribute's kind from the shape of the value it was handed, which can
/// never be a label. The bound and the escaping every host string passes
/// through is what stands in for that guarantee here.
pub const HOST_ORIGIN: &[Attribute] = &[
	Attribute { key: "host.platform", kind: AttributeKind::Text },
	Attribute { key: "host.app_variant", kind: AttributeKind::Text },
	Attribute { key: "host.app_flavor", kind: AttributeKind::Text },
	Attribute { key: "host.native_app_version", kind: AttributeKind::Text },
	Attribute { key: "host.os_version", kind: AttributeKind::Text },
	Attribute { key: "host.launch_id", kind: AttributeKind::Text },
	Attribute { key: "host.app_build", kind: AttributeKind::Count },
];

/// Declares every marker once.
///
/// Each entry gives a constant, the dotted target it carries, and its class:
/// `Local`, or `Export(Warn)`, `Export(Error)`. An entry may then declare what
/// it carries, as `carries { "key": Kind, .. }` and `with SHARED_GROUP` for a
/// set several markers share. From that one list this emits the constant, its
/// entry in [`MARKERS`], its arm in [`marker_of`] and its variant of
/// [`CoreMarker`], so a marker cannot be declared without being listed.
macro_rules! markers {
	($(
		$(#[$entry:meta])*
		$name:ident = $target:literal => $class:ident $(($severity:ident))?
			$(carries { $($key:literal : $kind:ident),* $(,)? })?
			$(with $group:ident)?;
	)*) => {
		$(
			$(#[$entry])*
			pub const $name: Marker = Marker {
				target: $target,
				class: MarkerClass::$class $({ severity: Severity::$severity })?,
				carries: &[
					$(&[$(Attribute { key: $key, kind: AttributeKind::$kind }),*],)?
					$($group,)?
				],
			};
		)*

		/// Every marker the core addresses to a host, grouped by subsystem.
		///
		/// A host reads this once and matches a target exactly. A marker the core
		/// raises without listing here is refused on its way out, so forgetting
		/// this table costs the line rather than exporting it.
		pub const MARKERS: &[Marker] = &[$($name,)*];

		/// The entry `target` names, or `None` when the table does not list it.
		///
		/// This is what decides whether a marker may leave the device and what it
		/// may carry, because it answers from the table rather than from a value
		/// a caller built. Two entries sharing a target leave the second arm
		/// unreachable, which the compiler rejects.
		pub fn marker_of(target: &str) -> Option<Marker> {
			match target {
				$($target => Some($name),)*
				_ => None,
			}
		}

		/// The class of `target`, or `None` when the table does not list it.
		pub fn class_of(target: &str) -> Option<MarkerClass> {
			marker_of(target).map(|marker| marker.class)
		}

		paste::paste! {
			/// Every marker the table declares, as a name rather than a
			/// spelling.
			///
			/// A caller outside the core names one of these instead of
			/// writing a dotted target, so a misspelling is a compile
			/// error where it is written rather than a report that never
			/// arrives. The variant is the constant's name in camel case,
			/// and [`CoreMarker::marker`] is the entry it stands for.
			#[derive(Debug, Clone, Copy, PartialEq, Eq)]
			#[cfg_attr(not(target_arch = "wasm32"), derive(uniffi::Enum))]
			pub enum CoreMarker {
				$(
					$(#[$entry])*
					[<$name:camel>],
				)*
			}

			impl CoreMarker {
				/// Every name the table declares, in the order it declares
				/// them.
				///
				/// The names and the entries come from one repetition, so
				/// this agrees with [`MARKERS`] unless the macro itself is
				/// wrong.
				pub const ALL: &'static [Self] = &[$(Self::[<$name:camel>],)*];

				/// The table entry this names.
				///
				/// Total, because the variant came from the table rather
				/// than from a string a caller built.
				#[must_use]
				pub const fn marker(self) -> Marker {
					match self {
						$(Self::[<$name:camel>] => $name,)*
					}
				}
			}
		}
	};
}

markers! {
	// ---------------------------------------------------------------- core

	/// The core finished starting. Detail carries its version string.
	CORE_STARTED = "truapi.core.started" => Local;

	/// A chain refused another follow because the node's budget is spent.
	/// Carries `chain`, `held` and `budget`, then counts over the follows
	/// holding a slot: `oldest_open_s`, `idlest_call_s`, `never_called`,
	/// `dropped` and `calls`. A lost receiver is the fault among them and an
	/// idle slot the suspicion, because every live follow sees the node's
	/// blocks whether anyone reads it or not. Never an account, a call or a
	/// product: the follows themselves are named only on the device.
	CHAIN_FOLLOW_BUDGET_REACHED = "truapi.chain.follow_budget_reached" => Export(Warn)
		carries {
			"chain": Text, "held": Count, "budget": Count, "oldest_open_s": Count,
			"idlest_call_s": Count, "never_called": Count, "dropped": Count, "calls": Count,
		};

	/// A chain call failed. Carries `kind`, the failure's own label, `method`,
	/// the call's own tag, `seen`, how many times that pair has failed in a row,
	/// and `chain`, the genesis hash it was made against, where the failure was
	/// raised against one.
	CHAIN_CALL_FAILED = "truapi.chain.call_failed" => Export(Warn)
		carries { "kind": Label, "method": Label, "seen": Count, "chain": Text };

	/// A chain follow ended before it was asked to, and is torn down rather
	/// than resumed, so a caller holding its id has to open a new one. Carries
	/// `chain`, the genesis hash it followed, and `loss`, which of the three
	/// ways it ended.
	CHAIN_FOLLOW_INTERRUPTED = "truapi.chain.follow_interrupted" => Export(Warn)
		carries { "chain": Text, "loss": Label };

	/// A `tracing` warning raised anywhere in the crate. Detail is the event's own
	/// message, written for whoever reads a device, so it stays on the device. A
	/// warning worth exporting carries a marker of its own.
	TRACING_WARN = "truapi.tracing.warn" => Local;

	/// A `tracing` error raised anywhere in the crate. Detail is the event's own
	/// message, written for whoever reads a device, so it stays on the device. An
	/// error worth exporting carries a marker of its own.
	TRACING_ERROR = "truapi.tracing.error" => Local;

	// --------------------------------------------------------------- workers

	/// A line a product worker's script logged, or one the core logged about that script:
	/// a module or a timer of it, or what it used of its engine's bounds. Detail can be
	/// the product's own text, so it stays on the device.
	WORKER_SCRIPT_LOG = "truapi.worker.script_log" => Local;

	/// A product worker's script ended without being stopped. Detail says why, and can
	/// carry the error the script threw, so it stays on the device.
	WORKER_SCRIPT_ENDED = "truapi.worker.script_ended" => Local;

	/// One frame a product worker's script and the core exchanged. Detail names the
	/// product, the method, the leg, the outcome, the payload's size and the request id
	/// the script chose. A frame refused as malformed or failed in the host carries its
	/// reason, which the script may have written, so it stays on the device.
	WORKER_SCRIPT_FRAME = "truapi.worker.script_frame" => Local;

	// --------------------------------------------------------------- session

	/// A pairing host cleared its stored session because it reached its
	/// lifetime. Carries nothing.
	SESSION_EXPIRED = "truapi.session.expired" => Local;

	/// A pairing host ended its session because the signing host stopped
	/// serving its keys during a key change that nothing on this device
	/// completed. Carries nothing.
	SESSION_REPLACED = "truapi.session.replaced" => Local;

	// ----------------------------------------------------------------- stack

	/// The core told the host the status of the stack it runs, at start and on
	/// each change. Detail carries the generation, the status flags, the
	/// number of chain mismatches and the last fetch's outcome. Most of these
	/// describe a stack running normally, so it stays on the device.
	STACK_STATUS = "truapi.stack.status" => Local;

	/// The core told the host that the facts `StackServices::chain_facts` gives
	/// changed, after it read the stack's chains. Carries nothing. A normal
	/// launch can cause it, so it stays on the device.
	STACK_CHAIN_FACTS_CHANGED = "truapi.stack.chain_facts_changed" => Local;

	// --------------------------------------------------------- wire dispatch
	//
	// A frame the core could not act on. Every value is a count: a trait or
	// method id, a message type, a protocol version, or a frame's length. None
	// of them carries a payload, so what a product sent stays on the device.

	/// A product frame did not decode, so the product waits for a response that
	/// never comes. Carries `frame_len`.
	WIRE_UNDECODABLE_FRAME = "truapi.wire.undecodable_frame" => Export(Error)
		carries { "frame_len": Count };

	/// A request arrived in a protocol version this core does not know. Carries
	/// `trait_id`, `method_id`, `version` and `newest_version`.
	WIRE_VERSION_REFUSED = "truapi.wire.version_refused" => Export(Error)
		carries {
			"trait_id": Count, "method_id": Count, "version": Count, "newest_version": Count,
		};

	/// A request method was handed a message type it cannot receive. Carries
	/// `trait_id`, `method_id` and `message_type`.
	WIRE_REQUEST_MESSAGE_TYPE = "truapi.wire.request_message_type" => Export(Error)
		carries { "trait_id": Count, "method_id": Count, "message_type": Count };

	/// A subscription was handed a message type it cannot receive. Carries
	/// `trait_id`, `method_id` and `message_type`.
	WIRE_SUBSCRIPTION_MESSAGE_TYPE = "truapi.wire.subscription_message_type" => Export(Error)
		carries { "trait_id": Count, "method_id": Count, "message_type": Count };

	/// A request arrived under an id already in flight, so it was dropped rather
	/// than leaving two calls sharing one id. Carries `trait_id` and `method_id`.
	WIRE_REQUEST_ID_IN_FLIGHT = "truapi.wire.request_id_in_flight" => Export(Error)
		carries { "trait_id": Count, "method_id": Count };

	/// A frame named a trait and method pair this core does not implement.
	/// Carries `trait_id` and `method_id`.
	WIRE_UNKNOWN_DISCRIMINANT = "truapi.wire.unknown_discriminant" => Export(Error)
		carries { "trait_id": Count, "method_id": Count };

	// --------------------------------------------------------------- durable

	/// A durable failure named a domain the registry does not list, so nothing
	/// decides whether it is built again. Carries `id` alone. The domain's own
	/// label stays on the device, because the condition this marker fires on is
	/// that no set the core holds contains it, which leaves nothing to gate it
	/// against.
	DURABLE_DOMAIN_NOT_REGISTERED = "truapi.durable.domain_not_registered" => Export(Error)
		carries { "id": Count };

	/// The stream of waiting durable submissions ended, so none is observed
	/// again until the runtime is built afresh. Carries nothing.
	DURABLE_SUBMISSIONS_UNOBSERVABLE = "truapi.durable.submissions_unobservable" => Export(Error);

	// ---------------------------------------------------------- funding store
	//
	// What funding keeps between runs, rather than what one session did. These
	// carry no session labels and no `funding.ref`, so they sit outside the
	// `truapi.funding.` contract below. A record the core cannot read is left
	// in place rather than dropped, so a later build can still read it.
	// `table` is a table name written in this crate.

	/// Stored funding records are of an older format than this build reads, and
	/// were left in place. Raised once a table, carrying `table`, `records`,
	/// how many there were, `stored`, the oldest format among them, and
	/// `format`, the one this build reads.
	FUNDING_STORE_RECORD_OLDER_FORMAT = "truapi.funding_store.record_older_format" => Export(Error)
		carries { "table": Label, "records": Count, "stored": Count, "format": Count };

	/// Stored funding records did not decode, and were left in place. Raised
	/// once a table, carrying `table` and `records`, how many there were.
	FUNDING_STORE_RECORD_UNDECODABLE = "truapi.funding_store.record_undecodable" => Export(Error)
		carries { "table": Label, "records": Count };

	/// The funding resume marker could not be left in place or could not be
	/// cleared, so the next launch starts funding when it should not, or does
	/// not when it should. Carries `op`, either `write` or `remove`, and
	/// `cause`, the io error's own kind.
	FUNDING_STORE_RESUME_MARKER_UNWRITTEN = "truapi.funding_store.resume_marker_unwritten" => Export(Error)
		carries { "op": Label, "cause": Label };

	// ------------------------------------------------------- funding provider
	//
	// What a provider sent that this core cannot act on, as opposed to how a
	// session went.

	/// A provider's answer to a cancel does not fit the session it answers, so
	/// the cancel is recorded as refused and the user may ask again. Carries
	/// `kind`, the answer's own variant name.
	FUNDING_PROVIDER_CANCEL_ANSWER_UNFIT = "truapi.funding_provider.cancel_answer_unfit" => Export(Warn)
		carries { "kind": Label };

	// ------------------------------------------------------- funding facts
	//
	// One `CoreEvent` per fact of a funding session, built in
	// `runtime/funding_telemetry.rs`. Each carries its own attributes, then
	// `funding.ref`, a random label drawn per session and kept in memory
	// only, the session's labels and its `age_ms`. Every value is a label
	// from a closed set, a condition, or a count or milliseconds; never an
	// intent, a quote, transaction or reference id, an address, an exact
	// amount, fee or limit, a provider's own text, or a URL. Below, a key
	// with no values listed is a condition, and one ending in `_ms` or naming
	// a number is a count, left off when unknown.
	//
	// The session's labels: `direction` (`in`, `out`), `opener` (`host`,
	// `product`), `product` (a first-party product's dotNS label,
	// `third_party`, `none`), `rail` (`card`, `bank`, `crypto`, `none`),
	// `provider` (a provider the host lists, `other`, `none`), `asset` and
	// `network` (a known id a provider route declares, such as `usdt` or
	// `polkadot-asset-hub`, else `other`; `none`), `amount_bucket` (CASH: `<10`, `10-50`, `50-100`, `100-250`,
	// `250-500`, `500-1k`, `1k-5k`, `5k+`, `unset`). A session the core no
	// longer holds carries `session` as `unknown` instead, and no age.

	/// The overlay opened on a new session. `amount_preset`: `true` when the
	/// opener named the amount.
	FUNDING_OVERLAY_OPENED = "truapi.funding.overlay_opened" => Local;

	/// The overlay closed. `outcome`: `started`, `dismissed`, `failed`.
	/// `furthest`, how far the user got: `amount`, `rail`, `quotes`,
	/// `provider`. `age_ms` is how long it was up.
	FUNDING_OVERLAY_CLOSED = "truapi.funding.overlay_closed" => Local;

	/// Every provider asked for one quote request answered, or a newer
	/// request replaced it first. `region`: `eu`, `uk`, `us`, `other`,
	/// `unset`. `issue`: `none`, `not_enough_balance`, `below_minimum`,
	/// `above_maximum`. `superseded`. Counts `asked`, `quoted`,
	/// `refused_country`, `refused_min`, `refused_max`,
	/// `refused_unavailable`, `refused_other`, `timed_out`, `pending`;
	/// `first_quote_ms` and `settle_ms` from the request.
	FUNDING_QUOTES_SETTLED = "truapi.funding.quotes_settled" => Local;

	/// The session was handed to a provider on one of its quotes. `best`.
	/// `fee_bucket`, fees against what the user sends in basis points:
	/// `<50`, `50-100`, `100-200`, `200-500`, `500+`. `eta_bucket`: `<1m`,
	/// `1-10m`, `10-60m`, `1-24h`, `1d+`, `unknown`. `rank` by what the user
	/// gets, and `quote_count`.
	FUNDING_PROVIDER_CHOSEN = "truapi.funding.provider_chosen" => Local;

	/// The provider's worker took the session, or first failed to.
	/// `outcome`: `taken`, `not_taken`. `take_ms` since it was handed over.
	FUNDING_PROVIDER_TOOK = "truapi.funding.provider_took" => Local;

	/// The session first reached a milestone. `step`: `received`, `added`,
	/// `sent`. `since_prev_ms` since the milestone before.
	FUNDING_STEP_REACHED = "truapi.funding.step_reached" => Local;

	/// The session first showed a warning state. `flag`: `taking_longer`,
	/// `retrying`, `retrying_payout`.
	FUNDING_STATUS_FLAG = "truapi.funding.status_flag" => Local;

	/// The provider is done with the session, on an ending that is no fault.
	/// `outcome`: `topped_up`, `sent`, `refunded`, `payout_failed`, `failed`,
	/// `expired`, `cancelled`, `paid_out_after_cancel`. `reason`: `none`,
	/// `refunded`, `payout_failed`, a failure's kind such as `declined`, the
	/// core's `not_claimed` or `payment_failed`, or `provider_other`.
	/// `payout_failed` comes only under `ended_unexpectedly`. `money_moved`,
	/// `region`, and `to_received_ms`; `age_ms` is the session's whole run.
	FUNDING_ENDED = "truapi.funding.ended" => Local;

	/// An ending that is a fault: failed, a failed payout, or expired once
	/// money moved, and not the user's or the rules' doing. Carries what
	/// `truapi.funding.ended` does.
	FUNDING_ENDED_UNEXPECTEDLY = "truapi.funding.ended_unexpectedly" => Export(Error)
		carries {
			"outcome": Label, "reason": Label, "money_moved": Flag, "region": Label,
			"to_received_ms": Count,
		}
		with FUNDING_SESSION;

	/// The user asked to cancel. `result`: `cancelled`, `requested`,
	/// `pending`, `too_late`, `refused`. `status_at`: the status variant when
	/// asked, such as `waiting_for_payment`. `money_moved`.
	FUNDING_CANCEL_REQUESTED = "truapi.funding.cancel_requested" => Local;

	/// The provider answered a cancel, or its worker first failed to.
	/// `answer`: `offered`, `refused`, `stopped`, `no_answer`. `fee_bucket`:
	/// an offer's fee against its total, as on `provider_chosen`, or `none`.
	/// `answer_ms` since the cancel was asked.
	FUNDING_CANCEL_ANSWERED = "truapi.funding.cancel_answered" => Local;

	/// The user answered a cancel offer. `result`: `accepted`, `declined`,
	/// `lapsed`, `no_offer`, `too_late`.
	FUNDING_CANCEL_CONFIRMED = "truapi.funding.cancel_confirmed" => Local;

	/// The provider asked to show a screen. `target`: `app`, `page`.
	/// `replaced`: whether it replaced one still waiting.
	FUNDING_FRAME_REQUESTED = "truapi.funding.frame_requested" => Local;

	/// The host opened a screen the provider asked for. `target`, and
	/// `wait_ms` since it was asked for.
	FUNDING_FRAME_OPENED = "truapi.funding.frame_opened" => Local;

	/// A provider's screen closed. `target`. `outcome`: `closed`,
	/// `dismissed`, `returned` or `failed` once shown, `closed_by_core` when
	/// withdrawn before it showed, `dropped_unopened` when the user never
	/// opened it. `open_ms` on screen.
	FUNDING_FRAME_CLOSED = "truapi.funding.frame_closed" => Local;

	// ------------------------------------------------------------- materials

	/// A `Materials` node draws its children plain. Detail names the node, the
	/// material and the reason. It stays on the device: a node that falls back is
	/// the product's to hear about, not a crash, and with materials off every
	/// node does.
	MATERIALS_NODE_PLAIN = "truapi.materials.node_plain" => Local;

	// ------------------------------------------------- native host callbacks
	//
	// These stay on the device. Their details describe what the person is doing
	// right now: the page they are opening, the notification they are being shown,
	// the permission they are being asked for.

	/// The host was asked to open a URL. Detail carries that URL.
	NATIVE_NAVIGATE_TO = "truapi.native.callback.navigate_to" => Local;

	/// The host was asked to raise a notification. Detail carries its body.
	NATIVE_PUSH_NOTIFICATION = "truapi.native.callback.push_notification" => Local;

	/// The host was asked to withdraw a notification. Detail carries its id.
	NATIVE_CANCEL_NOTIFICATION = "truapi.native.callback.cancel_notification" => Local;

	/// The host was asked to confirm a permission with the person.
	NATIVE_CONFIRM_PERMISSION = "truapi.native.callback.confirm_permission" => Local;

	/// The host was asked to confirm an action with the person.
	NATIVE_CONFIRM_USER_ACTION = "truapi.native.callback.confirm_user_action" => Local;

	/// The host was asked for a device permission. Detail names which.
	NATIVE_DEVICE_PERMISSION = "truapi.native.callback.device_permission" => Local;

	/// The host reported a device permission's current state.
	NATIVE_DEVICE_PERMISSION_STATUS = "truapi.native.callback.device_permission_status" => Local;

	/// The host was asked to confirm a remote permission with the person.
	NATIVE_REMOTE_PERMISSION = "truapi.native.callback.remote_permission" => Local;

	/// The host was asked whether it supports a feature. Detail names it.
	NATIVE_FEATURE_SUPPORTED = "truapi.native.callback.feature_supported" => Local;

	/// The host reported that auth state changed for the person signed in.
	NATIVE_AUTH_STATE_CHANGED = "truapi.native.callback.auth_state_changed" => Local;

	/// An expanded card was covered or uncovered. Detail says whether it is covered.
	NATIVE_SET_EXPANDED_CARD_COVERED = "truapi.native.callback.set_expanded_card_covered" => Local;

	/// An expanded card was turned. Detail names the side turned up.
	NATIVE_TURN_EXPANDED_CARD = "truapi.native.callback.turn_expanded_card" => Local;

	/// The host's chain socket connected. Detail names the chain.
	NATIVE_CHAIN_CONNECTED = "truapi.native.callback.chain_connected" => Local;

	/// The host's chain socket is closing. Detail names the chain.
	NATIVE_CHAIN_CLOSING = "truapi.native.callback.chain_closing" => Local;

	/// The host could not close a chain socket. Detail carries the host's reason.
	NATIVE_CHAIN_CLOSE_FAILED = "truapi.native.callback.chain_close_failed" => Local;

	/// The host could not send on a chain socket. Detail carries the host's reason.
	NATIVE_CHAIN_SEND_FAILED = "truapi.native.callback.chain_send_failed" => Local;

	/// Responses already held were served again rather than re-requested.
	NATIVE_CHAIN_RESPONSES_REUSED = "truapi.native.chain.responses_reused" => Local;

	/// The host runtime booted. Detail carries its configuration.
	NATIVE_HOST_RUNTIME_BOOT = "truapi.native.host_runtime.boot" => Local;

	/// A preimage was found in the store. Detail carries its key.
	NATIVE_PREIMAGE_FOUND = "truapi.native.preimage.found" => Local;

	/// A preimage lookup is being retried. Detail carries its key.
	NATIVE_PREIMAGE_RETRYING = "truapi.native.preimage.retrying" => Local;

	// ------------------------------------------------------------ ws bridge
	//
	// The local WebSocket bridge a product's web view talks to. Every detail
	// that leaves the device carries a port, a count or the kind of error,
	// never a peer's address, a product payload, or a sentence an error wrote
	// about either. The two that record a connection opening and closing name
	// the peer, and stay on the device for it. None of these is an error: the
	// bridge recovers from every one of them, by rebinding, by retrying, or by
	// dropping the one connection that failed.

	/// The bridge's listener came up. Detail carries the port and runtime id.
	WS_BRIDGE_STARTED = "truapi.ws_bridge.started" => Local;

	/// The bridge's accept loop is exiting.
	WS_BRIDGE_SHUTDOWN = "truapi.ws_bridge.shutdown" => Local;

	/// A connection was accepted. Carries the peer's address, and `open` against
	/// `limit`. The address names whoever reached the bridge, so it stays here.
	WS_BRIDGE_CONNECTION_OPEN = "truapi.ws_bridge.connection_open" => Local;

	/// A connection closed. Carries the peer's address, and `open` against
	/// `limit`, as the marker that opened it does.
	WS_BRIDGE_CONNECTION_CLOSED = "truapi.ws_bridge.connection_closed" => Local;

	/// The listener was rebound after being lost. Carries the new `port`.
	WS_BRIDGE_RELISTENED = "truapi.ws_bridge.relistened" => Local;

	/// A requested bind port was ignored because the listener was already up.
	/// Carries the port `requested` and the one already `running`.
	WS_BRIDGE_BIND_PORT_IGNORED = "truapi.ws_bridge.bind_port_ignored" => Export(Warn)
		carries { "requested": Count, "running": Count };

	/// A text frame was dropped because the bridge speaks binary. The marker is
	/// the whole of it: what the frame said is the product's business.
	WS_BRIDGE_TEXT_FRAME_IGNORED = "truapi.ws_bridge.text_frame_ignored" => Export(Warn);

	/// One execution reached its connection limit. Carries the refused
	/// connection's `port`.
	WS_BRIDGE_CONNECTION_LIMIT_EXECUTION = "truapi.ws_bridge.connection_limit_execution" => Export(Warn)
		carries { "port": Count };

	/// The bridge reached its total connection limit across executions. Carries
	/// the refused connection's `port`.
	WS_BRIDGE_CONNECTION_LIMIT_TOTAL = "truapi.ws_bridge.connection_limit_total" => Export(Warn)
		carries { "port": Count };

	/// A half-finished handshake was evicted to make room. Carries the `port` of
	/// the connection admitted in its place, because the evicted one is a task
	/// whose address the backlog does not keep.
	WS_BRIDGE_HANDSHAKE_BACKLOG_EVICTED = "truapi.ws_bridge.handshake_backlog_evicted" => Export(Warn)
		carries { "port": Count };

	/// A handshake ran out of time. Carries the connection's `port`.
	WS_BRIDGE_HANDSHAKE_TIMEOUT = "truapi.ws_bridge.handshake_timeout" => Export(Warn)
		carries { "port": Count };

	/// A connection was refused because its token did not match. Carries the
	/// refused connection's `port`.
	WS_BRIDGE_REJECT_UNAUTHORIZED = "truapi.ws_bridge.reject_unauthorized" => Export(Warn)
		carries { "port": Count };

	/// An execution was revoked while one of its connections was still setting
	/// up. Carries the connection's `port`.
	WS_BRIDGE_CONNECTION_REVOKED_DURING_SETUP = "truapi.ws_bridge.connection_revoked_during_setup" => Export(Warn)
		carries { "port": Count };

	/// The listener could not accept. Carries `kind` and `io`, the socket
	/// kind behind it.
	WS_BRIDGE_ACCEPT_ERROR = "truapi.ws_bridge.accept_error" => Export(Warn)
		carries { "kind": Label, "io": Label };

	/// A frame the product sent could not be handled. Carries `kind`, which
	/// error the runtime gave, never a decoder's reason or the frame's own bytes.
	WS_BRIDGE_FRAME_ERROR = "truapi.ws_bridge.frame_error" => Export(Warn)
		carries { "kind": Label };

	/// A handshake failed. Carries `kind`, which error, and `io`, the socket
	/// kind behind an I/O one. Never a status line or a close reason the peer
	/// wrote.
	WS_BRIDGE_HANDSHAKE_ERROR = "truapi.ws_bridge.handshake_error" => Export(Warn)
		carries { "kind": Label, "io": Label };

	/// A read failed. Carries `kind`, which error, and `io`, the socket kind
	/// behind an I/O one.
	WS_BRIDGE_READ_ERROR = "truapi.ws_bridge.read_error" => Export(Warn)
		carries { "kind": Label, "io": Label };

	/// A send failed. Carries `kind`, which error, and `io`, the socket kind
	/// behind an I/O one.
	WS_BRIDGE_SEND_ERROR = "truapi.ws_bridge.send_error" => Export(Warn)
		carries { "kind": Label, "io": Label };

	/// The listener was lost and the socket was dropped to free its port.
	/// Carries `kind` and `io`, the socket kind behind it.
	WS_BRIDGE_LISTENER_LOST = "truapi.ws_bridge.listener_lost" => Export(Warn)
		carries { "kind": Label, "io": Label };

	/// The listener could not be rebound. Carries `kind` and `io`, the socket
	/// kind behind it.
	WS_BRIDGE_RELISTEN_FAILED = "truapi.ws_bridge.relisten_failed" => Export(Warn)
		carries { "kind": Label, "io": Label };

	// --------------------------------------------------------- host signals

	/// A product notification the host meant to book did not reach the system
	/// and the store together. Carries `product`, which product asked for it,
	/// `reason`, which step failed, `error_type`, what the system named the
	/// failure, and `notification_id`. The deeplink, the title and the text
	/// are the product's and belong in none of them, which the host writing
	/// the call is what settles, since every key here takes a string the host
	/// built and the core checks its shape rather than where it came from.
	///
	/// A booking the host refused is [`PRODUCT_NOTIFICATION_LIMIT_REACHED`]
	/// instead, so each carries its own severity.
	PRODUCT_NOTIFICATION_NOT_SCHEDULED =
		"truapi.product_notification.not_scheduled" => Export(Error)
		carries {
			"product": Text, "reason": Text, "error_type": Text,
			"notification_id": Count
		}
		with HOST_ORIGIN;

	/// A product asked for a notification while the host's own store was
	/// full, so the host booked nothing. The cap counts every product's
	/// bookings together, so `product` names which one was refused rather
	/// than which one filled it, and `booked` is how many the store held.
	///
	/// This is the host working rather than failing, and it is a warning
	/// because the product's intent went unserved and a store sitting full
	/// is worth seeing. Nothing broke, so it is not an error.
	PRODUCT_NOTIFICATION_LIMIT_REACHED =
		"truapi.product_notification.limit_reached" => Export(Warn)
		carries { "product": Text, "booked": Count }
		with HOST_ORIGIN;

	/// A payment a product asked for ended in a failed status. Carries
	/// `product`, which product it was for, and `reason`, which of the host's
	/// own failure constants the payment stopped on.
	///
	/// `reason` is a closed set the host writes in its own source, so it names
	/// the condition rather than describing it, and an amount, a destination
	/// or a provider's own words belong in none of it. This is a warning
	/// because the payment ran its course and the product was told, so nothing
	/// is left in an unknown state.
	PRODUCT_PAYMENT_FAILED = "truapi.product_payment.failed" => Export(Warn)
		carries { "product": Text, "reason": Text }
		with HOST_ORIGIN;

	/// A payment or a top-up a product asked for could not be started, for a
	/// reason the host has no case for. Carries `product`, which product
	/// asked, `request`, which of the two it was, and `error_type`, what the
	/// host named the failure.
	///
	/// A refusal the host does have a case for, such as an insufficient
	/// balance or a duplicate request, reaches the product as that case and
	/// raises nothing here, so what is left is the remainder the host could
	/// not name. `error_type` is the type behind the failure rather than its
	/// message, so an amount, a destination or a provider's own words leave
	/// in none of it.
	PRODUCT_PAYMENT_REQUEST_FAILED =
		"truapi.product_payment.request_failed" => Export(Error)
		carries { "product": Text, "request": Text, "error_type": Text }
		with HOST_ORIGIN;

	/// A stream a product reads payment state from failed. Carries `stream`,
	/// which of them it was, `error_type`, what the host named the failure,
	/// and `product` where the stream was scoped to one, which the balance
	/// stream is not.
	///
	/// This is a warning rather than an error because the host answers the
	/// product that the state is unavailable rather than leaving it waiting.
	/// `error_type` is the type behind the failure rather than its message,
	/// so an amount, a destination or a provider's own words leave in none of
	/// it.
	PRODUCT_PAYMENT_STREAM_FAILED =
		"truapi.product_payment.stream_failed" => Export(Warn)
		carries { "stream": Text, "error_type": Text, "product": Text }
		with HOST_ORIGIN;
}

#[cfg(test)]
mod tests;
