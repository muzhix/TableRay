import Foundation
@preconcurrency import TableRayBridge

enum EngineSchemaBridgeMapper {
    static func fromFfiSnapshot(_ snap: FfiTableSchemaSnapshot) -> AppTableSchemaSnapshot {
        AppTableSchemaSnapshot(
            identity: EngineM2BridgeMapper.fromFfiObjectIdentity(snap.identity),
            engineKind: EngineBridgeMapper.fromFfiEngineKind(snap.engineKind),
            serverVersion: snap.serverVersion,
            snapshotRevision: snap.snapshotRevision,
            schemaDigest: snap.schemaDigest,
            capturedAt: snap.capturedAt,
            comment: snap.comment,
            columns: snap.columns.map(fromFfiColumn),
            indexes: snap.indexes.map(fromFfiIndex),
            foreignKeys: snap.foreignKeys.map { foreignKey in
                AppForeignKeySpec(
                    name: foreignKey.name,
                    columns: foreignKey.columns,
                    referencedSchema: foreignKey.referencedSchema,
                    referencedTable: foreignKey.referencedTable,
                    referencedColumns: foreignKey.referencedColumns,
                    onUpdate: foreignKey.onUpdate,
                    onDelete: foreignKey.onDelete
                )
            },
            checkConstraints: snap.checkConstraints.map {
                AppCheckConstraintSpec(name: $0.name, expression: $0.expression)
            },
            triggers: snap.triggers.map {
                AppTriggerSummary(name: $0.name, timing: $0.timing, event: $0.event)
            },
            tableMeta: fromFfiTableMeta(snap.tableMeta),
            rawDdl: snap.rawDdl,
            uncoveredItems: snap.uncoveredItems.map {
                AppUncoveredSchemaItem(category: $0.category, name: $0.name, reason: $0.reason)
            }
        )
    }

    private static func fromFfiTableMeta(_ meta: FfiDialectTableMeta) -> AppDialectTableMeta {
        switch meta {
        case let .mySql(engine, charset, collation, rowFormat, autoIncrement, isPartitioned):
            .mysql(
                engine: engine,
                charset: charset,
                collation: collation,
                rowFormat: rowFormat,
                autoIncrement: autoIncrement,
                isPartitioned: isPartitioned
            )
        case let .postgres(tablespace, relkind, hasRls, isPartitioned):
            .postgres(
                tablespace: tablespace,
                relkind: relkind,
                hasRls: hasRls,
                isPartitioned: isPartitioned
            )
        case let .generic(storageEngine, summary):
            .generic(storageEngine: storageEngine, summary: summary)
        }
    }

    private static func fromFfiColumn(_ col: FfiColumnSchemaSpec) -> AppColumnSchemaSpec {
        let def: AppColumnDefaultKind = switch col.defaultValue {
        case .none: .none
        case .null: .null
        case let .literal(value): .literal(value)
        case let .expression(value): .expression(value)
        }
        let meta: AppDialectColumnMeta = switch col.dialectMeta {
        case let .mySql(charset, collation, autoInc, onUpdate, genExpr, genKind, extraRaw):
            .mysql(
                charset: charset,
                collation: collation,
                autoIncrement: autoInc,
                onUpdateExpression: onUpdate,
                generationExpression: genExpr,
                generationKind: genKind,
                extraRaw: extraRaw
            )
        case let .postgres(collation, identity, genExpr, storage):
            .postgres(
                collation: collation,
                identity: identity,
                generationExpression: genExpr,
                storage: storage
            )
        case let .generic(extra, genExpr, genKind):
            .generic(
                extra: extra,
                generationExpression: genExpr,
                generationKind: genKind
            )
        }
        return AppColumnSchemaSpec(
            ordinal: col.ordinal,
            name: col.name,
            dataType: col.dataType,
            nullable: col.nullable,
            defaultValue: def,
            isPrimaryKey: col.isPrimaryKey,
            comment: col.comment,
            dialectMeta: meta
        )
    }

