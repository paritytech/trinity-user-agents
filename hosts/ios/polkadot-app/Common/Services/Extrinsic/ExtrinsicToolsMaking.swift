import SubstrateSdk

protocol ExtrinsicToolsMaking<Tools> {
    associatedtype Tools

    func makeTools(for version: Extrinsic.Version) throws -> Tools
}
