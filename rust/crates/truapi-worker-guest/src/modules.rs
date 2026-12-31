//! Module names confined to the worker's folder, and loading them through the host.
//!
//! A module name is a path relative to the worker's folder, such as `lib/util.js`.
//! Relative specifiers resolve against the importing module. Root-relative ones, such as
//! `/lib/util.js`, resolve against the folder. The resolver refuses a bare specifier,
//! because a worker bundles its dependencies, and any name that leaves the folder.

use std::rc::Rc;

use rquickjs::{
	Ctx, Module,
	loader::{ImportAttributes, Loader, Resolver},
	module::Declared,
};

use truapi_worker_abi::GuestHost;

/// The module name `specifier` means when imported from `base`, or `None` when it is bare
/// or leaves the worker's folder.
pub fn resolve_name(base: &str, specifier: &str) -> Option<String> {
	let joined = if let Some(from_root) = specifier.strip_prefix('/') {
		from_root.to_string()
	} else if specifier.starts_with("./") || specifier.starts_with("../") {
		match base.rsplit_once('/') {
			Some((directory, _)) => format!("{directory}/{specifier}"),
			None => specifier.to_string(),
		}
	} else {
		return None;
	};

	let mut parts: Vec<&str> = Vec::new();
	for part in joined.split('/') {
		match part {
			"" | "." => {},
			".." => {
				parts.pop()?;
			},
			part => parts.push(part),
		}
	}
	(!parts.is_empty()).then(|| parts.join("/"))
}

/// Resolves specifiers to module names.
pub struct ModuleResolver;

impl Resolver for ModuleResolver {
	fn resolve<'js>(
		&mut self,
		_ctx: &Ctx<'js>,
		base: &str,
		name: &str,
		_attributes: Option<ImportAttributes<'js>>,
	) -> rquickjs::Result<String> {
		resolve_name(base, name).ok_or_else(|| {
			rquickjs::Error::new_resolving_message(
				base,
				name,
				"only relative or root-relative imports inside the worker's folder are allowed",
			)
		})
	}
}

/// Loads module sources from the host.
pub struct HostLoader<H> {
	host: Rc<H>,
}

impl<H> HostLoader<H> {
	/// A loader that asks `host` for each module.
	pub fn new(host: Rc<H>) -> Self {
		Self { host }
	}
}

impl<H: GuestHost> Loader for HostLoader<H> {
	fn load<'js>(
		&mut self,
		ctx: &Ctx<'js>,
		name: &str,
		_attributes: Option<ImportAttributes<'js>>,
	) -> rquickjs::Result<Module<'js, Declared>> {
		let source = self.host.load_module(name).ok_or_else(|| {
			rquickjs::Error::new_loading_message(name, "the worker's folder does not provide it")
		})?;
		Module::declare(ctx.clone(), name, source)
	}
}

#[cfg(test)]
mod tests;
