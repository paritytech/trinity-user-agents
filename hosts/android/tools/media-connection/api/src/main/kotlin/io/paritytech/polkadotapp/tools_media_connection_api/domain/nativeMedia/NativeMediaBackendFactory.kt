package io.paritytech.polkadotapp.tools_media_connection_api.domain.nativeMedia

interface NativeMediaBackendFactory {
    /** [confirmCalling] asks the user whether the product may make and receive calls. */
    fun create(productId: String, confirmCalling: suspend () -> Boolean): NativeMediaBackend
}
