import Foundation
import Observation

/// Filter chip tabs in the Schema Compare workspace (`plan-m5.md §3.5.2`).
public enum SchemaCompareFilterKind: String, CaseIterable, Identifiable, Sendable {
    case all = "全部"
    case addition = "新增"
    case modification = "修改"
    case deletion = "删除"
    case rename = "候选改名"
    case uncovered = "未覆盖"

    public var id: String { rawValue }
}

/// Active item selected in the left diff tree.
public enum SchemaCompareSelection: Hashable, Sendable {
    case diffItem(String)
    case renameCandidate(String)
    case uncoveredSummary
    case permissionGapsSummary
}

/// Lower-right inspector tabs (`plan-m5.md §3.5.2`).
public enum SchemaCompareBottomTab: String, CaseIterable, Identifiable, Sendable {
    case migrationSql = "迁移 SQL 预览"
    case prechecks = "前置预检查询"
    case unhandled = "未处理与未覆盖清单"

    public var id: String { rawValue }
}

/// Narrow-window dual-pane mode (`< 1120 pt`).
public enum SchemaCompareCompactPane: String, CaseIterable, Identifiable, Sendable {
    case diffTree = "差异列表"
    case detailAndScript = "详情与脚本"

    public var id: String { rawValue }
}

/// Purpose for which the in-window temporary credential sheet was opened.
public enum SchemaCompareCredentialPurpose: Equatable, Sendable {
    case captureAndCompare
    case discovery(isTarget: Bool)
}

/// Lightweight credential prompt shown inside the compare window for unopened profiles
/// without launching extra main workspace windows.
public struct SchemaCompareCredentialPrompt: Identifiable, Equatable, Sendable {
    public let id = UUID()
    public let sideLabel: String
    public let profile: AppConnectionProfile
    public let requiresSshPassword: Bool
    public let reason: String
}

/// Selection summary counts rendered in the bottom fixed action bar.
public struct SchemaCompareSelectionStats: Equatable, Sendable {
    public let totalSelected: Int
    public let added: Int
    public let modified: Int
    public let deleted: Int
    public let renamed: Int
    public let unhandledOrUncovered: Int
}

/// Stateful ViewModel for the dedicated cross-environment Schema Compare window (`M5-07` / `M5-08`).
/// Strictly enforces 1.0 `PlanOnly` boundary: no direct cross-environment execution API exists here.
@MainActor
@Observable
public final class SchemaCompareViewModel {
    public let engine: EngineClient
    public let keychain: any KeychainStoring

    public var profiles: [AppConnectionProfile] = []
    public var desiredConnectionId: String?
    public var targetConnectionId: String?
    public var desiredDatabase = ""
    public var targetDatabase = ""
    public var desiredSchema = ""
    public var targetSchema = ""
    public var focusedTableName: String?

    public var desiredDiscovery = SchemaCompareEndpointDiscoveryState()
    public var targetDiscovery = SchemaCompareEndpointDiscoveryState()
    public var pendingCredentialPurpose: SchemaCompareCredentialPurpose = .captureAndCompare

    public var bindingMode: AppPlanBindingMode = .onlineProfiles
    public var desiredSnapshot: AppDatabaseSchemaSnapshot?
    public var targetSnapshot: AppDatabaseSchemaSnapshot?
    public var diff: AppSchemaDiff?
    public var plan: AppMigrationPlan?

    public var selectedItemIds: Set<String> = []
    public var renameDecisions: [String: AppRenameDecision] = [:]
    public var hideMetadataOnly = false
    public var pgIndexConcurrently = false

    public var filterKind: SchemaCompareFilterKind = .all
    public var searchText = ""
    public var activeSelection: SchemaCompareSelection?
    public var bottomTab: SchemaCompareBottomTab = .migrationSql
    public var compactPane: SchemaCompareCompactPane = .diffTree

    public var isCapturing = false
    public var isEndpointSheetPresented = false
    public var credentialPrompt: SchemaCompareCredentialPrompt?
    public var statusBanner: (message: String, isWarning: Bool)?
    public var errorMessage: String?
    public var isConfigStale = false
    public var staleConfigDetail: String?

    /// Transient in-memory passwords keyed by connectionId only for the duration of a capture request.
    @ObservationIgnored
    var transientDbPasswords: [String: String] = [:]
    @ObservationIgnored
    var transientSshPasswords: [String: String] = [:]

    public init(
        engine: EngineClient,
        keychain: any KeychainStoring,
        launchPayload: SchemaCompareLaunchPayload = SchemaCompareLaunchPayload()
    ) {
        self.engine = engine
        self.keychain = keychain
        reloadProfiles(initialPayload: launchPayload)
    }

    public var desiredProfile: AppConnectionProfile? {
        guard let desiredConnectionId else { return nil }
        return profiles.first { $0.connectionId == desiredConnectionId }
    }

    public var targetProfile: AppConnectionProfile? {
        guard let targetConnectionId else { return nil }
        return profiles.first { $0.connectionId == targetConnectionId }
    }

