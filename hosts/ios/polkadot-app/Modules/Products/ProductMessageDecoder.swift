import Foundation
import Materials
import PolkadotUI
import Products
import SwiftUI

final class ProductMessageDecoder: ChatMessageCustomDecoding {
    let identifier: MessageDecoderIdentifier = .product

    let resolveImage: WidgetImageResolver

    private let runtime: ChatRuntimeProtocol
    private let description: String?
    private let logger: LoggerProtocol
    private let makeMaterialsFace: ChatMaterialsFaceMaking?
    private var viewModels: [String: ProductWidgetViewModel] = [:]
    private var roomFooterCards: [String: (footer: Chat.RoomFooter, viewModel: ProductWidgetViewModel)] = [:]

    init(
        runtime: ChatRuntimeProtocol,
        description: String?,
        resolveImage: WidgetImageResolver,
        logger: LoggerProtocol,
        makeMaterialsFace: ChatMaterialsFaceMaking? = nil
    ) {
        self.runtime = runtime
        self.description = description
        self.resolveImage = resolveImage
        self.logger = logger
        self.makeMaterialsFace = makeMaterialsFace
    }

    func decode(data: Data, context: ChatMessageDecodingContext) -> [any HashableContentConfiguration] {
        let viewModel = viewModels[context.messageId] ?? ProductWidgetViewModel(
            roomId: context.roomId,
            messageId: context.messageId,
            messageType: context.identifier,
            messageData: data,
            runtime: runtime,
            logger: logger,
            makeMaterialsFace: materialsFaceMaker(context: context)
        )
        viewModels[context.messageId] = viewModel

        let messageId = context.messageId
        let processAction = context.processAction

        let widgetView = ProductWidgetChatView(
            messageId: messageId,
            nodeProvider: viewModel,
            onAction: { actionId, payload in
                processAction(.customMessage(
                    actionId: actionId,
                    payload: payload,
                    messageId: messageId
                ))
            },
            resolveImage: resolveImage,
            materialsDrawer: viewModel.materialsDrawer,
            touchAreas: viewModel.touchAreas
        )

        return [SwiftUIContentConfiguration(view: widgetView)]
    }

    /// The input slot that holds the card the product docked in the footer of `roomId`.
    func makeRoomFooterCard(
        roomId: String,
        messageType: String,
        payload: Data
    ) -> (any ChatInputViewConfigurationProtocol)? {
        let footer = Chat.RoomFooter.card(messageType: messageType, payload: payload)
        guard let handler = runtime as? TrUAPIChatHandler else { return nil }

        let viewModel: ProductWidgetViewModel
        if let docked = roomFooterCards[roomId], docked.footer == footer {
            viewModel = docked.viewModel
        } else {
            clearRoomFooterCard(roomId: roomId)
            viewModel = ProductWidgetViewModel(
                messageId: roomId,
                render: { await handler.renderRoomFooter(roomId: roomId, messageType: messageType, payload: payload) },
                logger: logger
            )
            roomFooterCards[roomId] = (footer, viewModel)
        }

        return ProductRoomFooterCardConfiguration(
            roomId: roomId,
            messageType: messageType,
            payload: payload,
            nodeProvider: viewModel,
            onAction: { actionId, actionPayload in
                Task {
                    await handler.dispatchRoomFooterEvent(
                        roomId: roomId,
                        messageType: messageType,
                        actionId: actionId,
                        payload: actionPayload
                    )
                }
            },
            resolveImage: resolveImage
        )
    }

    /// Stops drawing the card docked in the footer of `roomId`, once the room docks another or none.
    func clearRoomFooterCard(roomId: String) {
        roomFooterCards.removeValue(forKey: roomId)?.viewModel.renderTask?.cancel()
    }

    func previewString(data _: Data) -> String {
        description ?? String(localized: .Common.productWidgetMessage)
    }
}

/// Makes the Materials face of one message card, by room, message and message type.
typealias ChatMaterialsFaceMaking = @MainActor (_ roomId: String, _ messageId: String, _ messageType: String)
    -> MaterialsFace

private extension ProductMessageDecoder {
    /// Only a message card draws Materials. The room footer card gets no face and draws its nodes Plain.
    func materialsFaceMaker(context: ChatMessageDecodingContext) -> (@MainActor () -> MaterialsFace)? {
        guard let makeMaterialsFace, let roomId = context.roomId else { return nil }
        let messageId = context.messageId
        let messageType = context.identifier
        return { makeMaterialsFace(roomId, messageId, messageType) }
    }
}
