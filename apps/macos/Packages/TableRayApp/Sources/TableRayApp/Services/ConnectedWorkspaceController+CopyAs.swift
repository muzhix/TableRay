import AppKit
import Foundation

/// Grid `Copy As` clipboard serialization actions backed by the Rust engine (`ADR-0013`).
public extension ConnectedWorkspaceController {
    func copyTableRowsAs(tabId: String, rowIndices: [Int], format: AppCopyAsFormat) async {
        guard let item = tabRegistry.tabs.first(where: { $0.id == tabId }),
              case let .table(state) = item
        else { return }
        let validIndices = rowIndices.filter { $0 >= 0 && $0 < state.rows.count }
        guard !validIndices.isEmpty else { return }

        var hydratedRows: [AppTypedRow] = []
        hydratedRows.reserveCapacity(validIndices.count)
        for rowIdx in validIndices {
            var values = state.rows[rowIdx].values
            for col in state.columns {
                let ord = Int(col.ordinal)
                guard ord < values.count else { continue }
                if case .unloaded = values[ord] {
                    guard let full = await fetchFullCellValue(tabId: tabId, rowIndex: rowIdx, column: col) else {
                        statusMessage = "回读超长字段 `\(col.name)` 失败，已取消复制以避免写入截断预览。"
                        return
                    }
                    values[ord] = full
                }
            }
            hydratedRows.append(AppTypedRow(values: values))
        }

        let req = AppCopyAsRequest(
            engineKind: profile.engineKind,
            target: state.target,
            columns: state.columns,
            rows: hydratedRows,
            primaryKeyColumns: state.pkColumns,
            format: format
        )
        performCopyAs(request: req, rowCount: hydratedRows.count)
    }

    func copySqlResultRowsAs(tabId: String, rowIndices: [Int], format: AppCopyAsFormat) {
        guard let item = tabRegistry.tabs.first(where: { $0.id == tabId }),
              case let .sql(state) = item
        else { return }
        let activeSet = state.lastReport?.resultSets.first { $0.resultSetIndex == state.activeResultSetIndex }
            ?? state.lastReport?.resultSets.first
        guard let activeSet else { return }
        let validRows = rowIndices
            .filter { $0 >= 0 && $0 < activeSet.rows.count }
            .map { activeSet.rows[$0] }
        guard !validRows.isEmpty else { return }

        let req = AppCopyAsRequest(
            engineKind: profile.engineKind,
            target: nil,
            columns: activeSet.columns,
            rows: validRows,
            primaryKeyColumns: [],
            format: format
        )
        performCopyAs(request: req, rowCount: validRows.count)
    }

    private func performCopyAs(request: AppCopyAsRequest, rowCount: Int) {
        do {
            let text = try engine.formatRowsCopyAs(request: request)
            NSPasteboard.general.clearContents()
            NSPasteboard.general.setString(text, forType: .string)
            statusMessage = "已复制 \(rowCount) 行（\(copyFormatLabel(request.format))，\(text.count) 字符）"
        } catch {
            statusMessage = "复制失败：\(error.localizedDescription)"
        }
    }

    private func copyFormatLabel(_ format: AppCopyAsFormat) -> String {
        switch format {
        case .tsv(_, true): "TSV 列名"
        case .tsv: "TSV"
        case .csv: "CSV"
        case .json: "JSON"
        case .sqlInsert: "SQL INSERT"
        case .sqlUpdate: "SQL UPDATE"
        case .markdownTable: "Markdown"
        }
    }
}
