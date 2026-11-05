package io.paritytech.polkadotapp.feature_products_impl.domain.truapi.worker

import io.mockk.coEvery
import io.mockk.every
import io.mockk.mockk
import io.parity.truapi.TrUAPIHostRuntime
import uniffi.truapi.WorkerExecution
import io.parity.truapi.WorkerClaim
import uniffi.truapi.WorkerState
import io.paritytech.polkadotapp.common.domain.model.DataByteArray
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatMessageId
import io.paritytech.polkadotapp.feature_products_api.model.JsUiEvent
import io.paritytech.polkadotapp.feature_products_api.model.JsWidget
import io.paritytech.polkadotapp.feature_products_api.model.ProductChatIdParameter
import io.paritytech.polkadotapp.feature_products_api.model.RoomParticipation
import io.paritytech.polkadotapp.feature_products_impl.domain.bot.FakeChatMessaging
import io.paritytech.polkadotapp.feature_products_impl.domain.bot.ProductChatMessaging
import io.paritytech.polkadotapp.feature_products_impl.domain.bot.model.ProductChatRoom
import io.paritytech.polkadotapp.test_shared.any
import io.paritytech.polkadotapp.test_shared.argThat
import io.paritytech.polkadotapp.test_shared.eq
import io.paritytech.polkadotapp.test_shared.testDispatchers
import io.paritytech.polkadotapp.test_shared.whenever
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.awaitCancellation
import kotlinx.coroutines.cancel
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.flow
import kotlinx.coroutines.flow.flowOf
import kotlinx.coroutines.flow.toList
import kotlinx.coroutines.launch
import kotlinx.coroutines.test.StandardTestDispatcher
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.advanceTimeBy
import kotlinx.coroutines.test.advanceUntilIdle
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Test
import org.mockito.Mockito.mock
import org.mockito.Mockito.never
import org.mockito.Mockito.times
import org.mockito.Mockito.verify
import uniffi.truapi.ChatActionPayload
import uniffi.truapi.ChatMessageContent
import uniffi.truapi.HostChatActionSubscribeItem
import uniffi.truapi.HostRendererActionSubscribeItem
import uniffi.truapi.ProductId
import uniffi.truapi.ProductRendererRenderRequest
import uniffi.truapi.ProductRuntimeException
import uniffi.truapi.RenderContext
import uniffi.truapi.NativeSubscription
import uniffi.truapi.RendererObserver
import uniffi.truapi.RendererNode
import kotlin.time.Duration.Companion.minutes

@OptIn(ExperimentalCoroutinesApi::class)
class TrUAPIChatWorkerTest {
    private val productId = ProductId.parse("chat.dot").getOrThrow()
    private val roomId = ProductChatIdParameter("room-1")
    private val messageId: ChatMessageId = "msg-1"
    private val messageType = "custom.widget"
    private val messageData = DataByteArray.empty()

    private val claim = mockk<WorkerClaim>(relaxUnitFun = true)

    private fun TestScope.worker(
        runtime: TrUAPIHostRuntime = mock(),
        chatMessaging: ProductChatMessaging = FakeChatMessaging(),
        scope: CoroutineScope = CoroutineScope(StandardTestDispatcher(testScheduler)),
    ) = TrUAPIChatWorker(productId, runtime, claim, chatMessaging, scope, testDispatchers())

    private fun WorkerExecution.renders(vararg replies: RendererObserver.() -> Unit): NativeSubscription {
        val subscription: NativeSubscription = mock()
        var attempt = 0
        whenever(render(any(), any())).thenAnswer { invocation ->
            replies[minOf(attempt++, replies.lastIndex)](invocation.getArgument(1))
            subscription
        }
        return subscription
    }

    private fun RendererObserver.drawOnce() {
        onUpdate(RendererNode.Nil)
        onComplete()
    }

    private fun runningRuntime(execution: WorkerExecution): TrUAPIHostRuntime {
        val runtime: TrUAPIHostRuntime = mock()
        whenever(runtime.workerExecutionState(productId)).thenReturn(flowOf(WorkerState.Running(execution)))
        coEvery { claim.waitForExecution() } returns execution
        return runtime
    }

