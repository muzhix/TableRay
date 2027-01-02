import AppKit
import SwiftUI

/// Step 1 of the two-step New Connection modal sheet (`ADR-0015`, `DESIGN.md §5.1`).
///
/// Presents an auto-focused real-time engine search bar, category filter capsules,
/// optional frequently-used shortcut row, 3-column adaptive L2 card grid, keyboard navigation,
/// and a connection URI import shortcut.
public struct EnginePickerView: View {
    public let catalog: [AppEngineCatalogEntry]
    public let frequentEngines: [AppEngineKind]
    @Binding public var selectedEngine: AppEngineKind
    public let onCancel: () -> Void
    public let onContinue: (AppEngineKind) -> Void
    public let onParseUri: (String) -> Result<AppParsedConnectionUri, AppEngineError>
    public let onImportParsedUri: (AppParsedConnectionUri) -> Void

    @State private var searchText = ""
    @State private var selectedCategory: AppEngineCategory?
    @State private var isUriPopoverPresented = false
    @FocusState private var isSearchFocused: Bool

    private let gridColumns = [
        GridItem(.flexible(), spacing: 10),
        GridItem(.flexible(), spacing: 10),
        GridItem(.flexible(), spacing: 10),
    ]

    public init(
        catalog: [AppEngineCatalogEntry],
        frequentEngines: [AppEngineKind] = [],
        selectedEngine: Binding<AppEngineKind>,
        onCancel: @escaping () -> Void,
        onContinue: @escaping (AppEngineKind) -> Void,
        onParseUri: @escaping (String) -> Result<AppParsedConnectionUri, AppEngineError>,
        onImportParsedUri: @escaping (AppParsedConnectionUri) -> Void
    ) {
        self.catalog = catalog
        self.frequentEngines = frequentEngines
        _selectedEngine = selectedEngine
        self.onCancel = onCancel
        self.onContinue = onContinue
        self.onParseUri = onParseUri
        self.onImportParsedUri = onImportParsedUri
    }

    public var body: some View {
        VStack(spacing: 0) {
            pickerHeader
            Divider()
            pickerGridContent
            Divider()
            pickerFooterBar
        }
        .background(SemanticTokens.windowBackground)
        .background(hiddenPickerShortcuts)
        .onAppear {
            ensureValidSelection()
            isSearchFocused = true
        }
        .onChange(of: searchText) { _, _ in
            ensureValidSelection()
        }
        .onChange(of: selectedCategory) { _, _ in
            ensureValidSelection()
        }
    }
}

private extension EnginePickerView {
    var filteredEntries: [AppEngineCatalogEntry] {
        catalog.filter { entry in
            if let selectedCategory, entry.category != selectedCategory {
                return false
            }
            return entry.matchesSearch(searchText)
        }
    }

    var groupedSections: [(category: AppEngineCategory, entries: [AppEngineCatalogEntry])] {
        AppEngineCategory.allCases.compactMap { category in
            let items = filteredEntries.filter { $0.category == category }
            return items.isEmpty ? nil : (category: category, entries: items)
        }
    }

    var frequentEntries: [AppEngineCatalogEntry] {
        guard selectedCategory == nil,
              searchText.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
        else { return [] }
        return frequentEngines.compactMap { kind in
            catalog.first { $0.engineKind == kind && $0.isCompiledEnabled }
        }.prefix(3).map(\.self)
    }

    var visibleOrderedEntries: [AppEngineCatalogEntry] {
        groupedSections.flatMap(\.entries)
    }

    var selectedEntry: AppEngineCatalogEntry? {
        catalog.first { $0.engineKind == selectedEngine }
    }

    var canProceed: Bool {
        selectedEntry?.isCompiledEnabled == true
    }

    var pickerHeader: some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack(alignment: .center, spacing: SemanticTokens.spacingMD) {
                VStack(alignment: .leading, spacing: 2) {
                    Text("选择数据库引擎")
                        .font(.title3.weight(.semibold))
                        .foregroundStyle(SemanticTokens.primaryText)
                    Text("先选定目标数据库类型，再配置连接端点与安全护栏")
                        .font(.caption)
                        .foregroundStyle(SemanticTokens.secondaryText)
                }

                Spacer(minLength: SemanticTokens.spacingSM)

                searchField
                    .frame(width: 224)
            }

