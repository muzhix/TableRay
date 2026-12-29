import Foundation

// MARK: - Local Single-Table Schema Draft & DDL Plan Models

public enum AppColumnPosition: Sendable, Equatable {
    case end
    case first
    case after(String)
}

public struct AppDraftAddColumn: Sendable, Equatable, Identifiable {
    public let id: UUID
    public var name: String
    public var dataType: String
    public var nullable: Bool
    public var defaultValue: AppColumnDefaultKind
    public var autoIncrementOrIdentity: Bool
    public var charset: String?
    public var collation: String?
    public var comment: String?
    public var position: AppColumnPosition

    public init(
        id: UUID = UUID(),
        name: String = "",
        dataType: String = "varchar(255)",
        nullable: Bool = true,
        defaultValue: AppColumnDefaultKind = .none,
        autoIncrementOrIdentity: Bool = false,
        charset: String? = nil,
        collation: String? = nil,
        comment: String? = nil,
        position: AppColumnPosition = .end
    ) {
        self.id = id
        self.name = name
        self.dataType = dataType
        self.nullable = nullable
        self.defaultValue = defaultValue
        self.autoIncrementOrIdentity = autoIncrementOrIdentity
        self.charset = charset
        self.collation = collation
        self.comment = comment
        self.position = position
    }
}

public struct AppDraftAlterColumn: Sendable, Equatable, Identifiable {
    public var id: String { originalName }
    public let originalName: String
    public var newName: String
    public var dataType: String
    public var nullable: Bool
    public var defaultValue: AppColumnDefaultKind
    public var charset: String?
    public var collation: String?
    public var comment: String?
    public var dataTypeChanged: Bool
    public var nullableChanged: Bool
    public var defaultChanged: Bool
    public var commentChanged: Bool
    public var preserveAutoIncrement: Bool
    public var preserveOnUpdate: String?
    public var isGeneratedColumn: Bool

    public init(
        originalName: String,
        newName: String,
        dataType: String,
        nullable: Bool,
        defaultValue: AppColumnDefaultKind,
        charset: String?,
        collation: String?,
        comment: String?,
        dataTypeChanged: Bool = false,
        nullableChanged: Bool = false,
        defaultChanged: Bool = false,
        commentChanged: Bool = false,
        preserveAutoIncrement: Bool = false,
        preserveOnUpdate: String? = nil,
        isGeneratedColumn: Bool = false
    ) {
        self.originalName = originalName
        self.newName = newName
        self.dataType = dataType
        self.nullable = nullable
        self.defaultValue = defaultValue
        self.charset = charset
        self.collation = collation
        self.comment = comment
        self.dataTypeChanged = dataTypeChanged
        self.nullableChanged = nullableChanged
        self.defaultChanged = defaultChanged
        self.commentChanged = commentChanged
        self.preserveAutoIncrement = preserveAutoIncrement
        self.preserveOnUpdate = preserveOnUpdate
        self.isGeneratedColumn = isGeneratedColumn
    }

    public static func fromOriginal(_ column: AppColumnSchemaSpec) -> AppDraftAlterColumn {
        switch column.dialectMeta {
        case let .mysql(charset, collation, autoInc, onUpdate, genExpr, genKind, _):
            AppDraftAlterColumn(
                originalName: column.name,
                newName: column.name,
                dataType: column.dataType,
                nullable: column.nullable,
                defaultValue: column.defaultValue,
                charset: charset,
                collation: collation,
                comment: column.comment,
                preserveAutoIncrement: autoInc,
                preserveOnUpdate: onUpdate,
                isGeneratedColumn: genExpr != nil || genKind != nil
            )
        case let .postgres(collation, _, genExpr, _):
            AppDraftAlterColumn(
                originalName: column.name,
                newName: column.name,
                dataType: column.dataType,
                nullable: column.nullable,
                defaultValue: column.defaultValue,
                charset: nil,
                collation: collation,
                comment: column.comment,
                preserveAutoIncrement: false,
                preserveOnUpdate: nil,
                isGeneratedColumn: genExpr != nil
            )
        }
    }

