package io.paritytech.polkadotapp.feature_chats_impl.data.rustchat

import io.novasama.substrate_sdk_android.koltinx_serialization_scale.binary.BinaryScale
import io.novasama.substrate_sdk_android.koltinx_serialization_scale.binary.decodeFromByteArray
import io.paritytech.polkadotapp.database.dao.ChatMessageDao
import io.paritytech.polkadotapp.database.dao.ChatMessageReactionDao
import io.paritytech.polkadotapp.database.dao.ChatRoomDao
import io.paritytech.polkadotapp.database.dao.MessageRevisionDao
import io.paritytech.polkadotapp.database.model.ChatMessageLocal
import io.paritytech.polkadotapp.database.model.ChatMessageReactionLocal
import io.paritytech.polkadotapp.database.model.ChatRoomLocal
import io.paritytech.polkadotapp.database.model.MessageRevisionLocal
import io.paritytech.polkadotapp.feature_chats_api.domain.LegacyProductChatSource
import io.paritytech.polkadotapp.feature_chats_api.domain.LegacyProductRoomFooter
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatExtensionId
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatId
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ProductRoomRef
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ProductsMessageContent
import io.paritytech.polkadotapp.feature_chats_api.domain.model.toProductRoomRef
import io.paritytech.polkadotapp.feature_chats_impl.domain.models.scale.ChatMessageContentLocal
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.delay
import timber.log.Timber
import uniffi.truapi.ChatCustomBody
import uniffi.truapi.ChatImportOutcome
import uniffi.truapi.ChatMessageAuthor
import uniffi.truapi.ChatMessageBody
import uniffi.truapi.ChatMessageStatus
import uniffi.truapi.ChatRoomFooter
import uniffi.truapi.ChatStoreException
import uniffi.truapi.ImageSource
import uniffi.truapi.ImportedChatMessage
import uniffi.truapi.ImportedChatReaction
import uniffi.truapi.ImportedProductRoom
import uniffi.truapi.LegacyRoomOwnership
import uniffi.truapi.NativeChatRevision
import uniffi.truapi.NativeChatStore
import uniffi.truapi.ProductId
import java.util.Base64
import javax.inject.Inject

/** One legacy product room, keyed the way the store owns it. */
data class LegacyRoomKey(val productId: String, val roomId: String)

/** How the Rust store sees each legacy room after the import. */
data class LegacyRoomImportReport(val ownership: Map<LegacyRoomKey, LegacyRoomOwnership>)

/**
 * Reads the existing Room v81 product rooms and imports each one once into the Rust chat store,
 * before the store serves product rooms. Only explicit product rooms with a room id are read:
 * contact chats, internal rows, DMs and roomless extensions stay untouched. One room is read and
 * imported at a time, with no Room transaction held across the import call; a room the import
 * cannot keep faithfully stays in native storage.
 */
