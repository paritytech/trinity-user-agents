package io.paritytech.polkadotapp.feature_products_impl.domain.truapi

import io.novasama.substrate_sdk_android.extensions.fromHex
import io.novasama.substrate_sdk_android.ss58.SS58Encoder.toAccountId
import io.paritytech.polkadotapp.common.domain.model.toDataByteArray
import io.paritytech.polkadotapp.feature_account_api.domain.derivation.DerivationIndex32
import io.paritytech.polkadotapp.feature_products_api.domain.accountsProtocol.VrfTranscriptItem
import io.paritytech.polkadotapp.feature_products_api.model.ProductAccountId
import io.paritytech.polkadotapp.feature_products_api.model.signing.RawPayloadContent
import io.paritytech.polkadotapp.feature_products_api.model.signing.SignerPayloadJson
import io.paritytech.polkadotapp.feature_products_api.model.signing.SigningAccount
import io.paritytech.polkadotapp.feature_products_api.model.signing.SigningRawLegacyPayload
import io.paritytech.polkadotapp.feature_products_api.model.signing.SigningRawPayload
import io.paritytech.polkadotapp.feature_products_api.model.signing.SigningRequestBody
import io.paritytech.polkadotapp.feature_products_api.model.signing.createTransaction.TxPayload
import io.paritytech.polkadotapp.feature_transactions.api.data.extensions.EncodedTransactionExtensionValue
import uniffi.truapi.AllocatableResource
import uniffi.truapi.CreateTransactionReview
import uniffi.truapi.DerivationIndex
import uniffi.truapi.HonourAction
import uniffi.truapi.HonourDirection
import uniffi.truapi.HonourNotice
import uniffi.truapi.HonourRemovedVote
import uniffi.truapi.HonourSheet
import uniffi.truapi.HonourSubject
import uniffi.truapi.HostSignPayloadData
import uniffi.truapi.LegacySigningAccount
import uniffi.truapi.NftPurseDrainDestination
import uniffi.truapi.NftPurseOwner
import uniffi.truapi.ProductId
import uniffi.truapi.RawPayload
import uniffi.truapi.RingLocation
import uniffi.truapi.SignPayloadReview
import uniffi.truapi.SignRawReview
import uniffi.truapi.SignVrfReview
import uniffi.truapi.TxPayloadExtension
import uniffi.truapi.UserConfirmationReview
import uniffi.truapi.ProductAccountId as NativeProductAccountId

/**
 * Maps a core [UserConfirmationReview] onto the prompt the app shows for it.
 *
 * Exhaustive on purpose, with no catch-all: a variant added upstream must break
 * this compile rather than silently become a denial, which is how seven of the
 * eleven variants were being refused.
 */
