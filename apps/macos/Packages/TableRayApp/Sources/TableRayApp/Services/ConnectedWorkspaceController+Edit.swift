import AppKit
import Foundation

/// Active cell editing modal payload.
public struct ActiveCellEditTarget: Identifiable, Sendable, Equatable {
    public let id = UUID()
    public let tabId: String
    public let rowIndex: Int?
    public let insertedRowKey: String?
    public let columnInfo: AppColumnEditInfo
    public let initialValue: AppTypedValue
}

/// Active conflict review modal payload.
public struct ActiveConflictPresentation: Identifiable, Sendable, Equatable {
    public let id = UUID()
    public let tabId: String
    public let tableName: String
    public let conflicts: [AppConflictRecord]
}

/// M3 controlled cell editing, inline draft commit, and paste actions on `ConnectedWorkspaceController`.
public extension ConnectedWorkspaceController {
    func probeTableEditCapability(tabId: String) async {
        guard let metaId = metadataSessionId ?? browseSessionId,
              let item = tabRegistry.tabs.first(where: { $0.id == tabId }),
              case let .table(state) = item
        else { return }

        if let cap = try? await engine.describeTableEditCapability(
            sessionId: metaId,
            target: state.target
        ) {
            tabRegistry.updateTableTab(id: tabId) { $0.editCapability = cap }
        }
    }

    func openCellEditor(tabId: String, rowIndex: Int, columnOrdinal: Int) async {
        guard let item = tabRegistry.tabs.first(where: { $0.id == tabId }),
              case let .table(state) = item,
              let capability = state.editCapability,
              capability.editable,
              let colInfo = capability.columns.first(where: { Int($0.meta.ordinal) == columnOrdinal }),
              let kind = state.editDraft.rowKind(forGridRow: rowIndex, existingRowCount: state.rows.count)
        else { return }

        switch kind {
        case let .inserted(insIdx):
            if colInfo.isGenerated {
                statusMessage = "生成列 \(colInfo.meta.name) 为只读列，由数据库自动计算。"
                return
            }
            let insRow = state.editDraft.insertedRows[insIdx]
            let current = insRow.cells[colInfo.meta.ordinal] ?? .text("")
            activeCellEdit = ActiveCellEditTarget(
                tabId: tabId,
                rowIndex: nil,
                insertedRowKey: insRow.clientRowKey,
                columnInfo: colInfo,
                initialValue: current
            )
        case let .existing(existingIdx):
            await openExistingCellEditor(
                tabId: tabId,
                state: state,
                existingIdx: existingIdx,
                columnOrdinal: columnOrdinal,
                colInfo: colInfo
            )
        }
    }

    private func openExistingCellEditor(
        tabId: String,
        state: TableTabDocumentState,
        existingIdx: Int,
        columnOrdinal: Int,
        colInfo: AppColumnEditInfo
    ) async {
        if case .readOnly = colInfo.editMode {
            statusMessage = "该列为只读列（主键/生成列），不可原位修改。"
            return
        }
        let baseValue: AppTypedValue
        let rawVal = columnOrdinal < state.rows[existingIdx].values.count
            ? state.rows[existingIdx].values[columnOrdinal]
            : .null
        if rawVal.isUnloaded {
            baseValue = await fetchFullCellValue(tabId: tabId, rowIndex: existingIdx, column: colInfo.meta)
                ?? rawVal
            if baseValue.isUnloaded {
                statusMessage = "无法拉取超长单元格完整值，已阻止编辑截断预览。"
                return
            }
        } else {
            baseValue = rawVal
        }
        let current = state.editDraft.effectiveValue(
            rowIndex: existingIdx,
            columnOrdinal: columnOrdinal,
            baseline: baseValue
        )
        activeCellEdit = ActiveCellEditTarget(
            tabId: tabId,
            rowIndex: existingIdx,
            insertedRowKey: nil,
            columnInfo: colInfo,
            initialValue: current
        )
    }

