package io.paritytech.polkadotapp.app.root.navigation.sso

import androidx.navigation.NavDestination
import io.mockk.every
import io.mockk.mockk
import io.mockk.verify
import io.paritytech.polkadotapp.app.R
import io.paritytech.polkadotapp.app.root.navigation.NavigationHolder
import io.paritytech.polkadotapp.feature_sso_impl.presentation.pairRequest.PairRequestPayload
import org.junit.Test

class SsoNavigatorTest {
    @Test
    fun `a second pairing request cannot cover the one waiting for approval`() {
        val sheet = mockk<NavDestination> {
            every { id } returns R.id.pairRequestBottomSheet
        }
        val navigation = mockk<NavigationHolder> {
            every { navController?.currentDestination } returns sheet
        }

        SsoNavigator(navigation).openPairRequest(PairRequestPayload("polkadotapp://pair?handshake=0x01"))

        verify(exactly = 0) { sheet.getAction(R.id.action_global_to_pairRequestBottomSheet) }
    }
}
