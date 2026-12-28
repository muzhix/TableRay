import Foundation
@preconcurrency import TableRayBridge

enum EngineSchemaBridgeMapper {
    static func fromFfiSnapshot(_ snap: FfiTableSchemaSnapshot) -> AppTableSchemaSnapshot {
        AppTableSchemaSnapshot(
            identity: EngineM2BridgeMapper.fromFfiObjectIdentity(snap.identity),
            dialect: EngineBridgeMapper.fromFfiDialect(snap.dialect),
            dialectVersion: snap.dialectVersion,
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
        case let .mySql(engine, charset, collation, rowFormat, isPartitioned):
            .mysql(
                engine: engine,
                charset: charset,
                collation: collation,
                rowFormat: rowFormat,
                isPartitioned: isPartitioned
            )
        case let .postgres(tablespace, relkind, hasRls, isPartitioned):
            .postgres(
                tablespace: tablespace,
                relkind: relkind,
                hasRls: hasRls,
                isPartitioned: isPartitioned
            )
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
            dialect: EngineBridgeMapper.toFfiDialect(snapshot.dialect),
            baseSnapshotRevision: snapshot.snapshotRevision,
            baseSchemaDigest: snapshot.schemaDigest,
            addColumns: draft.addColumns.map { col in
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
            },
            alterColumns: draft.alterColumns.map { col in
                FfiDraftAlterColumn(
                    originalName: col.originalName,
                    newName: col.newName,
                    dataType: col.dataType,
                    nullable: col.nullable,
                    defaultValue: toFfiDefault(col.defaultValue),
                    charset: col.charset,
                    collation: col.collation,
                    comment: col.comment,
                    dataTypeChanged: col.dataTypeChanged,
                    nullableChanged: col.nullableChanged,
                    defaultChanged: col.defaultChanged,
                    commentChanged: col.commentChanged,
                    preserveAutoIncrement: col.preserveAutoIncrement,
                    preserveOnUpdate: col.preserveOnUpdate,
                    isGeneratedColumn: col.isGeneratedColumn
                )
            },
            dropColumns: draft.dropColumns,
            addIndexes: draft.addIndexes.map { idx in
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
            },
            dropIndexes: draft.dropIndexes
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
        let eligibility: AppDdlExecutionEligibility = switch plan.eligibility {
        case .executableWhitelist: .executableAllowed
        case .planOnlyHighRisk: .planOnlyHighRisk
        case .blockedByPolicy: .blockedByPolicy
        }
        let risk: AppSchemaRiskLevel = switch plan.overallRisk {
        case .low: .low
        case .medium: .medium
        case .high: .high
        }
        return AppSingleTableDdlPlan(
            planId: plan.planId,
            target: EngineM2BridgeMapper.fromFfiObjectIdentity(plan.target),
            dialect: EngineBridgeMapper.fromFfiDialect(plan.dialect),
            baseSnapshotRevision: plan.baseSnapshotRevision,
            baseSchemaDigest: plan.baseSchemaDigest,
            eligibility: eligibility,
            overallRisk: risk,
            transactionNotice: plan.transactionNotice,
            steps: plan.steps.map { step in
                let stepRisk: AppSchemaRiskLevel = switch step.riskLevel {
                case .low: .low
                case .medium: .medium
                case .high: .high
                }
                let targetKind: AppDdlStepTargetKind = switch step.targetKind {
                case .addColumn: .addColumn
                case .alterColumn: .alterColumn
                case .dropColumn: .dropColumn
                case .addIndex: .addIndex
                case .dropIndex: .dropIndex
                }
                return AppDdlPlanStep(
                    stepIndex: step.stepIndex,
                    targetKind: targetKind,
                    targetName: step.targetName,
                    summary: step.summary,
                    sql: step.sql,
                    riskLevel: stepRisk,
                    isAllowedExecutable: step.isWhitelistExecutable,
                    blockReason: step.blockReason
                )
            },
            combinedSql: plan.combinedSql,
            uncoveredWarnings: plan.uncoveredWarnings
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
