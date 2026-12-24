import Foundation

public enum NetworkCondition: Hashable {
    case fine
    case slow
    case connecting
    case offline
}

public struct NetworksSummary: Hashable {
    public struct Network: Hashable, Identifiable {
        public let icon: ChainStatusIcon
        public let condition: NetworkCondition

        public var id: ChainStatusIcon { icon }
    }

    public enum Sign: Hashable {
        case none
        case network(Network)
        case several(NetworkCondition)
    }

    /// Always in the order People, Hub, Bulletin, Store.
    public let networks: [Network]

    public init(rows: [ChainConnectionStatusViewModel]) {
        networks = Self.displayOrder.compactMap { icon in
            rows.first { $0.icon == icon }.map { row in
                Network(icon: icon, condition: NetworkCondition(row: row))
            }
        }
    }

    public var sign: Sign {
        let sortedNetworks = networksWorstFirst

        guard let worst = sortedNetworks.first, worst.condition != .fine else {
            return .none
        }

        let isShared = sortedNetworks.dropFirst().first?.condition == worst.condition
        return isShared ? .several(worst.condition) : .network(worst)
    }

    public var networksWorstFirst: [Network] {
        NetworkCondition.worstFirst.flatMap { condition in
            networks.filter { $0.condition == condition }
        }
    }
}

private extension NetworksSummary {
    static let displayOrder: [ChainStatusIcon] = [.people, .assetHub, .bulletin, .statementStore]
}

private extension NetworkCondition {
    static let worstFirst: [NetworkCondition] = [.offline, .slow, .connecting, .fine]

    static let slowThreshold: Double = 0.5

    /// Follows the indication rather than the state: the provider holds the previous indication
    /// for 3 s before it reports a chain dead, so a short drop must not raise a sign here either.
    init(row: ChainConnectionStatusViewModel) {
        switch row.indication {
        case .normal:
            self = .fine
        case let .outage(liveness):
            let isSlow = row.icon != .statementStore && liveness < Self.slowThreshold
            self = isSlow ? .slow : .fine
        case .dead:
            self = row.state == .offline ? .offline : .connecting
        }
    }
}
