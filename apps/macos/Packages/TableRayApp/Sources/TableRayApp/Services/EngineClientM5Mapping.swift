import Foundation
@preconcurrency import TableRayBridge

/// M5 UniFFI DTO converters (schema compare snapshots, diff, rename adjudication, migration plan & export).
enum EngineM5BridgeMapper {
    static func toFfiScope(_ scope: AppSnapshotScopeKind) -> FfiSnapshotScopeKind {
        switch scope {
        case .wholeDatabase:
            .wholeDatabase
        case let .singleSchema(schemaName):
            .singleSchema(schemaName: schemaName)
        case let .singleTable(schemaName, tableName):
            .singleTable(schemaName: schemaName, tableName: tableName)
        }
    }

    static func fromFfiScope(_ scope: FfiSnapshotScopeKind) -> AppSnapshotScopeKind {
        switch scope {
        case .wholeDatabase:
            .wholeDatabase
        case let .singleSchema(schemaName):
            .singleSchema(schemaName: schemaName)
        case let .singleTable(schemaName, tableName):
            .singleTable(schemaName: schemaName, tableName: tableName)
        }
    }

    static func fromFfiSnapshot(_ snap: FfiDatabaseSchemaSnapshot) -> AppDatabaseSchemaSnapshot {
        AppDatabaseSchemaSnapshot(
            snapshotId: snap.snapshotId,
            endpoint: fromFfiEndpoint(snap.endpoint),
            display: fromFfiDisplay(snap.display),
            scope: fromFfiScope(snap.scope),
            snapshotRevision: snap.snapshotRevision,
            schemaDigest: snap.schemaDigest,
            capturedAt: snap.capturedAt,
            tableCount: snap.tableCount,
            tableNames: snap.tableNames,
            uncoveredCount: snap.uncoveredCount,
            permissionGaps: snap.permissionGaps.map(fromFfiPermissionGap),
            snapshotJson: snap.snapshotJson
        )
    }

    static func fromFfiDiff(_ diff: FfiSchemaDiff) -> AppSchemaDiff {
        AppSchemaDiff(
            desiredEndpoint: fromFfiEndpoint(diff.desiredEndpoint),
            targetEndpoint: fromFfiEndpoint(diff.targetEndpoint),
            desiredDisplay: fromFfiDisplay(diff.desiredDisplay),
            targetDisplay: fromFfiDisplay(diff.targetDisplay),
            desiredSnapshotId: diff.desiredSnapshotId,
            targetSnapshotId: diff.targetSnapshotId,
            desiredSnapshotRevision: diff.desiredSnapshotRevision,
            targetSnapshotRevision: diff.targetSnapshotRevision,
            desiredSchemaDigest: diff.desiredSchemaDigest,
            targetSchemaDigest: diff.targetSchemaDigest,
            scope: fromFfiScope(diff.scope),
            additions: diff.additions.map(fromFfiDiffItem),
            modifications: diff.modifications.map(fromFfiDiffItem),
            deletions: diff.deletions.map(fromFfiDiffItem),
            renameCandidates: diff.renameCandidates.map(fromFfiRenameCandidate),
            unsupportedOrUncovered: diff.unsupportedOrUncovered.map(fromFfiUncovered),
            permissionGaps: diff.permissionGaps.map(fromFfiPermissionGap)
        )
    }

    static func toFfiPlanRequest(_ req: AppMigrationPlanRequest) -> FfiMigrationPlanRequest {
        let mode: FfiPlanBindingMode = switch req.bindingMode {
        case .onlineProfiles: .onlineProfiles
        case .offlineSnapshots: .offlineSnapshots
        }
        return FfiMigrationPlanRequest(
            bindingMode: mode,
            selectedItemIds: req.selectedItemIds,
            renameDecisions: req.renameDecisions.map { entry in
                let dec: FfiRenameDecision = switch entry.decision {
                case .unresolved: .unresolved
                case .renameColumn: .renameColumn
                case .separateDropAndAdd: .separateDropAndAdd
                }
                return FfiRenameDecisionEntry(candidateId: entry.candidateId, decision: dec)
            },
            filterMetadataOnly: req.filterMetadataOnly,
            pgIndexConcurrently: req.pgIndexConcurrently
        )
    }

