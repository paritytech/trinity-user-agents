package io.paritytech.polkadotapp.feature_products_impl.domain.truapi

import io.paritytech.polkadotapp.common.domain.model.toDataByteArray
import io.paritytech.polkadotapp.feature_account_api.domain.derivation.DerivationIndex32
import io.paritytech.polkadotapp.feature_products_api.model.ProductAccountId
import io.paritytech.polkadotapp.feature_products_impl.model.signing.RawPayloadContent
import io.paritytech.polkadotapp.feature_products_impl.model.signing.SigningAccount
import io.paritytech.polkadotapp.feature_products_impl.model.signing.SigningRequestBody
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.truapi.AccountAccessReview
import uniffi.truapi.AllocatableResource
import uniffi.truapi.ConfirmationBlock
import uniffi.truapi.ConfirmationOrigin
import uniffi.truapi.ConfirmationRequester
import uniffi.truapi.ConfirmationTitle
import uniffi.truapi.ContentReview
import uniffi.truapi.CreateTransactionReview
import uniffi.truapi.DerivationIndex
import uniffi.truapi.HonourAction
import uniffi.truapi.HonourDirection
import uniffi.truapi.HonourVoteRemoval
import uniffi.truapi.HonourReview
import uniffi.truapi.HonourSheet
import uniffi.truapi.HonourSubject
import uniffi.truapi.HostAccountSignVrfRequest
import uniffi.truapi.HostSignPayloadData
import uniffi.truapi.HostSignPayloadRequest
import uniffi.truapi.HostSignPayloadWithLegacyAccountRequest
import uniffi.truapi.HostSignRawRequest
import uniffi.truapi.HostSignRawWithLegacyAccountRequest
import uniffi.truapi.IdentityDisclosureReview
import uniffi.truapi.ImageFormat
import uniffi.truapi.ImageReference
import uniffi.truapi.LegacyAccountTxPayload
import uniffi.truapi.LegacySigningAccount
import uniffi.truapi.NftPurseDrainDestination
import uniffi.truapi.NftPurseDrainReview
import uniffi.truapi.NftPurseOwner
import uniffi.truapi.ProductAccountTxPayload
import uniffi.truapi.ProductBrand
import uniffi.truapi.ProductId
import uniffi.truapi.ProductSubtreeReview
import uniffi.truapi.RawPayload
import uniffi.truapi.ResourceAllocationReview
import uniffi.truapi.SignPayloadReview
import uniffi.truapi.SignRawReview
import uniffi.truapi.SignVrfReview
import uniffi.truapi.StatementSlotHolder
import uniffi.truapi.StatementSlotReplacementReview
import uniffi.truapi.StatementStoreProductSignReview
import uniffi.truapi.TxPayloadExtension
import uniffi.truapi.UserConfirmationReview
import uniffi.truapi.VrfTranscriptItem
import uniffi.truapi.ProductAccountId as NativeProductAccountId

private const val ALICE_SS58 = "5GrwvaEF5zXb26Fz9rcQpDWS57CtERHpNehXCPcNoHGKutQY"

class ConfirmationReviewMappingTest {
    private val drainer = ProductId.parse("drainer.dot").getOrThrow()
    private val owner = ProductId.parse("owner.dot").getOrThrow()
    private val caller = ProductId.parse("caller-product.dot").getOrThrow()

    @OptIn(ExperimentalStdlibApi::class)
    private fun aliceAccountId() =
        "d43593c715fdd31c61141abd04a99fd6822c8558854ccde39a5684e7a56da27d".hexToByteArray()

    @Test
    fun `sign payload product maps to transaction`() {
        val review = UserConfirmationReview.SignPayload(
            SignPayloadReview.Product(
                callingProductId = caller,
                request = HostSignPayloadRequest(account = nativeAccount(), payload = signPayloadData()),
            ),
        )

        val body = review.signingRequest() as SigningRequestBody.Transaction

        assertEquals(SigningAccount.Product(demoAccount()), review.signingAccount())
        assertEquals(ProductAccountId(ProductId.parse("demo-product.dot").getOrThrow(), DerivationIndex32.fromUInt(7u)), body.payload.account)
        assertArrayEquals(byteArrayOf(0xde.toByte(), 0xad.toByte()), body.payload.method)
        assertEquals(listOf("CheckNonce", "CheckWeight"), body.payload.signedExtensions)
        assertEquals(4, body.payload.version)
        assertEquals(1, body.payload.mode)
        assertEquals(true, body.payload.withSignedTransaction)
    }

