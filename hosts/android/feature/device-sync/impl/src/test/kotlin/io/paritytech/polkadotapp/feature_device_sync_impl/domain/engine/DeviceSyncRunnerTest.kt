package io.paritytech.polkadotapp.feature_device_sync_impl.domain.engine

import io.mockk.coEvery
import io.mockk.every
import io.mockk.mockk
import io.novasama.substrate_sdk_android.koltinx_serialization_scale.binary.BinaryScale
import io.novasama.substrate_sdk_android.koltinx_serialization_scale.binary.encodeToByteArray
import io.paritytech.polkadotapp.common.data.time.TimeProvider
import io.paritytech.polkadotapp.common.domain.model.intoAccountId
import io.paritytech.polkadotapp.feature_device_sync_impl.data.mappers.toScale
import io.paritytech.polkadotapp.feature_device_sync_impl.data.model.scale.SyncMessageScale
import io.paritytech.polkadotapp.tools_media_connection_api.domain.PeerChannel
import io.paritytech.polkadotapp.tools_media_connection_api.domain.models.PeerChannelConnectionState
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.test.advanceTimeBy
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Test
import kotlin.time.Duration.Companion.milliseconds
import kotlin.time.Duration.Companion.nanoseconds
import kotlin.time.Duration.Companion.seconds
import kotlin.time.Instant

@OptIn(ExperimentalCoroutinesApi::class)
class DeviceSyncRunnerTest {
    private val changes = MutableSharedFlow<Unit>()
    private val incoming = MutableSharedFlow<ByteArray>()
    private val outgoing = mutableListOf<ByteArray>()
    private val checkpoints = mutableListOf<Instant>()
    private val collectedFrom = mutableListOf<Instant>()
    private val start = Instant.fromEpochMilliseconds(1_000L)
    private val timeProvider = mockk<TimeProvider>()
    private val collector = mockk<SyncEntityCollector>()

    @Test
    fun `a retry keeps the last checkpoint until the matching ack`() = runTest {
        val chats = listOf(SyncEntity.ChatsAdded(listOf(ByteArray(32).intoAccountId())))
        coEvery { collector.collect(capture(collectedFrom)) } returnsMany listOf(chats, chats, emptyList())
        every { timeProvider.now() } returnsMany listOf(start, start + 31.seconds, start + 32.seconds)
        val runner = runner()
        backgroundScope.launch { runner.run(channel(), start) }
        runCurrent()

        changes.emit(Unit)
        runCurrent()
        advanceTimeBy(30.seconds)
        runCurrent()
        incoming.emit(ack(6u))
        runCurrent()
        assertEquals(listOf(start, start) to emptyList<Instant>(), collectedFrom to checkpoints)

        incoming.emit(ack(7u))
        runCurrent()
        changes.emit(Unit)
        runCurrent()

        val sent = outgoing.map {
            val message = BinaryScale.decodeFromByteArray(SyncMessageScale.serializer(), it) as SyncMessageScale.Update
            message.update.id to message.update.timePoint
        }
        assertEquals(listOf(6u to 999uL, 7u to 31_999uL), sent)
        val afterAck = Instant.fromEpochMilliseconds(31_999L)
        assertEquals(listOf(start, start, afterAck), collectedFrom)
        assertEquals(listOf(afterAck, afterAck + 1.seconds), checkpoints)
    }

    @Test
    fun `empty scans advance by whole milliseconds and never go backwards when the clock rolls back`() = runTest {
        coEvery { collector.collect(capture(collectedFrom)) } returns emptyList()
        every { timeProvider.now() } returnsMany listOf(start + 2.milliseconds + 1.nanoseconds, start, start)
        val runner = runner()
        backgroundScope.launch { runner.run(channel(), start) }
        runCurrent()

        repeat(3) {
            changes.emit(Unit)
            runCurrent()
        }

        assertEquals(emptyList<ByteArray>(), outgoing)
        assertEquals(listOf(start, start + 1.milliseconds, start + 1.milliseconds), collectedFrom)
        assertEquals(List(3) { start + 1.milliseconds }, checkpoints)
    }

    private fun ack(id: UInt) = BinaryScale.encodeToByteArray(SyncMessage.Ack(id).toScale())

    private fun channel() = mockk<PeerChannel> {
        every { connectionState } returns MutableStateFlow(PeerChannelConnectionState.Connected)
        every { dataTransport } returns mockk {
            every { subscribeMessages(any()) } returns incoming
            coEvery { send(any(), capture(outgoing)) } returns Unit
        }
    }

    private fun runner() = DeviceSyncRunner(
        peerLogId = "desktop",
        advanceCheckpoint = { checkpoints += it },
        updateIdProvider = mockk { coEvery { nextId() } returnsMany listOf(6u, 7u) },
        collectors = listOf(collector),
        applier = mockk(),
        localSyncTrigger = mockk { every { observe() } returns changes },
        timeProvider = timeProvider,
        databaseWriteLock = mockk {
            coEvery { withWriteLock(any<suspend () -> Instant>()) } coAnswers { firstArg<suspend () -> Instant>().invoke() }
        },
    )
}
