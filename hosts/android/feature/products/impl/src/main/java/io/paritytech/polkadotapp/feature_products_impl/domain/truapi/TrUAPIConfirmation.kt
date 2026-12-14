package io.paritytech.polkadotapp.feature_products_impl.domain.truapi

import io.paritytech.polkadotapp.feature_products_impl.model.signing.SigningAccount
import io.paritytech.polkadotapp.feature_products_impl.model.signing.SigningRequestBody
import uniffi.truapi.HonourAction
import uniffi.truapi.HonourSheet
import uniffi.truapi.ImageReference
import uniffi.truapi.ProductId

/**
 * A core-initiated action awaiting the user's yes/no.
 *
 * The UI holds value types and answers; the core retains signing authority.
 */
sealed interface TrUAPIConfirmation {
    /** Product the core is acting on behalf of, or null for a host action. */
    val requesterProductId: ProductId?

    /**
     * Signing, in all four of its flavours. Goes to the app's own signing sheet
     * rather than a prompt, so the user sees the decoded call. Confirm-only:
     * the core holds the key and signs after approval.
     */
    class Signing(
        override val requesterProductId: ProductId?,
        val request: SigningRequestBody,
        val account: SigningAccount,
    ) : TrUAPIConfirmation

    /**
     * A confirmation the core rendered in full. The signing sheet shows what it carries and decodes nothing. The
     * app only answers it.
     */
    data class Content(
        override val requesterProductId: ProductId,
        /** The name the product's manifest gives it, or its id when it gives none. */
        val requesterName: String,
        /** The icon the product's manifest gives it, loaded through the core, or null when it gives none. */
        val requesterIcon: ImageReference?,
        /** The call's pallet and function, as `Balances.transfer_keep_alive`. */
        val callName: String,
        /** The call as text, shown under "View details". */
        val details: String,
        val account: SigningAccount,
    ) : TrUAPIConfirmation

    /** Everything the app has no dedicated screen for, rendered generically. */
    sealed interface Prompt : TrUAPIConfirmation {
        override val requesterProductId: ProductId
    }

    /** Sign a Statement Store proof payload with a product account. */
    class StatementSign(
        override val requesterProductId: ProductId,
        val payloadSize: Int,
    ) : TrUAPIConfirmation.Prompt

    /** Derive a contextual alias for a ring. */
    class AccountAlias(
        override val requesterProductId: ProductId,
        val proofContext: ProductId,
        val ring: String,
    ) : TrUAPIConfirmation.Prompt

    /** Create a ring-VRF proof for a ring. */
    class CreateProof(
        override val requesterProductId: ProductId,
        val proofContext: ProductId,
        val ring: String,
        val messageSize: Int,
    ) : TrUAPIConfirmation.Prompt

    /** Disclose the user's primary identity to a product. */
    class IdentityDisclosure(
        override val requesterProductId: ProductId,
    ) : TrUAPIConfirmation.Prompt

    /** Allocate host resources to the product. */
    class ResourceAllocation(
        override val requesterProductId: ProductId,
        val resources: List<String>,
    ) : TrUAPIConfirmation.Prompt

    /** Let one product act on another product's account. */
    class AccountAccess(
        override val requesterProductId: ProductId,
        val targetProductId: ProductId,
    ) : TrUAPIConfirmation.Prompt

    /** Resolve a product's own account subtree over SSO. */
    class ProductSubtree(
        override val requesterProductId: ProductId,
    ) : TrUAPIConfirmation.Prompt

    /** Move NFT items out of a purse the requesting product does not own. */
    data class NftPurseDrain(
        override val requesterProductId: ProductId,
        val fromPurse: UInt,
        /** The product that owns the purse, or null when the user's own account does. */
        val ownerProductId: ProductId?,
        val itemCount: UInt,
        val destination: Destination,
    ) : TrUAPIConfirmation.Prompt {
        /** Where the items go. */
        sealed interface Destination {
            /** Fresh keys of another purse. */
            data class Purse(val purse: UInt) : Destination

            /** A key outside every purse, as hex. */
            data class ExternalKey(val keyHex: String) : Destination

            /** A cheque the product hands to another user. */
            data object Cheque : Destination

            /** The keys of a deposited cheque, back to its sender. */
            data object Refund : Destination
        }
    }

    /** Take a Statement Store slot another account holds, with no free slot left this period. */
    data class StatementSlotReplacement(
        override val requesterProductId: ProductId,
        val holder: Holder,
    ) : TrUAPIConfirmation.Prompt {
        /** What loses the slot. */
        sealed interface Holder {
            data class Product(val productId: ProductId) : Holder

            /** The wallet's own sign-in account. */
            data object Wallet : Holder

            /** A fixed account the wallet keeps renewed, such as a paired device's. */
            data class TrackedAccount(val label: String) : Holder

            data object Unknown : Holder
        }
    }

    /** Cast or clear the user's Honour vote on a subject, or state why it is not submitted. */
    data class Honour(
        override val requesterProductId: ProductId,
        val subject: String,
        val action: HonourAction,
        val sheet: HonourSheet,
    ) : TrUAPIConfirmation.Prompt
}
