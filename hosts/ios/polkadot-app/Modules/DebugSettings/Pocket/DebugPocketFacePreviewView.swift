import GPURendering
import PolkadotUI
import SwiftUI

/// The face-preview loop: type a URL, draw what comes back in the card frame.
struct DebugPocketFacePreviewView: View {
    @State var viewModel = DebugPocketFacePreviewViewModel()
    @State private var cardWidth: CGFloat = 0
    @Environment(\.displayScale) private var displayScale

    var body: some View {
        ScrollView {
            VStack(spacing: 16) {
                TextField("Face URL", text: $viewModel.url)
                    .keyboardType(.URL)
                    .textInputAutocapitalization(.never)
                    .autocorrectionDisabled()
                    .textFieldStyle(.roundedBorder)

                Button("Draw") { Task { await viewModel.load() } }
                    .buttonStyle(.borderedProminent)
                    .disabled(viewModel.isLoading)

                // Drawn in the real card frame, so what is seen here is what the
                // Pocket will show.
                previewCard

                if let refusal = viewModel.refusal {
                    Text(refusal)
                        .textStyle(.body14Regular())
                        .foregroundStyle(Color(.fgError))
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .textSelection(.enabled)
                }

                if !materialLines.isEmpty {
                    Text(materialLines.joined(separator: "\n"))
                        .font(.caption.monospaced())
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .textSelection(.enabled)
                }
            }
        }
        .padding(PocketCardSize.sideMargin)
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
        .background(Color(.bgSurfaceMain))
        .navigationTitle("Pocket face preview")
        .onChange(of: viewModel.draws) { _, _ in refreshBaseImage() }
        .onChange(of: cardWidth) { _, _ in refreshBaseImage() }
        .onDisappear { viewModel.stop() }
    }
}

private extension DebugPocketFacePreviewView {
    var materialLines: [String] {
        viewModel.materialStates + viewModel.materialLog + [viewModel.gpuStats].filter { !$0.isEmpty }
    }

    var previewCard: some View {
        Group {
            if let renderer = viewModel.materialRenderer, let context = viewModel.gpuContext,
               viewModel.baseImage != nil, !viewModel.isOverGPUBudget {
                GPUSurface(
                    renderable: renderer,
                    context: context,
                    systemState: .shared,
                    onStats: { viewModel.gpuStats = Self.describe($0) },
                    onPlain: { viewModel.goPlainOverBudget() }
                )
                .clipShape(RoundedRectangle(cornerRadius: PocketCardSize.cornerRadius))
            } else {
                plainCard
            }
        }
        .id(viewModel.draws)
        .frame(maxWidth: .infinity)
        .frame(height: PocketCardSize.height)
        .background(
            GeometryReader { proxy in
                Color.clear.task(id: proxy.size.width) { cardWidth = proxy.size.width }
            }
        )
    }

    var plainCard: some View {
        PocketProductCardView(title: "Preview", face: viewModel.face, resolveImage: viewModel.imageResolver)
    }

    /// Snapshots the plain card at the width it is laid out at, as the base the material layers draw over.
    func refreshBaseImage() {
        guard cardWidth > 0 else {
            viewModel.useBase(nil)
            return
        }
        let snapshot = ImageRenderer(content: plainCard.frame(width: cardWidth, height: PocketCardSize.height))
        snapshot.scale = displayScale
        viewModel.useBase(snapshot.cgImage)
    }

    static func describe(_ stats: GPUFrameStats) -> String {
        let format: (Double) -> String = { $0.formatted(.number.precision(.fractionLength(2))) }
        return "GPU ms over \(stats.frames) frames: min \(format(stats.minimum)), "
            + "median \(format(stats.median)), max \(format(stats.maximum)); "
            + "cap \(stats.framesPerSecond) fps, scale \(stats.resolutionScale.formatted())"
    }
}
