package io.paritytech.polkadotapp.tools_remoteconfig_impl.domain

import io.mockk.coEvery
import io.mockk.coVerify
import io.mockk.coVerifyOrder
import io.mockk.every
import io.mockk.mockk
import io.paritytech.polkadotapp.tools_remoteconfig_api.DeviceGroup
import io.paritytech.polkadotapp.tools_remoteconfig_impl.data.RemoteConfigDataSource
import kotlinx.coroutines.flow.emptyFlow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Test

class RealDeviceGroupsTest {
    private val dataSource = mockk<RemoteConfigDataSource> {
        every { configUpdates() } returns emptyFlow()
        coEvery { setCustomSignal(any(), any()) } returns Result.success(Unit)
        coEvery { sync() } returns Result.success(Unit)
    }
    private val deviceGroups = RealDeviceGroups(dataSource)

    @Test
    fun `lists every device group parameter with the membership Firebase reported`() = runTest {
        coEvery { dataSource.keysWithPrefix("device_group_") } returns setOf("device_group_tester", "device_group_payments")
        coEvery { dataSource.getBoolean("device_group_tester") } returns true
        coEvery { dataSource.getBoolean("device_group_payments") } returns false

        assertEquals(
            listOf(DeviceGroup(id = "payments", isMember = false), DeviceGroup(id = "tester", isMember = true)),
            deviceGroups.groups().first()
        )
    }

    @Test
    fun `joining sends the group signal before refetching so Firebase evaluates the new membership`() = runTest {
        deviceGroups.setMember("tester", isMember = true)

        coVerifyOrder {
            dataSource.setCustomSignal("group_tester", "true")
            dataSource.sync()
        }
    }

    @Test
    fun `leaving removes the group signal`() = runTest {
        deviceGroups.setMember("tester", isMember = false)

        coVerify { dataSource.setCustomSignal("group_tester", null) }
    }
}
