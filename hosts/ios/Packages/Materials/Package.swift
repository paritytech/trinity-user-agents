// swift-tools-version: 6.2
// The swift-tools-version declares the minimum version of Swift required to build this package.

import PackageDescription

let package = Package(
    name: "Materials",
    platforms: [.iOS(.v17)],
    products: [
        .library(
            name: "GPURendering",
            targets: ["GPURendering"]
        ),
        .library(
            name: "Materials",
            targets: ["Materials"]
        )
    ],
    dependencies: [
        .package(name: "trinity-user-agents", path: "../../../.."),
        .package(path: "../FoundationExt"),
        .package(path: "../IssueMonitoring"),
        .package(path: "../StructuredConcurrency"),
        .package(
            url: "https://github.com/paritytech/polkadot-app-design-system-ios",
            from: "0.0.18"
        ),
        .package(
            url: "https://github.com/novasamatech/substrate-sdk-ios",
            from: "5.7.0"
        ),
        .package(
            url: "https://github.com/novasamatech/logger-ios",
            from: "0.0.1"
        )
    ],
    targets: [
        .target(
            name: "GPURendering",
            dependencies: ["FoundationExt"]
        ),
        .target(
            name: "Materials",
            dependencies: [
                .product(name: "TrUAPIHost", package: "trinity-user-agents"),
                "GPURendering",
                "FoundationExt",
                "IssueMonitoring",
                .product(name: "DesignSystem", package: "polkadot-app-design-system-ios"),
                .product(name: "SubstrateSdk", package: "substrate-sdk-ios"),
                .product(name: "SDKLogger", package: "logger-ios")
            ]
        ),
        .testTarget(
            name: "MaterialsTests",
            dependencies: [
                "Materials",
                "GPURendering",
                "IssueMonitoring",
                .product(name: "TrUAPIHost", package: "trinity-user-agents"),
                .product(name: "StructuredConcurrency", package: "StructuredConcurrency"),
                .product(name: "StructuredConcurrencyTestSupport", package: "StructuredConcurrency"),
                .product(name: "SDKLogger", package: "logger-ios")
            ],
            resources: [.process("Resources")]
        ),
        .testTarget(
            name: "GPURenderingTests",
            dependencies: ["GPURendering"]
        )
    ],
    swiftLanguageModes: [.v5]
)