    func commitInlineCellValue(tabId: String, gridRow: Int, columnOrdinal: Int, newValue: AppTypedValue?) {
        guard let item = tabRegistry.tabs.first(where: { $0.id == tabId }),
              case let .table(state) = item,
              let capability = state.editCapability,
              capability.editable,
              let colInfo = capability.columns.first(where: { Int($0.meta.ordinal) == columnOrdinal }),
              let kind = state.editDraft.rowKind(forGridRow: gridRow, existingRowCount: state.rows.count)
        else { return }

        tabRegistry.updateTableTab(id: tabId) { tab in
            switch kind {
            case let .existing(existingIdx):
                guard let value = newValue else { return }
                let cacheKey = "\(existingIdx):\(columnOrdinal)"
                let baseline = tab.loadedFullValues[cacheKey]
                    ?? (columnOrdinal < tab.rows[existingIdx].values.count
                        ? tab.rows[existingIdx].values[columnOrdinal]
                        : .null)
                tab.editDraft.setCellValue(
                    rowIndex: existingIdx,
                    columnOrdinal: columnOrdinal,
                    newValue: value,
                    baseline: baseline
                )
            case let .inserted(insIdx):
                let insKey = tab.editDraft.insertedRows[insIdx].clientRowKey
                if let value = newValue {
                    tab.editDraft.updateInsertedCell(
                        clientRowKey: insKey,
                        columnOrdinal: colInfo.meta.ordinal,
                        value: value
                    )
                } else {
                    tab.editDraft.revertInsertedCell(clientRowKey: insKey, columnInfo: colInfo)
                }
            }
        }
    }

    func revertGridCell(tabId: String, gridRow: Int, columnOrdinal: Int) {
        guard let item = tabRegistry.tabs.first(where: { $0.id == tabId }),
              case let .table(state) = item,
              let capability = state.editCapability,
              let colInfo = capability.columns.first(where: { Int($0.meta.ordinal) == columnOrdinal }),
              let kind = state.editDraft.rowKind(forGridRow: gridRow, existingRowCount: state.rows.count)
        else { return }

        tabRegistry.updateTableTab(id: tabId) { tab in
            switch kind {
            case let .existing(existingIdx):
                tab.editDraft.revertCell(rowIndex: existingIdx, columnOrdinal: columnOrdinal)
            case let .inserted(insIdx):
                let insKey = tab.editDraft.insertedRows[insIdx].clientRowKey
                tab.editDraft.revertInsertedCell(clientRowKey: insKey, columnInfo: colInfo)
            }
        }
    }

    func applyCellDraftEdit(_ target: ActiveCellEditTarget, newValue: AppTypedValue) {
        tabRegistry.updateTableTab(id: target.tabId) { state in
            if let insKey = target.insertedRowKey {
                state.editDraft.updateInsertedCell(
                    clientRowKey: insKey,
                    columnOrdinal: target.columnInfo.meta.ordinal,
                    value: newValue
                )
            } else if let rowIdx = target.rowIndex, rowIdx < state.rows.count {
                let colOrd = Int(target.columnInfo.meta.ordinal)
                let cacheKey = "\(rowIdx):\(colOrd)"
                let baseline = state.loadedFullValues[cacheKey]
                    ?? (colOrd < state.rows[rowIdx].values.count ? state.rows[rowIdx].values[colOrd] : .null)
                state.editDraft.setCellValue(
                    rowIndex: rowIdx,
                    columnOrdinal: colOrd,
                    newValue: newValue,
                    baseline: baseline
                )
            }
        }
        activeCellEdit = nil
    }

    func setCellQuickSentinel(tabId: String, rowIndex: Int, columnOrdinal: Int, value: AppTypedValue) {
        guard let item = tabRegistry.tabs.first(where: { $0.id == tabId }),
              case let .table(state) = item,
              let capability = state.editCapability,
              capability.editable,
              let colInfo = capability.columns.first(where: { Int($0.meta.ordinal) == columnOrdinal }),
              let kind = state.editDraft.rowKind(forGridRow: rowIndex, existingRowCount: state.rows.count)
        else { return }

        switch kind {
        case let .inserted(insIdx):
            applyInsertedQuickSentinel(
                tabId: tabId,
                insKey: state.editDraft.insertedRows[insIdx].clientRowKey,
                colInfo: colInfo,
                value: value
            )
        case let .existing(existingIdx):
            applyExistingQuickSentinel(
                tabId: tabId,
                state: state,
                existingIdx: existingIdx,
                colInfo: colInfo,
                value: value
            )
        }
    }

