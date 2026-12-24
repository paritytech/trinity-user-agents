import Foundation
import FoundationExt
@testable import polkadot_app

func makeStackNoticeInteractor() -> StackNoticeInteractor {
    StackNoticeInteractor(
        appStateStreamFactory: ApplicationStateStreamFactory(notificationCenter: NotificationCenter())
    )
}
