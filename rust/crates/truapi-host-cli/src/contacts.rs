//! Contacts host for the CLI.
//!
//! The list is read from `TRUAPI_CONTACTS` as `name=0x<32-byte account>`
//! entries separated by `;`. With nothing configured the host serves a small
//! development list, so the generated example and the battery have someone to
//! pick without a chat extension behind them. An empty spec is an empty list,
//! which is how `NoContacts` gets exercised. Each name is also the username the
//! game product reads, so a spec names contacts by their dotNS label.
//!
//! The picker is this host's own approval surface: it names the contact it
//! would return and takes yes or no. A headless run auto-approves it, an
//! interactive one asks. That keeps the rule the API rests on, which is that a
//! contact reaches a product only because the user chose it.

use std::sync::Arc;

use truapi::{
	latest::GenericError,
	platform::{ContactsPlatform, HostContactPick, HostContactUsernames, ProductContext},
};

use crate::platform::CliPlatform;

/// One contact as this host stores it: the name it draws, and the account the
/// core is told about when the user picks it.
#[derive(Clone)]
struct HostContact {
	account: [u8; 32],
	display_name: Option<String>,
}

/// Contacts this host serves, and the surface it asks the user on.
pub struct CliContactsHost {
	contacts: Vec<HostContact>,
	platform: Arc<CliPlatform>,
}

impl CliContactsHost {
	/// Build a contacts host from `TRUAPI_CONTACTS`, falling back to the
	/// development list.
	pub fn from_env(platform: Arc<CliPlatform>) -> Arc<Self> {
		Arc::new(Self { contacts: configured(), platform })
	}
}

/// The contacts `TRUAPI_CONTACTS` lists, or else the development list.
fn configured() -> Vec<HostContact> {
	match std::env::var("TRUAPI_CONTACTS") {
		Ok(spec) => parse_contacts(&spec),
		Err(_) => development_contacts(),
	}
}

/// The contact the picker offers: the one `TRUAPI_CONTACT_PICK` names, or
/// the first. A CLI has no overlay to choose in, so the choice is
/// configuration and the user's part is approving it.
fn offered(contacts: &[HostContact]) -> Option<&HostContact> {
	match std::env::var("TRUAPI_CONTACT_PICK") {
		Ok(name) => named(contacts, name.trim()),
		Err(_) => contacts.first(),
	}
}

fn named<'a>(contacts: &'a [HostContact], name: &str) -> Option<&'a HostContact> {
	contacts.iter().find(|contact| contact.display_name.as_deref() == Some(name))
}

/// The name and account of the contact the user pays: the one called `name`,
/// or else the one the picker offers.
pub fn payee(name: Option<&str>) -> Option<(String, [u8; 32])> {
	let contacts = configured();
	let contact = match name {
		Some(name) => named(&contacts, name),
		None => offered(&contacts),
	}?;
	let name = contact.display_name.as_deref().unwrap_or("an unnamed contact");
	Some((name.to_string(), contact.account))
}

/// Parse `name=0x<hex>;name2=0x<hex>` into contacts, dropping entries whose
/// account is not 32 bytes.
fn parse_contacts(spec: &str) -> Vec<HostContact> {
	spec.split(';')
		.map(str::trim)
		.filter(|entry| !entry.is_empty())
		.filter_map(|entry| {
			let (name, account) = entry.split_once('=')?;
			let account = hex::decode(account.trim().trim_start_matches("0x")).ok()?;
			Some(HostContact {
				account: account.try_into().ok()?,
				display_name: Some(name.trim().to_string()),
			})
		})
		.collect()
}

/// Two contacts with accounts no chain issues, so a development run cannot pay
/// anyone real by accident.
fn development_contacts() -> Vec<HostContact> {
	[("alice", 0xA1u8), ("bob", 0xB0)]
		.into_iter()
		.map(|(name, byte)| HostContact {
			account: [byte; 32],
			display_name: Some(name.to_string()),
		})
		.collect()
}

#[async_trait::async_trait]
impl ContactsPlatform for CliContactsHost {
	async fn pick_contact(
		&self,
		product: &ProductContext,
	) -> Result<HostContactPick, GenericError> {
		if self.contacts.is_empty() {
			return Ok(HostContactPick::NoContacts);
		}
		let Some(contact) = offered(&self.contacts) else {
			return Ok(HostContactPick::Dismissed);
		};
		let name = contact.display_name.as_deref().unwrap_or("an unnamed contact");
		let detail = format!(
			"Product {} asked for a contact. Picking {name} hands it a handle for that person, \
             and no name or account.",
			product.product_id,
		);
		if self.platform.decide("pick contact", detail).await {
			Ok(HostContactPick::Picked { account: contact.account })
		} else {
			Ok(HostContactPick::Dismissed)
		}
	}

	async fn contact_usernames(
		&self,
		_product: &ProductContext,
	) -> Result<HostContactUsernames, GenericError> {
		let usernames = self
			.contacts
			.iter()
			.filter_map(|contact| contact.display_name.clone())
			.collect();
		Ok(HostContactUsernames::Listed { usernames })
	}
}

#[cfg(test)]
mod tests;
