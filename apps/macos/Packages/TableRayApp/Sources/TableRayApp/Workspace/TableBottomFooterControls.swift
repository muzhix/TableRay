import SwiftUI

/// Metrics summary, draft summary pills, filter/column popovers, and pagination controls
/// extracted from `TableBottomFooterView`.
extension TableBottomFooterView {
    var footerMetrics: some View {
        HStack(spacing: 8) {
            if state.subViewMode != .data {
                if state.schemaDraft.hasChanges {
                    schemaDraftSummaryPill
                } else {
                    schemaMetricsSummary
                }
            } else if state.editDraft.hasChanges {
                draftSummaryPill
            } else {
                dataMetricsSummary
            }
        }
    }

    @ViewBuilder
    private var schemaMetricsSummary: some View {
        if let snap = state.schemaSnapshot {
            Text(verbatim: "\(snap.columns.count) 列 · \(snap.indexes.count) 索引")
                .font(SemanticTokens.footerMetricFont)
                .foregroundStyle(SemanticTokens.primaryText)
                .lineLimit(1)
            if !isVeryCompactLayout, !snap.primaryKeyColumns.isEmpty {
                Text(verbatim: "主键: \(snap.primaryKeyColumns.joined(separator: ", "))")
                    .font(SemanticTokens.footerLabelFont)
                    .foregroundStyle(SemanticTokens.secondaryText)
                    .lineLimit(1)
            }
            if !isCompactLayout {
                let metaLabel = snap.tableMetaCompactSummary ?? "表属性"
                if let onEditTableProperties {
                    Button(action: onEditTableProperties) {
                        HStack(spacing: 3) {
                            Text(verbatim: metaLabel)
                                .font(.system(size: 11, design: .monospaced))
                            Image(systemName: "slider.horizontal.3")
                                .font(.system(size: 9.5))
                        }
                        .foregroundStyle(SemanticTokens.secondaryText)
                        .padding(.horizontal, 6)
                        .frame(height: 19)
                        .background(SemanticTokens.chromeBarBackground, in: RoundedRectangle(cornerRadius: 4))
                    }
                    .buttonStyle(.plain)
                    .help("点击编辑表级属性（表名、表注释、存储引擎、默认字符集与排序规则…）")
                } else if let meta = snap.tableMetaCompactSummary {
                    Text(verbatim: meta)
                        .font(.system(size: 11, design: .monospaced))
                        .foregroundStyle(SemanticTokens.tertiaryText)
                        .lineLimit(1)
                }
            }
        } else {
            Text(state.isLoadingSchema ? "正在采集结构…" : "结构视图")
                .font(SemanticTokens.footerLabelFont)
                .foregroundStyle(SemanticTokens.secondaryText)
                .lineLimit(1)
        }
    }

    @ViewBuilder
    private var dataMetricsSummary: some View {
        Text(
            verbatim: GridColumnLayoutHelper.paginationSummary(
                pageOffset: state.pageOffset,
                rowCount: state.rows.count,
                hasNext: state.hasNext
            )
        )
        .font(SemanticTokens.footerMetricFont)
        .foregroundStyle(SemanticTokens.primaryText)
        .lineLimit(1)

        if !isVeryCompactLayout, !state.pkColumns.isEmpty {
            Text(verbatim: "主键: \(state.pkColumns.joined(separator: ", "))")
                .font(SemanticTokens.footerLabelFont)
                .foregroundStyle(SemanticTokens.secondaryText)
                .lineLimit(1)
        }

        if !isCompactLayout {
            Text(verbatim: state.sessionTz)
                .font(.system(size: 11, design: .monospaced))
                .foregroundStyle(SemanticTokens.tertiaryText)
                .lineLimit(1)
        }
    }

    private var draftSummaryPill: some View {
        Button {
            onLocateFirstChange?()
        } label: {
            draftPillContent(text: compactDraftBadgeText)
        }
        .buttonStyle(.plain)
        .help("\(state.editDraft.summaryText)（点击定位到首个变更行）")
    }

