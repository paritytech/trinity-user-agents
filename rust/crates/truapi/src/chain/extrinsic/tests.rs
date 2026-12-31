//! Builder tests against the fixture runtimes. Each byte-level test compares
//! with an independent builder: the statement allowance assembler, its
//! implication, or subxt's own V4 transaction.

use std::{
	collections::BTreeMap,
	sync::{Arc, Mutex},
};

use frame_metadata::{RuntimeMetadata, RuntimeMetadataPrefixed, v16::TransactionExtensionMetadata};

use futures::executor::block_on;

use parity_scale_codec::{Compact, Decode, Encode};
use sp_crypto_hashing::blake2_256;

use subxt::{
	Metadata,
	config::{
		DefaultExtrinsicParamsBuilder, substrate::SubstrateConfig,
		transaction_extensions::VerifySignatureDetails,
	},
	dynamic::{Value, tx},
	ext::{
		frame_decode::extrinsics::{ExtrinsicTypeInfo, decode_extrinsic},
		scale_decode::DecodeAsType,
		scale_encode::{EncodeAsType, Error as EncodeError, TypeResolver},
	},
	tx::{Payload, Signer},
	utils::{AccountId32, H256, MultiSignature},
};

use super::{
	ExtensionError, ExtrinsicBuildError, ExtrinsicBuilder, ExtrinsicVersion, ExtrinsicVersionError,
	HostTransaction, InheritedImplication, TransactionExtension, UnfitVersion,
	builder::RuntimeAtBirth,
	signature::VerifySignatureExtension,
	version::{self, TransactionSigning, pipeline_names},
	well_known::default_value_for_type,
};
use crate::{
	chain::{HashAndNumber, MortalExtrinsic},
	host_internal::extrinsic::{
		Sr25519Signer,
		tests::{BULLETIN_METADATA_BYTES, bulletin_chain_state, split_v4},
	},
	host_logic::dotns_gateway::AsDotnsGatewayExtension,
};

const PEOPLE: &[u8] = include_bytes!(concat!(
	env!("CARGO_MANIFEST_DIR"),
	"/tests/fixtures/paseo-next-v2-metadata-v16.scale"
));
pub const ASSET_HUB: &[u8] = include_bytes!(concat!(
	env!("CARGO_MANIFEST_DIR"),
	"/tests/fixtures/paseo-next-asset-hub-3004000-metadata.scale"
));

pub const GENESIS: [u8; 32] = [0xab; 32];
const BIRTH: HashAndNumber = HashAndNumber { hash: H256([0x11; 32]), number: 100 };

mod offline_source;

pub use offline_source::OfflineSource;

pub fn runtime(metadata_bytes: &[u8]) -> RuntimeAtBirth {
	runtime_running(Metadata::decode_from(metadata_bytes).unwrap())
}

fn runtime_running(metadata: Metadata) -> RuntimeAtBirth {
	RuntimeAtBirth {
		birth: BIRTH,
		spec_version: 1_000_000,
		transaction_version: 1,
		metadata: metadata.arc(),
	}
}

pub fn test_signer() -> Sr25519Signer {
	let keypair = schnorrkel::MiniSecretKey::from_bytes(&[3; 32])
		.unwrap()
		.expand_to_keypair(schnorrkel::ExpansionMode::Ed25519);
	Sr25519Signer::from_keypair(&keypair)
}

fn remark() -> impl Payload + Send {
	tx("System", "remark", vec![Value::from_bytes([1, 2, 3])])
}

/// A source for a chain running the People runtime.
fn people() -> OfflineSource {
	OfflineSource::new(H256(GENESIS), runtime(PEOPLE))
}

/// A source for the Bulletin fixture chain.
fn bulletin() -> OfflineSource {
	OfflineSource::new(H256(bulletin_chain_state().genesis_hash), bulletin_runtime())
}

pub fn build_offline(
	builder: ExtrinsicBuilder<'_>,
) -> Result<MortalExtrinsic, ExtrinsicBuildError> {
	block_on(builder.build())
}

/// A value that is already encoded, written as it is whatever the type.
#[derive(Clone)]
struct PreencodedValue(Vec<u8>);

impl EncodeAsType for PreencodedValue {
	fn encode_as_type_to<R: TypeResolver>(
		&self,
		_type_id: R::TypeId,
		_types: &R,
		out: &mut Vec<u8>,
	) -> Result<(), EncodeError> {
		out.extend_from_slice(&self.0);
		Ok(())
	}
}

/// An extension with fixed, already-encoded values, for byte-level tests
/// against reference extrinsics.
struct FixedBytesExtension {
	name: &'static str,
	explicit: Vec<u8>,
	implicit: Vec<u8>,
}

impl FixedBytesExtension {
	fn explicit_only(name: &'static str, explicit: Vec<u8>) -> Self {
		Self { name, explicit, implicit: Vec::new() }
	}
}

impl TransactionExtension for FixedBytesExtension {
	type Implicit = PreencodedValue;
	type Explicit = PreencodedValue;

