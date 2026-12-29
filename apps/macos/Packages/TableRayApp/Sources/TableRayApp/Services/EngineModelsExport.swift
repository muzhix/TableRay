import Foundation

// MARK: - M3 Export Specification & Outcome Models

public enum AppExportFormat: Sendable, Equatable {
    case csv(mode: AppCsvExportMode, nullSentinel: AppCsvNullSentinel, includeHeader: Bool, delimiter: UInt8)
    case json(style: AppJsonExportStyle, preserveBigNumbersAsString: Bool)
}

public struct AppUnloadedCellLocator: Sendable, Equatable {
    public let rowIndex: UInt32
    public let columnOrdinal: UInt32
    public let columnName: String
    public let rowIdentity: AppRowIdentity
}

public enum AppExportScope: Sendable, Equatable {
    case selection(columns: [AppColumnMeta], rows: [AppTypedRow], unloadedLocators: [AppUnloadedCellLocator])
    case loadedBuffer(columns: [AppColumnMeta], rows: [AppTypedRow], isTruncated: Bool)
    case fullTableBrowse(connectionId: String, configRevision: UInt64, browseSpec: AppBrowseSpec)
    case fullConfirmedQuery(
        connectionId: String,
        configRevision: UInt64,
        database: String,
        schema: String?,
        confirmedSql: String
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
}