fun UserConfirmationReview.toConfirmation(callingProductId: ProductId?): TrUAPIConfirmation = when (this) {
    is UserConfirmationReview.SignPayload ->
        TrUAPIConfirmation.Signing(callingProductId, v1.toSigningRequestBody(), v1.signingAccount())
    is UserConfirmationReview.SignRaw ->
        TrUAPIConfirmation.Signing(callingProductId, v1.toSigningRequestBody(), v1.signingAccount())
    is UserConfirmationReview.CreateTransaction ->
        TrUAPIConfirmation.Signing(callingProductId, v1.toSigningRequestBody(), v1.signingAccount())
    is UserConfirmationReview.SignVrf ->
        TrUAPIConfirmation.Signing(
            v1.callingProductId,
            v1.toSigningRequestBody(),
            SigningAccount.Product(v1.request.account.toDomain()),
        )

    is UserConfirmationReview.StatementStoreProductSign ->
        TrUAPIConfirmation.StatementSign(
            requesterProductId = v1.account.dotNsIdentifier,
            payloadSize = v1.payload.size,
        )

    is UserConfirmationReview.AccountAlias ->
        TrUAPIConfirmation.AccountAlias(
            requesterProductId = v1.callingProductId,
            proofContext = v1.context.productId,
            ring = v1.ringLocation.describe(),
        )

    is UserConfirmationReview.CreateProof ->
        TrUAPIConfirmation.CreateProof(
            requesterProductId = v1.callingProductId,
            proofContext = v1.context.productId,
            ring = v1.ringLocation.describe(),
            messageSize = v1.message.size,
        )

    is UserConfirmationReview.IdentityDisclosure ->
        TrUAPIConfirmation.IdentityDisclosure(requesterProductId = v1.productId)

    is UserConfirmationReview.ResourceAllocation ->
        TrUAPIConfirmation.ResourceAllocation(
            requesterProductId = v1.callingProductId,
            resources = v1.resources.map { it.describe() },
        )

    is UserConfirmationReview.AccountAccess ->
        TrUAPIConfirmation.AccountAccess(
            requesterProductId = v1.requestingProductId,
            targetProductId = v1.targetProductId,
        )

    is UserConfirmationReview.ProductSubtree ->
        TrUAPIConfirmation.ProductSubtree(requesterProductId = v1.productId)

    is UserConfirmationReview.NftPurseDrain ->
        TrUAPIConfirmation.NftPurseDrain(
            requesterProductId = v1.callingProductId,
            fromPurse = v1.fromPurse,
            ownerProductId = (v1.owner as? NftPurseOwner.Product)?.v1,
            itemCount = v1.itemCount,
            destination = v1.destination.toDomain(),
        )

    is UserConfirmationReview.Honour ->
        TrUAPIConfirmation.Honour(
            requesterProductId = v1.callingProductId,
            subject = when (val subject = v1.subject) {
                is HonourSubject.Product -> subject.v1
            },
            action = when (val action = v1.action) {
                is HonourAction.Vote -> TrUAPIConfirmation.Honour.Action.Vote(action.v1.toDomain())
                HonourAction.Clear -> TrUAPIConfirmation.Honour.Action.Clear
            },
            sheet = v1.sheet.toDomain(),
        )
}

private fun HonourDirection.toDomain() = when (this) {
    HonourDirection.UP -> TrUAPIConfirmation.Honour.Direction.UP
    HonourDirection.DOWN -> TrUAPIConfirmation.Honour.Direction.DOWN
}

private fun HonourSheet.toDomain(): TrUAPIConfirmation.Honour.Sheet = when (this) {
    is HonourSheet.Confirm -> TrUAPIConfirmation.Honour.Sheet.Confirm(
        removed = removed?.toDomain(),
    )
    is HonourSheet.Notice -> TrUAPIConfirmation.Honour.Sheet.Notice(reason.toDomain())
}

private fun HonourRemovedVote.toDomain(): TrUAPIConfirmation.Honour.RemovedVote = when (this) {
    is HonourRemovedVote.ThisSubject -> TrUAPIConfirmation.Honour.RemovedVote.ThisSubject(direction.toDomain(), voteTime)
    is HonourRemovedVote.OtherSubject -> TrUAPIConfirmation.Honour.RemovedVote.OtherSubject(direction.toDomain(), voteTime)
}

private fun HonourNotice.toDomain(): TrUAPIConfirmation.Honour.Reason = when (this) {
    HonourNotice.AlreadyVoted -> TrUAPIConfirmation.Honour.Reason.AlreadyVoted
    is HonourNotice.ChangeTooSoon -> TrUAPIConfirmation.Honour.Reason.ChangeTooSoon(availableAt)
    is HonourNotice.NoPointAvailable -> TrUAPIConfirmation.Honour.Reason.NoPointAvailable(availableAt)
    HonourNotice.NotVoted -> TrUAPIConfirmation.Honour.Reason.NotVoted
    is HonourNotice.ClearTooSoon -> TrUAPIConfirmation.Honour.Reason.ClearTooSoon(availableAt)
    HonourNotice.InProgress -> TrUAPIConfirmation.Honour.Reason.InProgress
    HonourNotice.NotEligible -> TrUAPIConfirmation.Honour.Reason.NotEligible
}