    /** The core exposes this method, so refusing the variant denied it silently. */
    @Test
    fun `sign payload legacy hex signer maps to transaction legacy`() {
        val review = legacySignPayload(signer = "0x0102")
        val body = review.signingRequest() as SigningRequestBody.TransactionLegacy

        assertEquals(SigningAccount.Product(demoAccount()), review.signingAccount())
        assertArrayEquals(byteArrayOf(1, 2), body.payload.account.value)
        assertArrayEquals(byteArrayOf(0xde.toByte(), 0xad.toByte()), body.payload.method)
        assertEquals(listOf("CheckNonce", "CheckWeight"), body.payload.signedExtensions)
        assertEquals(4, body.payload.version)
    }

    /** The wire carries "SS58 or hex"; UTF-8 bytes of an SS58 string match nothing. */
    @Test
    fun `sign payload legacy ss58 signer decodes to an account id`() {
        val body = legacySignPayload(signer = ALICE_SS58).signingRequest() as SigningRequestBody.TransactionLegacy

        assertArrayEquals(aliceAccountId(), body.payload.account.value)
    }

    @Test
    fun `a legacy signer that is neither hex nor ss58 is unsupported`() {
        assertThrows(UnsupportedReviewException::class.java) {
            legacySignPayload(signer = "not-an-address").signingRequest()
        }
    }

    private fun legacySignPayload(signer: String) =
        UserConfirmationReview.SignPayload(
            SignPayloadReview.LegacyAccount(
                account = nativeAccount(),
                request = HostSignPayloadWithLegacyAccountRequest(signer = signer, payload = signPayloadData()),
            ),
        )

    @Test
    fun `sign raw product bytes maps to raw`() {
        val review = UserConfirmationReview.SignRaw(
            SignRawReview.Product(
                callingProductId = caller,
                request = HostSignRawRequest(
                    account = nativeAccount(),
                    payload = RawPayload.Bytes(byteArrayOf(0xca.toByte(), 0xfe.toByte())),
                ),
                watermarked = true,
            ),
        )

        val body = review.signingRequest() as SigningRequestBody.Raw

        assertEquals(SigningAccount.Product(demoAccount()), review.signingAccount())
        assertEquals(ProductAccountId(ProductId.parse("demo-product.dot").getOrThrow(), DerivationIndex32.fromUInt(7u)), body.payload.account)
        val content = body.payload.type as RawPayloadContent.Bytes
        assertArrayEquals(byteArrayOf(0xca.toByte(), 0xfe.toByte()), content.data)
    }

    @Test
    fun `sign raw legacy hex signer maps to raw legacy`() {
        val review = UserConfirmationReview.SignRaw(
            SignRawReview.LegacyAccount(
                account = LegacySigningAccount.Identity,
                request = HostSignRawWithLegacyAccountRequest(
                    signer = "0x0102",
                    payload = RawPayload.Payload("hello"),
                ),
                watermarked = true,
            ),
        )

        val body = review.signingRequest() as SigningRequestBody.RawLegacy

        assertEquals(SigningAccount.IdentityAccount, review.signingAccount())

        assertArrayEquals(byteArrayOf(1, 2), body.payload.account.value)
        assertEquals("hello", (body.payload.type as RawPayloadContent.Payload).data)
    }

    // The core says a host must warn that a signature over an unwatermarked payload can authorize a
    // transaction. This sheet shows a raw payload as a message and cannot say that, so the request is
    // refused instead of being shown as a harmless one.
    @Test
    fun `a raw payload with no transaction-payload protection is refused, not shown as a message`() {
        val product = UserConfirmationReview.SignRaw(
            SignRawReview.Product(
                callingProductId = caller,
                request = HostSignRawRequest(account = nativeAccount(), payload = RawPayload.Payload("hello")),
                watermarked = false,
            ),
        )
        val legacy = UserConfirmationReview.SignRaw(
            SignRawReview.LegacyAccount(
                account = LegacySigningAccount.Identity,
                request = HostSignRawWithLegacyAccountRequest(signer = "0x0102", payload = RawPayload.Payload("hello")),
                watermarked = false,
            ),
        )

        assertThrows(UnsupportedReviewException::class.java) { product.signingRequest() }
        assertThrows(UnsupportedReviewException::class.java) { legacy.signingRequest() }
    }

