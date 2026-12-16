//! Reading Trinity stack descriptors: where a stack value points, fetching and
//! loading its descriptor, and the roles a stack-derived network serves.

use std::{
	fs,
	time::{Duration, SystemTime, UNIX_EPOCH},
};

use anyhow::{Context, Result, anyhow, bail};
use reqwest::Url;
use trinity_stack::{Chain, Descriptor, Fetched, Pointer, accept};
use truapi::platform::{Pinned, ReservedValuesPolicy, Stack, StackError, StackFetchResponse};

/// A local file has no URL of its own; the pointer only carries the key to check. Every local
/// file is read under it, so its `stack_id` does not tell one file's stack from another's.
const LOCAL_FILE_URL: &str = "https://local-file.invalid/";
pub const FETCH_TIMEOUT: Duration = Duration::from_secs(10);
/// The largest body `fetch` reads. A descriptor is a few kilobytes, and the
/// largest light spec, a relay's with its checkpoint, is under 300 KiB.
pub const MAX_FETCH_BYTES: usize = 1024 * 1024;

pub fn refused(error: trinity_stack::Error) -> anyhow::Error {
	anyhow!("refused ({}): {error}", error.code())
}

/// A link (any URL with a `url` parameter) or a descriptor URL as a pointer, with `key` filling in
/// a link that has none. `None` for a path, which never parses as an absolute URL.
pub fn pointer_of(stack: &str, key: Option<&str>) -> Result<Option<Pointer>> {
	let Ok(parsed) = Url::parse(stack) else { return Ok(None) };
	if !parsed.query_pairs().any(|(name, _)| name == "url") {
		return Ok(Some(Pointer::new(stack, key).map_err(refused)?));
	}
	let linked = Pointer::from_link(stack).map_err(refused)?;
	let Some(given) = key else { return Ok(Some(linked)) };
	let keyed = Pointer::new(linked.url().as_str(), Some(given)).map_err(refused)?;
	if linked.key().is_some_and(|own| Some(own) != keyed.key()) {
		bail!("--key contradicts the key the link carries");
	}
	Ok(Some(keyed))
}

/// The pointer a stack value carries and the bytes it serves: a link or a URL, fetched, or a local
/// file, read under a pointer with no URL of its own and `key`. Fails when it is unreachable.
pub async fn read_stack(stack: &str, key: Option<&str>) -> Result<(Pointer, Vec<u8>)> {
	match pointer_of(stack, key)? {
		Some(pointer) => {
			let bytes = fetch(pointer.url().as_str(), FETCH_TIMEOUT)
				.await
				.map_err(|cause| anyhow!("{stack} is unreachable: {cause}"))?;
			Ok((pointer, bytes))
		},
		None => Ok((
			Pointer::new(LOCAL_FILE_URL, key).map_err(refused)?,
			fs::read(stack).with_context(|| format!("cannot read {stack}"))?,
		)),
	}
}

/// The descriptor in the local file at `path`, signed or not, with no key checked. Fails when it
/// cannot be read, breaks a rule or is past `expiresAt`; warns when it is past `validUntil`.
pub async fn read_local_descriptor(path: &str) -> Result<Descriptor> {
	let (pointer, bytes) = read_stack(path, None).await?;
	let accepted = accept(&pointer, None, Fetched::Document(&bytes), unix_now() as i64)
		.map_err(|error| anyhow!("stack {path} is {}", refused(error)))?;
	if accepted.expired {
		bail!("stack {path} is past expiresAt");
	}
	if accepted.stale {
		tracing::warn!("stack {path} is past validUntil; its operator should republish");
	}
	Ok(accepted.stack.descriptor)
}

/// The id of the stack in the local file at `path`: `file:` and its canonical path, so a file that
/// moves becomes another stack.
///
/// Refuses a path that is not a regular file, such as a pipe, since one path can carry any
/// descriptor.
pub fn local_file_id(path: &str) -> Result<String> {
	let metadata = fs::metadata(path).with_context(|| format!("cannot read {path}"))?;
	if !metadata.is_file() {
		bail!(
			"{path} is not a regular file, so it cannot name a stack; save the descriptor to a \
			 file and give its path"
		);
	}
	let canonical = fs::canonicalize(path).map_err(|error| {
		anyhow!(
			"cannot resolve the canonical path of {path}, which names the stack ({error}); save \
			 the descriptor to a file and give its path"
		)
	})?;
	Ok(format!("file:{}", canonical.display()))
}

