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