    @Test
    fun `create transaction product maps extensions`() {
        val review = UserConfirmationReview.CreateTransaction(
            CreateTransactionReview.Product(
                callingProductId = caller,
                payload = ProductAccountTxPayload(
                    signer = nativeAccount(),
                    genesisHash = ByteArray(32) { 3 },
                    callData = byteArrayOf(9),
                    extensions = listOf(
                        TxPayloadExtension(
                            id = "CheckNonce",
                            extra = byteArrayOf(1),
                            additionalSigned = byteArrayOf(2),
                        ),
                    ),
                    txExtVersion = 0u,
                ),
            ),
        )

        val body = review.signingRequest() as SigningRequestBody.CreateTransaction

        assertEquals(SigningAccount.Product(demoAccount()), review.signingAccount())
        assertEquals(ProductAccountId(ProductId.parse("demo-product.dot").getOrThrow(), DerivationIndex32.fromUInt(7u)), body.payload.signer)
        val extension = body.payload.extensions.single()
        assertEquals("CheckNonce", extension.id)
        assertArrayEquals(byteArrayOf(1), extension.explicit.value)
        assertArrayEquals(byteArrayOf(2), extension.implicit.value)
    }

    @Test
    fun `create transaction legacy maps raw signer`() {
        val body = legacyCreateTransaction(LegacySigningAccount.Identity).signingRequest()
            as SigningRequestBody.CreateTransactionLegacy

        assertArrayEquals(ByteArray(32) { 5 }, body.payload.signer.value)
    }

    /**
     * The sheet names the signer and decodes a transaction with its origin, which only a source for
     * an account the app knows can build, so the account must be the one the core resolved.
     */
    @Test
    fun `legacy reviews are shown as the account the core resolved`() {
        listOf(::legacyCreateTransaction, ::legacySignRaw).forEach { review ->
            assertEquals(SigningAccount.IdentityAccount, review(LegacySigningAccount.Identity).signingAccount())
            assertEquals(
                SigningAccount.Product(demoAccount()),
                review(LegacySigningAccount.Product(nativeAccount())).signingAccount(),
            )
        }
    }

    private fun legacySignRaw(account: LegacySigningAccount) = UserConfirmationReview.SignRaw(
        SignRawReview.LegacyAccount(
            account = account,
            request = HostSignRawWithLegacyAccountRequest(signer = "0x0102", payload = RawPayload.Payload("hello")),
            watermarked = true,
        ),
    )

    private fun legacyCreateTransaction(account: LegacySigningAccount) = UserConfirmationReview.CreateTransaction(
        CreateTransactionReview.LegacyAccount(
            account = account,
            payload = LegacyAccountTxPayload(
                signer = ByteArray(32) { 5 },
                genesisHash = ByteArray(32) { 3 },
                callData = byteArrayOf(9),
                extensions = emptyList(),
                txExtVersion = 0u,
            ),
        ),
    )

    /**
     * The sheet's title is where the user learns who is asking. A paired host relays a signature without naming its
     * caller, so the product whose account signs stands in; the wallet's identity account names no product.
     */
    @Test
    fun `a signature is titled with its caller, or else the product whose account signs`() {
        val titles = listOf(
            signRawReview(callingProductId = caller, signer = owner),
            signRawReview(callingProductId = null, signer = owner),
            legacySignRaw(LegacySigningAccount.Identity),
        ).map { it.toConfirmation().requesterProductId }

        assertEquals(listOf(caller, owner, null), titles)
    }