    private static func fromFfiIndex(_ idx: FfiIndexSchemaSpec) -> AppIndexSchemaSpec {
        let kind: AppIndexKind = switch idx.kind {
        case .primary: .primary
        case .unique: .unique
        case .regular: .regular
        case .fulltext: .fulltext
        case .spatial: .spatial
        }
        let meta: AppDialectIndexMeta = switch idx.dialectMeta {
        case let .mySql(isVisible):
            .mysql(isVisible: isVisible)
        case let .postgres(isValid, partialPredicate, tablespace):
            .postgres(isValid: isValid, partialPredicate: partialPredicate, tablespace: tablespace)
        case let .generic(isUnique, partialPredicate):
            .generic(isUnique: isUnique, partialPredicate: partialPredicate)
        }
        return AppIndexSchemaSpec(
            name: idx.name,
            kind: kind,
            method: idx.method,
            keyParts: idx.keyParts.map { keyPart in
                AppIndexKeyPart(
                    ordinal: keyPart.ordinal,
                    columnName: keyPart.columnName,
                    expression: keyPart.expression,
                    direction: keyPart.direction == .desc ? .desc : .asc,
                    prefixLength: keyPart.prefixLength,
                    nullsOrder: keyPart.nullsOrder
                )
            },
            includeColumns: idx.includeColumns,
            comment: idx.comment,
            dialectMeta: meta
        )
    }
}

extension EngineSchemaBridgeMapper {
    static func toFfiDraft(
        snapshot: AppTableSchemaSnapshot,
        draft: TableSchemaDraftState
    ) -> FfiTableSchemaDraft {
        FfiTableSchemaDraft(
            target: EngineM2BridgeMapper.toFfiObjectIdentity(snapshot.identity),
            engineKind: EngineBridgeMapper.toFfiEngineKind(snapshot.engineKind),
            baseSnapshotRevision: snapshot.snapshotRevision,
            baseSchemaDigest: snapshot.schemaDigest,
            alterTable: draft.alterTable.flatMap { $0.isEmpty ? nil : toFfiAlterTable($0) },
            addColumns: draft.addColumns.map(toFfiAddColumn),
            alterColumns: draft.alterColumns.map { toFfiAlterColumn($0, tableMeta: snapshot.tableMeta) },
            dropColumns: draft.dropColumns,
            addIndexes: draft.addIndexes.map(toFfiAddIndex),
            dropIndexes: draft.dropIndexes
        )
    }

    private static func toFfiAlterTable(_ tbl: AppDraftAlterTable) -> FfiDraftAlterTable {
        FfiDraftAlterTable(
            newName: tbl.newName,
            commentChanged: tbl.commentChanged,
            comment: tbl.comment,
            engine: tbl.engine,
            charset: tbl.charset,
            collation: tbl.collation,
            convertExistingColumns: tbl.convertExistingColumns,
            rowFormat: tbl.rowFormat,
            autoIncrement: tbl.autoIncrement
        )
    }

    private static func toFfiAddColumn(_ col: AppDraftAddColumn) -> FfiDraftAddColumn {
        FfiDraftAddColumn(
            name: col.name,
            dataType: col.dataType,
            nullable: col.nullable,
            defaultValue: toFfiDefault(col.defaultValue),
            autoIncrementOrIdentity: col.autoIncrementOrIdentity,
            charset: col.charset,
            collation: col.collation,
            comment: col.comment,
            position: toFfiPosition(col.position)
        )
    }

    private static func toFfiAlterColumn(
        _ col: AppDraftAlterColumn,
        tableMeta: AppDialectTableMeta
    ) -> FfiDraftAlterColumn {
        let omitInheritedMySqlCharset = !col.charsetOrCollationChanged
            && SchemaCharsetCatalog.isColumnCharsetInherited(
                colCharset: col.charset,
                colCollation: col.collation,
                tableMeta: tableMeta
            )
        return FfiDraftAlterColumn(
            originalName: col.originalName,
            newName: col.newName,
            dataType: col.dataType,
            nullable: col.nullable,
            defaultValue: toFfiDefault(col.defaultValue),
            charset: omitInheritedMySqlCharset ? nil : col.charset,
            collation: omitInheritedMySqlCharset ? nil : col.collation,
            comment: col.comment,
            dataTypeChanged: col.dataTypeChanged,
            nullableChanged: col.nullableChanged,
            defaultChanged: col.defaultChanged,
            commentChanged: col.commentChanged,
            charsetOrCollationChanged: col.charsetOrCollationChanged,
            preserveAutoIncrement: col.preserveAutoIncrement,
            preserveOnUpdate: col.preserveOnUpdate,
            isGeneratedColumn: col.isGeneratedColumn
        )
    }

    private static func toFfiAddIndex(_ idx: AppDraftAddIndex) -> FfiDraftAddIndex {
        FfiDraftAddIndex(
            name: idx.name,
            kind: toFfiIndexKind(idx.kind),
            method: idx.method,
            keyParts: idx.keyParts.map { keyPart in
                FfiDraftIndexKeyPart(
                    columnName: keyPart.columnName,
                    direction: keyPart.direction == .desc ? .desc : .asc,
                    prefixLength: keyPart.prefixLength
                )
            },
            comment: idx.comment,
            concurrently: idx.concurrently
        )
    }

