package io.paritytech.polkadotapp.app.root.domain.main

import io.paritytech.polkadotapp.common.data.memory.ComputationalScope
import io.paritytech.polkadotapp.feature_chats_api.domain.ChatMessageSender
import io.paritytech.polkadotapp.feature_usernames_api.domain.usecase.ObserveAccountOnboardingStatusUseCase
import kotlinx.coroutines.flow.first
import javax.inject.Inject

/**
 * Starts the chat extensions once the account is onboarded. It runs for the whole activity, because a
 * chat opened from a notification or restored after process death never shows the main screen.
 */
class StartChatExtensionsUseCase @Inject constructor(
    private val observeAccountOnboardingStatus: ObserveAccountOnboardingStatusUseCase,
    private val messageSender: ChatMessageSender,
) {
    context(scope: ComputationalScope)
    suspend operator fun invoke() {
        observeAccountOnboardingStatus().first { it.isOnboarded }
        messageSender.startExtensions()
    }
}
