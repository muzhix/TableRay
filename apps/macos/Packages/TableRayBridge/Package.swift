// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "TableRayBridge",
    platforms: [
        .macOS(.v15),
    ],
    products: [
        .library(
            name: "TableRayBridge",
            targets: ["TableRayBridge"]
        ),
    ],
    targets: [
        .binaryTarget(
            name: "TableRayCoreFFI",
            path: "Binaries/TableRayCoreFFI.xcframework"
        ),
        .target(
            name: "TableRayBridge",
            dependencies: ["TableRayCoreFFI"],
            path: "Sources/TableRayBridge",
            exclude: ["Generated/Headers"],
            swiftSettings: [
                .swiftLanguageMode(.v5),
            ],
            linkerSettings: [
                .linkedFramework("SystemConfiguration"),
            ]
        ),
    ]
)
