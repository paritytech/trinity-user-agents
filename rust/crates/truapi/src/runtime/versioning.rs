//! Capture a request's wire version once for all replies to it.

use core::future::Future;

use futures::StreamExt;

use crate::{
	CallError, Subscription,
	versioned::{FromLatest, IntoLatest, Versioned},
};

/// A request in the terms its handler reads, paired with the version its
/// caller understands.
#[derive(Debug, PartialEq, Eq)]
pub struct VersionedRequest<Request> {
	request: Request,
	version: u8,
}

/// Capture the caller's version before normalizing its request.
pub fn version<Request: IntoLatest>(request: Request) -> VersionedRequest<Request::Latest> {
	VersionedRequest { version: request.version(), request: request.into_latest() }
}

/// Capture the caller's version and convert its request into `Upgraded`.
///
/// Handlers use [`version`]. This is the exception for a method whose older
/// version carries a field that the latest payload has no form for and that
/// the handler must still screen, as the icon text of a v0.1 `create_room`:
/// upgrading first would drop it. `Upgraded` keeps each version's fields, and
/// its `From` impl is the only place that matches the envelope. The conversion
/// only moves fields: screening that can fail runs inside
/// [`VersionedRequest::exec`], so its error reaches the caller in the caller's
/// version.
pub fn version_into<Request: Versioned, Upgraded: From<Request>>(
	request: Request,
) -> VersionedRequest<Upgraded> {
	VersionedRequest { version: request.version(), request: request.into() }
}

impl<Request> VersionedRequest<Request> {
	/// Borrow the normalized request while retaining its reply version.
	pub fn request(&self) -> &Request {
		&self.request
	}

	/// Keep the caller's version while preparing the request for its handler.
	pub fn map<Mapped>(self, prepare: impl FnOnce(Request) -> Mapped) -> VersionedRequest<Mapped> {
		VersionedRequest { request: prepare(self.request), version: self.version }
	}

	/// Prepare one of several replies sent separately during a request.
	pub fn reply<Output: VersionedOutput>(&self, value: Output::Latest) -> Output {
		Output::from_latest(value, self.version)
	}

	/// Convert every handler outcome, including early exits, to the caller's version.
	pub async fn exec<Output: VersionedOutput, Fut: Future<Output = Output::Latest>>(
		self,
		handler: impl FnOnce(Request) -> Fut,
	) -> Output {
		Output::from_latest(handler(self.request).await, self.version)
	}
}

/// A result prepared in the caller's version.
pub trait VersionedOutput {
	/// The handler's output before encoding for the caller.
	type Latest;

	/// Convert the output to the requested version.
	fn from_latest(latest: Self::Latest, version: u8) -> Self;
}

impl<Response: FromLatest, Error: FromLatest> VersionedOutput
	for Result<Response, CallError<Error>>
{
	type Latest = Result<Response::Latest, CallError<Error::Latest>>;

	fn from_latest(latest: Self::Latest, version: u8) -> Self {
		latest
			.map(|response| Response::from_latest(response, version))
			.map_err(|error| error.map_domain(|domain| Error::from_latest(domain, version)))
	}
}

/// An item no variant of the caller's version carries is left out of the
/// stream, since that caller could not decode it.
impl<Item, Error> VersionedOutput for Subscription<Item, CallError<Error>>
where
	Item: FromLatest + Send + 'static,
	Error: FromLatest + Send + 'static,
	Item::Latest: 'static,
	Error::Latest: 'static,
{
	type Latest = Subscription<Item::Latest, CallError<Error::Latest>>;

	fn from_latest(latest: Self::Latest, version: u8) -> Self {
		Self::new(latest.filter_map(move |result| {
			core::future::ready(match result {
				Ok(item) => {
					let item = Item::try_from_latest(item, version);
					if item.is_none() {
						tracing::warn!(
							item = %core::any::type_name::<Item>(),
							"dropping a subscription item no v{version} variant carries"
						);
					}
					item.map(Ok)
				},
				Err(error) => {
					Some(Err(error.map_domain(|domain| Error::from_latest(domain, version))))
				},
			})
		}))
	}
}

#[cfg(test)]
mod tests;
