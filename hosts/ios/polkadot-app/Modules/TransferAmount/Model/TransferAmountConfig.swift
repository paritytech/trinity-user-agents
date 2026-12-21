import BigInt

struct TransferAmountConfig {
    let prefilledAmountInPlanks: BigUInt?
    let isAmountLocked: Bool
    /// Suppresses the partial-amount option in the degraded-privacy sheet for
    /// flows where the receiver expects exactly the stated amount.
    let requiresExactAmount: Bool

    static let `default` = TransferAmountConfig(
        prefilledAmountInPlanks: nil,
        isAmountLocked: false,
        requiresExactAmount: false
    )
}
