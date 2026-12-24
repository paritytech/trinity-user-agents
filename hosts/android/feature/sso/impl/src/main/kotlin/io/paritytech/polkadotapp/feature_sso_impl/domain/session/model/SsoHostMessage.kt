package io.paritytech.polkadotapp.feature_sso_impl.domain.session.model

import io.paritytech.polkadotapp.feature_statement_store_api.domain.models.EncodedMessage

/**
 * One message from a paired host, as the bytes the core decodes. Only the id every message starts with is read
 * here, so a request this app version does not know still reaches the core.
 */
class SsoHostMessage(
    val sessionId: SsoSessionId,
    val id: String,
    val bytes: EncodedMessage,
)
