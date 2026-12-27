import Foundation
@preconcurrency import TableRayBridge

/// M2 UniFFI DTO converters for multi-resultset SQL, transactions, and verifications.
extension EngineM2BridgeMapper {
    static func toFfiExecScope(_ scope: AppExecScope) -> FfiExecScope {
        switch scope {
        case let .selection(startByte, endByte):
            .selection(startByte: startByte, endByte: endByte)
        case let .currentStatement(cursorByte):
            .currentStatement(cursorByte: cursorByte)
        case .allStatements:
            .allStatements
        }
    }

    static func fromFfiTxState(_ state: FfiTransactionState) -> AppTransactionState {
        switch state {
        case .autoCommit: .autoCommit
        case .inTransaction: .inTransaction
        case .inTransactionAborted: .inTransactionAborted
        case .unknown: .unknown
        }
    }

    static func fromFfiMultiReport(_ rep: FfiMultiResultExecutionReport) -> AppMultiResultExecutionReport {
        AppMultiResultExecutionReport(
            resultSets: rep.resultSets.map { resultSet in
                AppResultSetSummary(
                    resultSetIndex: resultSet.resultSetIndex,
                    statementIndex: resultSet.statementIndex,
                    statementStartLine: resultSet.statementStartLine,
                    statementStartCol: resultSet.statementStartCol,
                    columns: resultSet.columns.map(fromFfiColumnMeta),
                    rows: resultSet.rows
                        .map { AppTypedRow(values: $0.values.map(EngineBridgeMapper.fromFfiTypedValue)) },
                    rowsAffected: resultSet.rowsAffected,
                    truncated: resultSet.truncated,
                    warnings: resultSet.warnings.map {
                        AppServerWarning(level: $0.level, code: $0.code, message: $0.message)
                    }
                )
            },
            failedStatementIndex: rep.failedStatementIndex,
            failedLine: rep.failedLine,
            failedColumn: rep.failedColumn,
            errorMessage: rep.errorMessage,
            errorNextAction: rep.errorNextAction,
            errorSqlstate: rep.errorSqlstate,
            transactionState: fromFfiTxState(rep.transactionState),
            currentDatabase: rep.currentDatabase,
            currentSearchPath: rep.currentSearchPath,
            durationMs: rep.durationMs,
            disconnectedUnknown: rep.disconnectedUnknown,
            createdVerificationId: rep.createdVerificationId
        )
    }

    static func fromFfiVerification(_ item: FfiVerificationItem) -> AppVerificationItem {
        let scope: AppVerificationScope = switch item.scope {
        case let .object(target):
            .object(target: fromFfiObjectIdentity(target))
        case let .database(connectionId, database):
            .database(connectionId: connectionId, database: database)
        }
        return AppVerificationItem(
            verificationId: item.verificationId,
            sourceRefId: item.sourceRefId,
            scope: scope,
            expectedSummaryJson: item.expectedSummaryJson,
            resolutionNote: item.resolutionNote,
            createdAt: item.createdAt,
            resolvedAt: item.resolvedAt
        )
    }
}
