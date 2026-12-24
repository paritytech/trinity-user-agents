package io.paritytech.polkadotapp.feature_device_sync_impl.data.signaling

import kotlinx.coroutines.flow.Flow

interface SyncSignalingTransport {
    fun send(envelope: SyncSignalingEnvelope)

    fun subscribeEnvelopes(): Flow<SyncSignalingEnvelope>
}
