package io.paritytech.polkadotapp.tools_media_connection_impl.di

import io.mockk.every
import io.mockk.mockk
import io.mockk.verify
import io.paritytech.polkadotapp.common.data.network.NetworkApiCreator
import io.paritytech.polkadotapp.common.data.network.TURN_ISSUER_SENTINEL_URL
import io.paritytech.polkadotapp.tools_media_connection_impl.turn.TurnApi
import okhttp3.OkHttpClient
import org.junit.Test

class MediaConnectionFeatureModuleTest {
    // The stack may name a TURN issuer apart from its DUB, and only calls to the TURN issuer's placeholder host are
    // sent to it.
    @Test
    fun `TURN credentials are fetched from the TURN issuer`() {
        val bearerClient = OkHttpClient()
        val creator = mockk<NetworkApiCreator> {
            every { createRetrofit(any(), any()) } returns mockk { every { create(TurnApi::class.java) } returns mockk() }
        }

        MediaConnectionFeatureModule.provideTurnApi(creator, bearerClient)

        verify { creator.createRetrofit(TURN_ISSUER_SENTINEL_URL, bearerClient) }
    }
}
