//! Remote storage host for the CLI: provider requests go out over HTTP, and a
//! plan is approved like any other confirmation, automatically or at a
//! prompt.

use std::{sync::Arc, time::Duration};

use truapi::{
	latest::GenericError,
	platform::{
		RemoteStorageHost, RemoteStoragePlanReview, StorageProviderMethod, StorageProviderRequest,
		StorageProviderResponse,
	},
};

use crate::platform::CliPlatform;

/// How long one provider request may take, uploads of a 256 KiB chunk
/// included.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(60);

/// The CLI's [`RemoteStorageHost`].
pub struct CliRemoteStorageHost {
	client: reqwest::Client,
	platform: Arc<CliPlatform>,
}

impl CliRemoteStorageHost {
	/// A host that asks the user through `platform`'s approval policy.
	pub fn new(platform: Arc<CliPlatform>) -> anyhow::Result<Self> {
		let client = reqwest::Client::builder()
			.timeout(REQUEST_TIMEOUT)
			.redirect(reqwest::redirect::Policy::none())
			.build()?;
		Ok(Self { client, platform })
	}
}

#[async_trait::async_trait]
impl RemoteStorageHost for CliRemoteStorageHost {
	async fn request(
		&self,
		request: StorageProviderRequest,
	) -> Result<StorageProviderResponse, GenericError> {
		let StorageProviderRequest { method, url, headers, body } = request;
		let method = match method {
			StorageProviderMethod::Get => reqwest::Method::GET,
			StorageProviderMethod::Put => reqwest::Method::PUT,
			StorageProviderMethod::Post => reqwest::Method::POST,
		};
		let mut builder = self.client.request(method, url);
		for (name, value) in headers {
			builder = builder.header(name, value);
		}
		if !body.is_empty() {
			builder = builder.body(body);
		}
		let failed = |error: reqwest::Error| GenericError { reason: error.to_string() };
		let response = builder.send().await.map_err(failed)?;
		let status = response.status().as_u16();
		let body = response.bytes().await.map_err(failed)?.to_vec();
		Ok(StorageProviderResponse { status, body })
	}

	async fn confirm_plan(&self, review: RemoteStoragePlanReview) -> Result<bool, GenericError> {
		let RemoteStoragePlanReview { product, bytes, funded_until, price } = review;
		let detail = format!(
			"Product {} asked for {bytes} bytes of remote storage, funded until {funded_until} \
			 (Unix seconds), for {price}.",
			product.product_id,
		);
		Ok(self.platform.decide("pay for remote storage", detail).await)
	}
}
