package io.paritytech.polkadotapp.app.root.navigation.sso

import android.os.Bundle
import androidx.navigation.NavController
import io.mockk.every
import io.mockk.mockk
import io.mockk.mockkStatic
import io.mockk.verify
import io.paritytech.polkadotapp.app.R
import io.paritytech.polkadotapp.common.utils.toPayloadBundle
import io.paritytech.polkadotapp.feature_sso_impl.presentation.pairRequest.PairRequestPayload
import org.junit.Test

class SsoNavigatorTest {
    @Test
    fun `a second pairing request cannot cover the one waiting for approval`() {
        val action = R.id.action_global_to_pairRequestBottomSheet
        val controller = mockk<NavController>(relaxed = true)
        val navigator = SsoNavigator(mockk { every { navController } returns controller })
        val request = PairRequestPayload("polkadotapp://pair?handshake=0x01")
        val arguments = mockk<Bundle>()

        mockkStatic(request::toPayloadBundle) {
            every { request.toPayloadBundle() } returns arguments
            every { controller.currentDestination?.id } returns R.id.deviceDetailsFragment
            navigator.openPairRequest(request)
            verify(exactly = 1) { controller.navigate(action, arguments, null) }

            every { controller.currentDestination?.id } returns R.id.pairRequestBottomSheet
            navigator.openPairRequest(request)
            verify(exactly = 1) { controller.navigate(action, arguments, null) }
        }
    }
}
