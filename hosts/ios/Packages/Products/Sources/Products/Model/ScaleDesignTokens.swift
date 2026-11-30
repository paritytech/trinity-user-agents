import BigInt
import Foundation
import SubstrateSdk

// MARK: - Shape

public enum ScaleShape {
    case rounded(BigUInt)
    case circle
}

extension ScaleShape: ScaleCodable {
    public init(scaleDecoder: any ScaleDecoding) throws {
        let discriminant = try UInt8(scaleDecoder: scaleDecoder)
        switch discriminant {
        case 0:
            self = try .rounded(BigUInt(scaleDecoder: scaleDecoder))
        case 1:
            self = .circle
        default:
            throw ScaleDecoderError.outOfBounds
        }
    }

    public func encode(scaleEncoder: any ScaleEncoding) throws {
        switch self {
        case let .rounded(radius):
            try UInt8(0).encode(scaleEncoder: scaleEncoder)
            try radius.encode(scaleEncoder: scaleEncoder)
        case .circle:
            try UInt8(1).encode(scaleEncoder: scaleEncoder)
        }
    }
}

// MARK: - Design Token Enums

public enum ScaleColorToken: UInt8, ScaleCodable {
    case textPrimary = 0
    case textSecondary = 1
    case textTertiary = 2
    case backgroundPrimary = 3
    case backgroundSecondary = 4
    case backgroundTertiary = 5
    case success = 6
    case error = 7
    case warning = 8

    public init(scaleDecoder: any ScaleDecoding) throws {
        let raw = try UInt8(scaleDecoder: scaleDecoder)
        guard let value = ScaleColorToken(rawValue: raw) else {
            throw ScaleDecoderError.outOfBounds
        }
        self = value
    }

    public func encode(scaleEncoder: any ScaleEncoding) throws {
        try rawValue.encode(scaleEncoder: scaleEncoder)
    }
}

public enum ScaleTypographyStyle: UInt8, ScaleCodable {
    case titleXL = 0
    case headline = 1
    case bodyM = 2
    case bodyS = 3
    case caption = 4

    public init(scaleDecoder: any ScaleDecoding) throws {
        let raw = try UInt8(scaleDecoder: scaleDecoder)
        guard let value = ScaleTypographyStyle(rawValue: raw) else {
            throw ScaleDecoderError.outOfBounds
        }
        self = value
    }

    public func encode(scaleEncoder: any ScaleEncoding) throws {
        try rawValue.encode(scaleEncoder: scaleEncoder)
    }
}

public enum ScaleButtonVariant: UInt8, ScaleCodable {
    case primary = 0
    case secondary = 1
    case text = 2

    public init(scaleDecoder: any ScaleDecoding) throws {
        let raw = try UInt8(scaleDecoder: scaleDecoder)
        guard let value = ScaleButtonVariant(rawValue: raw) else {
            throw ScaleDecoderError.outOfBounds
        }
        self = value
    }

    public func encode(scaleEncoder: any ScaleEncoding) throws {
        try rawValue.encode(scaleEncoder: scaleEncoder)
    }
}

public enum ScaleContentAlignment: UInt8, ScaleCodable {
    case topStart = 0
    case topCenter = 1
    case topEnd = 2
    case centerStart = 3
    case center = 4
    case centerEnd = 5
    case bottomStart = 6
    case bottomCenter = 7
    case bottomEnd = 8

    public init(scaleDecoder: any ScaleDecoding) throws {
        let raw = try UInt8(scaleDecoder: scaleDecoder)
        guard let value = ScaleContentAlignment(rawValue: raw) else {
            throw ScaleDecoderError.outOfBounds
        }
        self = value
    }

    public func encode(scaleEncoder: any ScaleEncoding) throws {
        try rawValue.encode(scaleEncoder: scaleEncoder)
    }
}

public enum ScaleHorizontalAlignment: UInt8, ScaleCodable {
    case start = 0
    case center = 1
    case end = 2

    public init(scaleDecoder: any ScaleDecoding) throws {
        let raw = try UInt8(scaleDecoder: scaleDecoder)
        guard let value = ScaleHorizontalAlignment(rawValue: raw) else {
            throw ScaleDecoderError.outOfBounds
        }
        self = value
    }

    public func encode(scaleEncoder: any ScaleEncoding) throws {
        try rawValue.encode(scaleEncoder: scaleEncoder)
    }
}

public enum ScaleVerticalAlignment: UInt8, ScaleCodable {
    case top = 0
    case center = 1
    case bottom = 2

    public init(scaleDecoder: any ScaleDecoding) throws {
        let raw = try UInt8(scaleDecoder: scaleDecoder)
        guard let value = ScaleVerticalAlignment(rawValue: raw) else {
            throw ScaleDecoderError.outOfBounds
        }
        self = value
    }

    public func encode(scaleEncoder: any ScaleEncoding) throws {
        try rawValue.encode(scaleEncoder: scaleEncoder)
    }
}

public enum ScaleArrangement: UInt8, ScaleCodable {
    case start = 0
    case end = 1
    case center = 2
    case spaceBetween = 3
    case spaceAround = 4
    case spaceEvenly = 5

    public init(scaleDecoder: any ScaleDecoding) throws {
        let raw = try UInt8(scaleDecoder: scaleDecoder)
        guard let value = ScaleArrangement(rawValue: raw) else {
            throw ScaleDecoderError.outOfBounds
        }
        self = value
    }

    public func encode(scaleEncoder: any ScaleEncoding) throws {
        try rawValue.encode(scaleEncoder: scaleEncoder)
    }
}
