package io.paritytech.polkadotapp.feature_settings_impl.domain.deviceDetails

import io.paritytech.polkadotapp.feature_sso_api.domain.PairedHosts
import io.paritytech.polkadotapp.feature_sso_api.domain.deviceId
import io.paritytech.polkadotapp.test_shared.assertSuccess
import io.paritytech.polkadotapp.test_shared.whenever
import kotlinx.coroutines.flow.flowOf
import kotlinx.coroutines.flow.toList
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Test
import org.mockito.Mockito.mock
import uniffi.truapi.PairedHost
import uniffi.truapi.PairedSsoPeer
import uniffi.truapi.PairingProposalMetadata
import uniffi.truapi.UnpairHostException

class DeviceDetailsInteractorTest {
    // MockK cannot unbox unpair's Result when the same interface declares a context parameter.
    private val pairedHosts = mock(PairedHosts::class.java)
    private val interactor = DeviceDetailsInteractor(pairedHosts)
    private val device = PairedHost(
        pairingId = 1L,
        peer = PairedSsoPeer(ByteArray(32) { 1 }, ByteArray(32) { 2 }),
        metadata = PairingProposalMetadata(null, null, null, null, null),
        pairedAt = 0uL,
    )

    @Test
    fun `a re-pair with the same keys closes the original device details`() = runTest {
        val replacement = device.copy(pairingId = 2L)
        whenever(pairedHosts.observe()).thenReturn(flowOf(listOf(device), listOf(replacement)))

        assertEquals(listOf(device, null), interactor.observeDevice(device.deviceId).toList())
    }

    @Test
    fun `a device that is no longer paired counts as removed`() = runTest {
        whenever(pairedHosts.unpair(device.peer)).thenReturn(Result.failure(UnpairHostException.NotPaired()))

        assertSuccess(interactor.removeDevice(device))
    }

    @Test
    fun `any other failure to unpair is reported`() = runTest {
        val failure = UnpairHostException.Storage("disk full")
        whenever(pairedHosts.unpair(device.peer)).thenReturn(Result.failure(failure))

        assertEquals(Result.failure<Unit>(failure), interactor.removeDevice(device))
    }
}
