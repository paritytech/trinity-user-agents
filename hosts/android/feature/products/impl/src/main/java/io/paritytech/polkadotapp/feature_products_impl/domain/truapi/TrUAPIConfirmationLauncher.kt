package io.paritytech.polkadotapp.feature_products_impl.domain.truapi

import io.paritytech.polkadotapp.common.domain.prompt.HostPrompt
import io.paritytech.polkadotapp.common.domain.prompt.HostPrompts
import io.paritytech.polkadotapp.feature_products_impl.domain.product.ProductIconUrlLookup
import io.paritytech.polkadotapp.feature_products_impl.model.signing.SigningPrompts
import io.paritytech.polkadotapp.feature_products_impl.presentation.productBotManagement.ProductsRouter
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import javax.inject.Inject
import javax.inject.Singleton

/**
 * One in-flight confirmation and the answer the core is waiting on.
 *
 * The core awaits [TrUAPIConfirmation] decisions on a blocking-pool thread, and
 * suspending there does not stall other TrUAPI traffic, so the sheet may stay
 * open for as long as the user takes.
 */
class TrUAPIConfirmationContext<C : TrUAPIConfirmation>(val confirmation: C) : HostPrompt<Boolean>(dismissed = false)

/** The generic prompt sheet for a [TrUAPIConfirmation.Prompt]. */
@Singleton
class TrUAPIConfirmationPrompts @Inject constructor(
    private val productsRouter: ProductsRouter,
) : HostPrompts<TrUAPIConfirmationContext<TrUAPIConfirmation.Prompt>>() {
    override suspend fun open(prompt: TrUAPIConfirmationContext<TrUAPIConfirmation.Prompt>) =
        productsRouter.openTrUAPIConfirmation()
}

/** The signing sheet that shows a [TrUAPIConfirmation.Content]. */
@Singleton
class ContentConfirmationPrompts @Inject constructor(
    private val productsRouter: ProductsRouter,
) : HostPrompts<TrUAPIConfirmationContext<TrUAPIConfirmation.Content>>() {
    override suspend fun open(prompt: TrUAPIConfirmationContext<TrUAPIConfirmation.Content>) =
        productsRouter.openContentConfirmation()
}

/**
 * Opens the confirmation prompt for a core-initiated action and awaits the
 * user's decision.
 *
 * A request ends with a no when its sheet cannot be shown, because nobody could answer it, and when the core
 * withdraws it by cancelling. The sheet closes itself once its request has an answer.
 */
// Singleton so one confirmation shows at a time across every tab's bridge.
@Singleton
class TrUAPIConfirmationLauncher @Inject constructor(
    private val prompts: TrUAPIConfirmationPrompts,
    private val contentPrompts: ContentConfirmationPrompts,
    private val signingPrompts: SigningPrompts,
    private val productIconUrlLookup: ProductIconUrlLookup,
) {
    // The core fires confirmUserAction concurrently; the kinds share the screen, so they take turns.
    private val oneAtATime = Mutex()

    suspend fun awaitDecision(confirmation: TrUAPIConfirmation): Boolean = oneAtATime.withLock {
        when (confirmation) {
            // The app's own signing sheet, so a core-initiated signature is reviewed the
            // same way a native one is, decoded call and all.
            is TrUAPIConfirmation.Signing -> signingPrompts.show(
                TrUAPISigningContext(
                    requesterName = confirmation.requesterProductId?.value ?: "A connected app",
                    requesterIconUrl = confirmation.requesterProductId
                        ?.let { productIconUrlLookup.iconUrlOf(it) }
                        .orEmpty(),
                    signingRequestBody = confirmation.request,
                    signingAccount = confirmation.account,
                )
            ).await()

            is TrUAPIConfirmation.Content -> contentPrompts.show(TrUAPIConfirmationContext(confirmation)).await()

            is TrUAPIConfirmation.Prompt -> prompts.show(TrUAPIConfirmationContext(confirmation)).await()
        }
    }
}
