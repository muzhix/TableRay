import Foundation

// MARK: - Table Schema Snapshot Models (`blueprint.md §7.1`, `docs/schema-designer-design.md §4`)

public enum AppDialectTableMeta: Sendable, Equatable {
    case mysql(
        engine: String?,
        charset: String?,
        collation: String?,
        rowFormat: String?,
        autoIncrement: UInt64?,
        isPartitioned: Bool
    )
    case postgres(
        tablespace: String?,
        relkind: String,
        hasRls: Bool,
        isPartitioned: Bool
    )
    case generic(
        storageEngine: String?,
        summary: String?
    )
}

public enum AppColumnDefaultKind: Sendable, Equatable, Hashable {
    case none
    case null
    case literal(String)
    case expression(String)

    public var displayLabel: String {
        switch self {
        case .none: "—"
        case .null: "NULL"
        case let .literal(rawValue): rawValue.isEmpty ? "''" : rawValue
        case let .expression(exprValue): exprValue
        }
    }

    public var isExpression: Bool {
        if case .expression = self { return true }
        return false
    }
}

public enum AppDialectColumnMeta: Sendable, Equatable {
    case mysql(
        charset: String?,
        collation: String?,
        autoIncrement: Bool,
        onUpdateExpression: String?,
        generationExpression: String?,
        generationKind: String?,
        extraRaw: String
    )
    case postgres(
        collation: String?,
        identity: String?,
        generationExpression: String?,
        storage: String?
    )
    case generic(
        extra: String?,
        generationExpression: String?,
        generationKind: String?
    )
}

public struct AppColumnSchemaSpec: Sendable, Equatable, Identifiable {
    public let ordinal: UInt32
    public let name: String
    public let dataType: String
    public let nullable: Bool
    public let defaultValue: AppColumnDefaultKind
    public let isPrimaryKey: Bool
    public let comment: String?
    public let dialectMeta: AppDialectColumnMeta

    public var id: String { "\(ordinal):\(name)" }

    public var extraDisplay: String {
        switch dialectMeta {
        case let .mysql(_, _, autoInc, onUpdate, _, genKind, extraRaw):
            var parts: [String] = []
            if autoInc { parts.append("auto_increment") }
            if let genKind, !genKind.isEmpty { parts.append(genKind) }
            if let onUpdate, !onUpdate.isEmpty { parts.append("on update \(onUpdate)") }
            let isOnlyDefaultGen = extraRaw.lowercased().contains("default_generated")
            if parts.isEmpty, !extraRaw.isEmpty, !isOnlyDefaultGen {
                parts.append(extraRaw)
            }
            return parts.joined(separator: " · ")
        case let .postgres(_, identity, genExpr, _):
            var parts: [String] = []
            if let identity { parts.append("IDENTITY (\(identity))") }
            if genExpr != nil { parts.append("GENERATED STORED") }
            return parts.joined(separator: " · ")
        case let .generic(extra, _, genKind):
            var parts: [String] = []
            if let genKind, !genKind.isEmpty { parts.append(genKind) }
            if let extra, !extra.isEmpty { parts.append(extra) }
            return parts.joined(separator: " · ")
        }
    }

    public var charsetCollationDisplay: String {
        switch dialectMeta {
        case let .mysql(charset, collation, _, _, _, _, _):
            switch (charset, collation) {
            case let (charsetName?, collationName?): "\(charsetName) · \(collationName)"
            case let (charsetName?, nil): charsetName
            case let (nil, collationName?): collationName
            case (nil, nil): "—"
            }
        case let .postgres(collation, _, _, _):
            collation ?? "—"
        case .generic:
            "—"
        }
    }

    public init(
        ordinal: UInt32,
        name: String,
        dataType: String,
        nullable: Bool,
        defaultValue: AppColumnDefaultKind,
        isPrimaryKey: Bool,
        comment: String?,
        dialectMeta: AppDialectColumnMeta
    ) {
        self.ordinal = ordinal
        self.name = name
        self.dataType = dataType
        self.nullable = nullable
        self.defaultValue = defaultValue
        self.isPrimaryKey = isPrimaryKey
        self.comment = comment
        self.dialectMeta = dialectMeta
    }
}

public enum AppIndexKind: String, Sendable, Equatable, CaseIterable, Identifiable {
    case primary = "PRIMARY"
    case unique = "UNIQUE"
    case regular = "INDEX"
    case fulltext = "FULLTEXT"
    case spatial = "SPATIAL"

    public var id: String { rawValue }
}

public enum AppIndexSortDirection: String, Sendable, Equatable, CaseIterable {
    case asc = "ASC"
    case desc = "DESC"
}

public struct AppIndexKeyPart: Sendable, Equatable, Identifiable {
    public let ordinal: UInt32
    public let columnName: String?
    public let expression: String?
    public let direction: AppIndexSortDirection
    public let prefixLength: UInt32?
    public let nullsOrder: String?

    public var id: String { "\(ordinal):\(columnName ?? expression ?? "")" }

    public var displayChip: String {
        var base = columnName ?? expression ?? "?"
        if let len = prefixLength, len > 0 {
            base += "(\(len))"
        }
        if direction == .desc {
            base += " DESC"
        }
        if let nullsOrder, !nullsOrder.isEmpty {
            base += " NULLS \(nullsOrder)"
        }
        return base
    }

