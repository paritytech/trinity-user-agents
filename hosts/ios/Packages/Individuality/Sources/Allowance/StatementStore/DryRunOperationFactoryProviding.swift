import ExtrinsicService

public protocol DryRunOperationFactoryProviding {
    /// A factory that builds at the version the runtime takes at that moment, so ask for one per dry run.
    func operationFactory() async throws -> ExtrinsicOperationFactoryProtocol
}
