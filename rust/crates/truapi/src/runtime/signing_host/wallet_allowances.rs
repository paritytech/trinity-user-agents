//! Trusted wallet-admin inspection; intentionally outside the product protocol.

use std::collections::HashSet;

use crate::platform::ProductId;
use truapi::latest::GenericError;

use super::SigningHost;
use crate::{
	host_logic::product_account::index_bytes,
	runtime::statement_allowance::{
		inspection::{
			AccountLabels, ActivationGuard, AllowanceSection, ProductAccounts, ReadOnlyChain,
			WalletAllowanceSnapshot,
		},
		rpc::RpcClient,
	},
};

const MAX_PRODUCT_IDS: usize = 32;

fn error(reason: impl ToString) -> GenericError {
	GenericError { reason: reason.to_string() }
}

fn validate_products(product_ids: &[String]) -> Result<(), GenericError> {
	if product_ids.len() > MAX_PRODUCT_IDS {
		return Err(error("wallet allowance inspection accepts at most 32 product IDs"));
	}
	let mut seen = HashSet::with_capacity(product_ids.len());
	for product in product_ids {
		let normalized = product.parse::<ProductId>().map_err(error)?;
		if normalized.as_str() != product || !seen.insert(product) {
			return Err(error("wallet allowance product IDs must be unique and canonical"));
		}
	}
	Ok(())
}

impl SigningHost {
	/// Read real capacity and current occupancy, without refresh, proof, claims,
	/// registration, renewal, signing, or a write to local storage.
	pub async fn get_wallet_allowance_snapshot(
		&self,
		activation_id: &str,
		product_ids: Vec<String>,
	) -> Result<WalletAllowanceSnapshot, GenericError> {
		validate_products(&product_ids)?;
		let session = self.identity_activation(activation_id)?;
		let account = session.identity_account_id.ok_or_else(|| error("no active local identity"))?;
		let (candidates, products, known_labels) = self.wallet.with_identity_key(&session, |entropy, _| {
			use crate::runtime::statement_allowance::{CollectionCandidate, collection::PersonhoodCollection};
			let candidates = vec![
				CollectionCandidate {
					collection: PersonhoodCollection::People,
					entropy: entropy.derive_full_person_ring_vrf_entropy(self.services.stack().tld()),
				},
				CollectionCandidate {
					collection: PersonhoodCollection::LitePeople,
					entropy: entropy.derive_lite_person_ring_vrf_entropy(self.services.stack().tld()),
				},
			];
			let mut labels = AccountLabels::new();
			labels.insert(account, (None, "Wallet identity / SSO".to_string()));
			let mut products = Vec::with_capacity(product_ids.len());
			for product_id in &product_ids {
				let product: ProductId = product_id.parse().map_err(error)?;
				if !product.matches_network(self.services.stack().tld()) {
					return Err(error("wallet allowance product is on a different network"));
				}
				let pgas = entropy.derive_product_keypair(&product, index_bytes(0))
					.map_err(error)?.public.to_bytes();
				let bulletin = entropy.derive_sr25519_hard_path(&["allowance", "bulletin", product_id])
					.map_err(error)?.public.to_bytes();
				let statement = entropy.derive_sr25519_hard_path(&["allowance", "statement-store", product_id])
					.map_err(error)?.public.to_bytes();
				labels.insert(statement, (Some(product_id.clone()), format!("Product: {product_id}")));
				products.push(ProductAccounts { product_id: product_id.clone(), pgas, bulletin });
			}
			Ok::<_, GenericError>((candidates, products, labels))
		}).map_err(error)??;
		let guard = || self.check_identity_activation(activation_id).map_err(|error| error.reason);
		let labels = self.wallet.inspection_labels(&session).await;
		guard().map_err(error)?;
		let labels = labels.map(|mut labels| {
			labels.extend(known_labels);
			labels
		});

		// Each chain pins one independent finalized block and fetches metadata,
		// policies, storage and clock from that block. No shared best-head cache.
		let (people, asset_hub, bulletin) = futures::join!(
			self.allowance_people(&guard),
			self.allowance_asset_hub(&guard),
			self.allowance_bulletin(&guard),
		);
		guard().map_err(error)?;
		let memberships = match &people {
			Ok(chain) => chain.memberships(&candidates).await,
			Err(reason) => Err(reason.clone()),
		};
		guard().map_err(error)?;
		let suffix = self.services.stack().tld().as_bytes();
		let (statement_store, pgas_claims, pgas_balances, bulletin_claims, bulletin_quotas) = futures::join!(
			async {
				match (&people, &memberships, &labels) {
					(Ok(chain), Ok(memberships), Ok(labels)) => chain
						.section(chain.statement(&candidates, memberships, suffix, labels).await),
					(Err(reason), _, _) | (_, Err(reason), _) | (_, _, Err(reason)) => {
						AllowanceSection::unavailable(reason)
					},
				}
			},
			async {
				match (&asset_hub, &people, &memberships) {
					(Ok(chain), Ok(people), Ok(memberships)) => chain.section(
						chain
							.pgas_claims(&candidates, memberships, &people.observation, suffix)
							.await,
					),
					(Err(reason), _, _) | (_, Err(reason), _) | (_, _, Err(reason)) => {
						AllowanceSection::unavailable(reason)
					},
				}
			},
			async {
				match &asset_hub {
					Ok(chain) => chain.section(chain.pgas_balances(&products).await),
					Err(reason) => AllowanceSection::unavailable(reason),
				}
			},
			async {
				match (&people, &memberships) {
					(Ok(chain), Ok(memberships)) => {
						chain.section(chain.bulletin_claims(&candidates, memberships, suffix).await)
					},
					(Err(reason), _) | (_, Err(reason)) => AllowanceSection::unavailable(reason),
				}
			},
			async {
				match &bulletin {
					Ok(chain) => chain.section(chain.bulletin_quotas(&products).await),
					Err(reason) => AllowanceSection::unavailable(reason),
				}
			},
		);
		// A stale activation is a failed request, never a partly-unavailable
		// response which might still reveal the previous identity's sections.
		guard().map_err(error)?;
		Ok(WalletAllowanceSnapshot {
			schema_version: 1,
			identity_account_id: format!("0x{}", hex::encode(account)),
			network_suffix: self.services.stack().tld().to_string(),
			product_ids,
			statement_store,
			pgas_claims,
			pgas_balances,
			bulletin_claims,
			bulletin_quotas,
		})
	}

