package io.paritytech.polkadotapp.feature_sso_impl.data.model.scale.session

import io.novasama.substrate_sdk_android.koltinx_serialization_scale.binary.annotations.EnumIndex
import io.novasama.substrate_sdk_android.koltinx_serialization_scale.binary.annotations.FixedLength
import kotlinx.serialization.Serializable

// The core's Honour messages (`sso_messages.rs`). This app does not cast Honour votes for a
// paired host, so it decodes the requests only to answer each with `HonourErrorScale.Unsupported`.
// The `Ok` types state the wire format; the app never sends them.

@Serializable
class HonourOperationScale(
    val subject: HonourSubjectScale,
    val action: HonourActionScale,
)

@Serializable
class HonourStatusQueryScale(val subject: HonourSubjectScale)

@Serializable
sealed class HonourSubjectScale {
    @Serializable
    @EnumIndex(0)
    class DotNs(val name: String) : HonourSubjectScale()

    @Serializable
    @EnumIndex(1)
    class Tag(val tag: String) : HonourSubjectScale()

    @Serializable
    @EnumIndex(2)
    class Item(val scope: String, val id: String) : HonourSubjectScale()
}

@Serializable
sealed class HonourActionScale {
    @Serializable
    @EnumIndex(0)
    class Vote(val direction: HonourDirectionScale) : HonourActionScale()

    @Serializable
    @EnumIndex(1)
    data object Clear : HonourActionScale()
}

@Serializable
enum class HonourDirectionScale {
    @EnumIndex(0)
    UP,

    @EnumIndex(1)
    DOWN,
}

/** `Ok(())` of a submitted vote or clear. */
@Serializable
class HonourSubmissionScale

@Serializable
sealed class HonourStatusScale {
    @Serializable
    @EnumIndex(0)
    data object None : HonourStatusScale()

    @Serializable
    @EnumIndex(1)
    class Pending(val action: HonourActionScale) : HonourStatusScale()

    @Serializable
    @EnumIndex(2)
    class InBlock(
        val action: HonourActionScale,
        @FixedLength(32) val blockHash: ByteArray,
        val blockNumber: ULong,
    ) : HonourStatusScale()

    @Serializable
    @EnumIndex(3)
    class Done(val action: HonourActionScale) : HonourStatusScale()

    @Serializable
    @EnumIndex(4)
    class Failed(val action: HonourActionScale, val reason: HonourFailureScale) : HonourStatusScale()
}

@Serializable
enum class HonourFailureScale {
    @EnumIndex(0)
    EXPIRED,

    @EnumIndex(1)
    REJECTED,

    @EnumIndex(2)
    DISPATCH_FAILED,
}

/** The core's `HonourError`, reduced to the one answer this app sends. */
@Serializable
sealed class HonourErrorScale {
    @Serializable
    @EnumIndex(10)
    data object Unsupported : HonourErrorScale()
}
