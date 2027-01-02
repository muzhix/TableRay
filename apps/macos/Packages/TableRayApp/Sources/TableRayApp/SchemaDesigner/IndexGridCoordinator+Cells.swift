import AppKit

/// Cell presentation helpers for `IndexGridCoordinator`.
extension IndexGridCoordinator {
    func configureIndexCell(
        cell: TableRayGridCellView,
        column: IndexGridColumnId,
        rowIndex: Int,
        model: IndexGridRowModel
    ) {
        switch model {
        case let .existing(idx):
            configureExistingCell(cell: cell, column: column, rowIndex: rowIndex, idx: idx)
        case let .added(addIdx):
            configureAddedCell(cell: cell, column: column, rowIndex: rowIndex, addIdx: addIdx)
        }
    }

    private func configureExistingCell(
        cell: TableRayGridCellView,
        column: IndexGridColumnId,
        rowIndex: Int,
        idx: AppIndexSchemaSpec
    ) {
        let isDropped = parent.draft.dropIndexes.contains(idx.name)
        cell.setTopInsertSeparatorVisible(false)
        cell.setPickerChevronVisible(false)
        cell.applyDraftBadge(isDropped ? .deleted : nil, showLeftAccent: false)

        if column == .rowNumber || column == .name || column == .columns {
            renderExistingPrimaryColumns(cell: cell, column: column, rowIndex: rowIndex, idx: idx, isDropped: isDropped)
        } else {
            renderExistingMetaColumns(cell: cell, column: column, idx: idx, isDropped: isDropped)
        }
    }

    private func renderExistingPrimaryColumns(
        cell: TableRayGridCellView,
        column: IndexGridColumnId,
        rowIndex: Int,
        idx: AppIndexSchemaSpec,
        isDropped: Bool
    ) {
        switch column {
        case .rowNumber:
            let prefix = isDropped ? "− " : ""
            cell.setDisplayText(
                "\(prefix)\(rowIndex + 1)",
                font: SemanticTokens.gridRowNumberNSFont,
                color: isDropped ? .systemRed : .tertiaryLabelColor,
                alignment: .right
            )
        case .name:
            let weight: NSFont.Weight = idx.kind == .primary ? .semibold : .regular
            cell.setDisplayText(
                idx.name,
                font: NSFont.monospacedSystemFont(ofSize: parent.gridFontSize, weight: weight),
                color: .labelColor,
                alignment: .left,
                strikethrough: isDropped
            )
        case .columns:
            cell.setDisplayText(
                formattedExistingKeyParts(idx),
                font: SemanticTokens.gridCellNSFont(size: parent.gridFontSize),
                color: .labelColor,
                alignment: .left,
                strikethrough: isDropped
            )
        default:
            break
        }
    }

    private func renderExistingMetaColumns(
        cell: TableRayGridCellView,
        column: IndexGridColumnId,
        idx: AppIndexSchemaSpec,
        isDropped: Bool
    ) {
        let monoFont = SemanticTokens.gridCellNSFont(size: parent.gridFontSize)
        switch column {
        case .kind:
            cell.setDisplayText(
                idx.kind.rawValue,
                font: NSFont.monospacedSystemFont(ofSize: 11.5, weight: .semibold),
                color: kindColor(idx.kind),
                alignment: .center,
                strikethrough: isDropped
            )
        case .method:
            cell.setDisplayText(
                idx.method.uppercased(),
                font: monoFont,
                color: .secondaryLabelColor,
                alignment: .center,
                strikethrough: isDropped
            )
        case .status:
            let isWarning = idx.statusDisplay.contains("INVISIBLE") || idx.statusDisplay.contains("INVALID")
            cell.setDisplayText(
                idx.statusDisplay,
                font: monoFont,
                color: isWarning ? .systemOrange : .secondaryLabelColor,
                alignment: .left,
                strikethrough: isDropped
            )
        case .comment:
            let text = (idx.comment?.isEmpty == false) ? (idx.comment ?? "") : "—"
            cell.setDisplayText(
                text,
                font: NSFont.systemFont(ofSize: 12),
                color: text == "—" ? .tertiaryLabelColor : .labelColor,
                alignment: .left,
                strikethrough: isDropped
            )
        default:
            break
        }
    }

