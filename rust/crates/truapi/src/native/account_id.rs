//! How an account id crosses the FFI surface: as its 32 bytes.

use subxt::utils::AccountId32;

uniffi::custom_type!(AccountId32, Vec<u8>, {
	remote,
	lower: |account| account.0.to_vec(),
	try_lift: |bytes| Ok(AccountId32(bytes.as_slice().try_into()?)),
});

#[cfg(test)]
mod tests;
