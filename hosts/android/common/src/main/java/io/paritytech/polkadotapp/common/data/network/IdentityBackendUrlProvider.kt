package io.paritytech.polkadotapp.common.data.network

/**
 * Placeholder base URL handed to Retrofit for identity-backend services. The real host is resolved
 * per-request from the Trinity stack by [OverrideBaseUrlInterceptor]; requests are only rewritten
 * when their host matches [IDENTITY_BACKEND_SENTINEL_HOST], so other base URLs pass through untouched.
 */
const val IDENTITY_BACKEND_SENTINEL_HOST = "identity-backend.sentinel"
const val IDENTITY_BACKEND_SENTINEL_URL = "https://$IDENTITY_BACKEND_SENTINEL_HOST/"

/** Placeholder base URL for the issuer of TURN credentials, rewritten the same way onto [IdentityBackendUrlProvider.getTurnUrl]. */
const val TURN_ISSUER_SENTINEL_HOST = "turn-issuer.sentinel"
const val TURN_ISSUER_SENTINEL_URL = "https://$TURN_ISSUER_SENTINEL_HOST/"

/**
 * Resolves the identity-backend base URL and the TURN issuer's. The app binds an implementation that reads
 * both from the services of the Trinity stack this launch runs.
 */
interface IdentityBackendUrlProvider {
    suspend fun getBaseUrl(): Result<String>

    /** The issuer of the short-lived TURN credentials calls use, which takes the identity backend's tokens. */
    suspend fun getTurnUrl(): Result<String>
}
