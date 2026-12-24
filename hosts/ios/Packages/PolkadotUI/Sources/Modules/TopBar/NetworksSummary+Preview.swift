#if DEBUG
    import Foundation

    extension NetworksSummary {
        static func preview(_ conditions: [ChainStatusIcon: NetworkCondition] = [:]) -> NetworksSummary {
            let icons: [ChainStatusIcon] = [.people, .assetHub, .bulletin, .statementStore]

            return NetworksSummary(rows: icons.map { icon in
                .preview(icon: icon, condition: conditions[icon] ?? .fine)
            })
        }
    }

    private extension ChainConnectionStatusViewModel {
        static func preview(icon: ChainStatusIcon, condition: NetworkCondition) -> ChainConnectionStatusViewModel {
            ChainConnectionStatusViewModel(
                id: "\(icon)",
                title: "\(icon)",
                state: condition.previewState,
                stateTitle: condition.title,
                icon: icon,
                indication: condition.previewIndication,
                liveness: nil,
                expectedBlockSeconds: 6
            )
        }
    }

    private extension NetworkCondition {
        var previewState: ChainConnectionState {
            switch self {
            case .fine,
                 .slow:
                .connected
            case .connecting:
                .connecting
            case .offline:
                .offline
            }
        }

        var previewIndication: ChainStatusIndication {
            switch self {
            case .fine:
                .normal
            case .slow:
                .outage(liveness: 0.25)
            case .connecting,
                 .offline:
                .dead
            }
        }
    }
#endif