    private func applyInsertedQuickSentinel(
        tabId: String,
        insKey: String,
        colInfo: AppColumnEditInfo,
        value: AppTypedValue
    ) {
        if colInfo.isGenerated {
            statusMessage = "生成列 \(colInfo.meta.name) 为只读列。"
            return
        }
        if value == .null, !colInfo.meta.nullable {
            statusMessage = "非空列 \(colInfo.meta.name) 不允许设为 NULL。"
            return
        }
        if value == .emptyString, !(colInfo.isPrimaryKey || colInfo.editMode.allowsInlineTextEdit) {
            statusMessage = "列 \(colInfo.meta.name) 不可设为文本空串。"
            return
        }
        tabRegistry.updateTableTab(id: tabId) {
            $0.editDraft.updateInsertedCell(
                clientRowKey: insKey,
                columnOrdinal: colInfo.meta.ordinal,
                value: value
            )
        }
    }

    private func applyExistingQuickSentinel(
        tabId: String,
        state: TableTabDocumentState,
        existingIdx: Int,
        colInfo: AppColumnEditInfo,
        value: AppTypedValue
    ) {
        let columnOrdinal = Int(colInfo.meta.ordinal)
        if value == .dbDefault {
            statusMessage = "DEFAULT 仅可用于新增行，不能用于已有行更新。"
            return
        }
        if value == .null, !colInfo.meta.nullable || !colInfo.editMode.allowsSettingNull {
            statusMessage = "列 \(colInfo.meta.name) 不允许设为 NULL。"
            return
        }
        if value == .emptyString, !colInfo.editMode.allowsInlineTextEdit {
            statusMessage = "列 \(colInfo.meta.name) 不可原位设为文本空串。"
            return
        }
        let cacheKey = "\(existingIdx):\(columnOrdinal)"
        let baseline = state.loadedFullValues[cacheKey]
            ?? (columnOrdinal < state.rows[existingIdx].values.count
                ? state.rows[existingIdx].values[columnOrdinal]
                : .null)
        tabRegistry.updateTableTab(id: tabId) {
            $0.editDraft.setCellValue(
                rowIndex: existingIdx,
                columnOrdinal: columnOrdinal,
                newValue: value,
                baseline: baseline
            )
        }
    }

    func handlePasteIntoTable(tabId: String, tsvText: String) {
        guard let item = tabRegistry.tabs.first(where: { $0.id == tabId }),
              case let .table(state) = item,
              let capability = state.editCapability,
              capability.editable,
              let anchorRow = state.selectedRowIndex
        else { return }

        let visibleColumns = state.columns.filter { !state.hiddenColumns.contains($0.name) }
        let anchorVisCol = visibleColumns.firstIndex { Int($0.ordinal) == state.selectedColumnIndex } ?? 0
        let totalRows = state.rows.count + state.editDraft.insertedRows.count
        let analysis = TablePasteAnalyzer.analyze(
            tsvText: tsvText,
            context: PasteGridContext(
                anchorRow: anchorRow,
                anchorVisibleCol: anchorVisCol,
                visibleColumns: visibleColumns,
                rowCount: totalRows,
                existingRowCount: state.rows.count,
                editCapability: capability
            )
        )
        if analysis.requiresPreviewConfirmation {
            pendingPastePreview = (tabId, analysis)
        } else {
            applyPasteAnalysis(tabId: tabId, analysis: analysis)
        }
    }

    func applyPasteAnalysis(tabId: String, analysis: PastePreviewAnalysis) {
        tabRegistry.updateTableTab(id: tabId) { state in
            for planned in analysis.plannedCells {
                if planned.rowIndex < state.rows.count {
                    let cacheKey = "\(planned.rowIndex):\(planned.columnOrdinal)"
                    let baseline = state.loadedFullValues[cacheKey]
                        ?? (planned.columnOrdinal < state.rows[planned.rowIndex].values.count
                            ? state.rows[planned.rowIndex].values[planned.columnOrdinal]
                            : .null)
                    state.editDraft.setCellValue(
                        rowIndex: planned.rowIndex,
                        columnOrdinal: planned.columnOrdinal,
                        newValue: planned.value,
                        baseline: baseline
                    )
                } else {
                    let insIdx = planned.rowIndex - state.rows.count
                    guard insIdx >= 0, insIdx < state.editDraft.insertedRows.count else { continue }
                    let insKey = state.editDraft.insertedRows[insIdx].clientRowKey
                    state.editDraft.updateInsertedCell(
                        clientRowKey: insKey,
                        columnOrdinal: UInt32(planned.columnOrdinal),
                        value: planned.value
                    )
                }
            }
        }
        pendingPastePreview = nil
    }
}