    @Test
    fun `sign vrf maps transcript`() {
        val review = UserConfirmationReview.SignVrf(
            SignVrfReview(
                callingProductId = ProductId.parse("caller-product.dot").getOrThrow(),
                request = HostAccountSignVrfRequest(
                    account = nativeAccount(),
                    transcriptLabel = "pop:airdrop".toByteArray(),
                    items = listOf(
                        VrfTranscriptItem(label = "round".toByteArray(), value = byteArrayOf(1)),
                    ),
                ),
            ),
        )

        val body = review.signingRequest() as SigningRequestBody.SignVrf

        assertEquals(SigningAccount.Product(demoAccount()), review.signingAccount())
        assertEquals(ProductAccountId(ProductId.parse("demo-product.dot").getOrThrow(), DerivationIndex32.fromUInt(7u)), body.account)
        assertArrayEquals("pop:airdrop".toByteArray(), body.transcriptLabel)
        val item = body.items.single()
        assertArrayEquals("round".toByteArray(), item.label.value)
        assertArrayEquals(byteArrayOf(1), item.value.value)
    }

    @Test
    fun `raw 32-byte derivation index maps to a raw selector`() {
        val review = signVrfReview(derivationIndex = DerivationIndex.Raw(ByteArray(32) { 9 }))

        val body = review.signingRequest() as SigningRequestBody.SignVrf

        val expected = DerivationIndex32.fromBytes(ByteArray(32) { 9 }.toDataByteArray()).getOrThrow()
        assertEquals(expected, body.account.index)
    }

    @Test
    fun `raw derivation index of the wrong length is unsupported`() {
        assertTrue(DerivationIndex.Raw(ByteArray(31)).toDomain().isFailure)
    }

    private fun signVrfReview(derivationIndex: DerivationIndex) = UserConfirmationReview.SignVrf(
        SignVrfReview(
            callingProductId = ProductId.parse("caller-product.dot").getOrThrow(),
            request = HostAccountSignVrfRequest(
                account = NativeProductAccountId(
                    dotNsIdentifier = ProductId.parse("demo-product.dot").getOrThrow(),
                    derivationIndex = derivationIndex,
                ),
                transcriptLabel = ByteArray(0),
                items = emptyList(),
            ),
        ),
    )

    @Test
    fun `statement store sign maps to a statement confirmation`() {
        val review = UserConfirmationReview.StatementStoreProductSign(
            StatementStoreProductSignReview(
                callingProductId = caller,
                account = nativeAccount(),
                payload = byteArrayOf(1, 2, 3),
            ),
        )

        val confirmation = review.toConfirmation() as TrUAPIConfirmation.StatementSign

        assertEquals(ProductId.parse("demo-product.dot").getOrThrow(), confirmation.requesterProductId)
        assertEquals(3, confirmation.payloadSize)
    }

    @Test
    fun `account access maps both products`() {
        val review = UserConfirmationReview.AccountAccess(
            AccountAccessReview(requestingProductId = ProductId.parse("caller.dot").getOrThrow(), targetProductId = ProductId.parse("target.dot").getOrThrow()),
        )

        val confirmation = review.toConfirmation() as TrUAPIConfirmation.AccountAccess

        assertEquals(ProductId.parse("caller.dot").getOrThrow(), confirmation.requesterProductId)
        assertEquals(ProductId.parse("target.dot").getOrThrow(), confirmation.targetProductId)
    }

    @Test
    fun `nft purse drain maps the purse, its root owner and the destination purse`() {
        val review = UserConfirmationReview.NftPurseDrain(
            NftPurseDrainReview(
                callingProductId = drainer,
                fromPurse = 4u,
                owner = NftPurseOwner.Root,
                itemCount = 2u,
                destination = NftPurseDrainDestination.Purse(purse = 0u),
            ),
        )

        val confirmation = review.toConfirmation()

        val expected = TrUAPIConfirmation.NftPurseDrain(
            requesterProductId = drainer,
            fromPurse = 4u,
            ownerProductId = null,
            itemCount = 2u,
            destination = TrUAPIConfirmation.NftPurseDrain.Destination.Purse(0u),
        )
        assertEquals(expected, confirmation)
    }

    @Test
    fun `nft purse drain into a cheque maps to the cheque destination`() {
        val review = UserConfirmationReview.NftPurseDrain(
            NftPurseDrainReview(
                callingProductId = drainer,
                fromPurse = 4u,
                owner = NftPurseOwner.Product(owner),
                itemCount = 1u,
                destination = NftPurseDrainDestination.Cheque,
            ),
        )

        val confirmation = review.toConfirmation()

        val expected = TrUAPIConfirmation.NftPurseDrain(
            requesterProductId = drainer,
            fromPurse = 4u,
            ownerProductId = owner,
            itemCount = 1u,
            destination = TrUAPIConfirmation.NftPurseDrain.Destination.Cheque,
        )
        assertEquals(expected, confirmation)
    }

