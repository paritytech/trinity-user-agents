package io.paritytech.polkadotapp.feature_products_impl.domain.hostApi

import io.mockk.coEvery
import io.mockk.coVerify
import io.mockk.every
import io.mockk.mockk
import io.parity.truapi.TrUAPIProductExecution
import io.paritytech.polkadotapp.feature_products_impl.domain.truapi.ProductTrUAPIHostBridge
import io.paritytech.polkadotapp.feature_products_impl.domain.truapi.TrUAPIHostRuntimeProvider
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.onEach
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.truapi.HostDevicePermissionRequest
import uniffi.truapi.PermissionAuthorizationRequest
import uniffi.truapi.PermissionAuthorizationStatus
import uniffi.truapi.ProductId

@OptIn(ExperimentalCoroutinesApi::class)
class NativeMediaPermissionsTest {
    private val product = ProductId.parse("game.dot").getOrThrow()
    private val revision = MutableStateFlow(0L)
    private val execution = mockk<TrUAPIProductExecution>(relaxUnitFun = true) {
        coEvery { callingPermissionAuthorizationRequest() } throws IllegalStateException("no account")
        coEvery { permissionAuthorizationStatus(any()) } returns PermissionAuthorizationStatus.AUTHORIZED
    }
    private val bridge = mockk<ProductTrUAPIHostBridge> {
        every { openPermissionExecution(any(), product) } returns execution
    }
    private val runtimeProvider = mockk<TrUAPIHostRuntimeProvider> {
        every { sessionRevision } returns revision
        every { sessionOwner } returns WALLET
        coEvery { withSessionMutation(any<suspend () -> Any?>()) } coAnswers { firstArg<suspend () -> Any?>()() }
    }
    private val permissions = NativeMediaPermissions(
        accounts = mockk { coEvery { getWalletAccount().id } returns WALLET },
        runtimeProvider = runtimeProvider,
        bridgeFactory = mockk { every { create(any()) } returns bridge },
        confirmationLauncher = mockk(),
        consent = mockk(),
    )

    @Test
    fun `the rows come back once a failed read is followed by one that works`() = runTest {
        coEvery { runtimeProvider.runtime() } returns Result.failure(IllegalStateException("booting")) andThen Result.success(mockk())

        val rows = permissions.observeMediaPermissions(product)
            .onEach { if (it.isEmpty()) revision.value++ }
            .first { it.isNotEmpty() }

        assertEquals(
            listOf(HostDevicePermissionRequest.CAMERA, HostDevicePermissionRequest.MICROPHONE),
            rows.map { (it.request as PermissionAuthorizationRequest.Device).v1 },
        )
    }

    @Test
    fun `a toggle that fails is returned, not thrown`() = runTest {
        coEvery { runtimeProvider.runtime() } returns Result.failure(IllegalStateException("booting"))

        assertTrue(permissions.toggleMediaPermission(product, mockk()).isFailure)
    }

    // As with the other permissions of a product, switching one off lets the product ask again.
    @Test
    fun `switching a permission off leaves it unanswered`() = runTest {
        coEvery { runtimeProvider.runtime() } returns Result.success(mockk())
        val camera = permissions.observeMediaPermissions(product).first().first()

        permissions.toggleMediaPermission(product, camera).getOrThrow()

        coVerify { execution.setPermissionAuthorizationStatus(camera.request, PermissionAuthorizationStatus.NOT_DETERMINED) }
    }

    private companion object {
        const val WALLET = 1L
    }
}
