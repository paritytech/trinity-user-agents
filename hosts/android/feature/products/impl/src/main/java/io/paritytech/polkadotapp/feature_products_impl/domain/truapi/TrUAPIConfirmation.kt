package io.paritytech.polkadotapp.feature_products_impl.domain.truapi

import io.paritytech.polkadotapp.feature_products_api.model.signing.SigningAccount
import io.paritytech.polkadotapp.feature_products_api.model.signing.SigningRequestBody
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

    /**
     * Cast or clear the user's Honour vote on a subject, or state why it is not
     * submitted. The core ignores the answer to a [Sheet.Notice], so its sheet
     * has only a close button. Times are seconds since the Unix epoch.
     */
    data class Honour(
        override val requesterProductId: ProductId,
        val subject: String,
        val action: Action,
        val sheet: Sheet,
    ) : TrUAPIConfirmation.Prompt {
        enum class Direction { UP, DOWN }

        sealed interface Action {
            data class Vote(val direction: Direction) : Action
            data object Clear : Action
        }

        sealed interface Sheet {
            data class Confirm(val removed: RemovedVote?) : Sheet
            data class Notice(val reason: Reason) : Sheet
        }

        sealed interface RemovedVote {
            val direction: Direction
            val voteTime: ULong

            data class ThisSubject(override val direction: Direction, override val voteTime: ULong) : RemovedVote

            /** The chain stores only this subject's id, so the sheet cannot show its name. */
            data class OtherSubject(override val direction: Direction, override val voteTime: ULong) : RemovedVote
        }

        sealed interface Reason {
            data object AlreadyVoted : Reason
            data class ChangeTooSoon(val availableAt: ULong) : Reason
            data class NoPointAvailable(val availableAt: ULong) : Reason
            data object NotVoted : Reason
            data class ClearTooSoon(val availableAt: ULong) : Reason
            data object InProgress : Reason
            data object NotEligible : Reason
        }
    }
}
