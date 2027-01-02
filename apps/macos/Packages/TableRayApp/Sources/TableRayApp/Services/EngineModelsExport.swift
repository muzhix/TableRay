import Foundation

// MARK: - Export & Copy-As Specification Models (`blueprint.md §8`, `ADR-0013`)

public enum AppCsvExportMode: String, Sendable, Equatable, CaseIterable {
    case rfc4180Lossless
    case spreadsheetSafe
}

public enum AppCsvNullSentinel: Sendable, Equatable {
    case emptyUnquoted
    case custom(String)
}

public enum AppJsonExportStyle: String, Sendable, Equatable, CaseIterable {
    case jsonArray
    case ndjson
}

public enum AppTextFileEncoding: String, CaseIterable, Identifiable, Sendable, Equatable {
    case utf8
    case utf8Bom

    public var id: String { rawValue }

    public var displayTitle: String {
        switch self {
        case .utf8: "UTF-8"
        case .utf8Bom: "UTF-8 with BOM（兼容 Excel 中文）"
        }
    }
}

public enum AppLineEnding: String, CaseIterable, Identifiable, Sendable, Equatable {
    case crlf
    case unixLf

    public var id: String { rawValue }

    public var displayTitle: String {
        switch self {
        case .crlf: "CRLF (\\r\\n · RFC 4180)"
        case .unixLf: "LF (\\n · Unix / macOS)"
        }
    }
}

public enum AppBinaryEncoding: String, CaseIterable, Identifiable, Sendable, Equatable {
    case hexPrefixed
    case base64

    public var id: String { rawValue }

    public var displayTitle: String {
        switch self {
        case .hexPrefixed: "十六进制 (0x...)"
        case .base64: "Base64"
        }
    }
}

public enum AppSqlDumpContent: String, CaseIterable, Identifiable, Sendable, Equatable {
    case structureOnly
    case dataOnly
    case structureAndData

    public var id: String { rawValue }

    public var displayTitle: String {
        switch self {
        case .structureOnly: "仅结构 (DDL)"
        case .dataOnly: "仅数据 (INSERT)"
        case .structureAndData: "结构与数据 (DDL + INSERT)"
        }
    }
}

public enum AppSqlInsertStyle: Sendable, Equatable {
    case singleRow
    case extended(maxRowsPerStmt: UInt32, maxBytesPerStmt: UInt32)
    case insertIgnore(maxRowsPerStmt: UInt32, maxBytesPerStmt: UInt32)
}

public struct AppSqlExportOptions: Sendable, Equatable {
    public var engineKind: AppEngineKind
    public var content: AppSqlDumpContent
    public var insertStyle: AppSqlInsertStyle
    public var includeColumnNames: Bool
    public var includeDropTable: Bool
    public var dropCascade: Bool
    public var wrapInTransaction: Bool
    public var disableForeignKeyChecks: Bool
    public var syncAutoIncrementOrSequence: Bool
    public var includeIndexesAndConstraints: Bool
    public var overrideTargetTableName: String?
    public var lineEnding: AppLineEnding

    public init(
        engineKind: AppEngineKind,
        content: AppSqlDumpContent = .structureAndData,
        insertStyle: AppSqlInsertStyle = .extended(maxRowsPerStmt: 500, maxBytesPerStmt: 1_048_576),
        includeColumnNames: Bool = true,
        includeDropTable: Bool = false,
        dropCascade: Bool = false,
        wrapInTransaction: Bool = true,
        disableForeignKeyChecks: Bool? = nil,
        syncAutoIncrementOrSequence: Bool = true,
        includeIndexesAndConstraints: Bool = true,
        overrideTargetTableName: String? = nil,
        lineEnding: AppLineEnding = .unixLf
    ) {
        self.engineKind = engineKind
        self.content = content
        self.insertStyle = insertStyle
        self.includeColumnNames = includeColumnNames
        self.includeDropTable = includeDropTable
        self.dropCascade = dropCascade
        self.wrapInTransaction = wrapInTransaction
        self.disableForeignKeyChecks = disableForeignKeyChecks ?? engineKind.defaultDisableForeignKeyChecks
        self.syncAutoIncrementOrSequence = syncAutoIncrementOrSequence
        self.includeIndexesAndConstraints = includeIndexesAndConstraints
        self.overrideTargetTableName = overrideTargetTableName
        self.lineEnding = lineEnding
    }
}

