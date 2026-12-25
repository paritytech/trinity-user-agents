//! Where a stack's dotNS names open on the web: its `web-gateway`.

use crate::{
	Descriptor, Error,
	format::{self, Schemes},
};
use url::{Host, Url};

impl Descriptor {
	/// The stack's most preferred `web-gateway`: the first URL its service lists.
	///
	/// `None` when the stack names none. Fails with [`Error::InvalidUrl`] only on a descriptor
	/// that skipped [`Descriptor::from_json`].
	pub fn web_gateway(&self) -> Result<Option<WebGateway>, Error> {
		let Some(gateway) = self.service("web-gateway").and_then(|service| service.urls.first())
		else {
			return Ok(None);
		};
		let url = format::url(gateway, Schemes::Gateway)?;
		Ok(Some(WebGateway { url, tld: self.tld.clone() }))
	}

	/// The URL a dotNS name opens at on the stack's [`web_gateway`](Self::web_gateway).
	///
	/// `None` when the stack names no gateway. Fails with [`Error::InvalidName`] on a name
	/// [`WebGateway::url`] refuses, whether or not the stack names a gateway.
	pub fn web_url(&self, name: &str) -> Result<Option<String>, Error> {
		bare_name(name, &self.tld)?;
		self.web_gateway()?.map(|gateway| gateway.url(name)).transpose()
	}
}

/// A stack's most preferred `web-gateway` URL, which its dotNS names open under.
///
/// [`Descriptor::web_gateway`] gives it.
#[derive(Clone, Debug)]
pub struct WebGateway {
	url: Url,
	tld: String,
}

/// A URL on a [`WebGateway`], read back by [`WebGateway::page`].
#[derive(Debug, PartialEq)]
pub struct WebPage {
	/// The dotNS name the URL opens, ending in the stack's TLD: `app.dim2.dot` for
	/// `https://dot.li/app.dim2` on a stack whose TLD is `dot`.
	pub name: String,
	/// The page within it, with its leading slash, query and fragment. The gateway's own query
	/// pairs are taken out.
	pub path: String,
}

impl WebGateway {
	/// The gateway's host: `dot.li` for `https://dot.li/`.
	///
	/// A name of one label goes in front of it.
	pub fn host(&self) -> &str {
		self.url
			.host_str()
			.expect("a web-gateway URL names a host, which validation checks")
	}

	/// The URL a dotNS name opens at.
	///
	/// The name is one label, or several ending in the stack's `tld`, and a URL host takes each
	/// label; fails with [`Error::InvalidName`] otherwise. So `my-app.dot` on a `testnet` stack is
	/// refused rather than opened as a subname under `dot`, and so is `xn--a`, which no host
	/// takes. A one-label name goes in front of the gateway's host,
	/// the only level its wildcard certificate covers, and a longer one after its path.
	///
	/// Gateways open the link of a name under a second-level `dot`, such as `app.dot.testnet`, as
	/// `app.testnet`, and [`Self::page`] reads it so too.
	pub fn url(&self, name: &str) -> Result<String, Error> {
		let bare = bare_name(name, &self.tld)?;
		let mut url = self.url.clone();
		if bare.contains('.') {
			url.path_segments_mut()
				.map_err(|()| Error::InvalidUrl(self.url.to_string()))?
				.pop_if_empty()
				.push(bare);
		} else {
			let host = format!("{bare}.{}", self.host());
			url.set_host(Some(&host)).map_err(|_| Error::InvalidName(name.to_owned()))?;
		}
		Ok(url.into())
	}

	/// The name `link` opens and the page within it, when `link` is a URL [`Self::url`] gives.
	///
	/// Either form counts: one label in front of the gateway's host, or several in the first path
	/// segment after the gateway's path. Gateways read that segment in any case and drop a `.dot`
	/// at its end whatever the stack's TLD is, and no other TLD, so `https://paseo.li/Browse.dot`
	/// opens `browse.paseo`. `None` for any other URL, including one whose first segment is one
	/// label, such as `https://dot.li/pay`, which hosts keep for themselves.
	///
	/// The link must carry every pair of the gateway's query, which picks the stack the gateway
	/// serves, so a link for another stack on the same gateway is refused. An `http` link to an
	/// `https` gateway is read too, since that is how a link typed without a scheme comes back.
	pub fn page(&self, link: &Url) -> Option<WebPage> {
		let same_scheme = link.scheme() == self.url.scheme() ||
			(link.scheme() == "http" && self.url.scheme() == "https");
		let same_gateway = same_scheme &&
			link.port() == self.url.port() &&
			link.username().is_empty() &&
			link.password().is_none();
		if !same_gateway {
			return None;
		}
		let after_gateway = link.path().strip_prefix(self.url.path())?;
		let (bare, page) = if link.host_str()? == self.host() {
			let (segment, page) = after_gateway.split_once('/').unwrap_or((after_gateway, ""));
			let segment = segment.to_ascii_lowercase();
			let bare = without_tld(&segment, "dot").unwrap_or(&segment);
			(segment.contains('.').then(|| bare.to_owned())?, page)
		} else {
			let label = link.host_str()?.strip_suffix(self.host())?.strip_suffix('.')?;
			(is_name_label(label).then(|| label.to_owned())?, after_gateway)
		};
		if !bare.split('.').all(is_name_label) {
			return None;
		}
		let query_pairs = |url: &Url| -> Vec<String> {
			let query = url.query().unwrap_or_default();
			query.split('&').filter(|pair| !pair.is_empty()).map(str::to_owned).collect()
		};
		let gateway_pairs = query_pairs(&self.url);
		let link_pairs = query_pairs(link);
		if !gateway_pairs.iter().all(|pair| link_pairs.contains(pair)) {
			return None;
		}
		let page_pairs: Vec<String> =
			link_pairs.into_iter().filter(|pair| !gateway_pairs.contains(pair)).collect();
		let query = if page_pairs.is_empty() {
			String::new()
		} else {
			format!("?{}", page_pairs.join("&"))
		};
		let fragment = link.fragment().map(|fragment| format!("#{fragment}")).unwrap_or_default();
		Some(WebPage {
			name: format!("{bare}.{}", self.tld),
			path: format!("/{page}{query}{fragment}"),
		})
	}
}

/// `name` without the stack's `tld`.
///
/// Fails with [`Error::InvalidName`] unless `name` is one label or several ending in `tld`, each
/// one [`is_name_label`].
fn bare_name<'name>(name: &'name str, tld: &str) -> Result<&'name str, Error> {
	let bare = match without_tld(name, tld) {
		Some(rest) => rest,
		None if !name.contains('.') => name,
		None => return Err(Error::InvalidName(name.to_owned())),
	};
	if bare.split('.').all(is_name_label) {
		Ok(bare)
	} else {
		Err(Error::InvalidName(name.to_owned()))
	}
}

/// One label of a dotNS name that a URL host also takes. `xn--a` is a DNS label that no host
/// takes.
fn is_name_label(label: &str) -> bool {
	// A host of one all-digit label, such as `09`, would be read as an IPv4 address.
	format::is_label(label) && Host::parse(&format!("{label}.invalid")).is_ok()
}

fn without_tld<'name>(name: &'name str, tld: &str) -> Option<&'name str> {
	name.strip_suffix(tld)?.strip_suffix('.')
}

#[cfg(test)]
mod tests;