    @Test
    fun `a stream that draws renders once, against the room and message it was given`() = runTest {
        val execution: WorkerExecution = mock()
        val subscription = execution.renders({ drawOnce() })
        val worker = worker(runtime = runningRuntime(execution))

        val results = worker.renderMessage(roomId, messageId, messageType, messageData).toList()

        assertEquals(listOf(Result.success(JsWidget.Spacer())), results)
        verify(subscription).cancel()
        verify(subscription).close()
        var captured: ProductRendererRenderRequest? = null
        verify(execution, times(1)).render(argThat { captured = it; true }, any())
        assertEquals(
            RenderContext.ChatMessage(roomId = roomId.value, messageId = messageId, messageType = messageType),
            requireNotNull(captured).context,
        )
    }

    @Test
    fun `a stream that ends without drawing is reopened`() = runTest {
        val execution: WorkerExecution = mock()
        execution.renders({ onComplete() }, { drawOnce() })
        val worker = worker(runtime = runningRuntime(execution))

        val results = worker.renderMessage(roomId, messageId, messageType, messageData).toList()

        assertEquals(listOf(Result.success(JsWidget.Spacer())), results)
        verify(execution, times(2)).render(any(), any())
    }

    @Test
    fun `a stream that fails outright is reopened`() = runTest {
        val execution: WorkerExecution = mock()
        val subscription = execution.renders({ onError("boom") }, { drawOnce() })
        val worker = worker(runtime = runningRuntime(execution))

        val results = worker.renderMessage(roomId, messageId, messageType, messageData).toList()

        assertEquals(listOf(Result.success(JsWidget.Spacer())), results)
        verify(subscription, times(2)).cancel()
        verify(subscription, times(2)).close()
        verify(execution, times(2)).render(any(), any())
    }

    @Test
    fun `a stream that fails after drawing keeps the drawn node and reopens without emitting a failure`() = runTest {
        val execution: WorkerExecution = mock()
        execution.renders({
            onUpdate(RendererNode.Nil)
            onError("boom")
        }, { drawOnce() })
        val worker = worker(runtime = runningRuntime(execution))

        val results = worker.renderMessage(roomId, messageId, messageType, messageData).toList()

        assertEquals(listOf(Result.success(JsWidget.Spacer()), Result.success(JsWidget.Spacer())), results)
        verify(execution, times(2)).render(any(), any())
    }

    @Test
    fun `a stream that keeps failing is reopened for as long as the cell is collected`() = runTest {
        val execution: WorkerExecution = mock()
        var opened = 0
        execution.renders({
            opened++
            onUpdate(RendererNode.Nil)
            onError("boom")
        })
        val worker = worker(runtime = runningRuntime(execution), scope = CoroutineScope(StandardTestDispatcher(testScheduler)))

        val results = mutableListOf<Result<JsWidget>>()
        val collector = launch {
            worker.renderMessage(roomId, messageId, messageType, messageData).collect { results += it }
        }
        advanceTimeBy(5.minutes)

        // Gaps of 1, 2, 4, 8, 16 and then 30 seconds: five minutes hold 14 openings, past any bounded attempt count.
        assertEquals(14, opened)
        assertTrue("a node that drew must not be replaced by an error", results.all { it.isSuccess })
        collector.cancel()
    }

    @Test
    fun `a cell that drew on an earlier stream keeps its face and its stream while later streams fail without drawing`() = runTest {
        val execution: WorkerExecution = mock()
        execution.renders({
            onUpdate(RendererNode.Nil)
            onError("boom")
        }, { onError("boom") })
        val worker = worker(runtime = runningRuntime(execution))

        val results = mutableListOf<Result<JsWidget>>()
        val collector = launch {
            worker.renderMessage(roomId, messageId, messageType, messageData).collect { results += it }
        }
        advanceTimeBy(5.minutes)

        verify(execution, times(14)).render(any(), any())
        assertEquals(listOf(Result.success(JsWidget.Spacer())), results)
        collector.cancel()
    }

    @Test
    fun `a stream that never draws reports its failure after the third stream, and a replacement execution still draws`() = runTest {
        val execution: WorkerExecution = mock()
        val replacement: WorkerExecution = mock()
        execution.renders({ onError("boom") })
        replacement.renders({ drawOnce() })
        val states = MutableStateFlow<WorkerState>(WorkerState.Running(execution))
        val runtime: TrUAPIHostRuntime = mock()
        whenever(runtime.workerExecutionState(productId)).thenReturn(states)
        val worker = worker(runtime = runtime)

        val results = mutableListOf<Result<JsWidget>>()
        val collector = launch {
            worker.renderMessage(roomId, messageId, messageType, messageData).collect { results += it }
        }
        advanceTimeBy(5.minutes)

        verify(execution, times(3)).render(any(), any())
        assertTrue("the failure is reported once", results.single().isFailure)
        assertTrue("the cell must still be collected for a replacement execution", collector.isActive)

        states.value = WorkerState.Running(replacement)
        advanceUntilIdle()

        assertEquals(Result.success(JsWidget.Spacer()), results.last())
        collector.cancel()
    }