    public mutating func recomputeDiffFlags(against original: AppColumnSchemaSpec) {
        let origCollation: String? = switch original.dialectMeta {
        case let .mysql(_, collation, _, _, _, _, _): collation
        case let .postgres(collation, _, _, _): collation
        }
        let collationChanged = (collation ?? "") != (origCollation ?? "")
        let isPostgres = if case .postgres = original.dialectMeta { true } else { false }
        dataTypeChanged = dataType.trimmingCharacters(in: .whitespacesAndNewlines) != original.dataType
            || (isPostgres && collationChanged)
        nullableChanged = nullable != original.nullable
        defaultChanged = defaultValue != original.defaultValue
        commentChanged = (comment ?? "") != (original.comment ?? "")
    }

    public func matchesOriginal(_ original: AppColumnSchemaSpec) -> Bool {
        let origCharset: String?
        let origCollation: String?
        switch original.dialectMeta {
        case let .mysql(charset, collation, _, _, _, _, _):
            origCharset = charset
            origCollation = collation
        case let .postgres(collation, _, _, _):
            origCharset = nil
            origCollation = collation
        }
        return newName == original.name
            && dataType.trimmingCharacters(in: .whitespacesAndNewlines) == original.dataType
            && nullable == original.nullable
            && defaultValue == original.defaultValue
            && (comment ?? "") == (original.comment ?? "")
            && (charset ?? "") == (origCharset ?? "")
            && (collation ?? "") == (origCollation ?? "")
    }
}

public struct AppDraftIndexKeyPart: Sendable, Equatable, Identifiable {
    public let id: UUID
    public var columnName: String
    public var direction: AppIndexSortDirection
    public var prefixLength: UInt32?

    public init(
        id: UUID = UUID(),
        columnName: String,
        direction: AppIndexSortDirection = .asc,
        prefixLength: UInt32? = nil
    ) {
        self.id = id
        self.columnName = columnName
        self.direction = direction
        self.prefixLength = prefixLength
    }
}

public struct AppDraftAddIndex: Sendable, Equatable, Identifiable {
    public let id: UUID
    public var name: String
    public var kind: AppIndexKind
    public var method: String
    public var keyParts: [AppDraftIndexKeyPart]
    public var comment: String?
    public var concurrently: Bool

    public init(
        id: UUID = UUID(),
        name: String = "",
        kind: AppIndexKind = .regular,
        method: String = "BTREE",
        keyParts: [AppDraftIndexKeyPart] = [],
        comment: String? = nil,
        concurrently: Bool = false
    ) {
        self.id = id
        self.name = name
        self.kind = kind
        self.method = method
        self.keyParts = keyParts
        self.comment = comment
        self.concurrently = concurrently
    }
}

public struct AppDraftAlterTable: Sendable, Equatable {
    public var newName: String?
    public var commentChanged: Bool
    public var comment: String?
    public var engine: String?
    public var charset: String?
    public var collation: String?
    public var convertExistingColumns: Bool
    public var rowFormat: String?
    public var autoIncrement: UInt64?

    public init(
        newName: String? = nil,
        commentChanged: Bool = false,
        comment: String? = nil,
        engine: String? = nil,
        charset: String? = nil,
        collation: String? = nil,
        convertExistingColumns: Bool = false,
        rowFormat: String? = nil,
        autoIncrement: UInt64? = nil
    ) {
        self.newName = newName
        self.commentChanged = commentChanged
        self.comment = comment
        self.engine = engine
        self.charset = charset
        self.collation = collation
        self.convertExistingColumns = convertExistingColumns
        self.rowFormat = rowFormat
        self.autoIncrement = autoIncrement
    }

    public var isEmpty: Bool {
        newName == nil && !commentChanged && engine == nil && charset == nil
            && collation == nil && rowFormat == nil && autoIncrement == nil
    }
}

public struct TableSchemaDraftState: Sendable, Equatable {
    public var alterTable: AppDraftAlterTable?
    public var addColumns: [AppDraftAddColumn] = []
    public var alterColumns: [AppDraftAlterColumn] = []
    public var dropColumns: [String] = []
    public var addIndexes: [AppDraftAddIndex] = []
    public var dropIndexes: [String] = []

    public init() {}

    public var hasTableAlter: Bool {
        alterTable.map { !$0.isEmpty } ?? false
    }

    public var hasChanges: Bool {
        hasTableAlter || !addColumns.isEmpty || !alterColumns.isEmpty || !dropColumns.isEmpty
            || !addIndexes.isEmpty || !dropIndexes.isEmpty
    }

