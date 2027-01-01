package io.paritytech.polkadotapp.feature_products_impl.model.signing

import io.paritytech.polkadotapp.common.domain.prompt.Prompt

/** What the signing sheet shows and answers. A dismissed sheet answers as a rejection. */
interface SigningContext : Prompt {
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

    /** The request's answer: the user's, or a no once the request is withdrawn. */
    suspend fun await(): Boolean
}