            categoryFilterBar
        }
        .padding(.horizontal, 20)
        .padding(.vertical, 14)
        .background(SemanticTokens.windowBackground)
    }

    var searchField: some View {
        HStack(spacing: 6) {
            Image(systemName: "magnifyingglass")
                .font(.system(size: 12))
                .foregroundStyle(SemanticTokens.tertiaryText)
            TextField("搜索引擎或缩写（pg / sqlite…）", text: $searchText)
                .textFieldStyle(.plain)
                .font(.system(size: 12.5))
                .focused($isSearchFocused)
                .onSubmit {
                    guard !isImeComposing() else { return }
                    confirmSelectedIfEnabled()
                }
            if !searchText.isEmpty {
                Button {
                    searchText = ""
                } label: {
                    Image(systemName: "xmark.circle.fill")
                        .font(.system(size: 11))
                        .foregroundStyle(SemanticTokens.tertiaryText)
                }
                .buttonStyle(.plain)
                .accessibilityLabel("清空搜索")
            }
        }
        .padding(.horizontal, 8)
        .padding(.vertical, 5)
        .background(SemanticTokens.elevatedCardSurface, in: RoundedRectangle(cornerRadius: 7))
        .overlay(
            RoundedRectangle(cornerRadius: 7)
                .strokeBorder(SemanticTokens.borderDefault, lineWidth: 0.75)
        )
    }

    var categoryFilterBar: some View {
        HStack(spacing: 6) {
            categoryPill(title: "全部", count: catalog.count, category: nil)
            ForEach(AppEngineCategory.allCases) { category in
                let count = catalog.filter { $0.category == category }.count
                categoryPill(title: category.shortTitle, count: count, category: category)
            }
            Spacer()
        }
    }

    func categoryPill(title: String, count: Int, category: AppEngineCategory?) -> some View {
        let isActive = selectedCategory == category
        return Button {
            selectedCategory = category
        } label: {
            HStack(spacing: 4) {
                Text(title)
                    .font(.system(size: 11.5, weight: isActive ? .semibold : .medium))
                Text(verbatim: "\(count)")
                    .font(.system(size: 10.5).monospacedDigit())
                    .opacity(isActive ? 0.9 : 0.75)
            }
            .foregroundStyle(isActive ? SemanticTokens.onAccentForeground : SemanticTokens.secondaryText)
            .padding(.horizontal, 9)
            .padding(.vertical, 4)
            .background(
                isActive ? SemanticTokens.interactiveAccent : SemanticTokens.neutralChipSurface,
                in: Capsule()
            )
        }
        .buttonStyle(.plain)
    }

    @ViewBuilder
    var pickerGridContent: some View {
        if visibleOrderedEntries.isEmpty {
            VStack(spacing: SemanticTokens.spacingSM) {
                Image(systemName: "magnifyingglass")
                    .font(.system(size: 26, weight: .light))
                    .foregroundStyle(SemanticTokens.tertiaryText)
                Text("未找到匹配的数据库引擎")
                    .font(.callout)
                    .foregroundStyle(SemanticTokens.secondaryText)
                Button("清空搜索条件") {
                    searchText = ""
                    selectedCategory = nil
                }
                .controlSize(.small)
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .background(SemanticTokens.windowBackground)
        } else {
            ScrollView {
                VStack(alignment: .leading, spacing: 16) {
                    if !frequentEntries.isEmpty {
                        sectionBlock(title: "常用引擎", entries: frequentEntries)
                    }
                    ForEach(groupedSections, id: \.category) { section in
                        sectionBlock(title: section.category.rawValue, entries: section.entries)
                    }
                }
                .padding(.horizontal, 20)
                .padding(.vertical, 14)
            }
            .background(SemanticTokens.windowBackground)
        }
    }

    func sectionBlock(title: String, entries: [AppEngineCatalogEntry]) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            Text(verbatim: title)
                .font(.system(size: 11.5, weight: .semibold))
                .foregroundStyle(SemanticTokens.secondaryText)
                .padding(.leading, 2)

            LazyVGrid(columns: gridColumns, spacing: 10) {
                ForEach(entries) { entry in
                    EnginePickerCard(
                        entry: entry,
                        isSelected: selectedEngine == entry.engineKind,
                        onSelect: { selectedEngine = entry.engineKind },
                        onConfirm: { confirmSelectedIfEnabled() }
                    )
                }
            }
        }
    }

    var pickerFooterBar: some View {
        HStack(spacing: SemanticTokens.spacingSM) {
            Button {
                isUriPopoverPresented.toggle()
            } label: {
                Label("从连接 URI 导入…", systemImage: "link")
            }
            .popover(isPresented: $isUriPopoverPresented, arrowEdge: .top) {
                ConnectionUriImportPopover(
                    onParseUri: onParseUri,
                    onApplyParsed: { parsed in
                        isUriPopoverPresented = false
                        onImportParsedUri(parsed)
                    },
                    onDismiss: { isUriPopoverPresented = false }
                )
            }

            if let entry = selectedEntry {
                Text(verbatim: entry.isCompiledEnabled ? entry.capabilitySummary : (entry.unavailableHint ?? "当前构建未启用"))
                    .font(.caption)
                    .foregroundStyle(
                        entry.isCompiledEnabled ? SemanticTokens.secondaryText : SemanticTokens.warningAccent
                    )
                    .lineLimit(1)
                    .truncationMode(.tail)
            }

            Spacer(minLength: SemanticTokens.spacingSM)

            Button("取消", action: handleEscapeOrCancel)
                .keyboardShortcut(.cancelAction)

            Button("下一步：配置连接") {
                confirmSelectedIfEnabled()
            }
            .buttonStyle(.borderedProminent)
            .disabled(!canProceed)
            .accessibilityIdentifier("enginePicker.continueButton")
        }
        .padding(.horizontal, 20)
        .padding(.vertical, SemanticTokens.spacingMD)
        .background(SemanticTokens.windowBackground)
    }

    var hiddenPickerShortcuts: some View {
        Group {
            Button("") { moveSelection(delta: -1) }
                .keyboardShortcut(.leftArrow, modifiers: [])
            Button("") { moveSelection(delta: 1) }
                .keyboardShortcut(.rightArrow, modifiers: [])
            Button("") { moveSelection(delta: -3) }
                .keyboardShortcut(.upArrow, modifiers: [])
            Button("") { moveSelection(delta: 3) }
                .keyboardShortcut(.downArrow, modifiers: [])
            Button("") {
                guard !isImeComposing() else { return }
                confirmSelectedIfEnabled()
            }
            .keyboardShortcut(.return, modifiers: [])
        }
        .frame(width: 0, height: 0)
        .opacity(0)
        .accessibilityHidden(true)
    }

    func handleEscapeOrCancel() {
        if !searchText.isEmpty {
            searchText = ""
        } else {
            onCancel()
        }
    }

    func ensureValidSelection() {
        let items = visibleOrderedEntries
        guard !items.isEmpty else { return }
        if !items.contains(where: { $0.engineKind == selectedEngine }) {
            selectedEngine = items.first(where: \.isCompiledEnabled)?.engineKind ?? items[0].engineKind
        }
    }

    func moveSelection(delta: Int) {
        let items = visibleOrderedEntries
        guard !items.isEmpty else { return }
        guard let idx = items.firstIndex(where: { $0.engineKind == selectedEngine }) else {
            selectedEngine = items[0].engineKind
            return
        }
        let nextIndex = max(0, min(items.count - 1, idx + delta))
        selectedEngine = items[nextIndex].engineKind
    }

    func confirmSelectedIfEnabled() {
        guard canProceed else { return }
        onContinue(selectedEngine)
    }

    /// Prevents committing selection while Chinese/Japanese/Korean IME composition is active (`DESIGN.md §6.2`).
    func isImeComposing() -> Bool {
        guard let textView = NSApp.keyWindow?.firstResponder as? NSTextView else {
            return false
        }
        return textView.hasMarkedText()
    }
}
