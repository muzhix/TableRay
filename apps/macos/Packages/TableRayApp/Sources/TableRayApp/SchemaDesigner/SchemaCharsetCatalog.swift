import Foundation

/// Dialect-accurate catalog for MySQL 8.4 character sets / linked collations, storage engines,
/// row formats, PostgreSQL 17 collations, string-column detection, and `AppDraftAlterTable` diffing
/// (`docs/structure-grid-and-table-properties-design.md §5.2, §5.4`).
public enum SchemaCharsetCatalog {
    public static let mysqlEngines: [String] = [
        "InnoDB",
        "MyISAM",
        "MEMORY",
        "ARCHIVE",
        "CSV",
    ]

    public static let mysqlRowFormats: [String] = [
        "DYNAMIC",
        "COMPACT",
        "COMPRESSED",
        "REDUNDANT",
    ]

    public static let mysqlCharsets: [String] = [
        "utf8mb4",
        "utf8mb3",
        "ascii",
        "latin1",
        "gbk",
        "gb18030",
        "binary",
    ]

    public static let postgresCollations: [String] = [
        "C",
        "POSIX",
        "ucs_basic",
        "en_US.utf8",
        "C.UTF-8",
    ]

    public static func mysqlCollations(forCharset charset: String, including current: String? = nil) -> [String] {
        var list: [String] = switch charset.lowercased() {
        case "utf8mb4":
            [
                "utf8mb4_0900_ai_ci",
                "utf8mb4_0900_as_cs",
                "utf8mb4_unicode_ci",
                "utf8mb4_general_ci",
                "utf8mb4_bin",
            ]
        case "utf8mb3", "utf8":
            [
                "utf8mb3_general_ci",
                "utf8mb3_unicode_ci",
                "utf8mb3_bin",
            ]
        case "ascii":
            [
                "ascii_general_ci",
                "ascii_bin",
            ]
        case "latin1":
            [
                "latin1_swedish_ci",
                "latin1_general_ci",
                "latin1_bin",
            ]
        case "gbk":
            [
                "gbk_chinese_ci",
                "gbk_bin",
            ]
        case "gb18030":
            [
                "gb18030_chinese_ci",
                "gb18030_bin",
            ]
        case "binary":
            ["binary"]
        default:
            []
        }
        if let current, !current.isEmpty, !list.contains(current) {
            list.insert(current, at: 0)
        }
        return list
    }

    public static func mysqlDefaultCollation(forCharset charset: String) -> String {
        mysqlCollations(forCharset: charset).first ?? "\(charset)_general_ci"
    }

    public static func mergedOptions(_ base: [String], including current: String?) -> [String] {
        guard let current, !current.isEmpty,
              !base.contains(where: { $0.caseInsensitiveCompare(current) == .orderedSame })
        else { return base }
        return [current] + base
    }

    /// Returns true only for string/character column types that legally support `CHARACTER SET` / `COLLATE`.
    public static func supportsCharsetOrCollation(dataType: String, dialect: AppEngineKind) -> Bool {
        let normalized = dataType
            .trimmingCharacters(in: .whitespacesAndNewlines)
            .lowercased()
            .split(separator: "(")
            .first
            .map(String.init)?
            .trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
        switch dialect {
        case .mysql, .mariadb:
            let base = normalized.split(separator: " ").first.map(String.init) ?? ""
            return ["char", "varchar", "tinytext", "text", "mediumtext", "longtext", "enum", "set"].contains(base)
        case .postgres, .cockroachdb, .redshift:
            return ["text", "varchar", "character varying", "character", "char", "bpchar", "citext"]
                .contains(normalized)
        case .sqlite, .duckdb, .libsql, .clickhouse, .mssql:
            return ["text", "varchar", "nvarchar", "char", "nchar"].contains(normalized)
        }
    }

    public static func tableDefaultCharset(from meta: AppDialectTableMeta) -> String? {
        if case let .mysql(_, charset, _, _, _, _) = meta {
            return charset
        }
        return nil
    }

    public static func tableDefaultCollation(from meta: AppDialectTableMeta) -> String? {
        if case let .mysql(_, _, collation, _, _, _) = meta {
            return collation
        }
        return nil
    }