    public var totalChangeCount: Int {
        (hasTableAlter ? 1 : 0) + addColumns.count + alterColumns.count + dropColumns.count
            + addIndexes.count + dropIndexes.count
    }

    public var summaryText: String {
        var parts: [String] = []
        if hasTableAlter { parts.append("~表属性") }
        if !addColumns.isEmpty { parts.append("+\(addColumns.count) 列") }
        if !alterColumns.isEmpty { parts.append("~\(alterColumns.count) 列") }
        if !dropColumns.isEmpty { parts.append("-\(dropColumns.count) 列") }
        if !addIndexes.isEmpty { parts.append("+\(addIndexes.count) 索引") }
        if !dropIndexes.isEmpty { parts.append("-\(dropIndexes.count) 索引") }
        return parts.joined(separator: " · ")
    }

    public mutating func clear() {
        alterTable = nil
        addColumns.removeAll()
        alterColumns.removeAll()
        dropColumns.removeAll()
        addIndexes.removeAll()
        dropIndexes.removeAll()
    }

    /// Removes a column (new or existing) and reconciles any draft indexes referencing it (fixes A10).
    public mutating func reconcileIndexesAfterRemovingColumn(named columnName: String) {
        let lower = columnName.lowercased()
        for idx in addIndexes.indices {
            addIndexes[idx].keyParts.removeAll { $0.columnName.lowercased() == lower }
        }
    }

    /// Reverts a single DDL plan step target from this local schema draft.
    public mutating func revertStep(kind: AppDdlStepTargetKind, targetName: String) {
        switch kind {
        case .alterTable:
            alterTable = nil
        case .addColumn:
            addColumns.removeAll { $0.name == targetName }
            reconcileIndexesAfterRemovingColumn(named: targetName)
        case .alterColumn:
            alterColumns.removeAll { $0.originalName == targetName }
        case .dropColumn:
            dropColumns.removeAll { $0 == targetName }
        case .addIndex:
            addIndexes.removeAll { $0.name == targetName }
        case .dropIndex:
            dropIndexes.removeAll { $0 == targetName }
        }
    }
}

public enum AppDdlStepTargetKind: Sendable, Equatable {
    case alterTable
    case addColumn
    case alterColumn
    case dropColumn
    case addIndex
    case dropIndex

    public var isIndexTarget: Bool {
        self == .addIndex || self == .dropIndex
    }
}

public enum AppSchemaRiskLevel: String, Sendable, Equatable {
    case low = "低风险"
    case medium = "中风险"
    case high = "高风险"
}

public enum AppDdlExecutionEligibility: Sendable, Equatable {
    case executableAllowed
    case planOnlyHighRisk
    case blockedByPolicy
}

public struct AppDdlPlanStep: Sendable, Equatable, Identifiable {
    public let stepIndex: UInt32
    public let targetKind: AppDdlStepTargetKind
    public let targetName: String
    public let summary: String
    public let sql: String
    public let riskLevel: AppSchemaRiskLevel
    public let isAllowedExecutable: Bool
    public let blockReason: String?

    public var id: UInt32 { stepIndex }
}

public struct AppSingleTableDdlPlan: Sendable, Equatable {
    public let planId: String
    public let target: AppObjectIdentity
    public let dialect: AppDialect
    public let baseSnapshotRevision: UInt64
    public let baseSchemaDigest: String
    public let eligibility: AppDdlExecutionEligibility
    public let overallRisk: AppSchemaRiskLevel
    public let transactionNotice: String
    public let steps: [AppDdlPlanStep]
    public let combinedSql: String
    public let uncoveredWarnings: [String]
}

public enum AppDdlApplyOutcome: Sendable, Equatable {
    case succeeded(
        task: AppTaskJobRecord,
        receipt: AppExecutionReceiptRecord,
        refreshedSnapshot: AppTableSchemaSnapshot
    )
    case drifted(latestSnapshot: AppTableSchemaSnapshot, reason: String)
    case failed(
        task: AppTaskJobRecord,
        receipt: AppExecutionReceiptRecord,
        failedStepIndex: UInt32,
        errorSummary: String
    )
    case pendingVerification(
        task: AppTaskJobRecord,
        verificationId: String,
        summary: String
    )
}