    private var schemaDraftSummaryPill: some View {
        Button {
            onLocateFirstSchemaChange?()
        } label: {
            draftPillContent(text: state.schemaDraft.summaryText)
        }
        .buttonStyle(.plain)
        .help("\(state.schemaDraft.summaryText)（点击定位到首个变更项）")
    }

    private func draftPillContent(text: String) -> some View {
        HStack(spacing: 5) {
            Image(systemName: "pencil.circle.fill")
                .font(.system(size: 11))
                .foregroundStyle(SemanticTokens.interactiveAccent)
            Text(verbatim: text)
                .font(.system(size: 11, weight: .semibold, design: .monospaced))
                .foregroundStyle(SemanticTokens.primaryText)
                .lineLimit(1)
            if !isCompactLayout {
                Text("未写入")
                    .font(.system(size: 10.5))
                    .foregroundStyle(SemanticTokens.secondaryText)
                    .lineLimit(1)
            }
        }
        .padding(.horizontal, 7)
        .frame(height: 20)
        .background(
            SemanticTokens.footerActionTintFill(.controlAccentColor),
            in: RoundedRectangle(cornerRadius: 4)
        )
    }

    private var compactDraftBadgeText: String {
        var parts: [String] = []
        if !state.editDraft.insertedRows.isEmpty {
            parts.append("+\(state.editDraft.insertedRows.count)")
        }
        if state.editDraft.updatedExistingRowCount > 0 {
            parts.append("~\(state.editDraft.updatedExistingRowCount)")
        }
        if !state.editDraft.deletedRowIndices.isEmpty {
            parts.append("−\(state.editDraft.deletedRowIndices.count)")
        }
        return parts.joined(separator: " · ")
    }

    var schemaFilterAndRefreshButtons: some View {
        let isFilterOpen = state.subViewMode == .structure
            ? state.isStructureFilterVisible
            : state.isIndexFilterVisible
        let hasQuery = state.subViewMode == .structure
            ? !state.structureFilterText.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
            : !state.indexFilterText.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
        return HStack(spacing: 5) {
            Button(action: onToggleFilter) {
                HStack(spacing: 4) {
                    Image(systemName: "line.3.horizontal.decrease.circle")
                        .font(.system(size: 11))
                    if !isCompactLayout {
                        Text("过滤")
                            .font(SemanticTokens.footerLabelFont)
                    }
                }
                .padding(.horizontal, isCompactLayout ? 5 : 7)
                .frame(height: 20)
                .foregroundStyle(
                    isFilterOpen || hasQuery ? SemanticTokens.interactiveAccent : SemanticTokens.secondaryText
                )
                .background(
                    isFilterOpen || hasQuery
                        ? SemanticTokens.footerActionTintFill(.controlAccentColor)
                        : Color.clear,
                    in: RoundedRectangle(cornerRadius: 4)
                )
            }
            .buttonStyle(.plain)
            .help("展开/收起过滤栏 (⌘F)")

            Button(action: onRefresh) {
                if state.isLoadingSchema {
                    ProgressView()
                        .controlSize(.mini)
                        .scaleEffect(0.7)
                        .frame(width: 20, height: 20)
                } else {
                    Image(systemName: "arrow.clockwise")
                        .font(.system(size: 11))
                        .frame(width: 20, height: 20)
                }
            }
            .buttonStyle(.plain)
            .foregroundStyle(SemanticTokens.secondaryText)
            .disabled(state.isLoadingSchema)
            .help("刷新表结构快照 (⌘R)")
        }
    }

