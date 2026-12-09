package io.paritytech.polkadotapp.feature_products_impl.domain.truapi

import kotlinx.coroutines.CompletableDeferred
import javax.inject.Inject
import javax.inject.Singleton

/** One in-flight [TrUAPIConfirmation.Content] and the answer the core is waiting on. */
class ContentConfirmationContext(val confirmation: TrUAPIConfirmation.Content) {
    private val decision = CompletableDeferred<Boolean>()

    fun approve() {
        decision.complete(true)
    }

    /** Also the answer for a dismissed sheet, so an abandoned confirmation fails closed. */
    fun reject() {
        decision.complete(false)
    }

    suspend fun await(): Boolean = decision.await()
}

/**
 * Parks the in-flight [ContentConfirmationContext] for its sheet to pick up, with the owner-guarded clear of
 * [TrUAPIConfirmationContextHolder].
 */
@Singleton
class ContentConfirmationContextHolder @Inject constructor() {
    private var context: ContentConfirmationContext? = null

    fun set(context: ContentConfirmationContext) {
        this.context = context
    }

    fun get(): ContentConfirmationContext? = context

    fun clear(owner: ContentConfirmationContext) {
        if (context === owner) {
            context = null
        }
    }
}
