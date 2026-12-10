package io.paritytech.polkadotapp.feature_usernames_impl.data.signing

import io.novasama.substrate_sdk_android.koltinx_serialization_scale.binary.annotations.FixedLength
import io.paritytech.polkadotapp.chains.util.scaleEncodeBinary
import io.paritytech.polkadotapp.common.domain.model.AccountId
import io.paritytech.polkadotapp.common.domain.model.EncodedPublicKey
import io.paritytech.polkadotapp.common.utils.scale.AccountEcdhKeyScaleSerializer
import io.paritytech.polkadotapp.feature_usernames_api.domain.model.Username
import kotlinx.serialization.Serializable

@Serializable
class UsernameConsumerRegistrationMessage(
    @FixedLength(32) val account: ByteArray,
    @FixedLength(32) val verifier: ByteArray,
    @FixedLength(AccountEcdhKeyScaleSerializer.CONTAINER_SIZE_BYTES) val identifierKey: ByteArray,
    val username: ByteArray,
    val reservedUsername: ByteArray?,
) {
    companion object {
        fun signingPayload(
            account: AccountId,
            verifier: AccountId,
            identifierKey: EncodedPublicKey,
            username: Username,
        ): ByteArray {
            return UsernameConsumerRegistrationMessage(
                account = account.value,
                verifier = verifier.value,
                identifierKey = identifierKey.value,
                username = username.getDisplayUsername().encodeToByteArray(),
                reservedUsername = username.base.encodeToByteArray(),
            ).scaleEncodeBinary()
        }
    }
}
