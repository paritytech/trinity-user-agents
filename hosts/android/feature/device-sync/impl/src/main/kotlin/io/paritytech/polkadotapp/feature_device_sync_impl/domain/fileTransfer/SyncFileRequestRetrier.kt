package io.paritytech.polkadotapp.feature_device_sync_impl.domain.fileTransfer

import io.paritytech.polkadotapp.common.utils.InformationSize
import io.paritytech.polkadotapp.feature_device_sync_api.domain.SiblingFileOutcome
import io.paritytech.polkadotapp.feature_device_sync_api.domain.SiblingFileRequest
import javax.inject.Inject

class SyncFileRequestRetrier @Inject constructor() {
    private companion object {
        const val HASH_MISMATCH_RETRY_COUNT = 2
    }

    suspend fun request(
        requester: SyncFileRequester,
        requests: List<SiblingFileRequest>,
        onBytes: (InformationSize) -> Unit,
    ): List<SiblingFileOutcome> {
        val outcomes = requester.request(requests, onBytes).toMutableList()

        repeat(HASH_MISMATCH_RETRY_COUNT) {
            val mismatched = outcomes.indices.filter { outcomes[it] == SiblingFileOutcome.HashMismatch }
            if (mismatched.isEmpty()) return outcomes

            val retried = requester.request(mismatched.map { requests[it] }, onBytes = {})
            mismatched.zip(retried).forEach { (index, outcome) -> outcomes[index] = outcome }
        }

        return outcomes
    }
}
