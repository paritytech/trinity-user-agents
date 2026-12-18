use futures::executor::block_on;
use parity_scale_codec::{Compact, Decode, Encode};
use subxt::{
	Metadata,
	dynamic::{Value, tx},
	ext::frame_decode::extrinsics::decode_extrinsic,
	utils::H256,
};

use super::{IntoMortalError, birth_number};
use crate::{
	chain::{
		EncodedExtrinsic, MortalExtrinsic, Mortality,
		extrinsic::{
			tests::{
				ASSET_HUB, GENESIS, build_offline, OfflineSource, runtime,
				test_signer,
			},
			well_known::CHECK_MORTALITY,
		},
	},
	durable::{FakeChain, block},
};

fn metadata() -> Metadata {
	Metadata::decode_from(ASSET_HUB).expect("the fixture decodes")
}

/// A remark signed on the Asset Hub fixture, born at block 100 with the
/// default period of 64, so its era's phase is 36.
fn signed_remark() -> EncodedExtrinsic {
	let source = OfflineSource::new(H256(GENESIS), runtime(ASSET_HUB));
	let signer = test_signer();
	let remark = tx("System", "remark", vec![Value::from_bytes([1, 2, 3])]);
	let builder = source.start_build().with_call(remark).with_origin(&signer);
	build_offline(builder).expect("the remark builds").extrinsic
}

/// `extrinsic` with `change` applied to its bytes, and its length prefix
/// written again to cover them.
fn changed(extrinsic: &EncodedExtrinsic, change: impl FnOnce(&mut Vec<u8>)) -> EncodedExtrinsic {
	let mut bytes = extrinsic.bytes().to_vec();
	change(&mut bytes);
	let mut body = &bytes[..];
	Compact::<u64>::decode(&mut body).expect("the extrinsic has a length prefix");
	EncodedExtrinsic::new(body.to_vec().encode())
}

fn read_back(extrinsic: EncodedExtrinsic) -> Result<MortalExtrinsic, IntoMortalError> {
	read_back_at(extrinsic, 130)
}

/// `extrinsic` read back while the chain's best block is `best`.
fn read_back_at(
	extrinsic: EncodedExtrinsic,
	best: u64,
) -> Result<MortalExtrinsic, IntoMortalError> {
	let chain = FakeChain::new(best.saturating_sub(10), best);
	block_on(extrinsic.into_mortal(H256(GENESIS), &metadata(), &*chain, &*chain))
}

/// A wrong birth makes the engine prove absence over the wrong window. The
/// era of period 64 and phase 36 started at 100 while it is open, and at 164
/// once it has closed.
#[test]
fn the_birth_is_the_start_of_the_era_open_at_the_best_block() {
	let births: Vec<u64> = [100, 163, 164].map(|best| birth_number(64, 36, best)).to_vec();

	assert_eq!(births, vec![100, 100, 164]);
}

/// The engine tracks a product's transaction over the era it was signed with.
#[test]
fn a_signed_transaction_reads_back_with_its_era() {
	let remark = signed_remark();

	let read = read_back(remark.clone()).expect("the remark is mortal");

	let mortality = Mortality::new(block(100), 64).expect("a valid era");
	assert_eq!(read, MortalExtrinsic { extrinsic: remark, mortality });
}

/// Bytes after the transaction would be broadcast along with it.
#[test]
fn a_transaction_with_trailing_bytes_is_refused() {
	let trailing = changed(&signed_remark(), |bytes| bytes.push(0));

	std::assert_matches!(read_back(trailing), Err(IntoMortalError::LeftoverBytes(1)));
}

/// The engine proves a failure by the era running out, so it never reaches a
/// verdict on a transaction that cannot expire.
#[test]
fn an_immortal_transaction_is_refused() {
	let remark = signed_remark();
	let metadata = metadata();
	let bytes = remark.bytes();
	let decoded = decode_extrinsic(&mut &bytes[..], &metadata, metadata.types()).expect("decodes");
	let extensions = decoded.transaction_extension_payload().expect("a signed extrinsic");
	let era = extensions
		.iter()
		.find(|extension| extension.name() == CHECK_MORTALITY)
		.expect("the remark has an era")
		.range();
	let immortal = changed(&remark, |bytes| {
		bytes.splice(era, [0]);
	});

	std::assert_matches!(read_back(immortal), Err(IntoMortalError::Immortal));
}

/// Without the birth block's hash the engine cannot prove the era over its
/// window. A node behind the signer, at block 30, has no block 36 yet, where
/// the remark's era of phase 36 starts.
#[test]
fn a_transaction_born_after_the_best_block_is_refused() {
	let remark = signed_remark();

	std::assert_matches!(read_back_at(remark, 30), Err(IntoMortalError::UnknownBirth(36)));
}
