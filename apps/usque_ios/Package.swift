// swift-tools-version: 6.0

import PackageDescription

let package = Package(
    name: "UsqueIOS",
    platforms: [
        .iOS(.v17),
        .macOS(.v14),
    ],
    products: [
        // Main app (xtool `product:` in xtool.yml).
        .library(
            name: "UsqueIOS",
            targets: ["UsqueIOS"]
        ),
        // PacketTunnel app extension (xtool `extensions:` in xtool.yml).
        // Built as a dynamic library product; xtool wraps it into a .appex.
        .library(
            name: "PacketTunnel",
            targets: ["PacketTunnel"]
        ),
    ],
    targets: [
        // Rust engine (crates/usque-ios in usque-app), cross-compiled for
        // aarch64-apple-ios. Rebuild with Engine/build-engine.sh.
        .binaryTarget(
            name: "CUsqueIos",
            path: "Engine/CUsqueIos.xcframework"
        ),
        .target(
            name: "UsqueIOS",
            dependencies: ["CUsqueIos"],
            linkerSettings: [
                .linkedFramework("NetworkExtension"),
                .linkedFramework("SafariServices"),
                .linkedFramework("Security"),
                .linkedFramework("SystemConfiguration"),
                .linkedLibrary("c++"),
            ]
        ),
        .target(
            name: "PacketTunnel",
            dependencies: ["CUsqueIos"],
            linkerSettings: [
                .linkedFramework("NetworkExtension"),
                .linkedFramework("Network"),
                .linkedFramework("Security"),
                .linkedFramework("SystemConfiguration"),
                .linkedLibrary("c++"),
                // Entry is _NSExtensionMain and the principal class is
                // looked up by name at runtime, so without this the
                // linker dead-strips the whole extension + engine.
                .unsafeFlags(["-Xlinker", "-u", "-Xlinker", "_OBJC_CLASS_$__TtC12PacketTunnel20PacketTunnelProvider"]),
            ]
        ),
    ]
)
