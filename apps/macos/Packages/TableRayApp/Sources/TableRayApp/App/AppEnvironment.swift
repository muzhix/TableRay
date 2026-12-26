import Foundation

/// Release channel with hard-isolated Bundle ID, Keychain service, and Application Support path.
public enum ReleaseChannel: String, Sendable, CaseIterable {
    case debug
    case beta
    case release
}

/// Resolved runtime environment configuration for a single TableRay channel.
public struct ChannelEnvironment: Sendable, Equatable {
    public let channel: ReleaseChannel
    public let bundleIdentifier: String
    public let keychainService: String
    public let dataDirName: String
    public let dataDirectoryURL: URL

    public init(
        channel: ReleaseChannel,
        bundleIdentifier: String,
        keychainService: String,
        dataDirName: String,
        applicationSupportBaseURL: URL
    ) {
        self.channel = channel
        self.bundleIdentifier = bundleIdentifier
        self.keychainService = keychainService
        self.dataDirName = dataDirName
        dataDirectoryURL = applicationSupportBaseURL.appendingPathComponent(
            dataDirName,
            isDirectory: true
        )
    }

    /// Resolves channel settings from the host `.app` Info.plist or falls back to Debug defaults.
    public static func current(
        bundle: Bundle = .main,
        applicationSupportBaseURL: URL? = nil
    ) -> ChannelEnvironment {
        let info = bundle.infoDictionary ?? [:]
        let rawChannel = (info["TableRayChannel"] as? String)?.lowercased() ?? "debug"
        let channel = ReleaseChannel(rawValue: rawChannel) ?? .debug
        let defaults = Self.defaults(for: channel, applicationSupportBaseURL: applicationSupportBaseURL)

        let bundleId = (info["CFBundleIdentifier"] as? String) ?? defaults.bundleIdentifier
        let keychain = (info["TableRayKeychainService"] as? String) ?? defaults.keychainService
        let dataDirName = (info["TableRayDataDirName"] as? String) ?? defaults.dataDirName
        let base = applicationSupportBaseURL ?? defaultAppSupportURL()

        return ChannelEnvironment(
            channel: channel,
            bundleIdentifier: bundleId,
            keychainService: keychain,
            dataDirName: dataDirName,
            applicationSupportBaseURL: base
        )
    }

    public static func defaults(
        for channel: ReleaseChannel,
        applicationSupportBaseURL: URL? = nil
    ) -> ChannelEnvironment {
        let base = applicationSupportBaseURL ?? defaultAppSupportURL()
        switch channel {
        case .debug:
            return ChannelEnvironment(
                channel: .debug,
                bundleIdentifier: "app.tableray.TableRay.debug",
                keychainService: "app.tableray.TableRay.debug.credentials",
                dataDirName: "TableRay-Debug",
                applicationSupportBaseURL: base
            )
        case .beta:
            return ChannelEnvironment(
                channel: .beta,
                bundleIdentifier: "app.tableray.TableRay.beta",
                keychainService: "app.tableray.TableRay.beta.credentials",
                dataDirName: "TableRay-Beta",
                applicationSupportBaseURL: base
            )
        case .release:
            return ChannelEnvironment(
                channel: .release,
                bundleIdentifier: "app.tableray.TableRay",
                keychainService: "app.tableray.TableRay.credentials",
                dataDirName: "TableRay",
                applicationSupportBaseURL: base
            )
        }
    }

    private static func defaultAppSupportURL() -> URL {
        FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask).first
            ?? FileManager.default.temporaryDirectory
    }
}