    @Test
    fun `nft purse drain back to a cheque's sender maps to the refund destination`() {
        val review = UserConfirmationReview.NftPurseDrain(
            NftPurseDrainReview(
                callingProductId = drainer,
                fromPurse = 4u,
                owner = NftPurseOwner.Product(owner),
                itemCount = 2u,
                destination = NftPurseDrainDestination.Refund,
            ),
        )

        val confirmation = review.toConfirmation()

        val expected = TrUAPIConfirmation.NftPurseDrain(
            requesterProductId = drainer,
            fromPurse = 4u,
            ownerProductId = owner,
            itemCount = 2u,
            destination = TrUAPIConfirmation.NftPurseDrain.Destination.Refund,
        )
        assertEquals(expected, confirmation)
    }

    @Test
    fun `statement slot replacement maps the product that loses its slot`() {
        val review = UserConfirmationReview.StatementSlotReplacement(
            StatementSlotReplacementReview(
                callingProductId = caller,
                currentHolder = StatementSlotHolder.Product(productId = owner),
            ),
        )

        val confirmation = review.toConfirmation()

        val expected = TrUAPIConfirmation.StatementSlotReplacement(
            requesterProductId = caller,
            holder = TrUAPIConfirmation.StatementSlotReplacement.Holder.Product(owner),
        )
        assertEquals(expected, confirmation)
    }

    @Test
    fun `statement slot replacement maps a holder the wallet cannot name`() {
        val review = UserConfirmationReview.StatementSlotReplacement(
            StatementSlotReplacementReview(
                callingProductId = caller,
                currentHolder = StatementSlotHolder.Unknown,
            ),
        )

        val confirmation = review.toConfirmation()

        val expected = TrUAPIConfirmation.StatementSlotReplacement(
            requesterProductId = caller,
            holder = TrUAPIConfirmation.StatementSlotReplacement.Holder.Unknown,
        )
        assertEquals(expected, confirmation)
    }

    @Test
    fun `product subtree maps the product as its own requester`() {
        val review = UserConfirmationReview.ProductSubtree(ProductSubtreeReview(productId = ProductId.parse("self.dot").getOrThrow()))

        val confirmation = review.toConfirmation() as TrUAPIConfirmation.ProductSubtree

        assertEquals(ProductId.parse("self.dot").getOrThrow(), confirmation.requesterProductId)
    }

    @Test
    fun `identity disclosure maps the product`() {
        val review = UserConfirmationReview.IdentityDisclosure(
            IdentityDisclosureReview(productId = ProductId.parse("discloser.dot").getOrThrow()),
        )

        val confirmation = review.toConfirmation() as TrUAPIConfirmation.IdentityDisclosure

        assertEquals(ProductId.parse("discloser.dot").getOrThrow(), confirmation.requesterProductId)
    }

    @Test
    fun `resource allocation labels every resource`() {
        val review = UserConfirmationReview.ResourceAllocation(
            ResourceAllocationReview(
                callingProductId = ProductId.parse("caller.dot").getOrThrow(),
                resources = listOf(
                    AllocatableResource.StatementStoreAllowance,
                    AllocatableResource.AutoSigning,
                ),
            ),
        )

        val confirmation = review.toConfirmation() as TrUAPIConfirmation.ResourceAllocation

        assertEquals(2, confirmation.resources.size)
    }

    @Test
    fun `honour review with dotNS subject`() {
        val action = HonourAction.Vote(HonourDirection.UP)
        val sheet = HonourSheet.Confirm(removal = HonourVoteRemoval.OtherSubject(direction = HonourDirection.DOWN, voteTime = 7u))
        val review = UserConfirmationReview.Honour(
            HonourReview(
                callingProductId = ProductId.parse("caller.dot").getOrThrow(),
                subject = HonourSubject.DotNs(ProductId.parse("chess.dot").getOrThrow()),
                action = action,
                sheet = sheet,
            ),
        )

        val expected = TrUAPIConfirmation.Honour(
            requesterProductId = ProductId.parse("caller.dot").getOrThrow(),
            subject = "chess.dot",
            action = action,
            sheet = sheet,
        )
        assertEquals(expected, review.toConfirmation())
    }

