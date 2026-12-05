use super::*;

struct AlwaysSupported;

#[async_trait::async_trait]
impl Features for AlwaysSupported {
	async fn feature_supported(
		&self,
		request: HostFeatureSupportedRequest,
	) -> Result<HostFeatureSupportedResponse, GenericError> {
		std::assert_matches!(request, HostFeatureSupportedRequest::Chain { .. });
		Ok(HostFeatureSupportedResponse { supported: true })
	}
}

struct AlwaysUnsupported;

#[async_trait::async_trait]
impl Features for AlwaysUnsupported {
	async fn feature_supported(
		&self,
		request: HostFeatureSupportedRequest,
	) -> Result<HostFeatureSupportedResponse, GenericError> {
		std::assert_matches!(request, HostFeatureSupportedRequest::Chain { .. });
		Ok(HostFeatureSupportedResponse { supported: false })
	}
}

fn req() -> HostFeatureSupportedRequest {
	HostFeatureSupportedRequest::Chain { genesis_hash: vec![0u8; 32] }
}

#[test]
fn delegates_supported_to_platform() {
	let resp =
		futures::executor::block_on(feature_supported(&AlwaysSupported, |_, _| false, false, req()))
			.unwrap();
	assert!(resp.supported);
}

#[test]
fn delegates_unsupported_to_platform() {
	let resp =
		futures::executor::block_on(feature_supported(&AlwaysUnsupported, |_, _| false, false, req()))
			.unwrap();
	assert!(!resp.supported);
}

/// The materials question is the core's to answer, from what it reads and
/// whether the host draws materials: the platform is not asked, whatever it
/// would say.
#[test]
fn the_core_answers_the_materials_question_not_the_platform() {
	let request = || HostFeatureSupportedRequest::Materials {
		format_version: 2,
		features: vec!["sl-pressure".to_string()],
	};
	let answer = |platform: &dyn Features, draws: bool| {
		let mut asked = None;
		let response = futures::executor::block_on(feature_supported(
			platform,
			|version, features: &[String]| {
				asked = Some((version, features.to_vec()));
				draws
			},
			!draws,
			request(),
		))
		.unwrap();
		(response.supported, asked)
	};

	let asked = Some((2, vec!["sl-pressure".to_string()]));
	assert_eq!(answer(&AlwaysSupported, false), (false, asked.clone()));
	assert_eq!(answer(&AlwaysUnsupported, true), (true, asked));
}

/// A product sends a `Touch` node only after a yes, so the answer is the
/// core's, from whether the host draws materials, whatever the platform says.
#[test]
fn the_core_answers_the_touch_question_not_the_platform() {
	let answer = |platform: &dyn Features, draws_touch: bool| {
		futures::executor::block_on(feature_supported(
			platform,
			|_, _| !draws_touch,
			draws_touch,
			HostFeatureSupportedRequest::RendererTouch,
		))
		.unwrap()
		.supported
	};

	assert_eq!(
		[answer(&AlwaysSupported, false), answer(&AlwaysUnsupported, true)],
		[false, true]
	);
}
