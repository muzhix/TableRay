import Foundation

/// Standard dialect data type presets for the AppKit inline `NSComboBox` inside `结构` grid.
enum SchemaDataTypePresets {
    static func presets(for dialect: AppDialect) -> [String] {
        switch dialect {
        case .mysql84:
            [
                "varchar(255)",
                "varchar(64)",
                "bigint unsigned",
                "bigint",
                "int",
                "decimal(20,6)",
                "datetime(6)",
                "timestamp",
                "json",
                "text",
                "mediumtext",
                "tinyint(1)",
            ]
        case .postgres17:
            [
                "varchar(255)",
                "text",
                "bigint",
                "integer",
                "numeric(20,6)",
                "timestamptz",
                "timestamp",
                "jsonb",
                "uuid",
                "boolean",
            ]
        }
    }
}
