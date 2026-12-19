import Testing
import UIKit
@testable import PolkadotUI

@MainActor
struct DSChatInputViewTests {
    @Test("The text of a failed send comes back, and text typed since stays whole after it")
    func restoresUnsentText() {
        let empty = makeInput()
        empty.restoreUnsentText("draft")
        #expect(empty.textView.text == "draft")

        let typing = makeInput()
        typing.textView.text = "new"
        typing.restoreUnsentText("draft")
        #expect(typing.textView.text == "draft\nnew")

        let nearlyFull = makeInput()
        nearlyFull.textView.text = "new"
        nearlyFull.restoreUnsentText("0123456789abcdefXYZ")
        #expect(nearlyFull.textView.text == "0123456789abcdef\nnew")

        let full = makeInput()
        let typed = String(repeating: "x", count: 20)
        full.textView.text = typed
        full.restoreUnsentText("draft")
        #expect(full.textView.text == typed)
    }

    // A reply or an edit the store refused comes back only to an empty input, so restored text must count as typed.
    @Test("Restored text makes the input hold text")
    func restoredTextIsNotEmpty() {
        let input = makeInput()
        #expect(input.isTextEmpty)
        input.restoreUnsentText("draft")
        #expect(!input.isTextEmpty)
    }

    private func makeInput() -> DSChatInputView {
        DSChatInputView(
            configuration: ChatInputViewConfiguration(
                placeholder: "Message",
                maxNumberOfLines: 5,
                maxCharacterCount: 20,
                canPay: false,
                canAttachFile: false,
                canSendWithoutText: false
            ),
            handler: nil
        )
    }
}