/// Whether the core runs the stack `descriptor` names, under `stack_id`, only
/// when it is allowed reserved values, as it runs a stack that names
/// Polkadot's genesis hashes or the `dot` TLD.
pub fn needs_reserved_values(stack_id: &str, descriptor: &Descriptor) -> bool {
	let unreserved = ReservedValuesPolicy::default();
	let started = Stack::local(stack_id.to_owned(), descriptor, &unreserved);
	matches!(started, Err(StackError::ReservedTld { .. } | StackError::ReservedGenesis { .. }))
}

/// One value for each chain role a host routes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Roles<T> {
	pub people: T,
	pub asset_hub: T,
	pub bulletin: T,
}

/// Each role's `role` in a descriptor's `chains`.
pub const ROLE_NAMES: Roles<&str> =
	Roles { people: "People", asset_hub: "AssetHub", bulletin: "Bulletin" };

impl<T> Roles<T> {
	/// Each role's value through a fallible `transform`; fails with its first
	/// error.
	pub fn try_map<U, E>(
		self,
		mut transform: impl FnMut(T) -> Result<U, E>,
	) -> Result<Roles<U>, E> {
		Ok(Roles {
			people: transform(self.people)?,
			asset_hub: transform(self.asset_hub)?,
			bulletin: transform(self.bulletin)?,
		})
	}

	/// Each role's value, People first, then Asset Hub, then Bulletin.
	pub fn iter(&self) -> impl Iterator<Item = &T> {
		[&self.people, &self.asset_hub, &self.bulletin].into_iter()
	}
}

/// The chains of `descriptor` the light client runs: the relay, then People,
/// Asset Hub and Bulletin. One the descriptor does not have is left out.
pub fn light_client_chains(descriptor: &Descriptor) -> impl Iterator<Item = &Chain> {
	let roles = ROLE_NAMES.iter().filter_map(|role| descriptor.chain(role));
	descriptor.relay().into_iter().chain(roles)
}

/// Whether `stack` and `other` agree in every field the CLI or the core reads
/// apart from the light specs: `id`, which is the product namespace, the TLD,
/// `generation`, the `dub` service, `dotns.popController`, `contracts`, and the
/// genesis hash and full `rpc` list of People, Asset Hub and Bulletin. The full
/// lists are compared because the Polkadot fork check contacts every node the
/// reference lists for a chain. A light spec is left out because a relay's
/// rotates with every fresh checkpoint and the light client fetches the one
/// the descriptor names itself. So are the other fields the core pins for a
/// stack its build allows reserved values, such as `assets` and `coinage`,
/// which [`bundles_same`] compares.
pub fn reads_same(stack: &Descriptor, other: &Descriptor) -> bool {
	fn role_chain<'a>(descriptor: &'a Descriptor, role: &str) -> Option<([u8; 32], &'a [String])> {
		descriptor.chain(role).map(|chain| (chain.genesis(), chain.rpc.as_slice()))
	}
	stack.id == other.id &&
		stack.tld == other.tld &&
		stack.generation == other.generation &&
		stack.service("dub") == other.service("dub") &&
		stack.dotns_address("popController") == other.dotns_address("popController") &&
		stack.contracts == other.contracts &&
		ROLE_NAMES.iter().all(|role| role_chain(stack, role) == role_chain(other, role))
}

/// Whether a bundled copy of `stack` can stay in place of `other`: they
/// [read the same](reads_same), name the same `lightSpec.sha256` for the
/// relay, People, Asset Hub and Bulletin, whose specs the binary ships, and
/// agree in every field the core's [`Pinned`] pins for a stack its build
/// allows reserved values. Which builds allow that is up to each host, so
/// every stack is compared as if pinned: a build that bundles a copy older in
/// a pinned field would refuse every published copy that has the change.
pub fn bundles_same(stack: &Descriptor, other: &Descriptor) -> bool {
	fn light_specs(descriptor: &Descriptor) -> impl Iterator<Item = Option<&str>> {
		light_client_chains(descriptor)
			.map(|chain| chain.light_spec.as_ref().map(|spec| spec.sha256.as_str()))
	}
	reads_same(stack, other) &&
		light_specs(stack).eq(light_specs(other)) &&
		Pinned::new(stack).refuse_change(other, &ReservedValuesPolicy::ALLOWED).is_ok()
}

