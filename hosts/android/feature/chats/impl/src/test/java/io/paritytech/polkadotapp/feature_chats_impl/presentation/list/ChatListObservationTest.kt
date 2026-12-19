package io.paritytech.polkadotapp.feature_chats_impl.presentation.list

import androidx.lifecycle.viewModelScope
import io.mockk.every
import io.mockk.mockk
import io.paritytech.polkadotapp.common.data.memory.ComputationalScope
import io.paritytech.polkadotapp.feature_chats_impl.domain.interactors.ChatListInteractor
import io.paritytech.polkadotapp.feature_chats_impl.domain.models.Chat
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.cancelAndJoin
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.flowOf
import kotlinx.coroutines.flow.launchIn
import kotlinx.coroutines.job
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.test.UnconfinedTestDispatcher
import kotlinx.coroutines.test.resetMain
import kotlinx.coroutines.test.setMain
import kotlinx.coroutines.withTimeout
import org.junit.Assert.assertEquals
import org.junit.Test

@OptIn(ExperimentalCoroutinesApi::class)
class ChatListObservationTest {
    @Test
    fun `a retained list observes only while the screen collects state`() = runBlocking<Unit> {
        val chats = MutableStateFlow(emptyList<Chat>())
        val interactor = mockk<ChatListInteractor> {
            every { with(any<ComputationalScope>()) { subscribeChats() } } returns chats
            every { with(any<ComputationalScope>()) { subscribeCallSignaling() } } returns flowOf(emptyList())
            every { subscribeDrafts() } returns flowOf(emptyMap())
            every { subscribeAllCustomMessageRenderers() } returns flowOf(emptyMap())
            every { subscribePendingIncomingRequestsCount() } returns flowOf(0)
            every { subscribeActiveCall() } returns flowOf(null)
        }
        Dispatchers.setMain(UnconfinedTestDispatcher())
        val model = ChatListViewModel(interactor, mockk(), mockk())
        try {
            assertEquals(0, chats.subscriptionCount.value)
            withTimeout(5_000) {
                repeat(2) {
                    val screen = model.state.launchIn(this)
                    chats.subscriptionCount.first { it == 1 }
                    screen.cancelAndJoin()
                    chats.subscriptionCount.first { it == 0 }
                }
            }
        } finally {
            model.viewModelScope.coroutineContext.job.cancelAndJoin()
            Dispatchers.resetMain()
        }
    }
}