    private static func toFfiDefault(_ def: AppColumnDefaultKind) -> FfiColumnDefaultKind {
        switch def {
        case .none: .none
        case .null: .null
        case let .literal(literalVal): .literal(value: literalVal)
        case let .expression(exprVal): .expression(value: exprVal)
        }
    }

    private static func toFfiPosition(_ pos: AppColumnPosition) -> FfiColumnPosition {
        switch pos {
        case .end: .end
        case .first: .first
        case let .after(col): .after(columnName: col)
        }
    }

    private static func toFfiIndexKind(_ kind: AppIndexKind) -> FfiIndexKind {
        switch kind {
        case .primary: .primary
        case .unique: .unique
        case .regular: .regular
        case .fulltext: .fulltext
        case .spatial: .spatial
        }
    }

    static func fromFfiDdlPlan(_ plan: FfiSingleTableDdlPlan) -> AppSingleTableDdlPlan {
        AppSingleTableDdlPlan(
            planId: plan.planId,
            target: EngineM2BridgeMapper.fromFfiObjectIdentity(plan.target),
            postApplyTarget: EngineM2BridgeMapper.fromFfiObjectIdentity(plan.postApplyTarget),
            engineKind: EngineBridgeMapper.fromFfiEngineKind(plan.engineKind),
            baseSnapshotRevision: plan.baseSnapshotRevision,
            baseSchemaDigest: plan.baseSchemaDigest,
            eligibility: fromFfiEligibility(plan.eligibility),
            overallRisk: fromFfiRisk(plan.overallRisk),
            transactionNotice: plan.transactionNotice,
            steps: plan.steps.map(fromFfiDdlStep),
            combinedSql: plan.combinedSql,
            uncoveredWarnings: plan.uncoveredWarnings
        )
    }

    private static func fromFfiEligibility(_ val: FfiDdlExecutionEligibility) -> AppDdlExecutionEligibility {
        switch val {
        case .directLowRisk: .directLowRisk
        case .confirmRequired: .confirmRequired
        case .blockedByPolicy: .blockedByPolicy
        }
    }

    private static func fromFfiRisk(_ val: FfiSchemaRiskLevel) -> AppSchemaRiskLevel {
        switch val {
        case .low: .low
        case .medium: .medium
        case .high: .high
        }
    }

    private static func fromFfiStepTargetKind(_ val: FfiDdlStepTargetKind) -> AppDdlStepTargetKind {
        switch val {
        case .createTable: .createTable
        case .alterTable: .alterTable
        case .addColumn: .addColumn
        case .alterColumn: .alterColumn
        case .dropColumn: .dropColumn
        case .addIndex: .addIndex
        case .dropIndex: .dropIndex
        }
    }

    private static func fromFfiDdlStep(_ step: FfiDdlPlanStep) -> AppDdlPlanStep {
        AppDdlPlanStep(
            stepIndex: step.stepIndex,
            targetKind: fromFfiStepTargetKind(step.targetKind),
            targetName: step.targetName,
            summary: step.summary,
            sql: step.sql,
            riskLevel: fromFfiRisk(step.riskLevel),
            requiresConfirmation: step.requiresConfirmation,
            requiresNonTx: step.requiresNonTx,
            riskReason: step.riskReason
        )
    }

    static func fromFfiDdlApplyOutcome(_ out: FfiDdlApplyOutcome) -> AppDdlApplyOutcome {
        switch out {
        case let .succeeded(task, receipt, refreshedSnapshot):
            .succeeded(
                task: EngineM3BridgeMapper.fromFfiTaskJob(task),
                receipt: EngineM3BridgeMapper.fromFfiReceipt(receipt),
                refreshedSnapshot: fromFfiSnapshot(refreshedSnapshot)
            )
        case let .drifted(latestSnapshot, reason):
            .drifted(latestSnapshot: fromFfiSnapshot(latestSnapshot), reason: reason)
        case let .failed(task, receipt, failedStepIndex, errorSummary):
            .failed(
                task: EngineM3BridgeMapper.fromFfiTaskJob(task),
                receipt: EngineM3BridgeMapper.fromFfiReceipt(receipt),
                failedStepIndex: failedStepIndex,
                errorSummary: errorSummary
            )
        case let .pendingVerification(task, verificationId, summary):
            .pendingVerification(
                task: EngineM3BridgeMapper.fromFfiTaskJob(task),
                verificationId: verificationId,
                summary: summary
            )
        }
    }
}