    public init(
        ordinal: UInt32,
        columnName: String?,
        expression: String?,
        direction: AppIndexSortDirection,
        prefixLength: UInt32?,
        nullsOrder: String?
    ) {
        self.ordinal = ordinal
        self.columnName = columnName
        self.expression = expression
        self.direction = direction
        self.prefixLength = prefixLength
        self.nullsOrder = nullsOrder
    }
}

public enum AppDialectIndexMeta: Sendable, Equatable {
    case mysql(isVisible: Bool)
    case postgres(isValid: Bool, partialPredicate: String?, tablespace: String?)
    case generic(isUnique: Bool, partialPredicate: String?)
}

public struct AppIndexSchemaSpec: Sendable, Equatable, Identifiable {
    public let name: String
    public let kind: AppIndexKind
    public let method: String
    public let keyParts: [AppIndexKeyPart]
    public let includeColumns: [String]
    public let comment: String?
    public let dialectMeta: AppDialectIndexMeta

    public var id: String { name }

    public var statusDisplay: String {
        switch dialectMeta {
        case let .mysql(isVisible):
            return isVisible ? "VISIBLE" : "INVISIBLE"
        case let .postgres(isValid, partial, _):
            var parts: [String] = []
            if !isValid { parts.append("INVALID") }
            if let partial, !partial.isEmpty { parts.append("WHERE \(partial)") }
            return parts.isEmpty ? "VALID" : parts.joined(separator: " · ")
        case let .generic(_, partial):
            if let partial, !partial.isEmpty { return "WHERE \(partial)" }
            return "ACTIVE"
        }
    }

    public init(
        name: String,
        kind: AppIndexKind,
        method: String,
        keyParts: [AppIndexKeyPart],
        includeColumns: [String],
        comment: String?,
        dialectMeta: AppDialectIndexMeta
    ) {
        self.name = name
        self.kind = kind
        self.method = method
        self.keyParts = keyParts
        self.includeColumns = includeColumns
        self.comment = comment
        self.dialectMeta = dialectMeta
    }
}

public struct AppForeignKeySpec: Sendable, Equatable, Identifiable {
    public let name: String
    public let columns: [String]
    public let referencedSchema: String?
    public let referencedTable: String
    public let referencedColumns: [String]
    public let onUpdate: String
    public let onDelete: String

    public var id: String { name }

    public var shortTarget: String {
        let tbl = referencedSchema.map { "\($0).\(referencedTable)" } ?? referencedTable
        return "→ \(tbl)(\(referencedColumns.joined(separator: ", ")))"
    }
}

public struct AppCheckConstraintSpec: Sendable, Equatable, Identifiable {
    public let name: String
    public let expression: String
    public var id: String { name }
}

public struct AppTriggerSummary: Sendable, Equatable, Identifiable {
    public let name: String
    public let timing: String
    public let event: String
    public var id: String { name }
}

public struct AppUncoveredSchemaItem: Sendable, Equatable, Identifiable {
    public let category: String
    public let name: String
    public let reason: String
    public var id: String { "\(category):\(name)" }
}

public struct AppTableSchemaSnapshot: Sendable, Equatable {
    public let identity: AppObjectIdentity
    public let engineKind: AppEngineKind
    public let serverVersion: String
    public let snapshotRevision: UInt64
    public let schemaDigest: String
    public let capturedAt: String
    public let comment: String?
    public let columns: [AppColumnSchemaSpec]
    public let indexes: [AppIndexSchemaSpec]
    public let foreignKeys: [AppForeignKeySpec]
    public let checkConstraints: [AppCheckConstraintSpec]
    public let triggers: [AppTriggerSummary]
    public let tableMeta: AppDialectTableMeta
    public let rawDdl: String
    public let uncoveredItems: [AppUncoveredSchemaItem]

    public var primaryKeyColumns: [String] {
        columns.filter(\.isPrimaryKey).map(\.name)
    }

    public func foreignKey(forColumn columnName: String) -> AppForeignKeySpec? {
        foreignKeys.first { $0.columns.contains(columnName) }
    }

    public var tableMetaCompactSummary: String? {
        switch tableMeta {
        case let .mysql(engine, charset, collation, _, _, _):
            let parts = [engine, collation ?? charset].compactMap(\.self).filter { !$0.isEmpty }
            return parts.isEmpty ? nil : parts.joined(separator: " · ")
        case let .postgres(tablespace, _, hasRls, isPartitioned):
            var parts: [String] = []
            if let tablespace, !tablespace.isEmpty { parts.append(tablespace) }
            if isPartitioned { parts.append("分区表") }
            if hasRls { parts.append("RLS") }
            return parts.isEmpty ? nil : parts.joined(separator: " · ")
        case let .generic(storageEngine, summary):
            let parts = [storageEngine, summary].compactMap(\.self).filter { !$0.isEmpty }
            return parts.isEmpty ? nil : parts.joined(separator: " · ")
        }
    }

    public var localCapturedTimeDisplay: String {
        let parser = ISO8601DateFormatter()
        parser.formatOptions = [.withInternetDateTime, .withFractionalSeconds]
        let date = parser.date(from: capturedAt) ?? {
            let fallback = ISO8601DateFormatter()
            fallback.formatOptions = [.withInternetDateTime]
            return fallback.date(from: capturedAt)
        }()
        guard let date else { return capturedAt }
        let formatter = DateFormatter()
        formatter.locale = Locale.current
        formatter.timeZone = TimeZone.current
        formatter.dateFormat = "HH:mm:ss"
        return formatter.string(from: date)
    }
}
