import Foundation

/// Standard dialect data type presets for the AppKit inline `NSComboBox` inside `结构` grid.
enum SchemaDataTypePresets {
    static func presets(for dialect: AppEngineKind) -> [String] {
        switch dialect {
        case .mysql, .mariadb:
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
        case .postgres, .cockroachdb, .redshift:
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
        case .sqlite, .libsql:
            ["INTEGER", "TEXT", "REAL", "BLOB", "NUMERIC"]
        case .duckdb:
            ["BIGINT", "VARCHAR", "DOUBLE", "DECIMAL(18,4)", "TIMESTAMP", "BOOLEAN", "JSON"]
        case .clickhouse:
            ["UInt64", "Int64", "String", "Float64", "Decimal(18, 4)", "DateTime64(3)", "UUID"]
        case .mssql:
            [
                "NVARCHAR(255)",
                "BIGINT",
                "INT",
                "DECIMAL(18,6)",
                "DATETIME2(6)",
                "DATETIMEOFFSET",
                "UNIQUEIDENTIFIER",
                "BIT",
            ]
        }
    }
}
