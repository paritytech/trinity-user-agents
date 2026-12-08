//! Public profile reads, and publication of the active identity's avatar through the
//! TrUAPI calls its Humanity product makes.

mod chain;

use std::{fs, io::Cursor, path::Path, sync::Arc};

use anyhow::{Context, Result, anyhow, ensure};
use async_trait::async_trait;
use futures::TryStreamExt;
use image::ImageReader;
use sha2::{Digest, Sha256};
use truapi::{
	HostRuntime, ImageFormat, ProfileAvatar, ProfileRecord, PublicProfile,
	PublicProfileResolutionOptions, SigningHost, check_image, preimage_key,
	latest::{HostProfilePresentError, HostProfilePresentRequest},
	platform::{ProductContext, ProfilePlatform},
};

use crate::network::Stack;
use crate::transcript::Transcript;

/// Reads understood profile metadata from dotNS without provisioning an identity.
///
/// Forces a dotNS lookup and reports invalid usernames and lookup failures.
pub async fn read(runtime: &HostRuntime<SigningHost>, username: &str) -> Result<String> {
	let profile = runtime
		.observe_public_profile(
			username,
			PublicProfileResolutionOptions { force_fresh: true, skip_stale: false },
		)
		.try_fold(None, |_, profile| async { Ok(Some(profile)) })
		.await?
		.context("profile resolution completed without a profile")?;
	Ok(format_profile(username, &profile))
}

/// Publishes a local avatar for the identity that owns `username`.
///
/// Rejects images the core would not load before any chain access. The allowance and the
/// upload go through the `peopl.<tld>` product's TrUAPI calls, with their usual
/// confirmations. Ownership, upload and publication failures return errors.
pub async fn upload(
	runtime: &HostRuntime<SigningHost>,
	network: &Stack,
	username: &str,
	path: &Path,
) -> Result<String> {
	let path = path.to_owned();
	let image = tokio::task::spawn_blocking(move || read_image(&path))
		.await
		.context("join profile image reader")??;
	let mut profile = chain::ChainProfile::connect(runtime, network, username).await?;
	let record = publish_avatar(&mut profile.backend(), image).await?;
	let published = PublicProfile { avatar: record.avatar() };
	Ok(format!("Profile published\n{}", format_profile(username, &published)))
}

fn format_profile(username: &str, profile: &PublicProfile) -> String {
	match &profile.avatar {
		Some(avatar) => format!("{username}\nAvatar: {} ({:?})", avatar.cid, avatar.format),
		None => format!("{username}\nNo avatar"),
	}
}

fn read_image(path: &Path) -> Result<(ImageFormat, Vec<u8>)> {
	let bytes = fs::read(path).with_context(|| format!("read avatar {}", path.display()))?;
	let format =
		check_image(&bytes, None).map_err(|rejection| anyhow!("image rejected: {rejection}"))?;
	ImageReader::new(Cursor::new(&bytes))
		.with_guessed_format()
		.context("avatar is not a supported image")?
		.decode()
		.context("avatar image cannot be decoded")?;
	Ok((format, bytes))
}

#[async_trait]
trait ProfileBackend: Send {
	type Prepared: Send;

	async fn read(&mut self) -> Result<Option<String>>;
	async fn prepare(&mut self, text: &str) -> Result<Self::Prepared>;
	async fn upload(&mut self, bytes: Vec<u8>) -> Result<[u8; 32]>;
	async fn publish(&mut self, prepared: Self::Prepared) -> Result<()>;
}

async fn publish_avatar(
	backend: &mut impl ProfileBackend,
	(format, bytes): (ImageFormat, Vec<u8>),
) -> Result<ProfileRecord> {
	let original = backend.read().await?;
	let mut record = match original.as_deref() {
		Some(text) => ProfileRecord::from_text(text)
			.context("existing profile record is malformed; refusing to overwrite it")?,
		None => ProfileRecord::default(),
	};
	let key = preimage_key(&bytes);
	record.set_avatar(ProfileAvatar { cid: key.into(), format });
	let text = record.to_text().context("profile record is too large for readers to decode")?;
	let prepared = backend.prepare(&text).await?;
	ensure!(backend.upload(bytes).await? == key, "uploaded avatar key does not match its bytes");
	ensure!(
		backend.read().await? == original,
		"profile changed during the upload; retry to preserve the new record"
	);
	backend.publish(prepared).await?;
	ensure!(
		backend.read().await?.as_deref() == Some(text.as_str()),
		"published profile does not match the submitted record"
	);
	Ok(record)
}

/// Records the CLI's host-owned presentations without writing bearer references.
pub(crate) struct CliProfileHost(Transcript);

impl CliProfileHost {
	pub(crate) fn from_env() -> Arc<Self> {
		Arc::new(Self(Transcript::from_env("TRUAPI_PROFILE_LOG", "profile")))
	}
}

#[async_trait]
impl ProfilePlatform for CliProfileHost {
	async fn present_profile(
		&self,
		product: &ProductContext,
		request: HostProfilePresentRequest,
	) -> Result<(), HostProfilePresentError> {
		let digest = hex::encode(Sha256::digest(request.reference.as_bytes()));
		// A reference format registered by the host may be logged; an arbitrary
		// prefix belongs to the bearer reference and must not be exposed.
		let kind = if request.reference.starts_with("seity-contacts:") {
			"seity-contacts"
		} else {
			"opaque"
		};
		tracing::info!(product = %product.product_id, %digest, "profile presented");
		self.0.record(serde_json::json!({
			"event": "present",
			"product": product.product_id,
			"kind": kind,
			"sha256": digest,
		}));
		Ok(())
	}
}

#[cfg(test)]
mod tests;