    /// True if either endpoint carries `Protected` or `ReadOnlyGuard` (no SQLite persistence).
    public var hasStrictSafetyGuard: Bool {
        let desiredSafety = desiredSnapshot?.display.safetyProfile ?? desiredProfile?.safetyProfile
        let targetSafety = targetSnapshot?.display.safetyProfile ?? targetProfile?.safetyProfile
        return (desiredSafety != nil && desiredSafety != .standard)
            || (targetSafety != nil && targetSafety != .standard)
    }

    public var isSingleTableScope: Bool {
        if let snap = desiredSnapshot {
            return snap.scope.isSingleTable
        }
        return !(focusedTableName ?? "").trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
    }

    public var canExportPlan: Bool {
        !isCapturing && !isConfigStale && plan != nil
    }

    public func reloadProfiles(initialPayload: SchemaCompareLaunchPayload? = nil) {
        profiles = (try? engine.listProfiles()) ?? []
        if let initialPayload {
            applyLaunchPayload(initialPayload)
        } else {
            checkConfigRevisionStaleness()
        }
    }

    private func applyLaunchPayload(_ payload: SchemaCompareLaunchPayload) {
        if applyPayloadSource(payload) {
            return
        }
        applyDefaultEndpointPair()
    }

    private func applyPayloadSource(_ payload: SchemaCompareLaunchPayload) -> Bool {
        guard let srcId = payload.initialSourceConnectionId,
              let src = profiles.first(where: { $0.connectionId == srcId })
        else { return false }
        desiredConnectionId = src.connectionId
        desiredDatabase = payload.initialDatabase ?? src.defaultDatabase ?? ""
        desiredSchema = payload.initialSchema ?? (src.engineKind == .postgres ? "public" : "")
        focusedTableName = payload.initialTableName

        // Prefer a safe non-production Standard peer; never silently pre-target Protected/Prod.
        let safePeer = profiles.first(where: {
            $0.connectionId != src.connectionId
                && $0.engineKind == src.engineKind
                && $0.safetyProfile == .standard
                && $0.environmentTag.tone != .prod
        })
        if let peer = safePeer {
            targetConnectionId = peer.connectionId
            targetDatabase = peer.defaultDatabase ?? ""
            targetSchema = peer.engineKind == .postgres
                ? (desiredSchema.isEmpty ? "public" : desiredSchema)
                : ""
        } else {
            targetConnectionId = nil
            targetDatabase = ""
            targetSchema = src.engineKind == .postgres ? "public" : ""
        }
        // Always open the endpoint configuration sheet on right-click launch so the user explicitly
        // verifies the target environment/database before capturing snapshots.
        isEndpointSheetPresented = true
        return true
    }

    private func applyDefaultEndpointPair() {
        guard let first = profiles.first else { return }
        desiredConnectionId = first.connectionId
        desiredDatabase = first.defaultDatabase ?? ""
        desiredSchema = first.engineKind == .postgres ? "public" : ""
        guard let second = profiles.first(where: {
            $0.connectionId != first.connectionId
                && $0.engineKind == first.engineKind
                && $0.safetyProfile == .standard
                && $0.environmentTag.tone != .prod
        }) else { return }
        targetConnectionId = second.connectionId
        targetDatabase = second.defaultDatabase ?? ""
        targetSchema = second.engineKind == .postgres ? "public" : ""
    }

    /// Observes `AppRuntime.shared.profileChangeGeneration`.
    /// Both `configRevision` bumps and profile deletions invalidate live online snapshots;
    /// display-only edits (name/group) keep snapshots valid.
    public func checkConfigRevisionStaleness() {
        guard bindingMode == .onlineProfiles,
              let dSnap = desiredSnapshot,
              let tSnap = targetSnapshot
        else {
            isConfigStale = false
            staleConfigDetail = nil
            return
        }
        let latestProfiles = (try? engine.listProfiles()) ?? profiles
        profiles = latestProfiles

        var changedNames: [String] = []
        if let liveDesired = latestProfiles.first(where: {
            $0.connectionId == dSnap.endpoint.connectionId
        }) {
            if liveDesired.configRevision != dSnap.endpoint.configRevision {
                let desc = "期望端「\(liveDesired.name)」(r\(dSnap.endpoint.configRevision)→r\(liveDesired.configRevision))"
                changedNames.append(desc)
            }
        } else {
            changedNames.append("期望端「\(dSnap.display.connectionName)」已删除")
        }

        if let liveTarget = latestProfiles.first(where: {
            $0.connectionId == tSnap.endpoint.connectionId
        }) {
            if liveTarget.configRevision != tSnap.endpoint.configRevision {
                let desc = "目标端「\(liveTarget.name)」(r\(tSnap.endpoint.configRevision)→r\(liveTarget.configRevision))"
                changedNames.append(desc)
            }
        } else {
            changedNames.append("目标端「\(tSnap.display.connectionName)」已删除")
        }

        if !changedNames.isEmpty {
            isConfigStale = true
            let joined = changedNames.joined(separator: "、")
            staleConfigDetail = "连接配置已变更或删除（\(joined)），当前比较快照已过期，请重新配置并采集快照后再导出。"
        } else {
            isConfigStale = false
            staleConfigDetail = nil
        }
    }
}