class LegacyProductRoomImporter @Inject constructor(
    private val chatRoomDao: ChatRoomDao,
    private val chatMessageDao: ChatMessageDao,
    private val chatMessageReactionDao: ChatMessageReactionDao,
    private val messageRevisionDao: MessageRevisionDao,
    private val source: LegacyProductChatSource,
) {
    suspend fun importAll(store: NativeChatStore): LegacyRoomImportReport {
        val outcomes = linkedMapOf<LegacyRoomKey, LegacyRoomOwnership>()
        for (room in chatRoomDao.getAllRooms()) {
            val ref = try {
                ChatId.fromRawValue(room.id).toProductRoomRef()
            } catch (error: CancellationException) {
                throw error
            } catch (error: Exception) {
                Timber.w(error, "Legacy product room row stays native: row does not decode")
                continue
            } ?: continue
            val key = LegacyRoomKey(productId = ref.productId.value, roomId = ref.roomId)
            if (ref.productId.value == "localhost" && ':' in ref.roomId) {
                val port = ref.roomId.substringBefore(':')
                val local = ProductId.parse("localhost:$port").getOrNull()
                if (local != null) {
                    // The legacy key cannot distinguish localhost's "port:room" from localhost:port's "room".
                    val name = ref.roomId.substringAfter(':')
                    store.blockLegacyRoom(local, name)
                    store.blockLegacyRoom(ref.productId, ref.roomId)
                    outcomes[LegacyRoomKey(local.value, name)] = LegacyRoomOwnership.BLOCKED
                    outcomes[key] = LegacyRoomOwnership.BLOCKED
                    continue
                }
            }
            outcomes[key] = importRoom(room, ref, store)
        }
        return LegacyRoomImportReport(outcomes)
    }

    private suspend fun importRoom(
        room: ChatRoomLocal,
        ref: ProductRoomRef,
        store: NativeChatStore,
    ): LegacyRoomOwnership {
        when (val ownership = store.legacyRoomOwnership(ref.productId, ref.roomId)) {
            LegacyRoomOwnership.IMPORTED -> return LegacyRoomOwnership.IMPORTED
            LegacyRoomOwnership.BLOCKED -> return LegacyRoomOwnership.BLOCKED
            LegacyRoomOwnership.PENDING -> Unit
            LegacyRoomOwnership.UNKNOWN -> {
                // Persist native ownership before reading so an interrupt or crash
                // cannot let a product create an empty Rust copy meanwhile.
                store.markLegacyRoomPending(ref.productId, ref.roomId)
            }
        }

        val attempts = 3
        for (attempt in 0 until attempts) {
            try {
                val imported = readRoom(room, ref)
                return when (store.importProductRoom(imported)) {
                    ChatImportOutcome.IMPORTED,
                    ChatImportOutcome.ALREADY_IMPORTED,
                    -> LegacyRoomOwnership.IMPORTED
                }
            } catch (error: CancellationException) {
                // The pending marker keeps native ownership until a later launch retries.
                throw error
            } catch (error: UnsupportedLegacyRoomException) {
                Timber.w(error, "Legacy product room %s/%s stays native read-only", ref.productId.value, ref.roomId)
                return blockPermanently(ref, store)
            } catch (error: ChatStoreException) {
                if (!isIncompatibleStoreError(error)) {
                    if (attempt + 1 < attempts) {
                        delay(100L shl attempt)
                        continue
                    }
                    Timber.w(error, "Legacy product room %s/%s waits for retry", ref.productId.value, ref.roomId)
                    return LegacyRoomOwnership.PENDING
                }
                Timber.w(error, "Legacy product room %s/%s stays native read-only", ref.productId.value, ref.roomId)
                return blockPermanently(ref, store)
            } catch (error: Exception) {
                if (attempt + 1 < attempts) {
                    delay(100L shl attempt)
                    continue
                }
                Timber.w(error, "Legacy product room %s/%s waits for retry", ref.productId.value, ref.roomId)
                return LegacyRoomOwnership.PENDING
            }
        }
        return LegacyRoomOwnership.PENDING
    }

    private suspend fun blockPermanently(ref: ProductRoomRef, store: NativeChatStore): LegacyRoomOwnership {
        store.blockLegacyRoom(ref.productId, ref.roomId)
        return when (store.legacyRoomOwnership(ref.productId, ref.roomId)) {
            LegacyRoomOwnership.IMPORTED -> LegacyRoomOwnership.IMPORTED
            LegacyRoomOwnership.BLOCKED -> LegacyRoomOwnership.BLOCKED
            LegacyRoomOwnership.PENDING,
            LegacyRoomOwnership.UNKNOWN,
            -> error("Legacy room ownership was not persisted")
        }
    }

    private fun isIncompatibleStoreError(error: ChatStoreException): Boolean = when (error) {
        is ChatStoreException.InvalidData,
        is ChatStoreException.ImportConflict,
        is ChatStoreException.UnsupportedConfig,
        -> true
        else -> false
    }

    private suspend fun readRoom(room: ChatRoomLocal, ref: ProductRoomRef): ImportedProductRoom {
        val rows = displayRows(chatMessageDao.getMessagesForImport(room.id))
        val messageIds = rows.map { it.id }
        val revisionsByMessage = revisionsByMessage(room.id, messageIds.toSet())
        val reactionsByMessage = if (messageIds.isEmpty()) {
            emptyMap()
        } else {
            messageIds.chunked(SQLITE_VARIABLE_LIMIT)
                .flatMap { chatMessageReactionDao.getReactionsForMessages(it) }
                .groupBy { it.messageId }
        }
        val messages = rows.map { row ->
            row.toImported(
                ref.extensionId,
                reactionsByMessage[row.id].orEmpty(),
                revisionsByMessage[row.id].orEmpty(),
            )
        }
        val name = room.name?.takeIf { it.isNotEmpty() }
            ?: source.productName(ref.productId)?.takeIf { it.isNotEmpty() }
            ?: throw UnsupportedLegacyRoomException("room has no name")
        return ImportedProductRoom(
            productId = ref.productId,
            roomId = ref.roomId,
            name = name,
            icon = legacyIcon(room.icon),
            footer = footerForImport(ref),
            createdAt = room.createdAt.toULongTimestamp("room creation"),
            messages = messages,
        )
    }

    // The reaction table holds the current reactions and message_revisions the edits: their event rows are not bubbles.
    private fun displayRows(rows: List<ChatMessageLocal>): List<ChatMessageLocal> = rows.filter { row ->
        when (row.type) {
            ChatMessageLocal.Type.REACTED, ChatMessageLocal.Type.REACTION_REMOVED -> false
            ChatMessageLocal.Type.EDITED -> if (row.origin.type == ChatMessageLocal.OriginType.USER) {
                false
            } else {
                throw UnsupportedLegacyRoomException("edit ${row.id} was not made by the user")
            }
            else -> true
        }
    }

    private suspend fun revisionsByMessage(
        chatId: ByteArray,
        messageIds: Set<String>,
    ): Map<String, List<MessageRevisionLocal>> {
        val revisions = messageRevisionDao.getRevisionsForChat(chatId).groupBy { it.messageId }
        revisions.keys.sorted().firstOrNull { it !in messageIds }?.let { target ->
            throw UnsupportedLegacyRoomException("an edit targets $target, which is not a message of the room")
        }
        return revisions
    }

    private fun footerForImport(ref: ProductRoomRef): ChatRoomFooter = when (val footer = source.roomFooter(ref.productId, ref.roomId)) {
        LegacyProductRoomFooter.Missing -> ChatRoomFooter.TextInput
        is LegacyProductRoomFooter.Stored -> footer.footer
        LegacyProductRoomFooter.Malformed -> throw UnsupportedLegacyRoomException("room footer does not decode")
    }

    private fun ChatMessageLocal.toImported(
        extensionId: ChatExtensionId,
        reactionRows: List<ChatMessageReactionLocal>,
        revisions: List<MessageRevisionLocal>,
    ): ImportedChatMessage {
        val (author, participantId) = originParticipant(origin, extensionId)
        val edited = editedState(id, author, decodeBody(this, extensionId), revisions)
        return ImportedChatMessage(
            messageId = id,
            author = author,
            originParticipantId = participantId,
            timestamp = timestamp.toULongTimestamp("message timestamp"),
            body = edited.body,
            status = status.toCoreStatus(),
            replyTo = replyToMessageId,
            editedAt = edited.editedAt,
            revision = edited.revision,
            order = sortOrder,
            unread = status == ChatMessageLocal.Status.NEW && origin.type != ChatMessageLocal.OriginType.USER,
            reactions = reactionRows
                .map { reaction -> reaction.toImported(extensionId) }
                .sortedWith(compareBy<ImportedChatReaction> { it.emoji }.thenBy { it.participantId }),
        )
    }

    /**
     * Room keeps each edit of a message as a message_revisions row, one per time, and the chat draws the revision
     * with the latest time. The store keeps an edited message as it keeps any edit: the latest text, its time, and
     * the one revision that edit replaced, with the time it had. Older revisions are not imported.
     */
    private fun editedState(
        messageId: String,
        author: ChatMessageAuthor,
        original: ChatMessageBody,
        revisions: List<MessageRevisionLocal>,
    ): EditedState {
        if (revisions.isEmpty()) return EditedState(original, editedAt = null, revision = null)
        if (author != ChatMessageAuthor.USER || original !is ChatMessageBody.Text) {
            throw UnsupportedLegacyRoomException("message $messageId has edits but is not the user's text")
        }
        val chain = revisions.sortedBy { it.timestamp }
        val latest = chain.last()
        val previous = chain.getOrNull(chain.size - 2)
        return EditedState(
            body = ChatMessageBody.Text(revisionText(latest)),
            editedAt = latest.timestamp.toULongTimestamp("edit time"),
            revision = NativeChatRevision(
                body = previous?.let { ChatMessageBody.Text(revisionText(it)) } ?: original,
                editedAt = previous?.timestamp?.toULongTimestamp("edit time"),
            ),
        )
    }

    private fun revisionText(revision: MessageRevisionLocal): String {
        val content = try {
            BinaryScale.decodeFromByteArray<ChatMessageContentLocal>(revision.content)
        } catch (error: Exception) {
            throw UnsupportedLegacyRoomException("an edit of message ${revision.messageId} does not decode", error)
        }
        val text = when (content) {
            is ChatMessageContentLocal.Text -> content.text
            is ChatMessageContentLocal.RichText ->
                content.content.text.takeIf { content.content.attachments.isNullOrEmpty() }
            else -> null
        }
        return text
            ?: throw UnsupportedLegacyRoomException("an edit of message ${revision.messageId} is not plain text")
    }

    private class EditedState(val body: ChatMessageBody, val editedAt: ULong?, val revision: NativeChatRevision?)

    private fun decodeBody(row: ChatMessageLocal, extensionId: ChatExtensionId): ChatMessageBody {
        if (row.type != ChatMessageLocal.Type.TEXT && row.type != ChatMessageLocal.Type.CUSTOM) {
            throw UnsupportedLegacyRoomException("message ${row.id} has unsupported native type ${row.type}")
        }
        return when (val content = decodeContent(row)) {
            is ChatMessageContentLocal.Text -> ChatMessageBody.Text(content.text)
            is ChatMessageContentLocal.Custom -> decodeCustom(row, content, extensionId)
            else -> throw UnsupportedLegacyRoomException("message ${row.id} has an unsupported content type")
        }
    }

    private fun decodeContent(row: ChatMessageLocal): ChatMessageContentLocal = try {
        BinaryScale.decodeFromByteArray<ChatMessageContentLocal>(row.content)
    } catch (error: Exception) {
        throw UnsupportedLegacyRoomException("message ${row.id} content does not decode", error)
    }

    private fun decodeCustom(
        row: ChatMessageLocal,
        content: ChatMessageContentLocal.Custom,
        extensionId: ChatExtensionId,
    ): ChatMessageBody {
        val raw = customPayload(row, content, extensionId)
        val custom = try {
            BinaryScale.decodeFromByteArray(ProductsMessageContent.serializer(), raw)
        } catch (error: Exception) {
            throw UnsupportedLegacyRoomException("message ${row.id} custom payload does not decode", error)
        }
        return ChatMessageBody.Custom(
            message = ChatCustomBody(
                messageType = custom.messageType,
                payload = custom.data.value,
            ),
            alt = custom.alt,
        )
    }

    private fun customPayload(
        row: ChatMessageLocal,
        content: ChatMessageContentLocal.Custom,
        extensionId: ChatExtensionId,
    ): ByteArray {
        if (content.rendererId != extensionId) {
            throw UnsupportedLegacyRoomException("message ${row.id} belongs to another renderer")
        }
        return content.rawContent
            ?: throw UnsupportedLegacyRoomException("message ${row.id} has no custom payload")
    }

    private fun originParticipant(
        origin: ChatMessageLocal.Origin,
        extensionId: ChatExtensionId,
    ): Pair<ChatMessageAuthor, String> = when (origin.type) {
        ChatMessageLocal.OriginType.USER ->
            ChatMessageAuthor.USER to USER_PARTICIPANT
        ChatMessageLocal.OriginType.MIDDLEWARE ->
            if (origin.key?.decodeToString() == extensionId) {
                ChatMessageAuthor.PRODUCT to PRODUCT_PARTICIPANT
            } else {
                ChatMessageAuthor.OTHER to OTHER_PARTICIPANT
            }
        ChatMessageLocal.OriginType.CONTACT ->
            ChatMessageAuthor.OTHER to OTHER_PARTICIPANT
    }

    private fun ChatMessageReactionLocal.toImported(extensionId: ChatExtensionId): ImportedChatReaction {
        val participant = when (origin.type) {
            ChatMessageLocal.OriginType.USER -> USER_PARTICIPANT
            ChatMessageLocal.OriginType.MIDDLEWARE ->
                if (origin.key?.decodeToString() == extensionId) PRODUCT_PARTICIPANT else OTHER_PARTICIPANT
            ChatMessageLocal.OriginType.CONTACT -> OTHER_PARTICIPANT
        }
        return ImportedChatReaction(
            participantId = participant,
            emoji = emoji,
            seen = participant == USER_PARTICIPANT,
        )
    }

    private fun ChatMessageLocal.Status.toCoreStatus(): ChatMessageStatus = when (this) {
        ChatMessageLocal.Status.PROCESSING -> ChatMessageStatus.PREPARING
        ChatMessageLocal.Status.NEW,
        ChatMessageLocal.Status.IS_SENT,
        -> ChatMessageStatus.SENT
        ChatMessageLocal.Status.IS_DELIVERED -> ChatMessageStatus.DELIVERED
        ChatMessageLocal.Status.IS_READ -> ChatMessageStatus.READ
        ChatMessageLocal.Status.DELIVERY_FAILED -> ChatMessageStatus.FAILED
    }

    private fun legacyIcon(text: String?): ImageSource? {
        if (text.isNullOrEmpty()) return null
        val comma = text.indexOf(',')
        if (comma <= 0) return null
        val header = text.substring(0, comma).lowercase()
        if (!header.startsWith("data:") || !header.endsWith(";base64")) return null
        val mediaType = header.removePrefix("data:").removeSuffix(";base64")
        val bytes = runCatching { Base64.getDecoder().decode(text.substring(comma + 1)) }.getOrNull() ?: return null
        if (bytes.isEmpty() || bytes.size > CHAT_ICON_MAX_BYTES) return null
        val matches = when (mediaType) {
            "image/png" -> bytes.size >= PNG_SIGNATURE.size &&
                bytes.copyOfRange(0, PNG_SIGNATURE.size).contentEquals(PNG_SIGNATURE)
            "image/jpeg" -> bytes.size >= 3 &&
                bytes[0] == 0xFF.toByte() && bytes[1] == 0xD8.toByte() && bytes[2] == 0xFF.toByte()
            "image/webp" -> bytes.size >= 12 &&
                bytes.copyOfRange(0, 4).contentEquals("RIFF".toByteArray()) &&
                bytes.copyOfRange(8, 12).contentEquals("WEBP".toByteArray())
            else -> false
        }
        return if (matches) ImageSource.Inline(bytes) else null
    }

    private fun Long.toULongTimestamp(what: String): ULong {
        if (this < 0) throw UnsupportedLegacyRoomException("$what is negative")
        return toULong()
    }

    private class UnsupportedLegacyRoomException(message: String, cause: Throwable? = null) : Exception(message, cause)

    private companion object {
        const val USER_PARTICIPANT = "user"
        const val PRODUCT_PARTICIPANT = "product"
        const val OTHER_PARTICIPANT = "other"
        const val CHAT_ICON_MAX_BYTES = 64 * 1024
        const val SQLITE_VARIABLE_LIMIT = 500
        val PNG_SIGNATURE = byteArrayOf(0x89.toByte(), 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A)
    }
}