    var filterAndColumnButtons: some View {
        HStack(spacing: 6) {
            let filterCount = state.filters.count
            Button(action: onToggleFilter) {
                HStack(spacing: 4) {
                    Image(systemName: "line.3.horizontal.decrease.circle")
                        .font(.system(size: 11))
                    if !isCompactLayout {
                        Text(filterCount > 0 ? "筛选 (\(String(filterCount)))" : "筛选")
                            .font(SemanticTokens.footerLabelFont)
                    } else if filterCount > 0 {
                        Text(verbatim: String(filterCount))
                            .font(SemanticTokens.footerMetricFont)
                    }
                }
                .padding(.horizontal, isCompactLayout ? 5 : 7)
                .frame(height: 20)
                .foregroundStyle(
                    filterCount > 0 || state.isFilterBarVisible
                        ? SemanticTokens.interactiveAccent
                        : SemanticTokens.secondaryText
                )
                .background(
                    filterCount > 0 || state.isFilterBarVisible
                        ? SemanticTokens.footerActionTintFill(.controlAccentColor)
                        : Color.clear,
                    in: RoundedRectangle(cornerRadius: 4)
                )
            }
            .buttonStyle(.plain)
            .help("展开/收起多条件参数化筛选 (⌘F)")

            Button {
                isColumnPopoverPresented.toggle()
            } label: {
                HStack(spacing: 3) {
                    Image(systemName: "rectangle.split.3x1")
                        .font(.system(size: 11))
                    if !isCompactLayout {
                        Text(state.hiddenColumns.isEmpty ? "列" : "列 (-\(String(state.hiddenColumns.count)))")
                            .font(SemanticTokens.footerLabelFont)
                    } else if !state.hiddenColumns.isEmpty {
                        Text(verbatim: "-\(state.hiddenColumns.count)")
                            .font(SemanticTokens.footerMetricFont)
                    }
                }
                .padding(.horizontal, isCompactLayout ? 5 : 6)
                .frame(height: 20)
                .foregroundStyle(
                    state.hiddenColumns.isEmpty ? SemanticTokens.secondaryText : SemanticTokens.interactiveAccent
                )
            }
            .buttonStyle(.plain)
            .popover(isPresented: $isColumnPopoverPresented, arrowEdge: .top) {
                columnVisibilityPopover
            }
            .help("选择显示或隐藏列")
        }
    }

    var paginationAndRefreshButtons: some View {
        HStack(spacing: 4) {
            Button(action: onPrevPage) {
                Image(systemName: "chevron.left")
                    .font(.system(size: 11, weight: .semibold))
                    .frame(width: 20, height: 20)
            }
            .buttonStyle(.plain)
            .foregroundStyle(state.hasPrev ? SemanticTokens.primaryText : SemanticTokens.tertiaryText)
            .disabled(!state.hasPrev)
            .help("上一页")

            Button(action: onNextPage) {
                Image(systemName: "chevron.right")
                    .font(.system(size: 11, weight: .semibold))
                    .frame(width: 20, height: 20)
            }
            .buttonStyle(.plain)
            .foregroundStyle(state.hasNext ? SemanticTokens.primaryText : SemanticTokens.tertiaryText)
            .disabled(!state.hasNext)
            .help("下一页")

            Button(action: onRefresh) {
                Image(systemName: "arrow.clockwise")
                    .font(.system(size: 11))
                    .frame(width: 20, height: 20)
            }
            .buttonStyle(.plain)
            .foregroundStyle(SemanticTokens.secondaryText)
            .help("刷新当前表 (⌘R)")
        }
    }

    var columnVisibilityPopover: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack {
                let visibleCount = state.columns.count - state.hiddenColumns.count
                Text("显示列（\(String(visibleCount))/\(String(state.columns.count))）")
                    .font(.caption.weight(.semibold))
                Spacer()
                if !state.hiddenColumns.isEmpty {
                    Button("全部显示", action: onShowAllColumns)
                        .controlSize(.mini)
                }
            }
            TextField("过滤列名…", text: $columnSearchText)
                .textFieldStyle(.roundedBorder)
                .controlSize(.small)

            let query = columnSearchText.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
            let matching = state.columns.filter { query.isEmpty || $0.name.lowercased().contains(query) }
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 4) {
                    ForEach(matching) { col in
                        let binding = Binding<Bool>(
                            get: { !state.hiddenColumns.contains(col.name) },
                            set: { onToggleColumnVisibility(col.name, $0) }
                        )
                        Toggle(isOn: binding) {
                            Text(verbatim: col.name)
                                .font(.system(size: 11.5, design: .monospaced))
                        }
                        .toggleStyle(.checkbox)
                    }
                }
            }
            .frame(maxHeight: 240)
        }
        .padding(10)
        .frame(width: 240)
    }
}