    @Test
    fun `honour subject text on the sheet`() {
        val subjects = listOf(
            HonourSubject.DotNs(ProductId.parse("chess.dot").getOrThrow()),
            HonourSubject.Tag("rust"),
            HonourSubject.Item(scope = ProductId.parse("market.dot").getOrThrow(), id = "item-8f3a"),
        )

        val texts = subjects.map { subject ->
            val review = UserConfirmationReview.Honour(
                HonourReview(
                    callingProductId = ProductId.parse("caller.dot").getOrThrow(),
                    subject = subject,
                    action = HonourAction.Clear,
                    sheet = HonourSheet.Confirm(removal = null),
                ),
            )
            (review.toConfirmation() as TrUAPIConfirmation.Honour).subject
        }

        assertEquals(listOf("chess.dot", "#rust", "market.dot/item-8f3a"), texts)
    }

    /** The sheet shows what the core rendered, so every value has to reach it unchanged. */
    @Test
    fun `content maps the brand, the call, its details and the signing account`() {
        val icon = ImageReference.Bulletin("icon-cid", ImageFormat.PNG)
        val review = contentReview(brand = ProductBrand(displayName = "Caller", icon = icon))

        val confirmation = review.toConfirmation()

        val expected = TrUAPIConfirmation.Content(
            requesterProductId = caller,
            requesterName = "Caller",
            requesterIcon = icon,
            callName = "System.remark",
            details = "{}",
            account = SigningAccount.Product(demoAccount()),
        )
        assertEquals(expected, confirmation)
    }

    /** A product whose manifest gives no brand is still named, by its id. */
    @Test
    fun `content without a brand is named by the product id`() {
        val confirmation = contentReview(brand = null).toConfirmation() as TrUAPIConfirmation.Content

        assertEquals(caller.value, confirmation.requesterName)
    }

    private fun contentReview(brand: ProductBrand?) = UserConfirmationReview.Content(
        ContentReview(
            requester = ConfirmationRequester(productId = caller, brand = brand),
            origin = ConfirmationOrigin.ProductAccount(nativeAccount()),
            title = ConfirmationTitle.Call(palletName = "System", callName = "remark"),
            blocks = listOf(ConfirmationBlock.Text("{}")),
        ),
    )

    private fun UserConfirmationReview.signingRequest(): SigningRequestBody =
        (toConfirmation() as TrUAPIConfirmation.Signing).request

    private fun UserConfirmationReview.signingAccount(): SigningAccount =
        (toConfirmation() as TrUAPIConfirmation.Signing).account

    private fun demoAccount() =
        ProductAccountId(ProductId.parse("demo-product.dot").getOrThrow(), DerivationIndex32.fromUInt(7u))

    private fun nativeAccount() = NativeProductAccountId(
        dotNsIdentifier = ProductId.parse("demo-product.dot").getOrThrow(),
        derivationIndex = DerivationIndex.Index(7u),
    )

    private fun signPayloadData() = HostSignPayloadData(
        blockHash = ByteArray(32) { 1 },
        blockNumber = byteArrayOf(0x2a),
        era = byteArrayOf(0),
        genesisHash = ByteArray(32) { 2 },
        method = byteArrayOf(0xde.toByte(), 0xad.toByte()),
        nonce = byteArrayOf(1),
        specVersion = byteArrayOf(4),
        tip = byteArrayOf(0),
        transactionVersion = byteArrayOf(2),
        signedExtensions = listOf("CheckNonce", "CheckWeight"),
        version = 4u,
        assetId = null,
        metadataHash = null,
        mode = 1u,
        withSignedTransaction = true,
    )
}

internal fun signRawReview(callingProductId: ProductId?, signer: ProductId) = UserConfirmationReview.SignRaw(
    SignRawReview.Product(
        callingProductId = callingProductId,
        request = HostSignRawRequest(
            account = NativeProductAccountId(dotNsIdentifier = signer, derivationIndex = DerivationIndex.Index(0u)),
            payload = RawPayload.Bytes(byteArrayOf(1)),
        ),
        watermarked = true,
    ),
)
