import Foundation
import Operation_iOS

/// Records every saved batch and hands it to a waiting test; fetches return nothing.
final class RecordingRepository<T: Identifiable & Sendable>: DataProviderRepositoryProtocol, @unchecked Sendable {
    typealias Model = T

    private let savesStream: AsyncStream<[T]>
    private let savesContinuation: AsyncStream<[T]>.Continuation
    private var savesIterator: AsyncStream<[T]>.Iterator

    init() {
        (savesStream, savesContinuation) = AsyncStream.makeStream()
        savesIterator = savesStream.makeAsyncIterator()
    }

    func nextSave() async -> [T]? {
        await savesIterator.next()
    }

    func fetchOperation(
        by _: @escaping () throws -> String,
        options _: RepositoryFetchOptions
    ) -> BaseOperation<T?> {
        ClosureOperation { nil }
    }

    func fetchAllOperation(with _: RepositoryFetchOptions) -> BaseOperation<[T]> {
        ClosureOperation { [] }
    }

    func fetchOperation(by _: RepositorySliceRequest, options _: RepositoryFetchOptions) -> BaseOperation<[T]> {
        ClosureOperation { [] }
    }

    func saveOperation(
        _ models: @escaping () throws -> [T],
        _: @escaping () throws -> [String]
    ) -> BaseOperation<Void> {
        ClosureOperation { [savesContinuation] in
            try savesContinuation.yield(models())
        }
    }

    func replaceOperation(_: @escaping () throws -> [T]) -> BaseOperation<Void> {
        ClosureOperation {}
    }

    func fetchCountOperation() -> BaseOperation<Int> {
        ClosureOperation { 0 }
    }

    func deleteAllOperation() -> BaseOperation<Void> {
        ClosureOperation {}
    }
}