	fn name(&self) -> &str {
		self.name
	}

	fn implicit(&self) -> PreencodedValue {
		PreencodedValue(self.implicit.clone())
	}

	fn explicit(
		&self,
		_implication: &InheritedImplication,
	) -> Result<PreencodedValue, ExtensionError> {
		Ok(PreencodedValue(self.explicit.clone()))
	}
}

/// `Some(ClaimLongTermStorage(proof, 3, 9, LitePeople))`, the People
/// `AsResources` value, whose variant indices are 3 and 1.
fn long_term_storage_claim_value() -> Vec<u8> {
	[vec![0x01, 0x03], vec![0xEEu8; 785].encode(), 3u32.encode(), 9u32.encode(), vec![0x01]]
		.concat()
}

/// Records the implication it was given, then answers with fixed bytes.
struct RecordingExtension {
	name: &'static str,
	explicit: Vec<u8>,
	seen: Arc<Mutex<Option<InheritedImplication>>>,
}

impl TransactionExtension for RecordingExtension {
	type Implicit = ();
	type Explicit = PreencodedValue;

	fn name(&self) -> &str {
		self.name
	}

	fn implicit(&self) {}

	fn explicit(
		&self,
		implication: &InheritedImplication,
	) -> Result<PreencodedValue, ExtensionError> {
		*self.seen.lock().unwrap() = Some(implication.clone());
		Ok(PreencodedValue(self.explicit.clone()))
	}
}

/// Blake2-256 of the authorized extrinsic for this call and `AsResources`
/// value, born at [`BIRTH`] with the default period.
const AUTHORIZED_EXTRINSIC_HASH: &str =
	"19abbb484e939308c893ae401cfb57347d6da84c3c7938002b4833dd0ff46788";

/// The proof-authorized layout the People runtime accepts: preamble,
/// extension order, the authorizer's value in its place, then the call.
#[test]
fn an_authorized_extrinsic_has_the_reference_bytes() {
	let extra = long_term_storage_claim_value();

	let source = people();
	let builder = source
		.start_build()
		.with_call(remark())
		.with_extension(FixedBytesExtension::explicit_only("AsResources", extra))
		.with_extrinsic_version(ExtrinsicVersion::V5 { extension_version: 0 });
	let built = build_offline(builder).unwrap();

	assert_eq!(hex::encode(blake2_256(built.extrinsic.bytes())), AUTHORIZED_EXTRINSIC_HASH);
}

/// A ring proof covers exactly the extensions after its authorizer; one more
/// or one fewer and the node rejects the proof.
///
/// The hash is the implication for this call after `AsResources`.
#[test]
fn an_authorizer_sees_the_implication_of_the_extensions_after_it() {
	let expected = "c229cd61e5d859c084764fe1e3dc826880f5bf5bd8478bb90bb5b0026d504495";
	let seen = Arc::new(Mutex::new(None));

	let source = people();
	let builder = source
		.start_build()
		.with_call(remark())
		.with_extension(RecordingExtension {
			name: "AsResources",
			explicit: vec![0x00],
			seen: seen.clone(),
		})
		.with_extrinsic_version(ExtrinsicVersion::V5 { extension_version: 0 });
	build_offline(builder).unwrap();

	let implication_hash = seen.lock().unwrap().as_ref().map(InheritedImplication::hash);
	assert_eq!(implication_hash.map(hex::encode).as_deref(), Some(expected));
}

/// Signs `call` on Bulletin through subxt, reusing `signature` so the bytes
/// are comparable, and returns subxt's extrinsic and signer payload.
fn subxt_bulletin_v4(
	nonce: u64,
	account: &AccountId32,
	signature: &MultiSignature,
) -> (Vec<u8>, Vec<u8>) {
	let state = bulletin_chain_state();
	let client = state.client_at(BIRTH.number).unwrap();
	let remark = tx("System", "remark", vec![Value::from_bytes([1, 2, 3])]);
	let params = DefaultExtrinsicParamsBuilder::<SubstrateConfig>::new()
		.mortal_from_unchecked(64, BIRTH.number, BIRTH.hash)
		.nonce(nonce)
		.build();
	let mut signable = client.tx().create_v4_signable_offline(&remark, params).unwrap();
	let payload = signable.signer_payload().unwrap();
	let signed = signable.sign_with_account_and_signature(account, signature).unwrap();
	(signed.into_encoded(), payload)
}

fn bulletin_runtime() -> RuntimeAtBirth {
	let state = bulletin_chain_state();
	RuntimeAtBirth {
		birth: BIRTH,
		spec_version: state.spec_version,
		transaction_version: state.transaction_version,
		metadata: state.metadata,
	}
}

fn build_bulletin_remark(
	signer: &Sr25519Signer,
	nonce_override: Option<u64>,
	account_nonce: u64,
) -> Vec<u8> {
	let source = bulletin().with_account_nonce(account_nonce);
	let mut builder = source.start_build().with_call(remark()).with_origin(signer);
	if let Some(nonce) = nonce_override {
		builder = builder.with_nonce(nonce);
	}
	build_offline(builder).unwrap().extrinsic.bytes().to_vec()
}

