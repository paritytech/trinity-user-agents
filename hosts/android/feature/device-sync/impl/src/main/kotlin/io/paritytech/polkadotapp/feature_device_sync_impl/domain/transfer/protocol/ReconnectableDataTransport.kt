package io.paritytech.polkadotapp.feature_device_sync_impl.domain.transfer.protocol

import io.paritytech.polkadotapp.tools_media_connection_api.domain.DataTransport

interface ReconnectableDataTransport : DataTransport {
    fun reconnect()
}
