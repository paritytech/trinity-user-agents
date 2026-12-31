// swift-tools-version: 5.10
import PackageDescription

let package = Package(
    name: "CottonCandyAvatar",
    platforms: [.iOS(.v17), .macOS(.v14)],
    products: [
        .library(name: "CottonCandyAvatar", targets: ["CottonCandyAvatar"])
    ],
    targets: [
        .target(name: "CottonCandyAvatar"),
        .testTarget(
            name: "CottonCandyAvatarTests",
            dependencies: ["CottonCandyAvatar"],
            resources: [.copy("vectors.txt")]
        )
    ]
)
