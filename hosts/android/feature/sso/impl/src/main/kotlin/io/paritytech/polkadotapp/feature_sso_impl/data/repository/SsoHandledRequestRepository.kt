package io.paritytech.polkadotapp.feature_sso_impl.data.repository

import io.paritytech.polkadotapp.database.dao.SsoHandledRequestDao
import io.paritytech.polkadotapp.database.model.SsoHandledRequestLocal
import io.paritytech.polkadotapp.feature_sso_impl.domain.session.model.SsoHostMessage
import javax.inject.Inject

class SsoHandledRequestRepository @Inject constructor(
    private val ssoHandledRequestDao: SsoHandledRequestDao,
) {
    suspend fun wasHandled(message: SsoHostMessage): Boolean {
        return ssoHandledRequestDao.isHandled(message.sessionId.value, message.id)
    }

    suspend fun markHandled(message: SsoHostMessage) {
        ssoHandledRequestDao.insert(
            SsoHandledRequestLocal(sessionId = message.sessionId.value, requestId = message.id)
        )
    }
}
