//! Trusted settings recovery. Never infer unused capacity from a failed read.

use super::{
	ProductAllocation, UndeliveredGrant, UndeliveredGrantKind, WalletAccountHolder,
	allowance::AllowanceAllocationError,
};
use crate::{
	host_core::ProductResourceStatus,
	host_internal::sso_messages::OnExistingAllowancePolicy,
	platform::ProductId,
	runtime::{
		authority::{AccountHolder, AuthorityError, AutoSigningKey},
		signing_host::SigningHost,
		statement_allowance::{ChainClient, fetch_bulletin_allowance, pgas, rpc::RpcClient},
	},
};
use truapi::{
	CallContext,
	latest::{DerivationIndex, ProductAccountId},
};
use zeroize::Zeroizing;

impl SigningHost {
	/// `None` inspects only. `Some(false)` reconciles an uncertain submission
	/// without ever spending a second slot. Only a fresh review permits `true`.
	pub(crate) async fn product_resources(
		&self,
		product: &ProductId,
		recover: Option<bool>,
	) -> Result<ProductResourceStatus, AuthorityError> {
		let wallet = &self.wallet;
		let session = wallet.current_session().ok_or(AuthorityError::Disconnected)?;
		let revision = self.accounts.grant_revision();
		let call = CallContext::default();
		let allocation = wallet.product_allocation(&session, product, &call)?;
		// Share the same locks as product requests, always in this order.
		let lock = |kind| {
			wallet.undelivered.allocation_lock(&UndeliveredGrant::new(
				&session,
				product.clone(),
				kind,
			))
		};
		let _bulletin = lock(UndeliveredGrantKind::Bulletin).lock_owned().await;
		let index = DerivationIndex::Index(0);
		let _contract =
			lock(UndeliveredGrantKind::SmartContract { derivation_index: index.clone() })
				.lock_owned()
				.await;
		let mut status = wallet.inspect_resources(allocation).await?;
		if let Some(allocate_missing) = recover {
			if !status.bulletin_available || !status.contract_funded {
				if !allocate_missing {
					return Err(AuthorityError::Unavailable { reason: "An earlier allocation is unconfirmed; missing capacity cannot be allocated again".into() });
				}
				if !status.bulletin_available {
					let secret = wallet
						.allocate_bulletin_allowance(
							allocation,
							OnExistingAllowancePolicy::Ignore,
							None,
						)
						.await?;
					drop(Zeroizing::new(secret));
					allocation.require_current(wallet)?;
				}
				if !status.contract_funded {
					wallet
						.allocate_smart_contract_allowance(
							allocation,
							index,
							OnExistingAllowancePolicy::Ignore,
							None,
							true,
						)
						.await?;
				}
				status = wallet.inspect_resources(allocation).await?;
				if !status.bulletin_available || !status.contract_funded {
					return Err(AuthorityError::Unavailable {
						reason: "Could not confirm both allowances".into(),
					});
				}
			}
			let (expected, key) = wallet.with_keys::<_, AuthorityError>(&session, |keys| {
				let pair = keys.product_subtree_keypair(product)?;
				Ok((
					pair.public.to_bytes(),
					AutoSigningKey::from_parts(
						pair.secret.to_bytes(),
						keys.ring_vrf_domain_entropy(product)?,
					),
				))
			})?;
			let current = wallet.require_current_session(&session)?;
			self.accounts
				.grants()
				.remember_auto_signing_key(&current, revision, product, expected, key)
				.await?;
		}
		let current = wallet.require_current_session(&session)?;
		status.auto_signing =
			self.accounts.grants().auto_signing_key(&current, product).await?.is_some();
		allocation.require_current(wallet)?;
		if !self.accounts.grant_is_current(&session, revision, product) ||
			(recover.is_some() && !status.auto_signing)
		{
			return Err(AuthorityError::Disconnected);
		}
		Ok(status)
	}
}

impl WalletAccountHolder {
	async fn inspect_resources(
		&self,
		allocation: ProductAllocation<'_>,
	) -> Result<ProductResourceStatus, AllowanceAllocationError> {
		allocation.require_current(self)?;
		let ProductAllocation { session, product_id, .. } = allocation;
		let (bulletin_account, contract_account) =
			self.with_keys::<_, AuthorityError>(session, |keys| {
				let handle = ProductAccountId {
					dot_ns_identifier: product_id.clone(),
					derivation_index: DerivationIndex::Index(0),
				};
				Ok((
					keys.bulletin_allowance_key(product_id)?.public.to_bytes(),
					keys.product_keypair(&handle)?.public.to_bytes(),
				))
			})?;
		let bulletin =
			RpcClient::new(self.services.bulletin.client("resource recovery").await.map_err(
				|source| AllowanceAllocationError::ChainRpcClient {
					context: "Bulletin resource recovery",
					source,
				},
			)?);
		let bulletin_available = fetch_bulletin_allowance(&bulletin, &bulletin_account)
			.await?
			.is_some_and(|authorization| authorization.available());
		allocation.require_current(self)?;
		let genesis = self.services.asset_hub_chain_genesis_hash();
		let rpc = self.services.chain.rpc_client("resource recovery", &genesis).await.map_err(
			|source| AllowanceAllocationError::ChainRpcClient {
				context: "Asset Hub resource recovery",
				source,
			},
		)?;
		let asset_hub = ChainClient::new(RpcClient::new(subxt_rpcs::RpcClient::new(rpc)), genesis);
		let chain = self.services.chain_context.get(&asset_hub).await?;
		let contract_funded =
			pgas::balance(asset_hub.rpc(), &chain.metadata, &contract_account).await? > 0;
		allocation.require_current(self)?;
		Ok(ProductResourceStatus {
			bulletin_account,
			bulletin_available,
			contract_account,
			contract_funded,
			auto_signing: false,
		})
	}
}