    private func configureAddedCell(
        cell: TableRayGridCellView,
        column: IndexGridColumnId,
        rowIndex: Int,
        addIdx: AppDraftAddIndex
    ) {
        let addedOffset = parent.draft.addIndexes.firstIndex(where: { $0.id == addIdx.id }) ?? 0
        cell.setTopInsertSeparatorVisible(addedOffset == 0 && rowIndex > 0)
        cell.setPickerChevronVisible(false)

        let missingName = addIdx.name.trimmingCharacters(in: .whitespaces).isEmpty
        let needsAttention = (column == .name && missingName) || (column == .columns && addIdx.keyParts.isEmpty)
        cell.applyDraftBadge(needsAttention ? .requiredMissing : .added, showLeftAccent: needsAttention)

        if column == .rowNumber || column == .name || column == .columns {
            renderAddedPrimaryColumns(
                cell: cell,
                column: column,
                addedOffset: addedOffset,
                addIdx: addIdx,
                missingName: missingName
            )
        } else {
            renderAddedMetaColumns(cell: cell, column: column, addIdx: addIdx)
        }
    }

    private func renderAddedPrimaryColumns(
        cell: TableRayGridCellView,
        column: IndexGridColumnId,
        addedOffset: Int,
        addIdx: AppDraftAddIndex,
        missingName: Bool
    ) {
        let monoFont = SemanticTokens.gridCellNSFont(size: parent.gridFontSize)
        switch column {
        case .rowNumber:
            cell.setDisplayText(
                "+\(addedOffset + 1)",
                font: SemanticTokens.gridRowNumberNSFont,
                color: .systemGreen,
                alignment: .right
            )
        case .name:
            cell.setDisplayText(
                missingName ? "输入索引名…" : addIdx.name,
                font: monoFont,
                color: missingName ? .tertiaryLabelColor : .labelColor,
                alignment: .left
            )
        case .columns:
            let summary = formattedDraftKeyParts(addIdx.keyParts)
            cell.setDisplayText(
                summary.isEmpty ? "点击选择索引列…" : summary,
                font: monoFont,
                color: summary.isEmpty ? .tertiaryLabelColor : .labelColor,
                alignment: .left
            )
            cell.setPickerChevronVisible(parent.canEdit)
        default:
            break
        }
    }

    private func renderAddedMetaColumns(
        cell: TableRayGridCellView,
        column: IndexGridColumnId,
        addIdx: AppDraftAddIndex
    ) {
        let monoFont = SemanticTokens.gridCellNSFont(size: parent.gridFontSize)
        switch column {
        case .kind:
            cell.setDisplayText(
                addIdx.kind.rawValue,
                font: NSFont.monospacedSystemFont(ofSize: 11.5, weight: .semibold),
                color: kindColor(addIdx.kind),
                alignment: .center
            )
            cell.setPickerChevronVisible(parent.canEdit)
        case .method:
            cell.setDisplayText(
                addIdx.method.uppercased(),
                font: monoFont,
                color: .secondaryLabelColor,
                alignment: .center
            )
            cell.setPickerChevronVisible(parent.canEdit)
        case .status:
            let label = parent.snapshot.engineKind == .postgres
                ? (addIdx.concurrently ? "CONCURRENTLY" : "常规 (事务内)")
                : "VISIBLE"
            cell.setDisplayText(label, font: monoFont, color: .secondaryLabelColor, alignment: .left)
            cell.setPickerChevronVisible(parent.canEdit && parent.snapshot.engineKind == .postgres)
        case .comment:
            let text = (addIdx.comment?.isEmpty == false) ? (addIdx.comment ?? "") : "—"
            cell.setDisplayText(
                text,
                font: NSFont.systemFont(ofSize: 12),
                color: text == "—" ? .tertiaryLabelColor : .labelColor,
                alignment: .left
            )
        default:
            break
        }
    }

    private func kindColor(_ kind: AppIndexKind) -> NSColor {
        switch kind {
        case .primary: .systemBlue
        case .unique: .systemOrange
        case .regular: .secondaryLabelColor
        case .fulltext, .spatial: .systemPurple
        }
    }

    private func formattedExistingKeyParts(_ idx: AppIndexSchemaSpec) -> String {
        var base = idx.keyParts.map(\.displayChip).joined(separator: ", ")
        if !idx.includeColumns.isEmpty {
            base += "  INCLUDE (\(idx.includeColumns.joined(separator: ", ")))"
        }
        return base
    }

    private func formattedDraftKeyParts(_ parts: [AppDraftIndexKeyPart]) -> String {
        parts.map { part in
            var label = part.columnName
            if let len = part.prefixLength, len > 0 { label += "(\(len))" }
            if part.direction == .desc { label += " DESC" }
            return label
        }.joined(separator: ", ")
    }
}
