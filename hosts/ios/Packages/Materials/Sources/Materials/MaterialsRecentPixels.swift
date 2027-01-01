import Foundation
import Metal
import UIKit

/// Keeps the pixels of the faces that left the screen last, so scrolling back to a card loads nothing. It keeps them
/// only while a session is open, and at most `byteBudget` bytes of them.
@MainActor
public final class MaterialsRecentPixels {
    public static let shared = MaterialsRecentPixels(byteBudget: 96 * 1_024 * 1_024)

    private let byteBudget: Int
    private var openSessions = 0
    /// Least recently shown first.
    private var holds: [MaterialsPixelHold] = []

    init(byteBudget: Int, center: NotificationCenter = .default) {
        self.byteBudget = byteBudget
        // Selectors run while the notification is posted. A task could wait until after the app is suspended.
        for name in [UIApplication.didReceiveMemoryWarningNotification, UIApplication.didEnterBackgroundNotification] {
            center.addObserver(self, selector: #selector(releaseAll), name: name, object: nil)
        }
    }

    /// Keeps pixels until the returned session is released. Closing the last one frees them, and a face that leaves the
    /// screen afterwards is not kept.
    public func openSession() -> MaterialsRecentPixelsSession {
        openSessions += 1
        return MaterialsRecentPixelsSession(recentPixels: self)
    }

    /// Takes over the hold of a node that left the screen. A face counts once, however many nodes it has.
    func keep(_ hold: MaterialsPixelHold) {
        forget(hold)
        guard openSessions > 0, [hold].textureBytes <= byteBudget else { return }
        holds.append(hold)
        while holds.textureBytes > byteBudget {
            holds.removeFirst()
        }
    }

    /// Lets go of the face `hold` holds, because it is on screen again.
    func forget(_ hold: MaterialsPixelHold) {
        holds.removeAll { $0.faceID == hold.faceID }
    }

    fileprivate func closeSession() {
        openSessions -= 1
        guard openSessions == 0 else { return }
        releaseAll()
    }

    @objc private func releaseAll() {
        holds = []
    }
}

/// An open screen whose cards may keep their pixels while scrolled away. Releasing it, or letting it go, ends that.
@MainActor
public final class MaterialsRecentPixelsSession {
    private let recentPixels: MaterialsRecentPixels

    fileprivate init(recentPixels: MaterialsRecentPixels) {
        self.recentPixels = recentPixels
    }

    isolated deinit {
        recentPixels.closeSession()
    }
}

@MainActor
private extension [MaterialsPixelHold] {
    /// The bytes of the distinct textures held, because faces share noise and images.
    var textureBytes: Int {
        let textures = flatMap(\.textures).map { (ObjectIdentifier($0), $0.pixelBytes) }
        return Dictionary(textures, uniquingKeysWith: { first, _ in first }).values.reduce(0, +)
    }
}

private extension MTLTexture {
    /// Computed, because `allocatedSize` is 0 on the simulator.
    var pixelBytes: Int {
        let bytesPerPixel =
            switch pixelFormat {
            case .rgba32Float: 16
            case .rg32Float: 8
            case .r8Unorm: 1
            default: 4
            }
        return width * height * bytesPerPixel
    }
}
