package io.paritytech.polkadotapp.app.root.domain.main

import io.mockk.every
import io.mockk.mockk
import io.mockk.verify
import io.paritytech.polkadotapp.common.data.memory.ComputationalScope
import io.paritytech.polkadotapp.feature_chats_api.domain.ChatMessageSender
import io.paritytech.polkadotapp.feature_usernames_api.domain.model.AccountOnboardingStatus
import io.paritytech.polkadotapp.feature_usernames_api.domain.model.Username
import io.paritytech.polkadotapp.feature_usernames_api.domain.usecase.ObserveAccountOnboardingStatusUseCase
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import org.junit.Test

class StartChatExtensionsUseCaseTest {
    private val onboarded = AccountOnboardingStatus(
        accountCreated = true,
        usernameClaimed = Username.fromParts("alice", 1),
        queuedUsername = null,
    )
    private val status = MutableStateFlow(AccountOnboardingStatus.EMPTY)
    private val observeStatus = mockk<ObserveAccountOnboardingStatusUseCase> {
        every { this@mockk.invoke() } returns status
    }
    private val messageSender = mockk<ChatMessageSender>(relaxed = true)
    private val startChatExtensions = StartChatExtensionsUseCase(observeStatus, messageSender)

    @Test
    fun `an onboarded account starts the extensions once`() = runTest {
        status.value = onboarded
        val scope = ComputationalScope(backgroundScope)

        startIn(scope)
        status.value = onboarded.copy(queuedUsername = Username.fromParts("alice", 2))
        runCurrent()

        verify(exactly = 1) { with(scope) { messageSender.startExtensions() } }
    }

    @Test
    fun `the extensions wait until onboarding ends`() = runTest {
        val scope = ComputationalScope(backgroundScope)

        startIn(scope)
        verify(exactly = 0) { with(scope) { messageSender.startExtensions() } }

        status.value = onboarded
        runCurrent()

        verify(exactly = 1) { with(scope) { messageSender.startExtensions() } }
    }

    private fun TestScope.startIn(scope: ComputationalScope) {
        backgroundScope.launch { with(scope) { startChatExtensions() } }
        runCurrent()
    }
}
