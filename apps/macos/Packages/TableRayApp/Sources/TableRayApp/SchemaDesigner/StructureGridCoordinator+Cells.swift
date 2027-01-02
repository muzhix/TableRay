import AppKit

/// Cell presentation helpers for `StructureGridCoordinator`.
extension StructureGridCoordinator {
    func configureCell(
        cell: TableRayGridCellView,
        column: StructureGridColumnId,
        rowIndex: Int,
        model: StructureGridRowModel
    ) {
        switch model {
        case let .existing(col):
            configureExistingCell(cell: cell, column: column, rowIndex: rowIndex, col: col)
        case let .added(addCol):
            configureAddedCell(cell: cell, column: column, rowIndex: rowIndex, addCol: addCol)
        }
    }

    private func configureExistingCell(
        cell: TableRayGridCellView,
        column: StructureGridColumnId,
        rowIndex: Int,
        col: AppColumnSchemaSpec
    ) {
        let alter = parent.draft.alterColumns.first { $0.originalName == col.name }
        let isDropped = parent.draft.dropColumns.contains(col.name)
        cell.setTopInsertSeparatorVisible(false)
        cell.setPickerChevronVisible(false)
        applyExistingBadge(cell: cell, column: column, col: col, alter: alter, isDropped: isDropped)

        if column == .rowNumber || column == .name || column == .dataType || column == .notNull {
            renderExistingCoreColumn(cell: cell, column: column, rowIndex: rowIndex, col: col)
        } else {
            renderExistingMetaColumn(cell: cell, column: column, col: col, alter: alter, isDropped: isDropped)
        }
    }

    private func applyExistingBadge(
        cell: TableRayGridCellView,
        column: StructureGridColumnId,
        col: AppColumnSchemaSpec,
        alter: AppDraftAlterColumn?,
        isDropped: Bool
    ) {
        if isDropped {
            cell.applyDraftBadge(.deleted, showLeftAccent: false)
        } else if isFieldModified(column: column, col: col, alter: alter) {
            cell.applyDraftBadge(.modified, showLeftAccent: true)
        } else if alter != nil, column == .rowNumber {
            cell.applyDraftBadge(.modified, showLeftAccent: false)
        } else {
            cell.applyDraftBadge(nil, showLeftAccent: false)
        }
    }

    private func renderExistingCoreColumn(
        cell: TableRayGridCellView,
        column: StructureGridColumnId,
        rowIndex: Int,
        col: AppColumnSchemaSpec
    ) {
        let alter = parent.draft.alterColumns.first { $0.originalName == col.name }
        let isDropped = parent.draft.dropColumns.contains(col.name)
        let monoFont = SemanticTokens.gridCellNSFont(size: parent.gridFontSize)
        let editable = parent.canEdit && !isDropped
        let foreignKey = parent.snapshot.foreignKey(forColumn: col.name)

        switch column {
        case .rowNumber:
            let prefix = isDropped ? "− " : (alter != nil ? "• " : "")
            let color: NSColor = isDropped ? .systemRed : (alter != nil ? .systemBlue : .tertiaryLabelColor)
            cell.setDisplayText(
                "\(prefix)\(col.ordinal + 1)",
                font: SemanticTokens.gridRowNumberNSFont,
                color: color,
                alignment: .right
            )
        case .name:
            setNameCellText(
                cell: cell,
                name: alter?.newName ?? col.name,
                isPk: col.isPrimaryKey,
                isFk: foreignKey != nil,
                isDropped: isDropped
            )
        case .dataType:
            cell.setDisplayText(
                alter?.dataType ?? col.dataType,
                font: monoFont,
                color: .labelColor,
                alignment: .left,
                strikethrough: isDropped
            )
            cell.setPickerChevronVisible(editable)
        case .notNull:
            let isNotNull = col.isPrimaryKey || !(alter?.nullable ?? col.nullable)
            let notNullCol = columnIndex(for: .notNull)
            cell.setCheckbox(checked: isNotNull, enabled: editable && !col.isPrimaryKey) { [weak self] checked in
                guard let self else { return }
                finishAllActiveEdits(commit: true)
                parent.onSelectCell(rowIndex, notNullCol)
                commitNullable(row: rowIndex, nullable: !checked)
            }
        default:
            break
        }
    }

