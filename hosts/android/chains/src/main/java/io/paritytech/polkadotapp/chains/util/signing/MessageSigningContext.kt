package io.paritytech.polkadotapp.chains.util.signing

fun interface MessageSigningContext {
    companion object {
        fun trustedContent(): MessageSigningContext {
            return MessageSigningContext { it }
        }
    }

    fun messageInContext(unsafeMessage: ByteArray): ByteArray
}

class PrefixedSigningContext(
    private val prefix: ByteArray
) : MessageSigningContext {
    override fun messageInContext(unsafeMessage: ByteArray): ByteArray {
        return prefix + unsafeMessage
    }
}