public enum AppExportFormat: Sendable, Equatable {
    case csv(
        mode: AppCsvExportMode,
        nullSentinel: AppCsvNullSentinel,
        includeHeader: Bool,
        delimiter: UInt8,
        quoteChar: UInt8 = UInt8(ascii: "\""),
        lineEnding: AppLineEnding = .crlf,
        encoding: AppTextFileEncoding = .utf8,
        binaryEncoding: AppBinaryEncoding = .hexPrefixed
    )
    case json(
        style: AppJsonExportStyle,
        prettyPrint: Bool = false,
        preserveBigNumbersAsString: Bool,
        binaryEncoding: AppBinaryEncoding = .hexPrefixed
    )
    case sqlScript(options: AppSqlExportOptions)
}

public struct AppUnloadedCellLocator: Sendable, Equatable {
    public let rowIndex: UInt32
    public let columnOrdinal: UInt32
    public let columnName: String
    public let rowIdentity: AppRowIdentity

    public init(
        rowIndex: UInt32,
        columnOrdinal: UInt32,
        columnName: String,
        rowIdentity: AppRowIdentity
    ) {
        self.rowIndex = rowIndex
        self.columnOrdinal = columnOrdinal
        self.columnName = columnName
        self.rowIdentity = rowIdentity
    }
}

public struct AppTableExportItem: Sendable, Equatable, Identifiable {
    public let target: AppObjectIdentity
    public let selectedColumns: [String]?
    public let browseSpec: AppBrowseSpec?

    public var id: String {
        target.schema.map { "\(target.database).\($0).\(target.objectName)" }
            ?? "\(target.database).\(target.objectName)"
    }

    public init(
        target: AppObjectIdentity,
        selectedColumns: [String]? = nil,
        browseSpec: AppBrowseSpec? = nil
    ) {
        self.target = target
        self.selectedColumns = selectedColumns
        self.browseSpec = browseSpec
    }
}

public enum AppExportScope: Sendable, Equatable {
    case selection(
        connectionId: String? = nil,
        configRevision: UInt64? = nil,
        sourceIdentity: AppObjectIdentity? = nil,
        columns: [AppColumnMeta],
        rows: [AppTypedRow],
        unloadedLocators: [AppUnloadedCellLocator],
        selectedColumns: [String]? = nil
    )
    case loadedBuffer(
        sourceIdentity: AppObjectIdentity? = nil,
        columns: [AppColumnMeta],
        rows: [AppTypedRow],
        isTruncated: Bool,
        selectedColumns: [String]? = nil
    )
    case fullTableBrowse(
        connectionId: String,
        configRevision: UInt64,
        browseSpec: AppBrowseSpec,
        selectedColumns: [String]? = nil,
        consistentSnapshot: Bool = false
    )
    case fullConfirmedQuery(
        connectionId: String,
        configRevision: UInt64,
        database: String,
        schema: String?,
        confirmedSql: String,
        selectedColumns: [String]? = nil
    )
    case multiTable(
        connectionId: String,
        configRevision: UInt64,
        tables: [AppTableExportItem],
        consistentSnapshot: Bool = true,
        continueOnTableError: Bool = false
    )
}

public struct AppExportSpec: Sendable, Equatable {
    public let scope: AppExportScope
    public let format: AppExportFormat
    public let targetLabel: String

    public init(scope: AppExportScope, format: AppExportFormat, targetLabel: String) {
        self.scope = scope
        self.format = format
        self.targetLabel = targetLabel
    }
}

public struct AppExportPreviewSample: Sendable, Equatable {
    public let previewText: String
    public let warnings: [String]
}

public struct AppExportOutcome: Sendable, Equatable {
    public let taskId: String
    public let rowsWritten: UInt64
    public let bytesWritten: UInt64
    public let outputPath: String
    public let cancelled: Bool
    public let uncoveredSummary: [String]
}

public enum AppCopyAsFormat: Sendable, Equatable {
    case tsv(includeHeader: Bool, headerOnly: Bool)
    case csv(includeHeader: Bool, mode: AppCsvExportMode)
    case json(pretty: Bool, preserveBigNumbersAsString: Bool)
    case sqlInsert(includeColumnNames: Bool, extended: Bool)
    case sqlUpdate
    case markdownTable
}

public struct AppCopyAsRequest: Sendable, Equatable {
    public let engineKind: AppEngineKind
    public let target: AppObjectIdentity?
    public let columns: [AppColumnMeta]
    public let rows: [AppTypedRow]
    public let primaryKeyColumns: [String]
    public let format: AppCopyAsFormat

    public init(
        engineKind: AppEngineKind,
        target: AppObjectIdentity?,
        columns: [AppColumnMeta],
        rows: [AppTypedRow],
        primaryKeyColumns: [String],
        format: AppCopyAsFormat
    ) {
        self.engineKind = engineKind
        self.target = target
        self.columns = columns
        self.rows = rows
        self.primaryKeyColumns = primaryKeyColumns
        self.format = format
    }
}