    // Nothing asks for a footer again once it failed, so its stream is never given up on.
    @Test
    fun `a footer that never draws is reopened for as long as it is collected`() = runTest {
        val execution: WorkerExecution = mock()
        execution.renders({ onError("boom") })
        val worker = worker(runtime = runningRuntime(execution))

        val results = mutableListOf<Result<JsWidget>>()
        val collector = launch {
            worker.renderRoomFooter(roomId, "register", DataByteArray.empty()).collect { results += it }
        }
        advanceTimeBy(5.minutes)

        verify(execution, times(14)).render(any(), any())
        assertTrue(results.isEmpty())
        collector.cancel()
    }

    @Test
    fun `a disposed worker stops retrying instead of reopening`() = runTest {
        val execution: WorkerExecution = mock()
        val subscription = execution.renders({})
        val states = MutableStateFlow<WorkerState>(WorkerState.Running(execution))
        val runtime: TrUAPIHostRuntime = mock()
        whenever(runtime.workerExecutionState(productId)).thenReturn(states)
        val worker = worker(runtime = runtime, scope = CoroutineScope(StandardTestDispatcher(testScheduler)))

        val results = mutableListOf<Result<JsWidget>>()
        val collector = launch {
            worker.renderMessage(roomId, messageId, messageType, messageData).collect { results += it }
        }
        advanceUntilIdle()
        verify(execution, times(1)).render(any(), any())

        states.value = WorkerState.Idle
        advanceUntilIdle()

        verify(subscription).cancel()
        verify(subscription).close()
        assertTrue(results.isEmpty())
        verify(execution, times(1)).render(any(), any())

        collector.cancel()
    }

    @Test
    fun `a render on a worker whose scope is already cancelled still draws`() = runTest {
        val execution: WorkerExecution = mock()
        execution.renders({ drawOnce() })
        val workerScope = CoroutineScope(StandardTestDispatcher(testScheduler))
        val worker = worker(runtime = runningRuntime(execution), scope = workerScope)

        workerScope.cancel()
        advanceUntilIdle()

        val results = worker.renderMessage(roomId, messageId, messageType, messageData).toList()

        assertEquals(listOf(Result.success(JsWidget.Spacer())), results)
        verify(execution, times(1)).render(any(), any())
    }

    @Test
    fun `a render whose execution dies before drawing is redrawn on the replacement execution`() = runTest {
        val dying: WorkerExecution = mock()
        val replacement: WorkerExecution = mock()
        dying.renders({ throw CancellationException("execution disposed") })
        replacement.renders({ drawOnce() })
        val states = MutableStateFlow<WorkerState>(WorkerState.Running(dying))
        val runtime: TrUAPIHostRuntime = mock()
        whenever(runtime.workerExecutionState(productId)).thenReturn(states)
        val worker = worker(runtime = runtime, scope = CoroutineScope(StandardTestDispatcher(testScheduler)))

        val results = mutableListOf<Result<JsWidget>>()
        val collector = launch {
            worker.renderMessage(roomId, messageId, messageType, messageData).collect { results += it }
        }
        advanceUntilIdle()

        assertTrue("the dying execution must not end the cell's flow", collector.isActive)

        states.value = WorkerState.Running(replacement)
        advanceUntilIdle()

        // The whole list, not lastOrNull(): a failure emitted here is a visible flash in the cell.
        assertEquals(listOf(Result.success(JsWidget.Spacer())), results)
        verify(replacement, times(1)).render(any(), any())
        verify(dying, times(1)).render(any(), any())

        collector.cancel()
    }

    @Test
    fun `an exception from the collector propagates instead of reopening the render`() = runTest {
        val execution: WorkerExecution = mock()
        execution.renders({ drawOnce() })
        val worker = worker(runtime = runningRuntime(execution))
        val boom = IllegalStateException("the feed blew up")

        val thrown = runCatching {
            worker.renderMessage(roomId, messageId, messageType, messageData).collect { throw boom }
        }.exceptionOrNull()

        // kotlinx copies the exception for stack-trace recovery, so identity is not preserved.
        assertEquals(boom.message, thrown?.message)
        verify(execution, times(1)).render(any(), any())
    }

