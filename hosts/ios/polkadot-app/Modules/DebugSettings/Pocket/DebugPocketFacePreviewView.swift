import PolkadotUI
import SwiftUI

/// The face-preview loop: type a URL, draw what comes back in the card frame.
struct DebugPocketFacePreviewView: View {
    @State var viewModel = DebugPocketFacePreviewViewModel()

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

                // Drawn in the real card frame, with the Pocket's Materials, so what is
                // seen here is what the Pocket will show.
                PocketProductCardView(
                    title: "Preview",
                    face: viewModel.face,
                    resolveImage: viewModel.imageResolver,
                    materialsDrawer: viewModel.materialsFace?.drawer
                )
                .id(viewModel.draws)

                if let refusal = viewModel.refusal {
                    Text(refusal)
                        .textStyle(.body14Regular())
                        .foregroundStyle(Color(.fgError))
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .textSelection(.enabled)
                }

                if !viewModel.materialLines.isEmpty {
                    Text(viewModel.materialLines.joined(separator: "\n"))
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
        .onDisappear { viewModel.stop() }
    }
}
