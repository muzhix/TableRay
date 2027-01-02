import Foundation
import TableRayBridge

/// Dedicated UniFFI mappers for Export (`T06` & `ADR-0013`) and Grid `Copy As`.
enum EngineExportBridgeMapper {
    static func toFfiExportFormat(_ fmt: AppExportFormat) -> FfiExportFormat {
        switch fmt {
        case let .csv(mode, nullSentinel, includeHeader, delimiter, quoteChar, lineEnding, encoding, binaryEncoding):
            let ffiMode: FfiCsvExportMode = mode == .rfc4180Lossless ? .rfc4180Lossless : .spreadsheetSafe
            let ffiNull: FfiCsvNullSentinel = switch nullSentinel {
            case .emptyUnquoted: .emptyUnquoted
            case let .custom(token): .custom(token: token)
            }
            return .csv(
                mode: ffiMode,
                nullSentinel: ffiNull,
                includeHeader: includeHeader,
                delimiter: delimiter,
                quoteChar: quoteChar,
                lineEnding: lineEnding == .crlf ? .crlf : .lf,
                encoding: encoding == .utf8 ? .utf8 : .utf8Bom,
                binaryEncoding: binaryEncoding == .hexPrefixed ? .hexPrefixed : .base64
            )
        case let .json(style, prettyPrint, preserveBig, binaryEncoding):
            let ffiStyle: FfiJsonExportStyle = style == .jsonArray ? .jsonArray : .ndjson
            return .json(
                style: ffiStyle,
                prettyPrint: prettyPrint,
                preserveBigNumbersAsString: preserveBig,
                binaryEncoding: binaryEncoding == .hexPrefixed ? .hexPrefixed : .base64
            )
        case let .sqlScript(options):
            return .sqlScript(options: toFfiSqlExportOptions(options))
        }
    }

    static func toFfiSqlExportOptions(_ opts: AppSqlExportOptions) -> FfiSqlExportOptions {
        let content: FfiSqlDumpContent = switch opts.content {
        case .structureOnly: .structureOnly
        case .dataOnly: .dataOnly
        case .structureAndData: .structureAndData
        }
        let insertStyle: FfiSqlInsertStyle = switch opts.insertStyle {
        case .singleRow: .singleRow
        case let .extended(maxRows, maxBytes):
            .extended(maxRowsPerStmt: maxRows, maxBytesPerStmt: maxBytes)
        case let .insertIgnore(maxRows, maxBytes):
            .insertIgnore(maxRowsPerStmt: maxRows, maxBytesPerStmt: maxBytes)
        }
        return FfiSqlExportOptions(
            engineKind: EngineBridgeMapper.toFfiEngineKind(opts.engineKind),
            content: content,
            insertStyle: insertStyle,
            includeColumnNames: opts.includeColumnNames,
            includeDropTable: opts.includeDropTable,
            dropCascade: opts.dropCascade,
            wrapInTransaction: opts.wrapInTransaction,
            disableForeignKeyChecks: opts.disableForeignKeyChecks,
            syncAutoIncrementOrSequence: opts.syncAutoIncrementOrSequence,
            includeIndexesAndConstraints: opts.includeIndexesAndConstraints,
            overrideTargetTableName: opts.overrideTargetTableName,
            lineEnding: opts.lineEnding == .crlf ? .crlf : .lf
        )
    }

    static func toFfiExportSpec(_ spec: AppExportSpec) -> FfiExportSpec {
        FfiExportSpec(
            scope: toFfiExportScope(spec.scope),
            format: toFfiExportFormat(spec.format),
            targetLabel: spec.targetLabel
        )
    }

