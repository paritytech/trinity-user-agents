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
