import Foundation
import Testing
import TrUAPIHost

@testable import Materials

/// A Materials node draws its layers only when the core has them ready and they compiled. Anything else draws its
/// children Plain, so a person never sees an empty card. A layer that does not compile, or whose image argument
/// cannot be drawn, is reported once, and the core's Plain answer reports nothing more. Layers wait for every image
/// in the node, so foil never shows over blank art.
@Suite("Materials node model")
struct MaterialsNodeModelTests {
    private static let layers = [layer(material: 1), layer(material: 2)]

    @Test(arguments: PlainCase.all)
    private func aNodeThatCannotDrawItsLayersDrawsPlainWithItsReport(_ plainCase: PlainCase) {
        let model = MaterialsNodeModel(
            node: plainCase.node,
            compile: plainCase.compile,
            childrenSettled: plainCase.childrenSettled
        )

        #expect(model.draw == .plain)
        #expect(model.report == plainCase.report)
    }

    @Test func readyLayersThatCompiledDraw() {
        let model = MaterialsNodeModel(
            node: .ready(layers: Self.layers),
            compile: .ready,
            childrenSettled: true
        )

        #expect(model.draw == .layers(Self.layers))
        #expect(model.report == nil)
    }

    private struct PlainCase: Sendable, CustomTestStringConvertible {
        let testDescription: String
        let node: NodeMaterials?
        let compile: MaterialsCompileState
        let childrenSettled: Bool
        let report: MaterialsNodeModel.Report?

        static let all: [PlainCase] = [
            PlainCase(
                testDescription: "loading node",
                node: .loading,
                compile: .notStarted,
                childrenSettled: true,
                report: nil
            ),
            PlainCase(
                testDescription: "node the core has not named",
                node: nil,
                compile: .notStarted,
                childrenSettled: true,
                report: nil
            ),
            PlainCase(
                testDescription: "ready layers not yet compiled",
                node: .ready(layers: layers),
                compile: .notStarted,
                childrenSettled: true,
                report: nil
            ),
            PlainCase(
                testDescription: "layer that does not compile is reported unsupported",
                node: .ready(layers: layers),
                compile: .failed(layer: 1),
                childrenSettled: true,
                report: MaterialsNodeModel.Report(material: layers[1].material, reason: .unsupported)
            ),
            PlainCase(
                testDescription: "child image still loading",
                node: .ready(layers: layers),
                compile: .ready,
                childrenSettled: false,
                report: nil
            ),
            PlainCase(
                testDescription: "missing image argument is reported not found",
                node: .ready(layers: layers),
                compile: .imageFailed(layer: 1, reason: .notFound),
                childrenSettled: false,
                report: MaterialsNodeModel.Report(material: layers[1].material, reason: .notFound)
            ),
            PlainCase(
                testDescription: "image argument failing its check is reported with that reason",
                node: .ready(layers: layers),
                compile: .imageFailed(layer: 0, reason: .limitExceeded),
                childrenSettled: true,
                report: MaterialsNodeModel.Report(material: layers[0].material, reason: .limitExceeded)
            ),
            PlainCase(
                testDescription: "layers over the GPU budget are reported limit exceeded without a material",
                node: .ready(layers: layers),
                compile: .overBudget,
                childrenSettled: true,
                report: MaterialsNodeModel.Report(material: nil, reason: .limitExceeded)
            ),
            PlainCase(
                testDescription: "core plain after the budget fallback reports nothing more",
                node: .plain(reason: .limitExceeded),
                compile: .overBudget,
                childrenSettled: true,
                report: nil
            ),
            PlainCase(
                testDescription: "core plain passes through without a second report",
                node: .plain(reason: .unsupported),
                compile: .failed(layer: 0),
                childrenSettled: true,
                report: nil
            ),
            PlainCase(
                testDescription: "ready node with no layers draws plain without a report",
                node: .ready(layers: []),
                compile: .ready,
                childrenSettled: true,
                report: nil
            ),
            PlainCase(
                testDescription: "GPU failure draws plain with no report",
                node: .ready(layers: layers),
                compile: .gpuFailed,
                childrenSettled: true,
                report: nil
            ),
            PlainCase(
                testDescription: "failed layer index past the last layer is reported without a material",
                node: .ready(layers: layers),
                compile: .failed(layer: 5),
                childrenSettled: true,
                report: MaterialsNodeModel.Report(material: nil, reason: .unsupported)
            )
        ]
    }
}

private func layer(material: UInt8) -> ReadyLayer {
    ReadyLayer(
        material: Data(repeating: material, count: 32),
        shader: MaterialShader(
            vertex: "",
            fragment: "",
            uniforms: [],
            vertexBlockSize: 0,
            fragmentBlockSize: 0,
            textures: [],
            readsTime: false,
            readsMotion: false
        ),
        args: []
    )
}
