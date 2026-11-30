import Foundation
import Testing
import TrUAPIHost

@testable import polkadot_app

/// A Materials node draws its layers only when the core has them ready, they compiled, and the face is a Pocket
/// card's. Anything else draws its children Plain, so a person never sees an empty card. A layer that does not
/// compile is reported once, and the core's Plain answer reports nothing more.
@Suite("Materials node model")
struct MaterialsNodeModelTests {
    private static let pocket = RenderContext.pocketCard(cardId: "humanity")
    private static let layers = [layer(material: 1), layer(material: 2)]

    @Test func loadingDrawsPlain() {
        let model = MaterialsNodeModel(node: .loading, context: Self.pocket, compile: .notStarted)

        expectPlainWithoutReport(model)
    }

    @Test func aNodeTheCoreHasNotNamedDrawsPlain() {
        let model = MaterialsNodeModel(node: nil, context: Self.pocket, compile: .notStarted)

        expectPlainWithoutReport(model)
    }

    @Test func readyLayersDrawPlainUntilTheyCompile() {
        let model = MaterialsNodeModel(node: .ready(layers: Self.layers), context: Self.pocket, compile: .notStarted)

        expectPlainWithoutReport(model)
    }

    @Test func readyLayersThatCompiledDraw() {
        let model = MaterialsNodeModel(node: .ready(layers: Self.layers), context: Self.pocket, compile: .ready)

        #expect(model.draw == .layers(Self.layers))
        #expect(model.report == nil)
    }

    @Test func aLayerThatDoesNotCompileDrawsPlainAndReportsItsMaterialUnsupported() {
        let model = MaterialsNodeModel(
            node: .ready(layers: Self.layers),
            context: Self.pocket,
            compile: .failed(layer: 1)
        )

        #expect(model.draw == .plain)
        #expect(model.report == MaterialsNodeModel.Report(material: Self.layers[1].material, reason: .unsupported))
    }

    @Test func theCoresPlainPassesThroughWithoutASecondReport() {
        let model = MaterialsNodeModel(
            node: .plain(reason: .unsupported),
            context: Self.pocket,
            compile: .failed(layer: 0)
        )

        expectPlainWithoutReport(model)
    }

    @Test func aFaceOutsideThePocketDrawsPlainEvenWhenReady() {
        let chat = RenderContext.chatMessage(roomId: "room", messageId: "message", messageType: "widget")

        let model = MaterialsNodeModel(node: .ready(layers: Self.layers), context: chat, compile: .ready)

        expectPlainWithoutReport(model)
    }

    private func expectPlainWithoutReport(_ model: MaterialsNodeModel) {
        #expect(model.draw == .plain)
        #expect(model.report == nil)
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