    static func fromFfiPlan(_ plan: FfiMigrationPlan) -> AppMigrationPlan {
        AppMigrationPlan(
            planId: plan.planId,
            allowedAction: plan.allowedAction,
            engineKind: EngineBridgeMapper.fromFfiEngineKind(plan.engineKind),
            overallRisk: fromFfiRisk(plan.overallRisk),
            transactionNotice: plan.transactionNotice,
            compatibilityWarnings: plan.compatibilityWarnings,
            steps: plan.steps.map(fromFfiStep),
            prechecks: plan.prechecks.map(fromFfiPrecheck),
            unselectedItems: plan.unselectedItems,
            unresolvedRenames: plan.unresolvedRenames,
            uncoveredItems: plan.uncoveredItems.map(fromFfiUncovered),
            permissionGaps: plan.permissionGaps.map(fromFfiPermissionGap),
            renderedSql: plan.renderedSql,
            renderedSqlDeterministic: plan.renderedSqlDeterministic,
            renderedPrechecksSql: plan.renderedPrechecksSql,
            createdAt: plan.createdAt,
            persistedToLocalStore: plan.persistedToLocalStore,
            planJson: plan.planJson
        )
    }

    static func toFfiBundleMode(_ mode: AppMigrationBundleMode) -> FfiMigrationBundleMode {
        switch mode {
        case .singleSqlFile: .singleSqlFile
        case .directoryBundle: .directoryBundle
        case .prechecksOnly: .prechecksOnly
        }
    }

    static func fromFfiBundleMode(_ mode: FfiMigrationBundleMode) -> AppMigrationBundleMode {
        switch mode {
        case .singleSqlFile: .singleSqlFile
        case .directoryBundle: .directoryBundle
        case .prechecksOnly: .prechecksOnly
        }
    }

    static func fromFfiBundleReceipt(_ receipt: FfiMigrationBundleReceipt) -> AppMigrationBundleReceipt {
        AppMigrationBundleReceipt(
            planId: receipt.planId,
            bundleMode: fromFfiBundleMode(receipt.bundleMode),
            outputPath: receipt.outputPath,
            writtenFiles: receipt.writtenFiles,
            totalBytes: receipt.totalBytes
        )
    }

    private static func fromFfiEndpoint(_ endpoint: FfiCompareEndpointIdentity) -> AppCompareEndpointIdentity {
        AppCompareEndpointIdentity(
            connectionId: endpoint.connectionId,
            configRevision: endpoint.configRevision,
            accountContext: endpoint.accountContext,
            engineKind: EngineBridgeMapper.fromFfiEngineKind(endpoint.engineKind),
            serverVersion: endpoint.serverVersion,
            database: endpoint.database,
            schema: endpoint.schema
        )
    }

    private static func fromFfiDisplay(_ display: FfiCompareEndpointDisplay) -> AppCompareEndpointDisplay {
        AppCompareEndpointDisplay(
            connectionName: display.connectionName,
            environmentTag: fromFfiEnvTag(display.environmentTag),
            safetyProfile: fromFfiSafety(display.safetyProfile)
        )
    }

    private static func fromFfiDiffItem(_ item: FfiSchemaDiffItem) -> AppSchemaDiffItem {
        AppSchemaDiffItem(
            diffItemId: item.diffItemId,
            tableKey: item.tableKey,
            schemaName: item.schemaName,
            tableName: item.tableName,
            objectName: item.objectName,
            objectKind: fromFfiObjectKind(item.objectKind),
            category: fromFfiCategory(item.category),
            significance: fromFfiSignificance(item.significance),
            riskLevel: fromFfiRisk(item.riskLevel),
            defaultSelected: item.defaultSelected,
            summary: item.summary,
            desiredSummary: item.desiredSummary,
            targetSummary: item.targetSummary,
            riskReason: item.riskReason,
            affectedByRenameCandidateId: item.affectedByRenameCandidateId
        )
    }

