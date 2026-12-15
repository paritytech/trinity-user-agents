package io.paritytech.polkadotapp.database.dao

import androidx.room.Room
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import io.paritytech.polkadotapp.database.AppDatabase
import io.paritytech.polkadotapp.database.model.ChatMessageLocal
import io.paritytech.polkadotapp.database.model.ChatRoomLocal
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.Deferred
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.async
import kotlinx.coroutines.runBlocking
import org.junit.After
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith

/**
 * A product room change reads the facts, takes the decision of the core's chat room rules and writes it in one
 * transaction of `ChatRoomDeclarationsDao.withTransaction` (ADAPT-TXN-001). The writes go through other DAOs too, so
 * this checks that they join that transaction: a failure after the first write leaves the room as it was.
 */
@RunWith(AndroidJUnit4::class)
class ChatRoomDeclarationsTransactionTest {
    private val chatId = byteArrayOf(0x01)

    private lateinit var database: AppDatabase

    @Before
    fun setUp() = runBlocking<Unit> {
        database = Room.inMemoryDatabaseBuilder(
            InstrumentationRegistry.getInstrumentation().targetContext,
            AppDatabase::class.java
        ).build()

        database.chatRoomDao().insert(ChatRoomLocal(id = chatId, createdAt = 0, name = null, icon = null))
        database.chatRoomDeclarationsDao().setConfig(chatId, byteArrayOf(0))
        withMessage("m1", content = "a")
    }

    @After
    fun tearDown() {
        database.close()
    }

    @Test
    fun aFailureAfterTheFirstWriteRollsBackEveryWrite() = runBlocking<Unit> {
        val declarations = database.chatRoomDeclarationsDao()

        val failure = runCatching {
            declarations.withTransaction {
                database.chatMessageDao().updateReplyTo("m1", "m0")
                declarations.setConfig(chatId, byteArrayOf(1))
                declarations.setPreview(chatId, byteArrayOf(2))
                error("the write after the first one fails")
            }
        }.exceptionOrNull()

        assertEquals("the write after the first one fails", failure?.message)
        assertNull(database.chatMessageDao().getMessage("m1")?.replyToMessageId)
        val stored = declarations.get(chatId)!!
        assertArrayEquals(byteArrayOf(0), stored.config)
        assertEquals(1L, stored.configGeneration)
        assertNull(stored.preview)
    }

    // A room and its configuration commit together, so a refused configuration leaves no room behind.
    @Test
    fun aRefusedConfigurationRollsBackTheNewRoom() = runBlocking<Unit> {
        val declarations = database.chatRoomDeclarationsDao()
        val newRoom = byteArrayOf(0x05)

        runCatching {
            declarations.withTransaction {
                database.chatRoomDao().insert(ChatRoomLocal(id = newRoom, createdAt = 0, name = "Lobby", icon = null))
                declarations.setConfig(newRoom, byteArrayOf(0))
                error("the configuration is refused")
            }
        }

        assertEquals(false, database.chatRoomDao().exists(newRoom))
        assertNull(declarations.get(newRoom))
    }

    @Test
    fun aDiscardClearsThePreviewAndKeepsTheRestOfTheDeclarations() = runBlocking<Unit> {
        val declarations = database.chatRoomDeclarationsDao()
        declarations.setPreview(chatId, byteArrayOf(2))

        declarations.withTransaction {
            database.chatMessageDao().deleteAllMessages(chatId)
            declarations.clearPreview(chatId)
            declarations.setConfig(chatId, byteArrayOf(1))
        }

        val stored = declarations.get(chatId)!!
        assertNull(stored.preview)
        assertArrayEquals(byteArrayOf(1), stored.config)
        assertEquals(2L, stored.configGeneration)
        assertNull(database.chatMessageDao().getMessage("m1"))
    }

    // A product's post checks its room and stores the message through the contact store's transaction. That
    // transaction joins the room check's one, so no delete can commit between the check and the insert.
    @Test
    fun aMessageStoredAfterTheRoomCheckCommitsWithIt() = runBlocking<Unit> {
        val declarations = database.chatRoomDeclarationsDao()

        runCatching {
            declarations.withTransaction {
                check(database.chatRoomDao().exists(chatId))
                database.contactDao().withTransaction { withMessage("m2", content = "b") }
                error("the transaction fails after the insert")
            }
        }

        assertNull(database.chatMessageDao().getMessage("m2"))
    }

    // A delete that starts while a post holds its room check waits for the post, and then removes its message too.
    @Test
    fun aDeleteThatStartsDuringAPostRemovesThePostedMessage() = runBlocking<Unit> {
        val declarations = database.chatRoomDeclarationsDao()
        val deleteStarted = CompletableDeferred<Unit>()
        lateinit var deletion: Deferred<Unit>

        declarations.withTransaction {
            check(database.chatRoomDao().exists(chatId))
            deletion = async(Dispatchers.IO) {
                deleteStarted.complete(Unit)
                declarations.withTransaction {
                    database.chatRoomDao().delete(chatId)
                    database.chatMessageDao().deleteAllMessages(chatId)
                }
            }
            deleteStarted.await()
            database.contactDao().withTransaction { withMessage("m2", content = "b") }
        }
        deletion.await()

        assertEquals(false to null, database.chatRoomDao().exists(chatId) to database.chatMessageDao().getMessage("m2"))
    }

    private suspend fun withMessage(id: String, content: String) {
        database.chatMessageDao().saveMessage(
            ChatMessageLocal(
                id = id,
                chatId = chatId,
                timestamp = 1,
                updatedAt = 0,
                sortOrder = ChatMessageLocal.UNORDERED,
                origin = ChatMessageLocal.Origin(type = ChatMessageLocal.OriginType.CONTACT, key = byteArrayOf(0x02)),
                status = ChatMessageLocal.Status.NEW,
                type = ChatMessageLocal.Type.TEXT,
                searchableContent = "",
                content = content.encodeToByteArray(),
                replyToMessageId = null,
                isInternal = false
            ),
            placement = ChatMessageDao.Placement.Latest,
            onSaved = {},
        )
    }
}