    private func renderExistingMetaColumn(
        cell: TableRayGridCellView,
        column: StructureGridColumnId,
        col: AppColumnSchemaSpec,
        alter: AppDraftAlterColumn?,
        isDropped: Bool
    ) {
        let monoFont = SemanticTokens.gridCellNSFont(size: parent.gridFontSize)
        switch column {
        case .defaultValue:
            let effDefault = alter?.defaultValue ?? col.defaultValue
            let isDim = effDefault == .none || effDefault == .null
            cell.setDisplayText(
                effDefault.displayLabel,
                font: monoFont,
                color: isDim ? .tertiaryLabelColor : .labelColor,
                alignment: .left,
                strikethrough: isDropped
            )
        case .extra:
            let extra = col.extraDisplay
            cell.setDisplayText(
                extra.isEmpty ? "—" : extra,
                font: monoFont,
                color: extra.isEmpty ? .tertiaryLabelColor : .secondaryLabelColor,
                alignment: .left,
                strikethrough: isDropped
            )
        case .comment:
            let effComment = alter?.comment ?? col.comment
            let text = (effComment?.isEmpty == false) ? (effComment ?? "") : "—"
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
        column: StructureGridColumnId,
        rowIndex: Int,
        addCol: AppDraftAddColumn
    ) {
        let addedOffset = parent.draft.addColumns.firstIndex(where: { $0.id == addCol.id }) ?? 0
        cell.setTopInsertSeparatorVisible(addedOffset == 0 && rowIndex > 0)
        cell.setPickerChevronVisible(false)
        let missingName = addCol.name.trimmingCharacters(in: .whitespaces).isEmpty
        cell.applyDraftBadge(column == .name && missingName ? .requiredMissing : .added, showLeftAccent: false)

        if column == .rowNumber || column == .name || column == .dataType || column == .notNull {
            renderAddedCoreColumn(cell: cell, column: column, rowIndex: rowIndex, addCol: addCol)
        } else {
            renderAddedMetaColumn(cell: cell, column: column, addCol: addCol)
        }
    }

    private func renderAddedCoreColumn(
        cell: TableRayGridCellView,
        column: StructureGridColumnId,
        rowIndex: Int,
        addCol: AppDraftAddColumn
    ) {
        let addedOffset = parent.draft.addColumns.firstIndex(where: { $0.id == addCol.id }) ?? 0
        let missingName = addCol.name.trimmingCharacters(in: .whitespaces).isEmpty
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
                missingName ? "输入列名…" : addCol.name,
                font: monoFont,
                color: missingName ? .tertiaryLabelColor : .labelColor,
                alignment: .left
            )
        case .dataType:
            cell.setDisplayText(addCol.dataType, font: monoFont, color: .labelColor, alignment: .left)
            cell.setPickerChevronVisible(parent.canEdit)
        case .notNull:
            let notNullCol = columnIndex(for: .notNull)
            cell.setCheckbox(checked: !addCol.nullable, enabled: parent.canEdit) { [weak self] checked in
                guard let self else { return }
                finishAllActiveEdits(commit: true)
                parent.onSelectCell(rowIndex, notNullCol)
                commitNullable(row: rowIndex, nullable: !checked)
            }
        default:
            break
        }
    }

    private func renderAddedMetaColumn(
        cell: TableRayGridCellView,
        column: StructureGridColumnId,
        addCol: AppDraftAddColumn
    ) {
        let monoFont = SemanticTokens.gridCellNSFont(size: parent.gridFontSize)
        switch column {
        case .defaultValue:
            let isDim = addCol.defaultValue == .none || addCol.defaultValue == .null
            cell.setDisplayText(
                addCol.defaultValue.displayLabel,
                font: monoFont,
                color: isDim ? .tertiaryLabelColor : .labelColor,
                alignment: .left
            )
        case .extra:
            let label = addCol.autoIncrementOrIdentity
                ? (parent.snapshot.engineKind == .mysql ? "auto_increment" : "IDENTITY")
                : "—"
            cell.setDisplayText(
                label,
                font: monoFont,
                color: addCol.autoIncrementOrIdentity ? .labelColor : .tertiaryLabelColor,
                alignment: .left
            )
            cell.setPickerChevronVisible(parent.canEdit)
        case .comment:
            let text = (addCol.comment?.isEmpty == false) ? (addCol.comment ?? "") : "—"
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

    private func setNameCellText(
        cell: TableRayGridCellView,
        name: String,
        isPk: Bool,
        isFk: Bool,
        isDropped: Bool
    ) {
        let attr = NSMutableAttributedString(
            string: name,
            attributes: [
                .font: SemanticTokens.gridCellNSFont(size: parent.gridFontSize),
                .foregroundColor: NSColor.labelColor,
            ]
        )
        if isPk {
            attr.append(NSAttributedString(
                string: "  PK",
                attributes: [
                    .font: NSFont.monospacedSystemFont(ofSize: 9.5, weight: .semibold),
                    .foregroundColor: NSColor.systemBlue,
                ]
            ))
        }
        if isFk {
            attr.append(NSAttributedString(
                string: "  FK",
                attributes: [
                    .font: NSFont.monospacedSystemFont(ofSize: 9.5, weight: .semibold),
                    .foregroundColor: NSColor.systemPurple,
                ]
            ))
        }
        if isDropped {
            attr.addAttribute(
                .strikethroughStyle,
                value: NSUnderlineStyle.single.rawValue,
                range: NSRange(location: 0, length: attr.length)
            )
        }
        cell.label.alignment = .left
        cell.label.attributedStringValue = attr
    }

    private func isFieldModified(
        column: StructureGridColumnId,
        col: AppColumnSchemaSpec,
        alter: AppDraftAlterColumn?
    ) -> Bool {
        guard let alter else { return false }
        switch column {
        case .name: return alter.newName != col.name
        case .dataType: return alter.dataTypeChanged
        case .notNull: return alter.nullableChanged
        case .defaultValue: return alter.defaultChanged
        case .comment: return alter.commentChanged
        default: return false
        }
    }
}