@OptIn(ExperimentalStdlibApi::class)
private fun NftPurseDrainDestination.toDomain(): TrUAPIConfirmation.NftPurseDrain.Destination = when (this) {
    is NftPurseDrainDestination.Purse -> TrUAPIConfirmation.NftPurseDrain.Destination.Purse(purse)
    is NftPurseDrainDestination.ExternalKey -> TrUAPIConfirmation.NftPurseDrain.Destination.ExternalKey(key.toHexString())
    NftPurseDrainDestination.Cheque -> TrUAPIConfirmation.NftPurseDrain.Destination.Cheque
    NftPurseDrainDestination.Refund -> TrUAPIConfirmation.NftPurseDrain.Destination.Refund
}

@OptIn(ExperimentalStdlibApi::class)
private fun RingLocation.describe(): String = chainId.toHexString()

private fun AllocatableResource.describe(): String = when (this) {
    is AllocatableResource.StatementStoreAllowance -> "statement-store allowance"
    is AllocatableResource.BulletinAllowance -> "bulletin allowance"
    is AllocatableResource.SmartContractAllowance -> "smart-contract allowance"
    is AllocatableResource.AutoSigning -> "auto-signing"
}

private fun NativeProductAccountId.toDomain(): ProductAccountId = ProductAccountId(
    productId = dotNsIdentifier,
    index = derivationIndex.toDomain()
        .getOrElse { throw UnsupportedReviewException("raw derivation index must be 32 bytes") },
)

/** The core's derivation index as the app's; only a raw one of the wrong length fails. */
internal fun DerivationIndex.toDomain(): Result<DerivationIndex32> = when (this) {
    is DerivationIndex.Index -> Result.success(DerivationIndex32.fromUInt(v1))
    is DerivationIndex.Raw -> DerivationIndex32.fromBytes(v1.toDataByteArray())
}

private fun <Signer> HostSignPayloadData.toSignerPayloadJson(account: Signer) = SignerPayloadJson(
    account = account,
    blockHash = blockHash,
    blockNumber = blockNumber,
    era = era,
    genesisHash = genesisHash,
    method = method,
    nonce = nonce,
    specVersion = specVersion,
    tip = tip,
    transactionVersion = transactionVersion,
    signedExtensions = signedExtensions,
    version = version.toInt(),
    assetId = assetId,
    metadataHash = metadataHash,
    mode = mode?.toInt(),
    withSignedTransaction = withSignedTransaction,
)

private fun SignPayloadReview.toSigningRequestBody(): SigningRequestBody = when (this) {
    is SignPayloadReview.Product ->
        SigningRequestBody.Transaction(request.payload.toSignerPayloadJson(request.account.toDomain()))
    is SignPayloadReview.LegacyAccount ->
        SigningRequestBody.TransactionLegacy(
            request.payload.toSignerPayloadJson(request.signer.parseLegacySigner().toDataByteArray()),
        )
}

private fun SignPayloadReview.signingAccount(): SigningAccount = when (this) {
    is SignPayloadReview.Product -> SigningAccount.Product(request.account.toDomain())
    is SignPayloadReview.LegacyAccount -> SigningAccount.Product(account.toDomain())
}

private fun SignRawReview.signingAccount(): SigningAccount = when (this) {
    is SignRawReview.Product -> SigningAccount.Product(request.account.toDomain())
    is SignRawReview.LegacyAccount -> account.toDomain()
}

private fun CreateTransactionReview.signingAccount(): SigningAccount = when (this) {
    is CreateTransactionReview.Product -> SigningAccount.Product(payload.signer.toDomain())
    is CreateTransactionReview.LegacyAccount -> account.toDomain()
}

