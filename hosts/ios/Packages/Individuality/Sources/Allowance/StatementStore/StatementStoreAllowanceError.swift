import Foundation

public enum StatementStoreAllowanceError: Error, Equatable {
    /// Every slot of the period is taken. Slots free up at the next period.
    case noSlotsAvailable
}
