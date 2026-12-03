package io.paritytech.polkadotapp.feature_products_api.model.signing

import io.paritytech.polkadotapp.common.domain.prompt.Prompt

/** What the signing sheet shows and answers. A dismissed sheet answers as a rejection. */
interface SigningContext : Prompt {
    val requesterName: String
    val requesterIconUrl: String
    val signingRequestBody: SigningRequestBody

    /** The account this request signs with, resolved before the signing screen is shown. */
    val signingAccount: SigningAccount

    /**
     * Delivers what the waiting caller needs on approval. The native path signs
     * with [sign] and hands back the signature. The TrUAPI core holds the key
     * and signs after it hears yes, so its context answers without calling it.
     */
    suspend fun approve(sign: suspend () -> Result<SignedTransaction>): Result<Unit>
}
