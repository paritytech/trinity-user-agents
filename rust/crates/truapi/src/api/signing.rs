//! Unified [`Signing`] trait.

use crate::{
	CallContext, CallError,
	versioned::signing::{
		HostCreateAndSubmitTransactionError, HostCreateAndSubmitTransactionRequest,
		HostCreateAndSubmitTransactionResponse, HostCreateTransactionError,
		HostCreateTransactionResponse, HostCreateTransactionWithLegacyAccountError,
		HostCreateTransactionWithLegacyAccountResponse, HostSignPayloadError,
		HostSignPayloadRequest, HostSignPayloadResponse, HostSignPayloadWithLegacyAccountError,
		HostSignPayloadWithLegacyAccountRequest, HostSignPayloadWithLegacyAccountResponse,
		HostSignRawError, HostSignRawRequest, HostSignRawResponse,
		HostSignRawWithLegacyAccountError, HostSignRawWithLegacyAccountRequest,
		HostSignRawWithLegacyAccountResponse, LegacyAccountTxPayload, ProductAccountTxPayload,
	},
	wire, wire_trait,
};

/// Signing operations.
#[wire_trait(id = 13)]
#[async_trait::async_trait]
pub trait Signing: Send + Sync {
	/// Construct a transaction for a product account.
	///
	/// Served locally without a user confirmation when an RFC-0010 `AutoSigning`
	/// grant covers the account; otherwise each call is confirmed by the user.
	///
	/// Under Extrinsic V5, omitting `VerifyMultiSignature` from `extensions`
	/// lets the host sign with the signer's key. Listing it — as `Disabled`,
	/// with a proof in a later extension — encodes the given bytes verbatim and
	/// returns an unsigned transaction.
	///
	/// `txExtVersion` is the version of the transaction extensions in
	/// `extensions`, as the runtime numbers them. The host picks the extrinsic
	/// format from it. V4 always uses version 0, so a non-zero version builds a
	/// V5 general transaction. Version 0 builds V5 when it includes
	/// `VerifyMultiSignature`, and a signed V4 transaction otherwise.
	///
	/// The host signs `callData` exactly as given.
	///
	/// Fails as `ChainUnavailable` when the chain stays unreachable, such as
	/// during a halt. Nothing was signed, so the call can be retried. Bound the
	/// attempts, and expect a confirmed call to prompt again. When the paired
	/// wallet builds the transaction, it reports this only if it answers
	/// through the TrUAPI core. Other and older wallets report it as `Unknown`.
	///
	/// ```ts
	/// const productContext = await truapi.system.getProductContext();
	/// assert(productContext.isOk(), "getProductContext failed:", productContext);
	///
	/// const people = await truapi.chain.getChainInfo({ chain: "People" });
	/// assert(people.isOk(), "getChainInfo failed:", people);
	///
	/// const payload = await buildCreateTransactionPayload({
	///   signer: {
	///     dotNsIdentifier: productContext.value.productId,
	///     derivationIndex: { tag: "Index", value: 0 },
	///   },
	///   genesisHash: people.value.genesisHash,
	///   callData: "0x000000",
	/// });
	/// assert(payload.isOk(), "buildCreateTransactionPayload failed:", payload);
	///
	/// const result = await truapi.signing.createTransaction(payload.value);
	/// assert(result.isOk(), "createTransaction failed:", result);
	/// console.log("transaction created:", result.value);
	/// ```
	#[wire(id = 0)]
	async fn create_transaction(
		&self,
		_cx: &CallContext,
		_request: ProductAccountTxPayload,
	) -> Result<HostCreateTransactionResponse, CallError<HostCreateTransactionError>> {
		Err(CallError::unavailable())
	}

