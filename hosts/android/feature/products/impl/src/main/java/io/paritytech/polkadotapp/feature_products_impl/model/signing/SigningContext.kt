package io.paritytech.polkadotapp.feature_products_impl.model.signing

interface SigningContext {
    val requesterName: String
    val requesterIconUrl: String
    val signingRequestBody: SigningRequestBody

    /** The account this request signs with, resolved before the signing screen is shown. */
    val signingAccount: SigningAccount

    /**
     * Delivers the user's yes to the waiting caller. The TrUAPI core holds the
     * key and signs after it hears it, so nothing is signed here.
     */
    suspend fun approve(): Result<Unit>

    suspend fun deliverRejection(): Result<Unit>

    /** The request's answer: the user's, or a no once the request is withdrawn. */
    suspend fun await(): Boolean

    /**
     * The sheet went away without an answer. Runs during `onCleared`, so it
     * cannot suspend, and it must be safe to call after a decision was already
     * delivered. No-op by default: a caller awaiting a signature is stranded
     * either way, but one holding a lock is not.
     */
    fun onAbandoned() = Unit
}
