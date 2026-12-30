package io.paritytech.polkadotapp.app.root.navigation.settings

import androidx.navigation.NavBackStackEntry
import androidx.navigation.NavController
import io.mockk.every
import io.mockk.mockk
import io.mockk.verify
import io.paritytech.polkadotapp.app.R
import io.paritytech.polkadotapp.app.root.navigation.NavigationHolder
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.test.runTest
import org.junit.Test

class SettingsNavigatorTest {
    @Test
    fun `a disconnected device cannot dismiss a pairing sheet on top of it`() = runTest {
        val details = mockk<NavBackStackEntry> { every { destination.id } returns R.id.deviceDetailsFragment }
        val sheet = mockk<NavBackStackEntry> { every { destination.id } returns R.id.pairRequestBottomSheet }
        val current = MutableStateFlow(sheet)
        val controller = mockk<NavController> {
            every { currentBackStackEntryFlow } returns current
            every { currentDestination } answers { current.value.destination }
            every { popBackStack() } returns true
        }
        val navigation = mockk<NavigationHolder> { every { navController } returns controller }
        val router = SettingsNavigator(navigation, mockk(), mockk(), mockk())

        val close = launch(start = CoroutineStart.UNDISPATCHED) { router.closeDeviceDetails() }
        verify(exactly = 0) { controller.popBackStack() }

        current.value = details
        close.join()
        verify(exactly = 1) { controller.popBackStack() }
    }
}