    @Test
    fun `cancelling the collector stops the render instead of leaking it`() = runTest {
        val execution: WorkerExecution = mock()
        val replacement: WorkerExecution = mock()
        val subscription = execution.renders({})
        val states = MutableStateFlow<WorkerState>(WorkerState.Running(execution))
        val runtime: TrUAPIHostRuntime = mock()
        whenever(runtime.workerExecutionState(productId)).thenReturn(states)
        val worker = worker(runtime = runtime, scope = CoroutineScope(StandardTestDispatcher(testScheduler)))

        val collector = launch {
            worker.renderMessage(roomId, messageId, messageType, messageData).collect { }
        }
        advanceUntilIdle()
        verify(execution).render(any(), any())
        verify(subscription, never()).cancel()

        collector.cancel()
        advanceUntilIdle()

        verify(subscription).cancel()
        verify(subscription).close()
        states.value = WorkerState.Running(replacement)
        advanceUntilIdle()
        verify(replacement, never()).render(any(), any())
    }

    @Test
    fun `dispatchEvent publishes a renderer action addressed by RenderContext ChatMessage`() = runTest {
        val execution: WorkerExecution = mock()
        val runtime: TrUAPIHostRuntime = mock()
        whenever(runtime.workerExecutionState(productId)).thenReturn(flowOf(WorkerState.Running(execution)))
        val worker = worker(runtime = runtime)
        advanceUntilIdle()

        worker.dispatchEvent(
            JsUiEvent(messageId, messageType, actionId = "onTap", eventType = JsUiEvent.Type.ButtonClick, roomId = roomId),
        )
        worker.dispatchEvent(
            JsUiEvent(
                messageId,
                messageType,
                actionId = "onChange",
                eventType = JsUiEvent.Type.InputFieldValueChange("hi"),
                roomId = roomId,
            ),
        )

        val captured = mutableListOf<HostRendererActionSubscribeItem>()
        verify(runtime, times(2)).publishWorkerRendererAction(any(), argThat { captured += it; true })
        assertEquals(RenderContext.ChatMessage(roomId.value, messageId, messageType), captured[0].context)
        assertEquals("onTap", captured[0].actionId)
        assertTrue(captured[0].payload.isEmpty())
        assertEquals("hi", captured[1].payload.toString(Charsets.UTF_8))
    }

    @Test
    fun `a docked footer card renders under RenderContext ChatRoomFooter with its payload`() = runTest {
        val requests = mutableListOf<ProductRendererRenderRequest>()
        val execution = mockk<WorkerExecution> {
            every { render(capture(requests), any()) } answers {
                secondArg<RendererObserver>().drawOnce()
                mockk(relaxed = true)
            }
        }
        val worker = worker(runtime = runningRuntime(execution))

        val results = worker.renderRoomFooter(roomId, "register", DataByteArray(byteArrayOf(1))).toList()

        assertEquals(listOf(Result.success(JsWidget.Spacer())), results)
        assertEquals(listOf(RenderContext.ChatRoomFooter(roomId = roomId.value, messageType = "register")), requests.map { it.context })
        assertTrue(requests.single().payload.contentEquals(byteArrayOf(1)))
    }

    // The core routes a press by context, so a footer press addressed as a chat
    // message would reach no card the product drew.
    @Test
    fun `a footer press publishes a renderer action addressed by RenderContext ChatRoomFooter`() = runTest {
        val runtime = runningRuntime(mock())
        val worker = worker(runtime = runtime)

        worker.dispatchRoomFooterEvent(roomId, "register", "join", JsUiEvent.Type.ButtonClick)

        verify(runtime).publishWorkerRendererAction(
            eq(productId),
            argThat { it.context == RenderContext.ChatRoomFooter(roomId.value, "register") && it.actionId == "join" },
        )
    }

    @Test
    fun `onUserMessage publishes a chat action with peer native`() = runTest {
        val execution: WorkerExecution = mock()
        val worker = worker(runtime = runningRuntime(execution))

        val result = worker.onUserMessage(roomId, "hello")

        assertTrue(result.isSuccess)
        var captured: HostChatActionSubscribeItem? = null
        verify(execution).publishChatAction(argThat { captured = it; true })
        assertEquals(
            HostChatActionSubscribeItem(roomId.value, "native", ChatActionPayload.MessagePosted(ChatMessageContent.Text("hello"))),
            captured,
        )
    }

