package io.paritytech.polkadotapp.tools_media_connection_api.domain.nativeMedia

interface NativeMediaConsent {
    /**
     * Asks the user whether the product may use the device behind the Android [permission].
     *
     * Throws a `CancellationException` when the user leaves without an answer.
     */
    suspend fun device(productId: String, permission: String): Boolean
}