    private static func fromFfiRenameCandidate(_ cand: FfiRenameCandidate) -> AppRenameCandidate {
        AppRenameCandidate(
            candidateId: cand.candidateId,
            tableKey: cand.tableKey,
            schemaName: cand.schemaName,
            tableName: cand.tableName,
            oldColumnName: cand.oldColumnName,
            newColumnName: cand.newColumnName,
            oldColumnSummary: cand.oldColumnSummary,
            newColumnSummary: cand.newColumnSummary,
            compatibilityScore: cand.compatibilityScore,
            alsoAltersDefinition: cand.alsoAltersDefinition,
            riskLevel: fromFfiRisk(cand.riskLevel),
            affectedIndexNames: cand.affectedIndexNames,
            renameDiffItemId: cand.renameDiffItemId,
            separateAddDiffItemId: cand.separateAddDiffItemId,
            separateDropDiffItemId: cand.separateDropDiffItemId
        )
    }

    private static func fromFfiStep(_ step: FfiMigrationStep) -> AppMigrationStep {
        AppMigrationStep(
            stepIndex: step.stepIndex,
            phaseName: step.phaseName,
            diffItemId: step.diffItemId,
            tableKey: step.tableKey,
            objectName: step.objectName,
            summary: step.summary,
            sql: step.sql,
            riskLevel: fromFfiRisk(step.riskLevel),
            requiresNonTx: step.requiresNonTx,
            riskReason: step.riskReason
        )
    }

    private static func fromFfiPrecheck(_ item: FfiPrecheckItem) -> AppPrecheckItem {
        AppPrecheckItem(
            id: item.id,
            title: item.title,
            targetTable: item.targetTable,
            severity: fromFfiPrecheckSeverity(item.severity),
            sql: item.sql,
            expectedCondition: item.expectedCondition
        )
    }

    private static func fromFfiUncovered(_ obj: FfiUncoveredDiffEntry) -> AppUncoveredDiffEntry {
        AppUncoveredDiffEntry(
            sourceSide: fromFfiCompareSide(obj.sourceSide),
            tableKey: obj.tableKey,
            category: obj.category,
            name: obj.name,
            reason: obj.reason
        )
    }

    private static func fromFfiPermissionGap(_ gap: FfiSchemaPermissionGap) -> AppSchemaPermissionGap {
        AppSchemaPermissionGap(
            scopeLabel: gap.scopeLabel,
            objectName: gap.objectName,
            reason: gap.reason
        )
    }
}

private extension EngineM5BridgeMapper {
    static func fromFfiCompareSide(_ side: FfiCompareSide) -> AppCompareSide {
        switch side {
        case .desired: .desired
        case .target: .target
        case .both: .both
        }
    }

    static func fromFfiCategory(_ cat: FfiDiffCategory) -> AppDiffCategory {
        switch cat {
        case .addition: .addition
        case .modification: .modification
        case .deletion: .deletion
        }
    }

    static func fromFfiSignificance(_ sig: FfiDiffSignificance) -> AppDiffSignificance {
        switch sig {
        case .structural: .structural
        case .metadataOnly: .metadataOnly
        }
    }

    static func fromFfiObjectKind(_ kind: FfiDiffObjectKind) -> AppDiffObjectKind {
        switch kind {
        case .table: .table
        case .column: .column
        case .index: .index
        case .tableMeta: .tableMeta
        }
    }

    static func fromFfiPrecheckSeverity(_ sev: FfiPrecheckSeverity) -> AppPrecheckSeverity {
        switch sev {
        case .info: .info
        case .warning: .warning
        case .critical: .critical
        }
    }

    static func fromFfiRisk(_ val: FfiSchemaRiskLevel) -> AppSchemaRiskLevel {
        switch val {
        case .low: .low
        case .medium: .medium
        case .high: .high
        }
    }

    static func fromFfiEnvTag(_ tag: FfiEnvironmentTag) -> EnvironmentTag {
        let tone: EnvironmentTone = switch tag.colorToken {
        case .blue, .purple, .gray: .dev
        case .teal: .test
        case .orange: .staging
        case .red: .prod
        }
        return EnvironmentTag(id: "env_\(tone.rawValue)", name: tag.name, symbolName: tag.symbolName, tone: tone)
    }

    static func fromFfiSafety(_ val: FfiSafetyProfile) -> AppSafetyProfile {
        switch val {
        case .standard: .standard
        case .protected: .protected
        case .readOnlyGuard: .readOnlyGuard
        }
    }
}