/// Why `fetched` cannot replace `stored`, the copy a stack already runs on:
/// a change to the TLD, which every account derives under, or to the `id`,
/// which the CLI names the network by. `None` when both stay.
pub fn describe_pin_change(stored: &Descriptor, fetched: &Descriptor) -> Option<String> {
	if fetched.tld != stored.tld {
		Some(format!(
			"changes the tld from {} to {}, which changes every account derived under it",
			stored.tld, fetched.tld
		))
	} else if fetched.id != stored.id {
		Some(format!(
			"changes the id from {} to {}, which the CLI names the network by",
			stored.id, fetched.id
		))
	} else {
		None
	}
}

/// Why a descriptor URL served no descriptor.
#[derive(derive_more::Display)]
pub enum FetchError {
	/// No answer, an error status or a redirect.
	#[display("{_0}")]
	Failed(String),
	/// The body is larger than the fetch reads.
	#[display("larger than {_0} bytes")]
	TooLarge(usize),
}

/// The bytes a descriptor or light spec URL serves, or why it is unreachable. Redirects are
/// refused: the URL rules hold for the URL the pointer names, and a redirect could lead to plain
/// http.
pub async fn fetch(url: &str, timeout: Duration) -> Result<Vec<u8>, FetchError> {
	match fetch_if_changed(url, timeout, None, MAX_FETCH_BYTES).await? {
		StackFetchResponse::Document { bytes, .. } => Ok(bytes),
		StackFetchResponse::NotModified => {
			unreachable!("a fetch without If-None-Match is never answered 304")
		},
	}
}

/// [`fetch`], sending `if_none_match` as `If-None-Match` when it is given and reading at most
/// `max_bytes`.
pub async fn fetch_if_changed(
	url: &str,
	timeout: Duration,
	if_none_match: Option<&str>,
	max_bytes: usize,
) -> Result<StackFetchResponse, FetchError> {
	let failed = |error: reqwest::Error| FetchError::Failed(error.to_string());
	let client = reqwest::Client::builder()
		.timeout(timeout)
		.redirect(reqwest::redirect::Policy::none())
		.build()
		.map_err(failed)?;
	let mut request = client.get(url);
	if let Some(etag) = if_none_match {
		request = request.header(reqwest::header::IF_NONE_MATCH, etag);
	}
	let response = request.send().await.map_err(|error| match error.is_timeout() {
		true => FetchError::Failed(format!("no answer within {}s", timeout.as_secs())),
		false => failed(error),
	})?;
	let status = response.status();
	if status == reqwest::StatusCode::NOT_MODIFIED && if_none_match.is_some() {
		return Ok(StackFetchResponse::NotModified);
	}
	if status.is_redirection() {
		let location = response.headers().get(reqwest::header::LOCATION);
		let location = location.and_then(|value| value.to_str().ok()).unwrap_or("nowhere");
		return Err(FetchError::Failed(format!(
			"HTTP {status} to {location}; redirects are not followed"
		)));
	}
	if !status.is_success() {
		return Err(FetchError::Failed(format!("HTTP {status}")));
	}
	if response.content_length().is_some_and(|length| length > max_bytes as u64) {
		return Err(FetchError::TooLarge(max_bytes));
	}
	let etag = response.headers().get(reqwest::header::ETAG);
	let etag = etag.and_then(|value| value.to_str().ok()).map(str::to_owned);
	let mut response = response;
	let mut bytes = Vec::new();
	while let Some(chunk) = response.chunk().await.map_err(failed)? {
		bytes.extend_from_slice(&chunk);
		if bytes.len() > max_bytes {
			return Err(FetchError::TooLarge(max_bytes));
		}
	}
	Ok(StackFetchResponse::Document { bytes, etag })
}

/// Seconds since the Unix epoch, or 0 when the clock is before it.
pub fn unix_now() -> u64 {
	SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| since.as_secs())
}

#[cfg(test)]
mod tests;
