// swift-tools-version: 6.2
// The swift-tools-version declares the minimum version of Swift required to build this package.

import PackageDescription

let package = Package(
    name: "GPURendering",
    platforms: [.iOS(.v17)],
    products: [
        .library(
            name: "GPURendering",
            targets: ["GPURendering"]
        )
    ],
    dependencies: [
        .package(path: "../FoundationExt")
    ],
    targets: [
        .target(
            name: "GPURendering",
            dependencies: ["FoundationExt"]
        ),
        .testTarget(
            name: "GPURenderingTests",
            dependencies: ["GPURendering"]
        )
    ],
    swiftLanguageModes: [.v5]
)