	/// Construct a transaction for a non-product (legacy) account.
	///
	/// The V5 `VerifyMultiSignature` rule is the same as
	/// [`Signing::create_transaction`]: omit it and the host signs, list it and
	/// the given bytes are used with no host signature.
	///
	/// ```ts
	/// const productContext = await truapi.system.getProductContext();
	/// assert(productContext.isOk(), "getProductContext failed:", productContext);
	///
	/// const people = await truapi.chain.getChainInfo({ chain: "People" });
	/// assert(people.isOk(), "getChainInfo failed:", people);
	///
	/// const accountResult = await truapi.account.getAccount({
	///   productAccountId: {
	///     dotNsIdentifier: productContext.value.productId,
	///     derivationIndex: { tag: "Index", value: 0 },
	///   },
	/// });
	/// assert(accountResult.isOk(), "getAccount failed:", accountResult);
	///
	/// const payload = await buildCreateTransactionPayload({
	///   signer: {
	///     dotNsIdentifier: productContext.value.productId,
	///     derivationIndex: { tag: "Index", value: 0 },
	///   },
	///   genesisHash: people.value.genesisHash,
	///   callData: "0x000000",
	/// });
	/// assert(payload.isOk(), "buildCreateTransactionPayload failed:", payload);
	///
	/// const result = await truapi.signing.createTransactionWithLegacyAccount({
	///   ...payload.value,
	///   signer: accountResult.value.account.publicKey,
	/// });
	/// assert(result.isOk(), "createTransactionWithLegacyAccount failed:", result);
	/// console.log("transaction created:", result.value);
	/// ```
	#[wire(id = 1)]
	async fn create_transaction_with_legacy_account(
		&self,
		_cx: &CallContext,
		_request: LegacyAccountTxPayload,
	) -> Result<
		HostCreateTransactionWithLegacyAccountResponse,
		CallError<HostCreateTransactionWithLegacyAccountError>,
	> {
		Err(CallError::unavailable())
	}

	/// Sign raw bytes with a non-product account.
	///
	/// ```ts
	/// const accountsResult = await truapi.account.getLegacyAccounts();
	/// assert(accountsResult.isOk(), "getLegacyAccounts failed:", accountsResult);
	/// const identityAccount =
	///   accountsResult.value.accounts.find((account) => account.name === "Identity") ??
	///   accountsResult.value.accounts[0];
	/// assert(identityAccount, "no legacy accounts available");
	///
	/// const result = await truapi.signing.signRawWithLegacyAccount({
	///   signer: identityAccount.publicKey,
	///   payload: {
	///     tag: "Bytes",
	///     value: { bytes: "0x48656c6c6f" },
	///   },
	/// });
	/// assert(result.isOk(), "signRawWithLegacyAccount failed:", result);
	/// console.log("raw bytes signed:", result.value);
	/// ```
	#[wire(id = 2)]
	async fn sign_raw_with_legacy_account(
		&self,
		_cx: &CallContext,
		_request: HostSignRawWithLegacyAccountRequest,
	) -> Result<HostSignRawWithLegacyAccountResponse, CallError<HostSignRawWithLegacyAccountError>>
	{
		Err(CallError::unavailable())
	}

	/// Sign an extrinsic payload with a non-product account.
	///
	/// ```ts
	/// const productContext = await truapi.system.getProductContext();
	/// assert(productContext.isOk(), "getProductContext failed:", productContext);
	///
	/// const assetHub = await truapi.chain.getChainInfo({ chain: "AssetHub" });
	/// assert(assetHub.isOk(), "getChainInfo failed:", assetHub);
	///
	/// const accountResult = await truapi.account.getAccount({
	///   productAccountId: {
	///     dotNsIdentifier: productContext.value.productId,
	///     derivationIndex: { tag: "Index", value: 0 },
	///   },
	/// });
	/// assert(accountResult.isOk(), "getAccount failed:", accountResult);
	///
	/// const result = await truapi.signing.signPayloadWithLegacyAccount({
	///   signer: accountResult.value.account.publicKey,
	///   payload: {
	///     blockHash: "0xd6eec26135305a8ad257a20d003357284c8aa03d0bdb2b357ab0a22371e11ef2",
	///     blockNumber: "0x00000000",
	///     era: "0x00",
	///     genesisHash: assetHub.value.genesisHash,
	///     method: "0x00003448656c6c6f2c20776f726c6421",
	///     nonce: "0x00000000",
	///     signedExtensions: [],
	///     specVersion: "0x00000000",
	///     tip: "0x00000000000000000000000000000000",
	///     transactionVersion: "0x00000000",
	///     version: 4,
	///   },
	/// });
	/// assert(result.isOk(), "signPayloadWithLegacyAccount failed:", result);
	/// console.log("payload signed:", result.value);
	/// ```
	#[wire(id = 3)]
	async fn sign_payload_with_legacy_account(
		&self,
		_cx: &CallContext,
		_request: HostSignPayloadWithLegacyAccountRequest,
	) -> Result<
		HostSignPayloadWithLegacyAccountResponse,
		CallError<HostSignPayloadWithLegacyAccountError>,
	> {
		Err(CallError::unavailable())
	}

