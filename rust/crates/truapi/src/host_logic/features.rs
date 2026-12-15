//! Feature-detection delegation.
//!
//! `feature_supported` is a platform syscall: each host owns the set of chains
//! it can service. This module forwards it to [`crate::platform::Features`],
//! except for the materials question, which the core answers itself, and the
//! touch question, which the platform answers only while the core resolves
//! touch.
//! `get_chain_info` is answered by the core from its [`crate::platform::Stack`]
//! instead.

use crate::platform::Features;
use truapi::latest::{GenericError, HostFeatureSupportedRequest, HostFeatureSupportedResponse};

/// Forward a feature-support query to the platform implementation, except
/// the materials question, which `draws_materials` answers from the core,
/// and the touch question, which is a no while `touch_enabled` is false.
pub async fn feature_supported<P: Features + ?Sized>(
	platform: &P,
	draws_materials: impl FnOnce(u32, &[String]) -> bool,
	touch_enabled: bool,
	request: HostFeatureSupportedRequest,
) -> Result<HostFeatureSupportedResponse, GenericError> {
	match request {
		HostFeatureSupportedRequest::Materials { format_version, features } => {
			Ok(HostFeatureSupportedResponse {
				supported: draws_materials(format_version, &features),
			})
		},
		HostFeatureSupportedRequest::RendererTouch if !touch_enabled => {
			Ok(HostFeatureSupportedResponse { supported: false })
		},
		request => platform.feature_supported(request).await,
	}
}

#[cfg(test)]
mod tests;
