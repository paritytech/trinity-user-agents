@file:OptIn(ExperimentalStdlibApi::class)

package io.paritytech.polkadotapp.feature_usernames_impl.data.signing

import io.paritytech.polkadotapp.common.domain.model.toDataByteArray
import io.paritytech.polkadotapp.feature_usernames_api.domain.model.Username
import org.junit.Assert.assertEquals
import org.junit.Test

class UsernameConsumerRegistrationMessageTest {
    @Test
    fun `payload appends the username and the reserved base after the identifier key`() {
        val payload = UsernameConsumerRegistrationMessage.signingPayload(
            account = ByteArray(32) { 1 }.toDataByteArray(),
            verifier = ByteArray(32) { 2 }.toDataByteArray(),
            identifierKey = ByteArray(65) { 3 }.toDataByteArray(),
            username = Username.fromParts("ab", index = null),
        )

        val username = "08" + "6162"
        val reservedUsername = "01" + "08" + "6162"
        val expected = "01".repeat(32) + "02".repeat(32) + "03".repeat(65) + username + reservedUsername

        assertEquals(expected, payload.toHexString())
    }
}