    /// Returns true when a column's charset/collation matches the table default (or is unset),
    /// allowing the UI to display "继承表默认" rather than noisy duplicated table defaults.
    public static func isColumnCharsetInherited(
        colCharset: String?,
        colCollation: String?,
        tableMeta: AppDialectTableMeta
    ) -> Bool {
        let trimmedCs = colCharset?.trimmingCharacters(in: .whitespacesAndNewlines)
        let trimmedCo = colCollation?.trimmingCharacters(in: .whitespacesAndNewlines)
        let hasCs = !(trimmedCs?.isEmpty ?? true)
        let hasCo = !(trimmedCo?.isEmpty ?? true)
        if !hasCs, !hasCo { return true }
        guard case let .mysql(_, tblCs, tblCo, _, _, _) = tableMeta else { return false }
        return trimmedCs == tblCs && trimmedCo == tblCo
    }
}

/// Input values gathered from `TablePropertiesEditSheet` for deterministic diffing.
public struct TablePropertiesFormInput: Sendable, Equatable {
    public var newName: String
    public var comment: String
    public var engine: String
    public var charset: String
    public var collation: String
    public var convertExistingColumns: Bool
    public var rowFormat: String
    public var autoIncrementText: String

    public init(
        newName: String,
        comment: String,
        engine: String = "",
        charset: String = "",
        collation: String = "",
        convertExistingColumns: Bool = false,
        rowFormat: String = "",
        autoIncrementText: String = ""
    ) {
        self.newName = newName
        self.comment = comment
        self.engine = engine
        self.charset = charset
        self.collation = collation
        self.convertExistingColumns = convertExistingColumns
        self.rowFormat = rowFormat
        self.autoIncrementText = autoIncrementText
    }
}

public extension SchemaCharsetCatalog {
    /// Computes a minimal `AppDraftAlterTable` diff against the current `AppTableSchemaSnapshot`.
    /// Returns `nil` when no table-level property has changed.
    static func buildTableAlterDraft(
        snapshot: AppTableSchemaSnapshot,
        input: TablePropertiesFormInput
    ) -> AppDraftAlterTable? {
        var draft = AppDraftAlterTable()
        let trimmedName = input.newName.trimmingCharacters(in: .whitespacesAndNewlines)
        if !trimmedName.isEmpty, trimmedName != snapshot.identity.objectName {
            draft.newName = trimmedName
        }

        let origComment = snapshot.comment ?? ""
        if input.comment != origComment {
            draft.commentChanged = true
            draft.comment = input.comment.isEmpty ? nil : input.comment
        }

        applyMysqlTableMetaDiff(into: &draft, tableMeta: snapshot.tableMeta, input: input)
        return draft.isEmpty ? nil : draft
    }

    private static func applyMysqlTableMetaDiff(
        into draft: inout AppDraftAlterTable,
        tableMeta: AppDialectTableMeta,
        input: TablePropertiesFormInput
    ) {
        guard case let .mysql(origEngine, origCharset, origCollation, origRowFormat, origAutoInc, _) = tableMeta else {
            return
        }
        let trimmedEngine = input.engine.trimmingCharacters(in: .whitespacesAndNewlines)
        if !trimmedEngine.isEmpty, trimmedEngine.caseInsensitiveCompare(origEngine ?? "") != .orderedSame {
            draft.engine = trimmedEngine
        }

        let trimmedCs = input.charset.trimmingCharacters(in: .whitespacesAndNewlines)
        let trimmedCo = input.collation.trimmingCharacters(in: .whitespacesAndNewlines)
        let charsetChanged = !trimmedCs.isEmpty && trimmedCs != (origCharset ?? "")
        let collationChanged = !trimmedCo.isEmpty && trimmedCo != (origCollation ?? "")
        if charsetChanged || collationChanged || input.convertExistingColumns {
            draft.charset = trimmedCs.isEmpty ? origCharset : trimmedCs
            draft.collation = trimmedCo.isEmpty ? nil : trimmedCo
            draft.convertExistingColumns = input.convertExistingColumns
        }

        let trimmedRf = input.rowFormat.trimmingCharacters(in: .whitespacesAndNewlines)
        if !trimmedRf.isEmpty, trimmedRf.caseInsensitiveCompare(origRowFormat ?? "") != .orderedSame {
            draft.rowFormat = trimmedRf.uppercased()
        }

        let trimmedAutoInc = input.autoIncrementText.trimmingCharacters(in: .whitespacesAndNewlines)
        if let parsed = UInt64(trimmedAutoInc), parsed != origAutoInc {
            draft.autoIncrement = parsed
        }
    }
}
