package io.paritytech.polkadotapp.feature_products_impl.domain.truapi

import io.paritytech.polkadotapp.feature_products_impl.domain.product.ProductIconUrlLookup
import io.paritytech.polkadotapp.feature_products_impl.model.signing.SigningContextHolder
import io.paritytech.polkadotapp.feature_products_impl.presentation.productBotManagement.ProductsRouter
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import uniffi.truapi.HostRejection
import javax.inject.Inject
import javax.inject.Singleton

/**
 * One in-flight confirmation and the answer the core is waiting on.
 *
 * The core awaits [TrUAPIConfirmation] decisions on a blocking-pool thread, and
 * suspending there does not stall other TrUAPI traffic, so the sheet may stay
 * open for as long as the user takes.
 */
class TrUAPIConfirmationContext<C : TrUAPIConfirmation>(val confirmation: C) {
    private val decision = CompletableDeferred<Boolean>()

    fun approve() {
        decision.complete(true)
    }

    fun reject() {
        decision.complete(false)
    }

    /**
     * The answer for a dismissed sheet, so an abandoned confirmation fails closed. The core stores a no to
     * [TrUAPIConfirmation.Calling], so dismissing that one leaves it unanswered instead.
     */
    fun dismiss() {
        if (confirmation is TrUAPIConfirmation.Calling) {
            decision.completeExceptionally(CancellationException("calling prompt was dismissed"))
        } else {
            reject()
        }
    }

    suspend fun await(): Boolean = decision.await()

    suspend fun awaitClosed() = decision.join()
}

/**
 * Holds the in-flight confirmation for its sheet to read.
 *
 * Mirrors `SigningContextHolder`, including its owner-guarded clear: a sheet's
 * ViewModel is cleared after the dismiss animation, by which time the holder may
 * already carry the next request.
 */
open class ConfirmationContextHolder<C : TrUAPIConfirmation> {
    private var context: TrUAPIConfirmationContext<C>? = null

    fun set(context: TrUAPIConfirmationContext<C>) {
        this.context = context
    }

    fun get(): TrUAPIConfirmationContext<C>? = context

    fun clear(owner: TrUAPIConfirmationContext<C>) {
        if (context === owner) {
            context = null
        }
    }
}

/** Holds the in-flight [TrUAPIConfirmation.Prompt] for the generic prompt sheet. */
@Singleton
class TrUAPIConfirmationContextHolder @Inject constructor() : ConfirmationContextHolder<TrUAPIConfirmation.Prompt>()

/** Holds the in-flight [TrUAPIConfirmation.Content] for the signing sheet that shows it. */
@Singleton
class ContentConfirmationContextHolder @Inject constructor() : ConfirmationContextHolder<TrUAPIConfirmation.Content>()

/**
 * Opens the confirmation prompt for a core-initiated action and awaits the
 * user's decision.
 *
 * A request ends with a no when its sheet cannot be shown, because nobody could answer it, and when the core
 * withdraws it by cancelling. The sheet closes itself once its request has an answer. The core stores the answer to
 * [TrUAPIConfirmation.Calling], so that one fails instead of answering no when its sheet cannot be shown.
 */
// Singleton because the holder is: a launcher per bridge would mean one mutex
// per tab, and up to MAX_LIVE_TABS + Explore bridges racing on the shared holder.
@Singleton
class TrUAPIConfirmationLauncher @Inject constructor(
    private val holder: TrUAPIConfirmationContextHolder,
    private val signingContextHolder: SigningContextHolder,
    private val contentHolder: ContentConfirmationContextHolder,
    private val productsRouter: ProductsRouter,
    private val productIconUrlLookup: ProductIconUrlLookup,
) {
    // The core fires confirmUserAction concurrently and the holder carries one
    // context, so an overlapping request would overwrite it and strand the
    // first caller. Released even if the sheet is dismissed: onCleared rejects.
    private val oneAtATime = Mutex()

    suspend fun awaitDecision(confirmation: TrUAPIConfirmation): Boolean = oneAtATime.withLock {
        when (confirmation) {
            is TrUAPIConfirmation.Signing -> awaitSigningDecision(confirmation)
            is TrUAPIConfirmation.Content ->
                awaitSheetDecision(confirmation, contentHolder) { productsRouter.openContentConfirmation() }
            is TrUAPIConfirmation.Calling ->
                awaitSheetDecision(confirmation, holder) {
                    productsRouter.openTrUAPIConfirmation() || throw HostRejection.Rejected("calling prompt could not be shown")
                }
            is TrUAPIConfirmation.Prompt ->
                awaitSheetDecision(confirmation, holder) { productsRouter.openTrUAPIConfirmation() }
        }
    }

    // The app's own signing sheet, so a core-initiated signature is reviewed the
    // same way a native one is, decoded call and all.
    private suspend fun awaitSigningDecision(confirmation: TrUAPIConfirmation.Signing): Boolean {
        val context = TrUAPISigningContext(
            requesterName = confirmation.requesterProductId?.value ?: "A connected app",
            requesterIconUrl = confirmation.requesterProductId?.let { productIconUrlLookup.iconUrlOf(it) }.orEmpty(),
            signingRequestBody = confirmation.request,
            signingAccount = confirmation.account,
        )
        signingContextHolder.set(context)
        return try {
            productsRouter.openSignTransaction() && context.await()
        } finally {
            context.onAbandoned()
        }
    }

    private suspend fun <C : TrUAPIConfirmation> awaitSheetDecision(
        confirmation: C,
        holder: ConfirmationContextHolder<C>,
        openSheet: suspend () -> Boolean,
    ): Boolean {
        val context = TrUAPIConfirmationContext(confirmation)
        holder.set(context)
        return try {
            openSheet() && context.await()
        } finally {
            context.reject()
        }
    }
}
