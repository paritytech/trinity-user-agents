package io.paritytech.polkadotapp.feature_chats_impl.data.declarations

import io.paritytech.polkadotapp.common.domain.model.toDataByteArray
import io.paritytech.polkadotapp.database.model.ChatRoomDeclarationsLocal
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatRoomDeclarations
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatRoomMetadataModel

// The core's chat room rules encode and read the configuration and the preview; the host keeps their bytes.
fun ChatRoomDeclarationsLocal.toDomain(): ChatRoomDeclarations = ChatRoomDeclarations(
    storedConfig = config?.toDataByteArray(),
    configGeneration = configGeneration,
    metadata = ChatRoomMetadataModel(description = description, placeholder = placeholder),
    storedPreview = preview?.toDataByteArray(),
)
