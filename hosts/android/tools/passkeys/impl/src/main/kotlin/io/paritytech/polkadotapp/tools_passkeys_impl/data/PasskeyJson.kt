package io.paritytech.polkadotapp.tools_passkeys_impl.data

import io.paritytech.polkadotapp.common.utils.mapError
import io.paritytech.polkadotapp.common.utils.runCancellableCatching
import kotlinx.serialization.DeserializationStrategy
import kotlinx.serialization.json.Json

class MalformedPasskeyResponseException(message: String) : IllegalStateException(message)

// The decoding error is not kept as the cause: its message can quote the response, PRF output included.
internal fun <T> Json.decodePasskeyResponse(
    deserializer: DeserializationStrategy<T>,
    responseJson: String,
): Result<T> {
    return runCancellableCatching { decodeFromString(deserializer, responseJson) }
        .mapError { error -> malformedResponse(deserializer, error) }
}

private fun malformedResponse(deserializer: DeserializationStrategy<*>, error: Throwable): Throwable {
    val expectedShape = deserializer.descriptor.serialName
    val failure = error::class.simpleName

    return MalformedPasskeyResponseException("Expected a $expectedShape JSON, got one that fails with $failure")
}
