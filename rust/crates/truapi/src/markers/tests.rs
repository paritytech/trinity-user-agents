use super::*;

/// The table and the lookup are two outputs of one list, so this holds
/// unless the macro itself is wrong.
#[test]
fn the_table_and_the_lookup_agree() {
	for marker in MARKERS {
		assert_eq!(class_of(marker.target), Some(marker.class), "{} is unreachable", marker.target);
	}
}

#[test]
fn every_target_is_host_addressed() {
	for marker in MARKERS {
		assert!(
			marker.target.starts_with(HOST_MARKER_PREFIX),
			"{} is not addressed to a host",
			marker.target
		);
	}
}

#[test]
fn an_unlisted_target_has_no_class() {
	assert_eq!(class_of("truapi.not.registered"), None);
	assert_eq!(class_of(CORE_STARTED.target), Some(CORE_STARTED.class));
}

#[test]
fn the_targets_the_layer_builds_stay_on_the_device() {
	for level in ["warn", "error"] {
		let target = format!("truapi.tracing.{level}");
		assert_eq!(
			class_of(&target),
			Some(MarkerClass::Local),
			"the layer raises {target} for every untargeted warning and error in the crate, \
			 carrying the event's own message, so exporting it exports free text from \
			 wherever it was written"
		);
	}
}

#[test]
fn a_frame_the_core_could_not_act_on_leaves_at_error() {
	for marker in MARKERS.iter().filter(|m| m.target.starts_with("truapi.wire.")) {
		assert_eq!(
			marker.class,
			MarkerClass::Export { severity: Severity::Error },
			"{} is a frame the core dropped, which leaves a product waiting for an answer \
			 that never comes",
			marker.target
		);
	}
}

#[test]
fn what_the_funding_store_reports_sits_outside_the_session_contract() {
	let outside: Vec<_> = MARKERS
		.iter()
		.filter(|m| {
			m.target.starts_with("truapi.funding_store.") ||
				m.target.starts_with("truapi.funding_provider.")
		})
		.collect();
	// Pinned, because `only_a_funding_fault_leaves_the_device` guards
	// `truapi.funding.` alone. A marker added here is a decision to report
	// something without a session rather than a default.
	assert_eq!(outside.len(), 4, "a marker joined or left the funding store namespaces");
	for marker in outside {
		assert_ne!(marker.class, MarkerClass::Local, "{} reports nothing", marker.target);
	}
}

#[test]
fn native_callbacks_stay_on_the_device() {
	for marker in MARKERS.iter().filter(|m| m.target.starts_with("truapi.native.")) {
		assert_eq!(marker.class, MarkerClass::Local, "{} would be exported", marker.target);
	}
}

/// An exported marker raised through a `tracing` macro sends whatever the
/// macro formatted, which is a sentence rather than the attributes a query
/// filters on. [`crate::logging::CoreEvent`] is the only way one leaves, so a
/// `target:` naming an exported marker is the mistake this catches.
///
/// Read off the source, because the mistake is a call site rather than a
/// value, and nothing the table holds can tell that a call was made.
#[test]
fn no_exported_marker_is_raised_through_a_tracing_macro() {
	let mut offenders = Vec::new();
	for (path, source) in crate_sources() {
		for raised in source.split("target: ").skip(1) {
			let Some(name) = raised.split(".target").next() else { continue };
			let Some(name) = name.rsplit("markers::").next().filter(|name| name == &name.trim())
			else {
				continue;
			};
			if MARKERS
				.iter()
				.any(|marker| exported_constant(marker, name) && marker.class != MarkerClass::Local)
			{
				offenders.push(format!("{path}: {name}"));
			}
		}
	}
	assert!(
		offenders.is_empty(),
		"these raise an exported marker as a tracing line rather than a CoreEvent: {offenders:?}"
	);
}

/// Every key an exported marker is given on a builder that names it is one the
/// table declares for it, under the kind the builder writes it as.
///
/// The builder refuses an undeclared key already, but only where a test drives
/// that call. Reading the source holds the call sites no test reaches.
///
/// It reads a chain that opens with a marker from the table and runs to its
/// `emit`, so it cannot see a key written behind a call, nor one given to a
/// marker a caller chose at runtime. Those are driven by tests of their own:
/// `every_marker_the_cause_helpers_feed_declares_what_they_write` in the
/// bridge, and the funding telemetry tests for the facts built there.
#[test]
fn every_key_an_exported_marker_is_given_is_declared() {
	let mut offenders = Vec::new();
	let mut checked = 0;
	for (path, source) in crate_sources() {
		for built in source.split("CoreEvent::new(").skip(1) {
			let Some(marker) = built_marker(built) else { continue };
			if marker.class == MarkerClass::Local {
				continue;
			}
			checked += 1;
			for (key, kind) in keys_given(built) {
				if !marker.declares(&key, kind) {
					offenders.push(format!("{path}: {} carries {key} as {kind:?}", marker.target));
				}
			}
		}
	}
	assert!(checked > 0, "no exported marker's builder was found to read");
	assert!(
		offenders.is_empty(),
		"these give an exported marker a key the table does not declare: {offenders:#?}"
	);
}

