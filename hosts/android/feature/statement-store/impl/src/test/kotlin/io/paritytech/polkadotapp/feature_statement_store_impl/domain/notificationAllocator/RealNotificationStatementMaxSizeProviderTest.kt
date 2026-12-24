package io.paritytech.polkadotapp.feature_statement_store_impl.domain.notificationAllocator

import io.mockk.coEvery
import io.mockk.mockk
import io.paritytech.polkadotapp.common.utils.InformationSize.Companion.bytes
import io.paritytech.polkadotapp.feature_statement_store_impl.data.repository.NotificationSlotRepository
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Test

class RealNotificationStatementMaxSizeProviderTest {
    private val repository: NotificationSlotRepository = mockk()
    private val provider = RealNotificationStatementMaxSizeProvider(repository)

    @Test
    fun `returns the on-chain allowance when the repository reads it`() = runBlocking {
        coEvery { repository.notificationStatementMaxSize() } returns Result.success(10_240.bytes)

        val maxSize = provider.maxSize()

        assertEquals(Result.success(10_240.bytes), maxSize)
    }

    @Test
    fun `falls back to the runtime default when the repository fails`() = runBlocking {
        val readFailure = IllegalStateException("RuntimeParametersKey has no StatementStorage.NotificationAllowance variant")
        coEvery { repository.notificationStatementMaxSize() } returns Result.failure(readFailure)

        val maxSize = provider.maxSize()

        assertEquals(Result.success(2_560.bytes), maxSize)
    }
}
