// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "TableRayApp",
    defaultLocalization: "en",
    platforms: [
        .macOS(.v15),
    ],
    products: [
        .library(
            name: "TableRayApp",
            targets: ["TableRayApp"]
        ),
    ],
    dependencies: [
        .package(path: "../TableRayBridge"),
    ],
    targets: [
        .target(
            name: "TableRayApp",
            dependencies: [
                .product(name: "TableRayBridge", package: "TableRayBridge"),
            ],
            resources: [
                .process("Resources"),
            ]
        ),
        .testTarget(
            name: "TableRayAppTests",
            dependencies: ["TableRayApp"]
        ),
    ]
)