/// Bulletin builds through subxt today; the builder must produce the same
/// V4 extrinsic and a signature over subxt's own payload.
#[test]
fn a_signed_v4_extrinsic_matches_subxt() {
	let signer = test_signer();
	let built = build_bulletin_remark(&signer, None, 7);
	let (account, signature, _) = split_v4(&built);
	let signature = MultiSignature::Sr25519(signature);

	let (expected, payload) = subxt_bulletin_v4(7, &AccountId32(account), &signature);

	assert_eq!(built, expected);
	assert!(verifies(&signer, &payload, &signature));
}

/// The signature is an ordinary extension wherever it was added: V4 finds it
/// in the list and signs the preamble with it.
#[test]
fn a_v4_extrinsic_signs_with_a_signature_added_as_an_extension() {
	let signer = test_signer();
	let source = bulletin().with_account_nonce(7);
	let builder = source
		.start_build()
		.with_call(remark())
		.with_extension(VerifySignatureExtension::signed(&signer));
	let built = build_offline(builder).unwrap().extrinsic.bytes().to_vec();
	let (account, signature, _) = split_v4(&built);
	let signature = MultiSignature::Sr25519(signature);

	let (expected, payload) = subxt_bulletin_v4(7, &AccountId32(account), &signature);

	assert_eq!(built, expected);
	assert!(verifies(&signer, &payload, &signature));
}

/// A nonce the caller sets wins over the one read from the pool.
#[test]
fn a_caller_nonce_overrides_the_account_nonce() {
	let signer = test_signer();
	let built = build_bulletin_remark(&signer, Some(5), 7);
	let (account, signature, _) = split_v4(&built);

	let (expected, _) =
		subxt_bulletin_v4(5, &AccountId32(account), &MultiSignature::Sr25519(signature));

	assert_eq!(built, expected);
}

fn verifies(signer: &Sr25519Signer, payload: &[u8], signature: &MultiSignature) -> bool {
	let MultiSignature::Sr25519(bytes) = signature else {
		return false;
	};
	let public = schnorrkel::PublicKey::from_bytes(&signer.account_id().0).unwrap();
	let signature = schnorrkel::Signature::from_bytes(bytes).unwrap();
	public
		.verify_simple(
			crate::host_logic::product_account::SR25519_SIGNING_CONTEXT,
			payload,
			&signature,
		)
		.is_ok()
}

/// How many times building `builder` reads the signer's nonce from `source`.
fn account_nonce_reads(source: &OfflineSource, builder: ExtrinsicBuilder<'_>) -> usize {
	let _ = build_offline(builder);
	source.nonce_reads()
}

/// The account nonce is read only when the build signs and the caller set none.
#[test]
fn only_a_signed_build_without_a_nonce_reads_the_account_nonce() {
	let signer = test_signer();
	let (signed, pinned, unsigned) = (bulletin(), bulletin(), bulletin());

	let signed_builder = signed.start_build().with_call(remark()).with_origin(&signer);
	let signed_reads = account_nonce_reads(&signed, signed_builder);
	let pinned_builder =
		pinned.start_build().with_call(remark()).with_origin(&signer).with_nonce(1);
	let pinned_reads = account_nonce_reads(&pinned, pinned_builder);
	let unsigned_reads = account_nonce_reads(&unsigned, unsigned.start_build().with_call(remark()));

	assert_eq!(signed_reads, 1);
	assert_eq!(pinned_reads, 0);
	assert_eq!(unsigned_reads, 0);
}

/// The version `extrinsic` was built as, read from its header.
fn version_of(extrinsic: &MortalExtrinsic) -> ExtrinsicVersion {
	let mut input = extrinsic.extrinsic.bytes();
	Compact::<u32>::decode(&mut input).unwrap();
	match *input {
		[0x84, ..] => ExtrinsicVersion::V4,
		[0x45, extension_version, ..] => ExtrinsicVersion::V5 { extension_version },
		_ => panic!("expected a V4 signed or V5 general extrinsic"),
	}
}