private fun LegacySigningAccount.toDomain(): SigningAccount = when (this) {
    LegacySigningAccount.Identity -> SigningAccount.IdentityAccount
    is LegacySigningAccount.Product -> SigningAccount.Product(v1.toDomain())
}

private fun RawPayload.toContent(): RawPayloadContent = when (this) {
    is RawPayload.Bytes -> RawPayloadContent.Bytes(bytes)
    is RawPayload.Payload -> RawPayloadContent.Payload(payload)
}

/**
 * An unwatermarked payload carries no `<Bytes>` protection, so a signature over it can authorize a
 * transaction; the core requires a host to say so. This sheet shows a raw payload as an ordinary
 * message and has nowhere to put that warning, and carrying the flag into the domain model would
 * reach the SSO SCALE mappers, which encode a wire message to the paired wallet. So the request is
 * refused rather than presented as the harmless thing it is not; a sheet that can warn lifts this.
 */
private fun SignRawReview.toSigningRequestBody(): SigningRequestBody = when (this) {
    is SignRawReview.Product -> {
        requireWatermark(watermarked)
        SigningRequestBody.Raw(SigningRawPayload(request.account.toDomain(), request.payload.toContent()))
    }
    is SignRawReview.LegacyAccount -> {
        requireWatermark(watermarked)
        SigningRequestBody.RawLegacy(
            SigningRawLegacyPayload(request.signer.parseLegacySigner().toDataByteArray(), request.payload.toContent()),
        )
    }
}

private fun requireWatermark(watermarked: Boolean) {
    if (!watermarked) throw UnsupportedReviewException("raw payload without transaction-payload protection")
}

private fun TxPayloadExtension.toDomain() = EncodedTransactionExtensionValue(
    id = id,
    // Rust: `additional_signed` = implicit (signed, not in body);
    //       `extra` = explicit (in extrinsic body).
    implicit = additionalSigned.toDataByteArray(),
    explicit = extra.toDataByteArray(),
)

private fun CreateTransactionReview.toSigningRequestBody(): SigningRequestBody = when (this) {
    is CreateTransactionReview.Product -> SigningRequestBody.CreateTransaction(
        TxPayload(
            signer = payload.signer.toDomain(),
            genesisHash = payload.genesisHash.toDataByteArray(),
            callData = payload.callData.toDataByteArray(),
            extensions = payload.extensions.map { it.toDomain() },
            txExtVersion = payload.txExtVersion,
        ),
    )
    is CreateTransactionReview.LegacyAccount -> SigningRequestBody.CreateTransactionLegacy(
        TxPayload(
            signer = payload.signer.toDataByteArray(),
            genesisHash = payload.genesisHash.toDataByteArray(),
            callData = payload.callData.toDataByteArray(),
            extensions = payload.extensions.map { it.toDomain() },
            txExtVersion = payload.txExtVersion,
        ),
    )
}

private fun SignVrfReview.toSigningRequestBody(): SigningRequestBody = SigningRequestBody.SignVrf(
    account = request.account.toDomain(),
    transcriptLabel = request.transcriptLabel,
    items = request.items.map { VrfTranscriptItem(it.label.toDataByteArray(), it.value.toDataByteArray()) },
)

/**
 * Parse a hex/SS58 legacy signer string from the wire into a raw AccountId.
 *
 * The non-hex branch must SS58-decode: taking the string's UTF-8 bytes yields a
 * 47-byte value that `ProductRequestAccountResolver` can never match, so every
 * SS58-addressed legacy request would be refused as an unknown account.
 */
private fun String.parseLegacySigner(): ByteArray =
    runCatching { if (startsWith("0x")) fromHex() else toAccountId() }
        .getOrElse { throw UnsupportedReviewException("legacy signer is neither hex nor SS58: $it") }

/** Thrown when a review variant can't be mapped to a signable request. */
class UnsupportedReviewException(what: String) : Exception("unsupported confirmation review: $what")