    static func toFfiCopyAsRequest(_ req: AppCopyAsRequest) -> FfiCopyAsRequest {
        let ffiFmt: FfiCopyAsFormat = switch req.format {
        case let .tsv(includeHeader, headerOnly):
            .tsv(includeHeader: includeHeader, headerOnly: headerOnly)
        case let .csv(includeHeader, mode):
            .csv(
                includeHeader: includeHeader,
                mode: mode == .rfc4180Lossless ? .rfc4180Lossless : .spreadsheetSafe
            )
        case let .json(pretty, preserveBig):
            .json(pretty: pretty, preserveBigNumbersAsString: preserveBig)
        case let .sqlInsert(includeColumnNames, extended):
            .sqlInsert(includeColumnNames: includeColumnNames, extended: extended)
        case .sqlUpdate:
            .sqlUpdate
        case .markdownTable:
            .markdownTable
        }
        return FfiCopyAsRequest(
            engineKind: EngineBridgeMapper.toFfiEngineKind(req.engineKind),
            target: req.target.map(EngineM2BridgeMapper.toFfiObjectIdentity),
            columns: req.columns.map(toFfiColumnMeta),
            rows: req.rows.map(toFfiRow),
            primaryKeyColumns: req.primaryKeyColumns,
            format: ffiFmt
        )
    }

    private static func toFfiExportScope(_ scope: AppExportScope) -> FfiExportScope {
        switch scope {
        case let .selection(connId, rev, sourceIdentity, columns, rows, locators, selectedColumns):
            .selection(
                connectionId: connId,
                configRevision: rev,
                sourceIdentity: sourceIdentity.map(EngineM2BridgeMapper.toFfiObjectIdentity),
                columns: columns.map(toFfiColumnMeta),
                rows: rows.map(toFfiRow),
                unloadedLocators: locators.map(toFfiLocator),
                selectedColumns: selectedColumns
            )
        case let .loadedBuffer(sourceIdentity, columns, rows, isTruncated, selectedColumns):
            .loadedBuffer(
                sourceIdentity: sourceIdentity.map(EngineM2BridgeMapper.toFfiObjectIdentity),
                columns: columns.map(toFfiColumnMeta),
                rows: rows.map(toFfiRow),
                isTruncated: isTruncated,
                selectedColumns: selectedColumns
            )
        case let .fullTableBrowse(connId, rev, browseSpec, selectedColumns, consistentSnapshot):
            .fullTableBrowse(
                connectionId: connId,
                configRevision: rev,
                browseSpec: EngineM2BridgeMapper.toFfiBrowseSpec(browseSpec),
                selectedColumns: selectedColumns,
                consistentSnapshot: consistentSnapshot
            )
        case let .fullConfirmedQuery(connId, rev, database, schema, sql, selectedColumns):
            .fullConfirmedQuery(
                connectionId: connId,
                configRevision: rev,
                database: database,
                schema: schema,
                confirmedSql: sql,
                selectedColumns: selectedColumns
            )
        case let .multiTable(connId, rev, tables, consistentSnapshot, continueOnTableError):
            toFfiMultiTableScope(
                connectionId: connId,
                configRevision: rev,
                tables: tables,
                consistentSnapshot: consistentSnapshot,
                continueOnTableError: continueOnTableError
            )
        }
    }

    private static func toFfiMultiTableScope(
        connectionId: String,
        configRevision: UInt64,
        tables: [AppTableExportItem],
        consistentSnapshot: Bool,
        continueOnTableError: Bool
    ) -> FfiExportScope {
        .multiTable(
            connectionId: connectionId,
            configRevision: configRevision,
            tables: tables.map {
                FfiTableExportItem(
                    target: EngineM2BridgeMapper.toFfiObjectIdentity($0.target),
                    selectedColumns: $0.selectedColumns,
                    browseSpec: $0.browseSpec.map(EngineM2BridgeMapper.toFfiBrowseSpec)
                )
            },
            consistentSnapshot: consistentSnapshot,
            continueOnTableError: continueOnTableError
        )
    }

    private static func toFfiLocator(_ loc: AppUnloadedCellLocator) -> FfiUnloadedCellLocator {
        FfiUnloadedCellLocator(
            rowIndex: loc.rowIndex,
            columnOrdinal: loc.columnOrdinal,
            columnName: loc.columnName,
            rowIdentity: EngineBridgeMapper.toFfiRowIdentity(loc.rowIdentity)
        )
    }

    private static func toFfiColumnMeta(_ col: AppColumnMeta) -> FfiColumnMeta {
        FfiColumnMeta(
            ordinal: col.ordinal,
            name: col.name,
            dialectType: col.dialectType,
            nullable: col.nullable
        )
    }

    private static func toFfiRow(_ row: AppTypedRow) -> FfiTypedRow {
        FfiTypedRow(values: row.values.map(EngineBridgeMapper.toFfiTypedValue))
    }
}