/// The version a remark on `metadata` is built as, signed by `signer` when
/// there is one.
fn built_version(
	metadata: Metadata,
	signer: Option<&Sr25519Signer>,
	setup: impl FnOnce(ExtrinsicBuilder<'_>) -> ExtrinsicBuilder<'_>,
) -> ExtrinsicVersion {
	version_of(&build_on(runtime_running(metadata), signer, setup).unwrap())
}

/// Asset Hub's pipelines 0, which lacks `VerifyMultiSignature`, and 1, which
/// has it.
fn asset_hub_pipelines() -> (Vec<String>, Vec<String>) {
	let metadata = Metadata::decode_from(ASSET_HUB).unwrap();
	(pipeline_names(&metadata, 0).unwrap(), pipeline_names(&metadata, 1).unwrap())
}

/// Asset Hub's runtime with its pipelines replaced by `pipelines`, numbered
/// from 0, each listed by extension name. It also declares `NewAuthorizer`,
/// an extension whose value is a `bool`, so it has no default and no
/// well-known value.
fn asset_hub_with_pipelines(pipelines: &[Vec<String>]) -> Metadata {
	Metadata::decode_from(&asset_hub_bytes_with_pipelines(pipelines)[..]).unwrap()
}

/// The `RuntimeMetadataPrefixed` bytes of [`asset_hub_with_pipelines`].
fn asset_hub_bytes_with_pipelines(pipelines: &[Vec<String>]) -> Vec<u8> {
	bytes_with_pipelines(ASSET_HUB, pipelines)
}

/// The fixture runtime `base` with its pipelines replaced, as
/// [`asset_hub_with_pipelines`] describes.
fn bytes_with_pipelines(base: &[u8], pipelines: &[Vec<String>]) -> Vec<u8> {
	let mut prefixed = RuntimeMetadataPrefixed::decode(&mut &base[..]).unwrap();
	let RuntimeMetadata::V16(runtime) = &mut prefixed.1 else {
		panic!("the fixture is metadata v16");
	};
	let extensions = &mut runtime.extrinsic.transaction_extensions;
	let restrict_origins = extensions
		.iter()
		.find(|extension| extension.identifier == "RestrictOrigins")
		.unwrap()
		.clone();
	extensions.push(TransactionExtensionMetadata {
		identifier: "NewAuthorizer".to_string(),
		..restrict_origins
	});
	let index_of = |name: &String| {
		let index = extensions.iter().position(|extension| extension.identifier == *name).unwrap();
		Compact(u32::try_from(index).unwrap())
	};
	let by_version: BTreeMap<u8, Vec<Compact<u32>>> = pipelines
		.iter()
		.enumerate()
		.map(|(version, names)| {
			(u8::try_from(version).unwrap(), names.iter().map(index_of).collect())
		})
		.collect();
	runtime.extrinsic.transaction_extensions_by_version = by_version;
	prefixed.encode()
}

/// A signed build takes the newest pipeline that verifies signatures, and an
/// unsigned one the newest pipeline. A runtime that adds a pipeline without
/// `VerifyMultiSignature` must not leave a signed build with nowhere to put
/// its signature, which the node rejects as `UnknownOrigin`.
#[test]
fn a_signed_build_takes_the_newest_pipeline_that_verifies_signatures() {
	let (without_signature, with_signature) = asset_hub_pipelines();
	let pipelines = [without_signature.clone(), with_signature, without_signature];
	let signer = test_signer();

	let signed =
		built_version(asset_hub_with_pipelines(&pipelines), Some(&signer), |builder| builder);
	let unsigned = built_version(asset_hub_with_pipelines(&pipelines), None, |builder| builder);

	assert_eq!(
		[signed, unsigned],
		[
			ExtrinsicVersion::V5 { extension_version: 1 },
			ExtrinsicVersion::V5 { extension_version: 2 }
		]
	);
}

/// Where no pipeline verifies signatures, as on a relay chain, a signed build
/// is V4, which carries its signature in the preamble.
#[test]
fn a_signed_build_is_v4_where_no_pipeline_verifies_signatures() {
	let (without_signature, _) = asset_hub_pipelines();
	let signer = test_signer();

	let version =
		built_version(asset_hub_with_pipelines(&[without_signature]), Some(&signer), |builder| {
			builder
		});

	assert_eq!(version, ExtrinsicVersion::V4);
}

/// A runtime upgrade that adds a pipeline the build cannot fill keeps builds
/// on the newest one they can fill, instead of failing every build on the
/// chain, until a caller supplies the new extension.
#[test]
fn a_newer_pipeline_the_build_cannot_fill_is_passed_over() {
	let (without_signature, with_signature) = asset_hub_pipelines();
	let mut requires_new_authorizer = with_signature.clone();
	requires_new_authorizer.push("NewAuthorizer".to_string());
	let pipelines = [without_signature, with_signature, requires_new_authorizer];
	let signer = test_signer();

	let left_unset =
		built_version(asset_hub_with_pipelines(&pipelines), Some(&signer), |builder| builder);
	let supplied = built_version(asset_hub_with_pipelines(&pipelines), Some(&signer), |builder| {
		builder.with_extension(FixedBytesExtension::explicit_only("NewAuthorizer", vec![0x01]))
	});

	assert_eq!(
		[left_unset, supplied],
		[
			ExtrinsicVersion::V5 { extension_version: 1 },
			ExtrinsicVersion::V5 { extension_version: 2 }
		]
	);
}

/// When no version can carry a build, the error says what each version
/// lacks, newest first, so the caller sees which extension to fix: the
/// supplied extensions its pipeline does not list, and the ones it lists that
/// nothing fills.
#[test]
fn a_build_no_version_can_carry_names_what_each_version_lacks() {
	let (without_signature, mut requires_new_authorizer) = asset_hub_pipelines();
	requires_new_authorizer.push("NewAuthorizer".to_string());
	let metadata = asset_hub_with_pipelines(&[without_signature, requires_new_authorizer]);
	let signer = test_signer();
	let names =
		|names: &[&str]| -> Vec<String> { names.iter().map(|name| name.to_string()).collect() };
	let unfit = |version, undeclared: &[&str], missing: &[&str]| UnfitVersion {
		version,
		undeclared: names(undeclared),
		missing: names(missing),
	};

	let error = build_on(runtime_running(metadata), Some(&signer), |builder| {
		builder.with_extension(FixedBytesExtension::explicit_only("AsPerson", vec![0x00]))
	})
	.unwrap_err();

	let ExtrinsicBuildError::Version(ExtrinsicVersionError::NoFitVersion { tried }) = error else {
		panic!("expected NoFitVersion, got {error:?}");
	};
	assert_eq!(
		tried,
		[
			unfit(ExtrinsicVersion::V5 { extension_version: 1 }, &["AsPerson"], &["NewAuthorizer"]),
			unfit(
				ExtrinsicVersion::V5 { extension_version: 0 },
				&["VerifyMultiSignature", "AsPerson"],
				&[]
			),
			unfit(ExtrinsicVersion::V4, &["AsPerson"], &[]),
		]
	);
}

/// A pinned version is built as pinned, even where a newer one would fit.
#[test]
fn a_pinned_version_wins_over_the_newest_that_fits() {
	let signer = test_signer();
	let metadata = Metadata::decode_from(ASSET_HUB).unwrap();

	let version = built_version(metadata, Some(&signer), |builder| {
		builder.with_extrinsic_version(ExtrinsicVersion::V4)
	});

	assert_eq!(version, ExtrinsicVersion::V4);
}

/// A host names what its transaction cannot go without and gets the newest
/// pipeline that lists it: its authorizer, and `VerifyMultiSignature` when
/// any of its transactions is signed. On the newest pipeline the host's
/// builder would drop the authorizer or the signature, and the node rejects
/// what is left.
#[test]
fn a_host_transaction_takes_the_newest_pipeline_listing_what_it_carries() {
	let (without_signature, with_signature) = asset_hub_pipelines();
	let metadata = asset_hub_bytes_with_pipelines(&[with_signature, without_signature.clone()]);
	let relay_like = asset_hub_bytes_with_pipelines(&[without_signature]);
	let version_for = |metadata: &[u8], extensions: &[&str], signing| {
		version::for_metadata(metadata, extensions, signing).unwrap()
	};

	assert_eq!(
		[
			version_for(&metadata, &[], TransactionSigning::Never),
			version_for(&metadata, &["AsPgas"], TransactionSigning::Never),
			version_for(&metadata, &[], TransactionSigning::Always),
			version_for(&metadata, &[], TransactionSigning::Sometimes),
			version_for(&relay_like, &[], TransactionSigning::Always),
		],
		[
			ExtrinsicVersion::V5 { extension_version: 1 },
			ExtrinsicVersion::V5 { extension_version: 0 },
			ExtrinsicVersion::V5 { extension_version: 0 },
			ExtrinsicVersion::V5 { extension_version: 0 },
			ExtrinsicVersion::V4,
		]
	);
}

/// A host hands over the metadata its chain registry stored: what
/// `Metadata_metadata_at_version` returns, an `Option` around the bytes, or
/// the bare bytes `state_getMetadata` returns. Both read alike.
#[test]
fn both_forms_of_stored_metadata_give_the_same_version() {
	let (without_signature, with_signature) = asset_hub_pipelines();
	let bare = asset_hub_bytes_with_pipelines(&[with_signature, without_signature]);
	let at_version = Some(bare.clone()).encode();

	assert_eq!(
		[
			version::for_metadata(&bare, &["AsPgas"], TransactionSigning::Never),
			version::for_metadata(&at_version, &["AsPgas"], TransactionSigning::Never),
		],
		[
			Ok(ExtrinsicVersion::V5 { extension_version: 0 }),
			Ok(ExtrinsicVersion::V5 { extension_version: 0 }),
		]
	);
}

/// Bytes that are not metadata are refused, so a host never builds with a
/// version nothing chose. A node serves them, so `[4]` must not take the app
/// down: it reads as an `OpaqueMetadata` of its own length, which
/// `Metadata::decode_from` decodes again without end.
#[test]
fn bytes_that_are_not_metadata_are_refused() {
	for bytes in [None::<Vec<u8>>.encode(), b"not metadata".to_vec(), Some(vec![4_u8]).encode()] {
		std::assert_matches!(
			version::for_metadata(&bytes, &[], TransactionSigning::Never),
			Err(ExtrinsicVersionError::Metadata { .. })
		);
	}
}

/// A V4 transaction has no origin but its signature, so on a runtime only V4
/// can carry, a host gets V4 only when every one of its transactions is
/// signed. An unsigned one would reach the chain with no origin at all.
#[test]
fn only_always_signed_host_transactions_take_v4() {
	let version_for = |signing| version::for_metadata(BULLETIN_METADATA_BYTES, &[], signing);

	assert_eq!(
		[
			version_for(TransactionSigning::Always),
			version_for(TransactionSigning::Sometimes),
			version_for(TransactionSigning::Never),
		],
		[
			Ok(ExtrinsicVersion::V4),
			Err(ExtrinsicVersionError::UnsignedV4),
			Err(ExtrinsicVersionError::UnsignedV4),
		]
	);
}

/// A kind of host transaction can only go on a pipeline that lists every
/// extension it names. On a pipeline without `VerifyMultiSignature`, a kind
/// that is never signed still goes, one that is always signed falls back to
/// V4, and one that is signed only sometimes is refused. A table row that
/// dropped an extension or misstated the signing would send the host's
/// transactions out without their origin or their signature.
#[test]
fn each_host_transaction_needs_what_it_names() {
	let people = pipeline_names(&Metadata::decode_from(PEOPLE).unwrap(), 0).unwrap();
	let (_, asset_hub) = asset_hub_pipelines();
	let kinds = [
		HostTransaction::Coinage,
		HostTransaction::InstallationRegistration,
		HostTransaction::PgasClaim,
		HostTransaction::Resources,
		HostTransaction::StatementStore,
		HostTransaction::PeopleDurable,
	];
	let mut without_signature = Vec::new();
	let mut carried_without = Vec::new();
	for kind in kinds {
		let (base, pipeline, names): (_, _, &[&str]) = match kind {
			HostTransaction::Coinage => (PEOPLE, &people, &["AsCoinage"]),
			HostTransaction::InstallationRegistration => (ASSET_HUB, &asset_hub, &[]),
			HostTransaction::PgasClaim => (ASSET_HUB, &asset_hub, &["AsPgas"]),
			HostTransaction::Resources => (PEOPLE, &people, &["AsResources"]),
			HostTransaction::StatementStore => {
				(PEOPLE, &people, &["AsResources", "RestrictOrigins"])
			},
			HostTransaction::PeopleDurable => (PEOPLE, &people, &["AsCoinage", "AsResources"]),
		};
		let only_pipeline_without = |dropped: &str| {
			let kept: Vec<String> =
				pipeline.iter().filter(|name| *name != dropped).cloned().collect();
			bytes_with_pipelines(base, &[kept])
		};
		without_signature
			.push(kind.extrinsic_version(only_pipeline_without("VerifyMultiSignature")));
		for name in names {
			let version = kind.extrinsic_version(only_pipeline_without(name));
			if !matches!(version, Err(ExtrinsicVersionError::NoFitVersion { .. })) {
				carried_without.push(*name);
			}
		}
	}

	let general = ExtrinsicVersion::V5 { extension_version: 0 };
	assert_eq!(
		(without_signature, carried_without),
		(
			vec![
				Err(ExtrinsicVersionError::UnsignedV4),
				Ok(ExtrinsicVersion::V4),
				Ok(general),
				Ok(general),
				Ok(general),
				Err(ExtrinsicVersionError::UnsignedV4),
			],
			vec![],
		)
	);
}

fn build_on(
	runtime: RuntimeAtBirth,
	signer: Option<&Sr25519Signer>,
	setup: impl FnOnce(ExtrinsicBuilder<'_>) -> ExtrinsicBuilder<'_>,
) -> Result<MortalExtrinsic, ExtrinsicBuildError> {
	let source = OfflineSource::new(H256(GENESIS), runtime);
	let mut builder = source.start_build().with_call(remark());
	if let Some(signer) = signer {
		builder = builder.with_origin(signer);
	}
	build_offline(setup(builder))
}

fn build_error(
	metadata_bytes: &[u8],
	signer: Option<&Sr25519Signer>,
	setup: impl FnOnce(ExtrinsicBuilder<'_>) -> ExtrinsicBuilder<'_>,
) -> ExtrinsicBuildError {
	build_on(runtime(metadata_bytes), signer, setup).unwrap_err()
}

#[test]
fn a_v4_extrinsic_without_a_signer_is_refused() {
	let error =
		build_error(PEOPLE, None, |builder| builder.with_extrinsic_version(ExtrinsicVersion::V4));

	std::assert_matches!(error, ExtrinsicBuildError::Version(ExtrinsicVersionError::UnsignedV4));
}

/// A runtime without V5 leaves an unsigned build only V4, so the error names
/// the missing signer.
#[test]
fn an_unsigned_build_on_a_v4_only_runtime_needs_a_signer() {
	let error = build_error(BULLETIN_METADATA_BYTES, None, |builder| builder);

	std::assert_matches!(error, ExtrinsicBuildError::Version(ExtrinsicVersionError::UnsignedV4));
}

/// The signature is an ordinary extension, so a pipeline that does not list it
/// refuses it by name rather than dropping it in silence.
#[test]
fn a_signer_on_a_pipeline_without_verify_multi_signature_is_refused() {
	let signer = test_signer();
	let v5_zero = ExtrinsicVersion::V5 { extension_version: 0 };
	let error =
		build_error(ASSET_HUB, Some(&signer), |builder| builder.with_extrinsic_version(v5_zero));

	std::assert_matches!(
		error,
		ExtrinsicBuildError::UndeclaredExtension { extension, extension_version: 0, .. }
			if extension == "VerifyMultiSignature"
	);
}

#[test]
fn an_extension_the_pipeline_does_not_list_is_refused() {
	let pgas_v0 = ExtrinsicVersion::V5 { extension_version: 0 };
	let error = build_error(ASSET_HUB, None, |builder| {
		builder
			.with_extension(FixedBytesExtension::explicit_only("AsPgas", vec![0x00]))
			.with_extrinsic_version(pgas_v0)
	});

	std::assert_matches!(
		error, ExtrinsicBuildError::UndeclaredExtension { extension, .. } if extension == "AsPgas"
	);
}

#[test]
fn an_extension_supplied_twice_is_refused() {
	let signer = test_signer();
	let error = build_error(PEOPLE, Some(&signer), |builder| {
		builder
			.with_extension(FixedBytesExtension::explicit_only("RestrictOrigins", vec![0x01]))
			.with_extension(FixedBytesExtension::explicit_only("RestrictOrigins", vec![0x00]))
	});

	std::assert_matches!(
		error, ExtrinsicBuildError::DuplicateExtension { extension } if extension == "RestrictOrigins"
	);
}

/// A value that does not decode as its type would sign one thing and send
/// another; it fails here with the bytes, not at the node.
/// The builder reports the era it signed, so a caller cannot sign another.
#[test]
fn a_supplied_era_is_refused() {
	let signer = test_signer();
	let error = build_error(PEOPLE, Some(&signer), |builder| {
		builder.with_extension(FixedBytesExtension {
			name: "CheckMortality",
			explicit: vec![0x00],
			implicit: GENESIS.to_vec(),
		})
	});

	std::assert_matches!(error, ExtrinsicBuildError::SuppliedMortality);
}

#[test]
fn a_value_that_does_not_match_its_type_is_refused() {
	let signer = test_signer();
	let error = build_error(PEOPLE, Some(&signer), |builder| {
		builder
			.with_extension(FixedBytesExtension::explicit_only("RestrictOrigins", vec![0x00, 0x00]))
	});

	std::assert_matches!(
		error,
		ExtrinsicBuildError::ExtensionShape { extension, value: "explicit", .. } if extension == "RestrictOrigins"
	);
}

#[test]
fn a_build_without_a_call_is_refused() {
	let source = people();

	std::assert_matches!(build_offline(source.start_build()), Err(ExtrinsicBuildError::NoCall));
}

/// A call the runtime does not have fails by its pallet and call name, before
/// anything is signed.
#[test]
fn a_call_the_runtime_does_not_have_is_refused() {
	let source = people();
	let unknown = tx("NoSuchPallet", "no_such_call", Vec::<Value>::new());

	let error = build_offline(source.start_build().with_call(unknown)).unwrap_err();

	std::assert_matches!(
		error,
		ExtrinsicBuildError::Call { pallet, call, .. } if pallet == "NoSuchPallet" && call == "no_such_call"
	);
}

/// The signature `VerifyMultiSignature` carries in a V5 `extrinsic` whose
/// pipeline puts it right after an empty first extension, as People's does.
fn v5_signature(extrinsic: &[u8], metadata: &Metadata) -> VerifySignatureDetails<SubstrateConfig> {
	let mut input = extrinsic;
	Compact::<u32>::decode(&mut input).unwrap();
	let [0x45, 0, ref values @ ..] = *input else {
		panic!("expected a V5 general extrinsic on pipeline 0");
	};
	let pipeline = metadata.extrinsic_extension_info(Some(0)).unwrap();
	let declared = pipeline
		.extension_ids
		.iter()
		.find(|declared| declared.name == "VerifyMultiSignature");
	let mut cursor = values;
	VerifySignatureDetails::decode_as_type(&mut cursor, declared.unwrap().id, metadata.types())
		.unwrap()
}

/// A V5 signature covers the extensions after `VerifyMultiSignature`, as the
/// node recomputes them; signing anything else is a `BadProof`. The hash is
/// the implication after `VerifyMultiSignature` for this call.
#[test]
fn a_signed_v5_extrinsic_signs_the_implication_after_verify_multi_signature() {
	let expected: [u8; 32] =
		hex::decode("ca6c57e219f83af09cc9415326fa2cf3f120d0497c4e172c44da0c289ba3b042")
			.unwrap()
			.try_into()
			.unwrap();
	let signer = test_signer();

	let source = people();
	let builder = source.start_build().with_call(remark()).with_origin(&signer).with_nonce(0);
	let built = build_offline(builder).unwrap();
	let metadata = Metadata::decode_from(PEOPLE).unwrap();

	let VerifySignatureDetails::Signed { signature, account } =
		v5_signature(built.extrinsic.bytes(), &metadata)
	else {
		panic!("expected a Signed VerifyMultiSignature");
	};
	assert_eq!(account, signer.account_id());
	assert!(verifies(&signer, &expected, &signature));
}

/// `CheckGenesis` signs the genesis the build was given, so a node reporting
/// another chain's genesis cannot make the extrinsic valid there.
#[test]
fn the_implication_carries_the_given_genesis() {
	let configured = H256([0x5c; 32]);
	let seen = Arc::new(Mutex::new(None));
	let source = OfflineSource::new(configured, runtime(PEOPLE));
	let builder = source
		.start_build()
		.with_call(remark())
		.with_extension(RecordingExtension {
			name: "AsResources",
			explicit: vec![0x00],
			seen: seen.clone(),
		})
		.with_extrinsic_version(ExtrinsicVersion::V5 { extension_version: 0 });
	build_offline(builder).unwrap();

	let implication = seen.lock().unwrap().clone().unwrap();
	let carries_configured = implication
		.encoded()
		.array_windows::<32>()
		.any(|window| window == configured.0.as_slice());
	assert!(carries_configured);
}

fn asset_hub_value_type(name: &str, implicit: bool) -> u32 {
	let metadata = Metadata::decode_from(ASSET_HUB).unwrap();
	let pipeline = metadata.extrinsic_extension_info(Some(1)).unwrap();
	let declared = pipeline.extension_ids.iter().find(|declared| declared.name == name).unwrap();
	if implicit { declared.implicit_id } else { declared.id }
}

/// An unset extension is `None` when its value is an `Option`, nothing when
/// its type is empty, and otherwise has no default, so the build names it.
#[test]
fn only_empty_and_option_extensions_have_an_unset_default() {
	let metadata = Metadata::decode_from(ASSET_HUB).unwrap();
	let types = metadata.types();
	let as_pgas = asset_hub_value_type("AsPgas", false);
	let check_weight = asset_hub_value_type("CheckWeight", false);
	let restrict_origins = asset_hub_value_type("RestrictOrigins", false);

	assert_eq!(default_value_for_type(as_pgas, types), Some(vec![0x00]));
	assert_eq!(default_value_for_type(check_weight, types), Some(Vec::new()));
	assert_eq!(default_value_for_type(restrict_origins, types), None);
}

/// Bulletin's runtime accepts only V4, so pinning V5 there fails by name
/// rather than producing bytes the node rejects.
#[test]
fn a_version_the_runtime_does_not_accept_is_refused() {
	let signer = test_signer();
	let v5 = ExtrinsicVersion::V5 { extension_version: 0 };
	let source = bulletin();
	let builder = source
		.start_build()
		.with_call(remark())
		.with_origin(&signer)
		.with_nonce(0)
		.with_extrinsic_version(v5);

	let error = build_offline(builder).unwrap_err();

	std::assert_matches!(
		error, ExtrinsicBuildError::UnsupportedVersion { supported, .. } if supported == [4]
	);
}

/// A node checks a V4 signature against the implication itself up to 256
/// bytes and against its Blake2-256 hash beyond that. The builder,
/// `createTransaction`'s V4 path and `signPayload` all sign what this returns,
/// so a boundary off by one fails every signature of exactly that length.
#[test]
fn a_v4_signer_payload_is_hashed_only_past_256_bytes() {
	let at_limit = vec![7; 256];
	let past_limit = vec![7; 257];

	let signer_payloads = [&at_limit, &past_limit].map(|encoded| {
		InheritedImplication::new(encoded.clone(), ExtrinsicVersion::V4).signer_payload()
	});

	assert_eq!(signer_payloads, [at_limit, blake2_256(&past_limit).to_vec()]);
}

/// The encoded value of the extension `name` in `extrinsic`.
fn extension_value(extrinsic: &[u8], metadata: &Metadata, name: &str) -> Vec<u8> {
	let decoded = decode_extrinsic(&mut &extrinsic[..], metadata, metadata.types()).unwrap();
	let extensions = decoded.transaction_extension_payload().unwrap();
	let extension = extensions.iter().find(|extension| extension.name() == name).unwrap();
	extrinsic[extension.range()].to_vec()
}

/// The gateway refuses a registration whose extrinsic does not restrict
/// origins, so the gateway origin sets `RestrictOrigins` itself and no caller
/// can forget it.
#[test]
fn a_gateway_origin_restricts_origins() {
	let who = test_signer();
	let authorizer = AsDotnsGatewayExtension {
		ring_proof: vec![0xEE; 785],
		ring_index: 0,
		revision: 0,
		who: &who,
	};
	let source = OfflineSource::new(H256(GENESIS), runtime(ASSET_HUB));
	let builder = source.start_build().with_call(remark()).with_origin(&authorizer);

	let built = build_offline(builder).unwrap();

	let metadata = Metadata::decode_from(ASSET_HUB).unwrap();
	assert_eq!(extension_value(built.extrinsic.bytes(), &metadata, "RestrictOrigins"), [1]);
}