/// The marker a builder opened with, where it named a constant from the table.
/// A builder handed a marker by its caller names none, and is skipped.
fn built_marker(built: &str) -> Option<&'static Marker> {
	let named = built.split(')').next()?.rsplit("markers::").next()?;
	let name: String = named
		.trim_start()
		.chars()
		.take_while(|character| character.is_ascii_uppercase() || *character == '_')
		.collect();
	MARKERS.iter().find(|marker| exported_constant(marker, &name))
}

/// The keys a builder goes on to give, with the kind each is written as, to
/// the end of its chain.
fn keys_given(built: &str) -> Vec<(String, AttributeKind)> {
	// To its `emit` where one follows close enough to belong to this builder,
	// and to the end of the statement otherwise, as a builder handed to a
	// caller has no `emit` of its own.
	const REACH: usize = 600;
	let chain = match built.find(".emit()") {
		Some(at) if at <= REACH => &built[..at],
		_ => built.split(';').next().unwrap_or(built),
	};
	let mut given = Vec::new();
	for (call, kind) in [
		(".label(\"", AttributeKind::Label),
		(".text(\"", AttributeKind::Text),
		(".count(\"", AttributeKind::Count),
		(".count_if_known(\"", AttributeKind::Count),
		(".flag(\"", AttributeKind::Flag),
	] {
		for at in chain.split(call).skip(1) {
			if let Some(key) = at.split('"').next() {
				given.push((key.to_owned(), kind));
			}
		}
	}
	given
}

#[test]
fn an_exported_marker_declares_each_key_once_and_within_the_cap() {
	for marker in MARKERS.iter().filter(|marker| marker.class != MarkerClass::Local) {
		let keys: Vec<_> =
			marker.carries.iter().flat_map(|group| group.iter()).map(|a| a.key).collect();
		let mut distinct = keys.clone();
		distinct.sort_unstable();
		distinct.dedup();
		assert_eq!(keys.len(), distinct.len(), "{} declares a key twice", marker.target);
		assert!(
			keys.len() <= crate::logging::CORE_EVENT_MAX_ATTRIBUTES,
			"{} declares more keys than one event may carry",
			marker.target
		);
	}
}

/// A host groups by these, so a key is written the way the table spells it
/// rather than the way a sentence would.
#[test]
fn every_declared_key_is_one_a_host_can_index() {
	for marker in MARKERS {
		for attribute in marker.carries.iter().flat_map(|group| group.iter()) {
			assert!(
				!attribute.key.is_empty() &&
					attribute.key.chars().all(|character| {
						character.is_ascii_lowercase() ||
							character.is_ascii_digit() ||
							character == '_' || character == '.'
					}),
				"{} declares {:?}, which is not a key a host can index",
				marker.target,
				attribute.key
			);
		}
	}
}

/// The kind is half the declaration: a key let through under another one would
/// admit a runtime string where the table promised a chosen name.
#[test]
fn a_key_declared_under_one_kind_is_not_declared_under_another() {
	assert!(CHAIN_CALL_FAILED.declares("method", AttributeKind::Label));
	assert!(!CHAIN_CALL_FAILED.declares("method", AttributeKind::Text));
	assert!(!CHAIN_CALL_FAILED.declares("method", AttributeKind::Count));
	assert!(!CHAIN_CALL_FAILED.declares("invented", AttributeKind::Label));
}

/// A shared group is reachable through the entries that name it, so a label
/// added to the envelope reaches every fact without being repeated.
#[test]
fn a_marker_carries_the_group_it_names() {
	assert!(FUNDING_ENDED_UNEXPECTEDLY.declares("outcome", AttributeKind::Label));
	assert!(FUNDING_ENDED_UNEXPECTEDLY.declares("funding.ref", AttributeKind::Text));
	assert!(FUNDING_ENDED_UNEXPECTEDLY.declares("age_ms", AttributeKind::Count));
	assert!(!CHAIN_CALL_FAILED.declares("funding.ref", AttributeKind::Text));
}

/// Whether `name` is the constant of `marker`, matched on the target's own
/// spelling so the test needs no second list to drift from.
fn exported_constant(marker: &Marker, name: &str) -> bool {
	marker.target.trim_start_matches("truapi.").replace('.', "_").to_uppercase() == name
}

/// Every `.rs` file in this crate, with its path, tests excluded.
fn crate_sources() -> Vec<(String, String)> {
	fn walk(at: &std::path::Path, into: &mut Vec<(String, String)>) {
		let Ok(entries) = std::fs::read_dir(at) else { return };
		for entry in entries.flatten() {
			let path = entry.path();
			if path.is_dir() {
				walk(&path, into);
				continue;
			}
			if !path.extension().is_some_and(|extension| extension == "rs") ||
				path.ends_with("tests.rs")
			{
				continue;
			}
			if let Ok(source) = std::fs::read_to_string(&path) {
				into.push((path.display().to_string(), source));
			}
		}
	}
	let mut sources = Vec::new();
	walk(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut sources);
	assert!(!sources.is_empty(), "no sources found to read");
	sources
}
