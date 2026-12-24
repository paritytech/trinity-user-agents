package io.paritytech.polkadotapp.common.di.modules

import io.mockk.coEvery
import io.mockk.every
import io.mockk.mockk
import io.mockk.slot
import io.paritytech.polkadotapp.common.data.network.IDENTITY_BACKEND_SENTINEL_URL
import io.paritytech.polkadotapp.common.data.network.IdentityBackendUrlProvider
import io.paritytech.polkadotapp.common.data.network.TURN_ISSUER_SENTINEL_URL
import okhttp3.Interceptor
import okhttp3.OkHttpClient
import okhttp3.Request
import org.junit.Assert.assertEquals
import org.junit.Test

class NetworkModuleTest {
    // A stack may name a TURN issuer apart from its DUB, so TURN credentials cannot follow the DUB's URL.
    @Test
    fun `sends identity backend calls to the DUB and TURN credential calls to the TURN issuer`() {
        val urls = mockk<IdentityBackendUrlProvider> {
            coEvery { getBaseUrl() } returns Result.success("https://dub.example/dub/")
            coEvery { getTurnUrl() } returns Result.success("https://turn.example/")
        }
        val builder = NetworkModule().provideOkHttpClientBuilder(mockk(), urls)

        val routed = listOf(
            builder.route("${IDENTITY_BACKEND_SENTINEL_URL}api/v1/attester"),
            builder.route("${TURN_ISSUER_SENTINEL_URL}api/v1/turn/issue"),
        )

        assertEquals(listOf("https://dub.example/dub/api/v1/attester", "https://turn.example/api/v1/turn/issue"), routed)
    }

    private fun OkHttpClient.Builder.route(url: String): String {
        val routed = interceptors().fold(Request.Builder().url(url).build()) { request, interceptor ->
            val proceeded = slot<Request>()
            val chain = mockk<Interceptor.Chain> {
                every { request() } returns request
                every { proceed(capture(proceeded)) } returns mockk()
            }
            interceptor.intercept(chain)
            proceeded.captured
        }
        return routed.url.toString()
    }
}