	/// Sign raw bytes or a message.
	///
	/// Served locally without a user confirmation when an RFC-0010 `AutoSigning`
	/// grant covers the account; otherwise each call is confirmed by the user.
	///
	/// ```ts
	/// const productContext = await truapi.system.getProductContext();
	/// assert(productContext.isOk(), "getProductContext failed:", productContext);
	///
	/// const result = await truapi.signing.signRaw({
	///   account: { dotNsIdentifier: productContext.value.productId, derivationIndex: { tag: "Index", value: 0 } },
	///   payload: {
	///     tag: "Bytes",
	///     value: {
	///       bytes: "0x48656c6c6f2c20776f726c6421",
	///     },
	///   },
	/// });
	/// assert(result.isOk(), "signRaw failed:", result);
	/// console.log("raw bytes signed:", result.value);
	/// ```
	#[wire(id = 4)]
	async fn sign_raw(
		&self,
		_cx: &CallContext,
		_request: HostSignRawRequest,
	) -> Result<HostSignRawResponse, CallError<HostSignRawError>> {
		Err(CallError::unavailable())
	}

	/// Sign an extrinsic payload.
	///
	/// Served locally without a user confirmation when an RFC-0010 `AutoSigning`
	/// grant covers the account; otherwise each call is confirmed by the user.
	///
	/// ```ts
	/// const productContext = await truapi.system.getProductContext();
	/// assert(productContext.isOk(), "getProductContext failed:", productContext);
	///
	/// const assetHub = await truapi.chain.getChainInfo({ chain: "AssetHub" });
	/// assert(assetHub.isOk(), "getChainInfo failed:", assetHub);
	///
	/// const result = await truapi.signing.signPayload({
	///   account: { dotNsIdentifier: productContext.value.productId, derivationIndex: { tag: "Index", value: 0 } },
	///   payload: {
	///     blockHash: "0xd6eec26135305a8ad257a20d003357284c8aa03d0bdb2b357ab0a22371e11ef2",
	///     blockNumber: "0x00000000",
	///     era: "0x00",
	///     genesisHash: assetHub.value.genesisHash,
	///     method: "0x00003448656c6c6f2c20776f726c6421",
	///     nonce: "0x00000000",
	///     signedExtensions: [],
	///     specVersion: "0x00000000",
	///     tip: "0x00000000000000000000000000000000",
	///     transactionVersion: "0x00000000",
	///     version: 4,
	///   },
	/// });
	/// assert(result.isOk(), "signPayload failed:", result);
	/// console.log("payload signed:", result.value);
	/// ```
	#[wire(id = 5)]
	async fn sign_payload(
		&self,
		_cx: &CallContext,
		_request: HostSignPayloadRequest,
	) -> Result<HostSignPayloadResponse, CallError<HostSignPayloadError>> {
		Err(CallError::unavailable())
	}

