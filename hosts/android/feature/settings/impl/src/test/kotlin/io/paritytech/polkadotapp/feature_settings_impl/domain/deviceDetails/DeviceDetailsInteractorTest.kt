package io.paritytech.polkadotapp.feature_settings_impl.domain.deviceDetails

import io.mockk.mockk
import io.paritytech.polkadotapp.feature_sso_api.domain.PairedHosts
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Test
import uniffi.truapi.PairedHost
import uniffi.truapi.PairedSsoPeer
import uniffi.truapi.PairingProposalMetadata
import uniffi.truapi.UnpairHostException
import uniffi.truapi.Unpaired

class DeviceDetailsInteractorTest {
    private val device = PairedHost(
        pairingId = 1L,
        peer = PairedSsoPeer(ByteArray(32) { 1 }, ByteArray(32) { 2 }),
        metadata = PairingProposalMetadata(null, null, null, null, null),
        pairedAt = 0uL,
    )

    // A device can disconnect while its removal waits for the user to confirm, and then nothing is left to remove.
    @Test
    fun `a device that is no longer paired counts as removed`() = runTest {
        val interactor = interactorWhoseUnpairing(Result.failure(UnpairHostException.NotPaired()))

        assertEquals(Result.success(Unit), interactor.removeDevice(device))
    }

    // A removal that failed leaves the device paired, so the user must not see it as removed.
    @Test
    fun `any other failure to unpair is reported`() = runTest {
        val failure = UnpairHostException.Storage("disk full")
        val interactor = interactorWhoseUnpairing(Result.failure(failure))

        assertEquals(Result.failure<Unit>(failure), interactor.removeDevice(device))
    }

    // mockk cannot stub a suspend function of an interface that has a function with a context parameter.
    private fun interactorWhoseUnpairing(result: Result<Unpaired>) = DeviceDetailsInteractor(
        object : PairedHosts by mockk() {
            override suspend fun unpair(peer: PairedSsoPeer) = result
        }
    )
}
