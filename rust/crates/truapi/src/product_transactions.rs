//! Durable transactions products hand over through `Signing`: calls the host
//! builds, signs and retries, and transactions the product signed, which the
//! host only tracks. Each one carries the product's name for it, a group and
//! a key, which `product_durable_tx` holds over the ledger.
//! [`with_product_transactions`] serves a product domain on each chain of
//! [`ProductDomains`], and [`ProductTransactions`] registers and reads.

mod dao;
mod domains;
mod group;
mod limits;
mod params;
mod policy;
mod refusal;
mod service;
mod signer;
#[cfg(test)]
mod testing;

pub use domains::{ProductDomains, with_product_transactions};
pub use service::{ProductTransactions, ProductTransactionsDeps};
pub use signer::ProductSigner;
#[cfg(test)]
pub use testing::offline_asset_hub;

#[cfg(test)]
mod tests;
