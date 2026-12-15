package io.paritytech.polkadotapp.database.model

import androidx.room.ColumnInfo
import androidx.room.Entity
import androidx.room.PrimaryKey

/**
 * What a product declared for one of its rooms (Chat Extension v2), keyed by the chat id of the room.
 * Each blob holds the bytes that the core's chat room rules make for its declaration. A null blob means
 * that the product declared nothing for that part.
 */
@Entity(tableName = "chat_room_declarations")
class ChatRoomDeclarationsLocal(
    @PrimaryKey val chatId: ByteArray,
    val config: ByteArray?,
    @ColumnInfo(defaultValue = "0") val configGeneration: Long,
    val description: String?,
    /** The text that the room screen shows while the room has no messages. */
    val placeholder: String?,
    val preview: ByteArray?,
)
