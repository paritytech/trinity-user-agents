//! What the CLI does for the stack the core runs: fetch its descriptor and
//! report what changes.

use std::time::Duration;

use trinity_stack::{Descriptor, Pointer};
use truapi::{
	latest::GenericError,
	platform::{
		StackFetchRequest, StackFetchResponse, StackHost, StackRefreshOutcome, StackStatus,
	},
};

use super::stack::{LightSpecs, Routes, routes, unrunnable};
use crate::stack_descriptor::{ROLE_NAMES, fetch_if_changed};

/// The CLI's [`StackHost`] for one stack.
#[derive(Clone)]
pub struct CliStackHost {
	pointer: Pointer,
	/// Whether a copy must name a light spec for each chain the light client
	/// runs.
	light_specs: LightSpecs,
	/// How long a fetch waits for the server.
	timeout: Duration,
	/// The chains and services the command started on, when this host keeps
	/// its stack current. A newer copy that no longer lists the RPC URL picked
	/// for a chain, or moves a service, is reported.
	started_on: Option<Routes>,
}

impl CliStackHost {
	/// The host of `pointer`'s stack, whose copies need light specs as
	/// `light_specs` says, and whose fetches wait at most `timeout` for the
	/// server.
	pub fn new(pointer: Pointer, light_specs: LightSpecs, timeout: Duration) -> Self {
		Self { pointer, light_specs, timeout, started_on: None }
	}

	/// This host, keeping current a stack the command started on `routes`.
	pub fn started_on(self, routes: Routes) -> Self {
		Self { started_on: Some(routes), ..self }
	}

	/// Warns when the last fetch brought a copy the core refused, such as one
	/// on another TLD. The CLI calls it after each fetch it waits on.
	pub fn warn_if_refused(&self, status: &StackStatus) {
		if let Some(StackRefreshOutcome::Refused { reason }) = &status.last_refresh {
			let url = self.pointer.url();
			tracing::warn!(
				"the descriptor at {url} is refused, so the CLI keeps its copy: {reason}"
			);
		}
	}

	/// Whether `descriptor`, the copy the core runs now, no longer lists the
	/// RPC URL a chain started on, or moves the identity backend or
	/// `dotns.popController` from the ones the command started on.
	fn moves_routes(&self, descriptor: &str) -> bool {
		let Some(started_on) = &self.started_on else { return false };
		let Ok(descriptor) = serde_json::from_str::<Descriptor>(descriptor) else { return false };
		let Ok(now) = routes(&descriptor) else { return false };
		let drops_an_endpoint =
			ROLE_NAMES.iter().zip(started_on.chains.iter()).any(|(role, started)| {
				descriptor.chain(role).is_some_and(|chain| !chain.rpc.contains(&started.ws))
			});
		drops_an_endpoint ||
			now.identity_backend != started_on.identity_backend ||
			now.pop_controller != started_on.pop_controller
	}
}

#[async_trait::async_trait]
impl StackHost for CliStackHost {
	/// Refuses a copy the CLI cannot run as a failed fetch, so the core keeps
	/// the one it holds. A copy that does not open under the pointer is passed
	/// on for the core to refuse with its own reason.
	async fn fetch_stack_descriptor(
		&self,
		request: StackFetchRequest,
	) -> Result<StackFetchResponse, GenericError> {
		let StackFetchRequest { url, if_none_match, max_bytes } = request;
		let max_bytes = usize::try_from(max_bytes).unwrap_or(usize::MAX);
		let fetched = fetch_if_changed(&url, self.timeout, if_none_match.as_deref(), max_bytes)
			.await
			.map_err(|error| GenericError::from(format!("{url}: {error}")))?;
		let (bytes, etag) = match fetched {
			StackFetchResponse::Document { bytes, etag } => (bytes, etag),
			StackFetchResponse::NotModified => return Ok(StackFetchResponse::NotModified),
		};
		if let Ok(opened) = trinity_stack::open(&bytes, &self.pointer) &&
			let Some(reason) = unrunnable(&opened.descriptor, self.light_specs)
		{
			let refused = format!("{url} is a copy the CLI cannot run: {reason}");
			tracing::warn!("{refused}; the CLI keeps the copy it holds");
			return Err(refused.into());
		}
		Ok(StackFetchResponse::Document { bytes, etag })
	}

	fn stack_changed(&self, status: StackStatus) {
		let url = self.pointer.url();
		if status.restart_required {
			tracing::warn!(
				"a newer descriptor of the stack at {url} changes its chains; restart truapi-host \
				 to run on it"
			);
		} else if self.moves_routes(&status.descriptor) {
			tracing::warn!(
				"a newer descriptor of the stack at {url} no longer lists the RPC URL this run \
				 picked for a chain, or moves the dub service or dotns.popController; restart \
				 truapi-host to run on it"
			);
		}
		if status.expired {
			tracing::warn!("the stack at {url} is past expiresAt; it has shut down");
		}
		self.warn_if_refused(&status);
	}
}

#[cfg(test)]
mod tests;