    @Test
    fun `onUserMessage fails when the claim ends before the worker runs`() = runTest {
        val runtime: TrUAPIHostRuntime = mock()
        coEvery { claim.waitForExecution() } returns null
        whenever(runtime.workerExecutionState(productId)).thenReturn(MutableStateFlow(WorkerState.Pending))
        val worker = worker(runtime = runtime)

        val result = worker.onUserMessage(roomId, "hello")

        assertTrue(result.exceptionOrNull() is IllegalStateException)
    }

    @Test
    fun `a publishChatAction failure is returned, not thrown`() = runTest {
        val execution: WorkerExecution = mock()
        val boom = ProductRuntimeException.Denied()
        whenever(execution.publishChatAction(any())).thenThrow(boom)
        val worker = worker(runtime = runningRuntime(execution))

        val result = worker.onUserMessage(roomId, "hello")

        assertSame(boom, result.exceptionOrNull())
    }

    @Test
    fun `a message with no room id is refused instead of reaching the core`() = runTest {
        val execution: WorkerExecution = mock()
        val worker = worker(runtime = runningRuntime(execution))

        val result = worker.onUserMessage(null, "hello")

        assertTrue(result.exceptionOrNull() is IllegalArgumentException)
        verify(execution, never()).publishChatAction(any())
    }

    @Test
    fun `a render with no room id fails instead of waiting on the core`() = runTest {
        val execution: WorkerExecution = mock()
        val worker = worker(runtime = runningRuntime(execution))

        val result = worker.renderMessage(null, messageId, messageType, messageData).first()

        assertTrue(result.exceptionOrNull() is IllegalArgumentException)
        verify(execution, never()).render(any(), any())
    }

    @Test
    fun `an event with no room id is dropped instead of reaching the core`() = runTest {
        val runtime = runningRuntime(mock())
        val worker = worker(runtime = runtime)

        worker.dispatchEvent(JsUiEvent(messageId, messageType, "action", JsUiEvent.Type.ButtonClick, roomId = null))

        verify(runtime, never()).publishWorkerRendererAction(any(), any())
    }

    @Test
    fun `onUserMessage propagates a genuine cancellation instead of returning a Result`() = runTest {
        val runtime: TrUAPIHostRuntime = mock()
        coEvery { claim.waitForExecution() } coAnswers { awaitCancellation() }
        whenever(runtime.workerExecutionState(productId)).thenReturn(flow { awaitCancellation() })
        val worker = worker(runtime = runtime)

        var result: Result<Unit>? = null
        val caller = launch {
            result = worker.onUserMessage(roomId, "hello")
        }
        runCurrent()

        caller.cancel()
        advanceUntilIdle()

        assertTrue(caller.isCancelled)
        assertNull("a swallowed cancellation would have let onUserMessage return a Result", result)
    }

    @Test
    fun `forwarding starts on the execution that follows a pending start, and moves to a replacement`() = runTest {
        val first: WorkerExecution = mock()
        val replacement: WorkerExecution = mock()
        val rooms = MutableSharedFlow<List<ProductChatRoom>>()
        val chatMessaging = FakeChatMessaging(rooms = rooms)
        val states = MutableStateFlow<WorkerState>(WorkerState.Pending)
        val runtime: TrUAPIHostRuntime = mock()
        whenever(runtime.workerExecutionState(productId)).thenReturn(states)

        worker(runtime = runtime, chatMessaging = chatMessaging, scope = CoroutineScope(StandardTestDispatcher(testScheduler)))
        advanceUntilIdle()

        states.value = WorkerState.Running(first)
        advanceUntilIdle()
        rooms.emit(listOf(ProductChatRoom(roomId.value, RoomParticipation.ROOM_HOST)))
        advanceUntilIdle()
        verify(first, times(1)).notifyChatRoomsChanged(any())

        states.value = WorkerState.Running(replacement)
        advanceUntilIdle()
        rooms.emit(listOf(ProductChatRoom(roomId.value, RoomParticipation.ROOM_HOST)))
        advanceUntilIdle()

        verify(replacement, times(1)).notifyChatRoomsChanged(any())
        verify(first, times(1)).notifyChatRoomsChanged(any())
    }
}
