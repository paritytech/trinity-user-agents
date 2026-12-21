//! The bindings behind `URL` and `URLSearchParams`, which parse as the URL standard says.

use rquickjs::{Ctx, Exception, Function, Object};
use url::{Url, form_urlencoded, quirks};

/// Add the bindings `url.js` builds its classes from.
pub fn install<'js>(ctx: &Ctx<'js>, bindings: &Object<'js>) -> rquickjs::Result<()> {
	bindings.set("urlParse", Function::new(ctx.clone(), parse)?)?;
	bindings.set("urlSet", Function::new(ctx.clone(), set)?)?;
	bindings.set("formParse", Function::new(ctx.clone(), form_parse)?)?;
	bindings.set("formSerialize", Function::new(ctx.clone(), form_serialize)?)?;
	Ok(())
}

/// The parts of `input`, resolved against `base` when there is one. `None` when either is
/// not a URL.
fn parse<'js>(
	ctx: Ctx<'js>,
	input: String,
	base: Option<String>,
) -> rquickjs::Result<Option<Object<'js>>> {
	let base = match base.as_deref().map(Url::parse) {
		Some(Ok(base)) => Some(base),
		Some(Err(_)) => return Ok(None),
		None => None,
	};
	match Url::options().base_url(base.as_ref()).parse(&input) {
		Ok(url) => parts(ctx, &url).map(Some),
		Err(_) => Ok(None),
	}
}

/// The parts of `href` after assigning `value` to `part`. A value the part cannot take
/// leaves the URL as it was, which is what assigning to a `URL` property does.
fn set<'js>(
	ctx: Ctx<'js>,
	href: String,
	part: String,
	value: String,
) -> rquickjs::Result<Option<Object<'js>>> {
	let Ok(mut url) = Url::parse(&href) else {
		return Ok(None);
	};
	// The refusals are dropped because the URL is then unchanged.
	let _ = match part.as_str() {
		"protocol" => quirks::set_protocol(&mut url, &value),
		"username" => quirks::set_username(&mut url, &value),
		"password" => quirks::set_password(&mut url, &value),
		"host" => quirks::set_host(&mut url, &value),
		"hostname" => quirks::set_hostname(&mut url, &value),
		"port" => quirks::set_port(&mut url, &value),
		"pathname" => {
			quirks::set_pathname(&mut url, &value);
			Ok(())
		},
		"search" => {
			quirks::set_search(&mut url, &value);
			Ok(())
		},
		"hash" => {
			quirks::set_hash(&mut url, &value);
			Ok(())
		},
		_ => return Err(Exception::throw_type(&ctx, &format!("a URL has no part {part} to set"))),
	};
	parts(ctx, &url).map(Some)
}

fn parts<'js>(ctx: Ctx<'js>, url: &Url) -> rquickjs::Result<Object<'js>> {
	let parts = Object::new(ctx)?;
	parts.set("href", quirks::href(url))?;
	parts.set("origin", quirks::origin(url))?;
	parts.set("protocol", quirks::protocol(url))?;
	parts.set("username", quirks::username(url))?;
	parts.set("password", quirks::password(url))?;
	parts.set("host", quirks::host(url))?;
	parts.set("hostname", quirks::hostname(url))?;
	parts.set("port", quirks::port(url))?;
	parts.set("pathname", quirks::pathname(url))?;
	parts.set("search", quirks::search(url))?;
	parts.set("hash", quirks::hash(url))?;
	Ok(parts)
}

fn form_parse(query: String) -> Vec<Vec<String>> {
	form_urlencoded::parse(query.as_bytes())
		.map(|(name, value)| vec![name.into_owned(), value.into_owned()])
		.collect()
}

fn form_serialize(ctx: Ctx<'_>, pairs: Vec<Vec<String>>) -> rquickjs::Result<String> {
	let mut query = form_urlencoded::Serializer::new(String::new());
	for pair in &pairs {
		let [name, value] = pair.as_slice() else {
			return Err(Exception::throw_type(&ctx, "a query pair is a name and a value"));
		};
		query.append_pair(name, value);
	}
	Ok(query.finish())
}