	async fn allowance_people<'a>(
		&self,
		guard: ActivationGuard<'a>,
	) -> Result<ReadOnlyChain<'a>, String> {
		guard()?;
		let client =
			self.services.statement_store.chain_client("wallet allowance inspection").await;
		guard()?;
		ReadOnlyChain::open_client(client.map_err(|error| error.to_string())?, guard).await
	}

	async fn allowance_asset_hub<'a>(
		&self,
		guard: ActivationGuard<'a>,
	) -> Result<ReadOnlyChain<'a>, String> {
		guard()?;
		let genesis = self.services.asset_hub_chain_genesis_hash();
		let client = self.services.chain.rpc_client("wallet allowance inspection", &genesis).await;
		guard()?;
		let rpc =
			RpcClient::new(subxt_rpcs::RpcClient::new(client.map_err(|error| error.to_string())?));
		ReadOnlyChain::open(rpc, genesis, guard).await
	}

	async fn allowance_bulletin<'a>(
		&self,
		guard: ActivationGuard<'a>,
	) -> Result<ReadOnlyChain<'a>, String> {
		guard()?;
		let genesis = self.services.stack().chains().bulletin;
		if genesis == [0; 32] {
			return Err("Bulletin is not configured".to_string());
		}
		let client = self.services.bulletin.client("wallet allowance inspection").await;
		guard()?;
		ReadOnlyChain::open(
			RpcClient::new(client.map_err(|error| error.to_string())?),
			genesis,
			guard,
		)
		.await
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn trusted_hints_reject_duplicates_noncanonical_and_unbounded_input() {
		assert!(validate_products(&["app.dot".to_string(), "app.dot".to_string()]).is_err());
		assert!(validate_products(&[" App.DOT ".to_string()]).is_err());
		assert!(validate_products(&["".to_string()]).is_err());
		let too_many =
			(0..=MAX_PRODUCT_IDS).map(|index| format!("app{index}.dot")).collect::<Vec<_>>();
		assert!(validate_products(&too_many).is_err());
	}
}
