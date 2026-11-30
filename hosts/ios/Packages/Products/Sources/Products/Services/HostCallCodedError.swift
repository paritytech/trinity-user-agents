import Foundation

/// Errors carrying a wire code serialize as `{"error": {"code": ..., "message": ...}}`
/// so product scripts can reconstruct typed errors.
public protocol HostCallCodedError: Error {
    var code: String { get }
    var message: String { get }
}
