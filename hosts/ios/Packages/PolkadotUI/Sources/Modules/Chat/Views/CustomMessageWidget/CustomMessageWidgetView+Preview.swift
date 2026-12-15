import SwiftUI
import UIKit
import DesignSystem

#if DEBUG
    #Preview {
        ScrollView {
            CustomMessageWidgetView(
                node: .previewTransferCard,
                onAction: { actionId, payload in
                    print("Action: \(actionId), payload bytes: \(payload?.count ?? 0)")
                },
                resolveImage: nil
            )
            .padding()
        }
    }

    extension CustomMessageWidgetNode {
        // swiftlint:disable function_body_length
        static var previewTransferCard: CustomMessageWidgetNode {
            let title = CustomMessageWidgetNode(
                content: .text(TextProps(
                    text: "Transfer DOT",
                    labelStyle: .title18SemiBold(),
                    color: Color(.textAndIconsPrimaryDark)
                ))
            )

            let subtitle = CustomMessageWidgetNode(
                content: .text(TextProps(
                    text: "Send tokens to another account",
                    labelStyle: .caption12Regular(),
                    color: Color(.textAndIconsSecondary)
                ))
            )

            let textField = CustomMessageWidgetNode(
                content: .textField(TextFieldProps(
                    text: "",
                    placeholder: "Enter address",
                    label: "Recipient",
                    valueChangeAction: "onAddressChange"
                )),
                modifiers: Modifiers(
                    padding: EdgeInsets(top: 4, leading: 0, bottom: 4, trailing: 0),
                    fillWidth: true
                )
            )

            let primaryButton = CustomMessageWidgetNode(
                content: .button(ButtonProps(
                    text: "Send",
                    variant: .primary,
                    clickAction: "onSend"
                )),
                modifiers: Modifiers(fillWidth: true)
            )

            let secondaryButton = CustomMessageWidgetNode(
                content: .button(ButtonProps(
                    text: "Cancel",
                    variant: .secondary,
                    clickAction: "onCancel"
                )),
                modifiers: Modifiers(fillWidth: true)
            )

            let buttonRow = CustomMessageWidgetNode(
                content: .row(
                    RowProps(alignment: .center, arrangement: .spaceBetween),
                    children: [secondaryButton, primaryButton]
                ),
                modifiers: Modifiers(fillWidth: true)
            )

            let badge = CustomMessageWidgetNode(
                content: .text(TextProps(
                    text: "Connected",
                    labelStyle: .caption10Regular(),
                    color: Color(.textAndIconsPrimaryLight)
                )),
                modifiers: Modifiers(
                    padding: EdgeInsets(top: 4, leading: 8, bottom: 4, trailing: 8),
                    background: Background(
                        color: Color(.brandGreen),
                        shape: AnyShape(RoundedRectangle(cornerRadius: 8))
                    )
                )
            )

            let loadingButton = CustomMessageWidgetNode(
                content: .button(ButtonProps(
                    text: "Processing...",
                    variant: .primary,
                    isLoading: true
                )),
                modifiers: Modifiers(fillWidth: true)
            )

            func spacer(height: CGFloat) -> CustomMessageWidgetNode {
                CustomMessageWidgetNode(
                    content: .spacer,
                    modifiers: Modifiers(height: height)
                )
            }

            return CustomMessageWidgetNode(
                content: .column(
                    ColumnProps(alignment: .leading, arrangement: .start),
                    children: [
                        title,
                        subtitle,
                        spacer(height: 8),
                        badge,
                        spacer(height: 8),
                        textField,
                        spacer(height: 12),
                        buttonRow,
                        spacer(height: 8),
                        loadingButton
                    ]
                ),
                modifiers: Modifiers(
                    padding: EdgeInsets(top: 12, leading: 16, bottom: 12, trailing: 16),
                    background: Background(
                        color: Color(.backgroundSecondary),
                        shape: AnyShape(RoundedRectangle(cornerRadius: 16))
                    ),
                    fillWidth: true
                )
            )
        }

        // swiftlint:enable function_body_length
    }
#endif