	/// Sign the supplied data without adding or removing a watermark.
	///
	/// Temporary compatibility API for runtime ownership proofs, including the
	/// 32-byte Resources alias used by Humanity. Payload decoding matches
	/// watermarked signing, but the decoded bytes are signed exactly as supplied.
	/// This permits transaction-shaped data and requires signing authorization
	/// and explicit user confirmation.
	///
	/// @deprecated Temporary unwatermarked signing; migrate to watermarked signing when the runtime supports it. This API will be removed. See <https://github.com/paritytech/trinity-user-agents/issues/612>
	///
	/// ```ts
	/// const productContext = await truapi.system.getProductContext();
	/// assert(productContext.isOk(), "getProductContext failed:", productContext);
	///
	/// const result = await truapi.signing.signRawUnwatermarkedDeprecated({
	///   account: { dotNsIdentifier: productContext.value.productId, derivationIndex: { tag: "Index", value: 0 } },
	///   payload: {
	///     tag: "Bytes",
	///     value: {
	///       bytes: "0x1111111111111111111111111111111111111111111111111111111111111111",
	///     },
	///   },
	/// });
	/// assert(result.isOk(), "signRawUnwatermarkedDeprecated failed:", result);
	/// console.log("raw bytes signed:", result.value);
	/// ```
	#[deprecated(
		note = "Temporary unwatermarked signing; migrate to watermarked signing when the runtime supports it. This API will be removed. See https://github.com/paritytech/trinity-user-agents/issues/612"
	)]
	#[wire(id = 6)]
	async fn sign_raw_unwatermarked_deprecated(
		&self,
		_cx: &CallContext,
		_request: HostSignRawRequest,
	) -> Result<HostSignRawResponse, CallError<HostSignRawError>> {
		Err(CallError::unavailable())
	}

	/// Sign the supplied data without adding or removing a watermark.
	///
	/// Temporary compatibility API for runtime ownership proofs, including the
	/// 32-byte Resources alias used by Humanity. Payload decoding matches
	/// watermarked signing, but the decoded bytes are signed exactly as supplied.
	/// This permits transaction-shaped data and requires signing authorization
	/// and explicit user confirmation.
	///
	/// @deprecated Temporary unwatermarked signing; migrate to watermarked signing when the runtime supports it. This API will be removed. See <https://github.com/paritytech/trinity-user-agents/issues/612>
	///
	/// ```ts
	/// const accountsResult = await truapi.account.getLegacyAccounts();
	/// assert(accountsResult.isOk(), "getLegacyAccounts failed:", accountsResult);
	/// const identityAccount =
	///   accountsResult.value.accounts.find((account) => account.name === "Identity") ??
	///   accountsResult.value.accounts[0];
	/// assert(identityAccount, "no legacy accounts available");
	///
	/// const result = await truapi.signing.signRawUnwatermarkedDeprecatedWithLegacyAccount({
	///   signer: identityAccount.publicKey,
	///   payload: {
	///     tag: "Bytes",
	///     value: { bytes: "0x1111111111111111111111111111111111111111111111111111111111111111" },
	///   },
	/// });
	/// assert(result.isOk(), "signRawUnwatermarkedDeprecatedWithLegacyAccount failed:", result);
	/// console.log("raw bytes signed:", result.value);
	/// ```
	#[deprecated(
		note = "Temporary unwatermarked signing; migrate to watermarked signing when the runtime supports it. This API will be removed. See https://github.com/paritytech/trinity-user-agents/issues/612"
	)]
	#[wire(id = 7)]
	async fn sign_raw_unwatermarked_deprecated_with_legacy_account(
		&self,
		_cx: &CallContext,
		_request: HostSignRawWithLegacyAccountRequest,
	) -> Result<HostSignRawWithLegacyAccountResponse, CallError<HostSignRawWithLegacyAccountError>>
	{
		Err(CallError::unavailable())
	}

	/// Hand the host a call for `origin`, under the caller's group and key.
	///
	/// The host decodes `callData` against the metadata of the chain
	/// `genesisHash` names, Asset Hub or People, and asks the user to confirm
	/// the call unless `origin` is one of the caller's own accounts. The host
	/// does not register, sign, broadcast or retry the call yet. An approved
	/// call answers `Ok`, and nothing reaches the chain. Only a signing host
	/// outside the browser serves the call. Other hosts answer `Unsupported`.
	///
	/// ```ts
	/// const productContext = await truapi.system.getProductContext();
	/// assert(productContext.isOk(), "getProductContext failed:", productContext);
	///
	/// const people = await truapi.chain.getChainInfo({ chain: "People" });
	/// assert(people.isOk(), "getChainInfo failed:", people);
	///
	/// const result = await truapi.signing.createAndSubmitTransaction({
	///   name: { group: "example", key: `remark-${Date.now()}` },
	///   origin: {
	///     tag: "ProductAccount",
	///     value: {
	///       dotNsIdentifier: productContext.value.productId,
	///       derivationIndex: { tag: "Index", value: 0 },
	///     },
	///   },
	///   genesisHash: people.value.genesisHash,
	///   callData: "0x000000",
	///   retryRules: { maxRetries: 1, deadline: undefined, retryOn: { expired: true, rejected: true } },
	/// });
	/// assert(result.isOk(), "createAndSubmitTransaction failed:", result);
	/// console.log("transaction handed over");
	/// ```
	#[wire(id = 8)]
	async fn create_and_submit_transaction(
		&self,
		_cx: &CallContext,
		_request: HostCreateAndSubmitTransactionRequest,
	) -> Result<
		HostCreateAndSubmitTransactionResponse,
		CallError<HostCreateAndSubmitTransactionError>,
	> {
		Err(CallError::unavailable())
	}
}
