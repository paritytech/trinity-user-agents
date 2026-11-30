import Foundation
import TrUAPIHost
@testable import polkadot_app

/// Records each resolution a face starts and cancels. A test pushes the materials of a resolution and reads the
/// reports the face makes against it. The face and the tests both run on the main actor.
final class StubMaterialsResolver: MaterialsResolving, @unchecked Sendable {
    enum Event: Equatable {
        case started(Int)
        case cancelled(Int)
    }

    private(set) var resolutions: [StubMaterialsResolution] = []
    private(set) var events: [Event] = []

    func resolveMaterials(
        tree _: RendererNode,
        context _: RenderContext,
        floatFilterable _: Bool
    ) -> any MaterialsResolutionProtocol {
        let number = resolutions.count
        let resolution = StubMaterialsResolution { [weak self] in
            self?.events.append(.cancelled(number))
        }
        resolutions.append(resolution)
        events.append(.started(number))
        return resolution
    }
}

/// The face and the tests both run on the main actor, so the recorded reports need no lock.
final class StubMaterialsResolution: MaterialsResolutionProtocol, @unchecked Sendable {
    struct Report: Equatable {
        let node: UInt32
        let material: Bytes32?
        let reason: MaterialFailure
    }

    let resolved: AsyncStream<ResolvedMaterials>
    private(set) var reports: [Report] = []
    private let materialsContinuation: AsyncStream<ResolvedMaterials>.Continuation
    private let reportStream: AsyncStream<Report>
    private let reportContinuation: AsyncStream<Report>.Continuation
    private let onCancel: () -> Void

    init(onCancel: @escaping () -> Void) {
        let (materials, materialsContinuation) = AsyncStream.makeStream(of: ResolvedMaterials.self)
        let (reportStream, reportContinuation) = AsyncStream.makeStream(of: Report.self)
        resolved = materials
        self.materialsContinuation = materialsContinuation
        self.reportStream = reportStream
        self.reportContinuation = reportContinuation
        self.onCancel = onCancel
    }

    func push(_ materials: ResolvedMaterials) {
        materialsContinuation.yield(materials)
    }

    /// Waits for the next report the face makes against this resolution. Each call takes the next unread report.
    func nextReport() async -> Report? {
        for await report in reportStream {
            return report
        }
        return nil
    }

    func report(node: UInt32, material: Bytes32?, reason: MaterialFailure) {
        let report = Report(node: node, material: material, reason: reason)
        reports.append(report)
        reportContinuation.yield(report)
    }

    func cancel() {
        materialsContinuation.finish()
        onCancel()
    }
}
