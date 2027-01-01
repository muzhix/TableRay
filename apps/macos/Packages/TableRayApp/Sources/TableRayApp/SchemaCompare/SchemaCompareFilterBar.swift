import AppKit
import SwiftUI

/// Top filter & search control strip for the Schema Compare workspace (`plan-m5.md §3.5.2`).
/// Automatically wraps into two clean rows on narrow windows (`< 1120 pt`) so trailing filter chips
/// (`候选改名`, `未覆盖`) are never silently clipped off-screen.
public struct SchemaCompareFilterBar: View {
    @Bindable public var viewModel: SchemaCompareViewModel
    public let isCompactWidth: Bool

    public init(viewModel: SchemaCompareViewModel, isCompactWidth: Bool) {
        self.viewModel = viewModel
        self.isCompactWidth = isCompactWidth
    }

    public var body: some View {
        Group {
            if isCompactWidth {
                VStack(alignment: .leading, spacing: 6) {
                    filterChipStrip
                    HStack(spacing: SemanticTokens.spacingSM) {
                        searchBox
                        Spacer(minLength: 4)
                        metadataToggle
                        if viewModel.isSingleTableScope {
                            expandScopeButton
                        }
                    }
                }
            } else {
                HStack(spacing: SemanticTokens.spacingSM) {
                    filterChipStrip
                    Spacer(minLength: 8)
                    searchBox
                    metadataToggle
                    if viewModel.isSingleTableScope {
                        expandScopeButton
                    }
                }
            }
        }
        .padding(.horizontal, SemanticTokens.spacingMD)
        .padding(.vertical, 6)
        .background(SemanticTokens.chromeBarBackground)
    }

    private var filterChipStrip: some View {
        HStack(spacing: 4) {
            ForEach(SchemaCompareFilterKind.allCases) { kind in
                let isSelected = viewModel.filterKind == kind
                let count = countForFilter(kind)
                Button {
                    viewModel.filterKind = kind
                    if kind == .uncovered {
                        viewModel.activeSelection = .uncoveredSummary
                        viewModel.bottomTab = .unhandled
                    }
                } label: {
                    HStack(spacing: 4) {
                        Text(kind.rawValue)
                            .font(.system(size: 11.5, weight: isSelected ? .semibold : .regular))
                        Text("\(count)")
                            .font(.system(size: 10.5, weight: .medium).monospacedDigit())
                            .padding(.horizontal, 5)
                            .padding(.vertical, 1)
                            .background(
                                isSelected
                                    ? SemanticTokens.onAccentForeground.opacity(0.22)
                                    : SemanticTokens.neutralChipSurface,
                                in: Capsule()
                            )
                    }
                    .padding(.horizontal, 8)
                    .padding(.vertical, 4)
                    .foregroundStyle(isSelected ? SemanticTokens.onAccentForeground : SemanticTokens.primaryText)
                    .background(
                        isSelected ? SemanticTokens.interactiveAccent : SemanticTokens.controlSurface,
                        in: RoundedRectangle(cornerRadius: 6)
                    )
                }
                .buttonStyle(.plain)
                .accessibilityLabel("\(kind.rawValue) \(count) 项")
                .accessibilityAddTraits(isSelected ? .isSelected : [])
            }
        }
    }

    private var searchBox: some View {
        HStack(spacing: 5) {
            Image(systemName: "magnifyingglass")
                .font(.system(size: 11))
                .foregroundStyle(SemanticTokens.tertiaryText)
            SchemaCompareImeSearchField(
                text: $viewModel.searchText,
                placeholder: "筛选表名或列名…",
                onEscape: {
                    if !viewModel.searchText.isEmpty {
                        viewModel.searchText = ""
                    }
                }
            )
            .frame(width: isCompactWidth ? 180 : 176, height: 18)
            if !viewModel.searchText.isEmpty {
                Button {
                    viewModel.searchText = ""
                } label: {
                    Image(systemName: "xmark.circle.fill")
                        .font(.system(size: 11))
                        .foregroundStyle(SemanticTokens.tertiaryText)
                }
                .buttonStyle(.plain)
                .accessibilityLabel("清空筛选")
            }
        }
        .padding(.horizontal, 7)
        .padding(.vertical, 4)
        .background(SemanticTokens.textBackground, in: RoundedRectangle(cornerRadius: 6))
        .overlay(
            RoundedRectangle(cornerRadius: 6)
                .strokeBorder(SemanticTokens.borderSubtle, lineWidth: 0.75)
        )
    }

    private var metadataToggle: some View {
        Toggle(
            isOn: Binding(
                get: { viewModel.hideMetadataOnly },
                set: { viewModel.setHideMetadataOnly($0) }
            )
        ) {
            Text(isCompactWidth ? "隐藏注释差异" : "隐藏仅元数据差异")
                .font(.system(size: 11.5))
        }
        .toggleStyle(.checkbox)
        .help("开启后立即取消勾选并剔除仅表/列注释或排序规则差异；关闭后恢复显示但保持未勾选")
        .accessibilityIdentifier("schemaCompare.hideMetadataToggle")
    }

    private var expandScopeButton: some View {
        Button {
            Task { await viewModel.expandToWholeDatabaseOrSchema() }
        } label: {
            Label("展开整库/Schema", systemImage: "arrow.up.left.and.arrow.down.right")
                .font(.system(size: 11.5, weight: .medium))
        }
        .buttonStyle(.bordered)
        .controlSize(.small)
        .disabled(viewModel.isCapturing)
        .accessibilityIdentifier("schemaCompare.expandScopeButton")
    }

    private func countForFilter(_ kind: SchemaCompareFilterKind) -> Int {
        guard let diff = viewModel.diff else { return 0 }
        let items = diff.allItems.filter { !viewModel.hideMetadataOnly || !$0.isMetadataOnly }
        switch kind {
        case .all:
            return items.count + diff.renameCandidates.count
        case .addition:
            return items.filter { $0.category == .addition }.count
        case .modification:
            return items.filter { $0.category == .modification }.count
        case .deletion:
            return items.filter { $0.category == .deletion }.count
        case .rename:
            return diff.renameCandidates.count
        case .uncovered:
            return diff.unsupportedOrUncovered.count + diff.permissionGaps.count
        }
    }
}

/// IME-safe inline search field (`hasMarkedText()` guard on Return/Esc, `DESIGN.md §6.2`).
struct SchemaCompareImeSearchField: NSViewRepresentable {
    @Binding var text: String
    let placeholder: String
    let onEscape: () -> Void

    func makeCoordinator() -> Coordinator {
        Coordinator(parent: self)
    }

    func makeNSView(context: Context) -> NSTextField {
        let field = NSTextField(string: text)
        field.placeholderString = placeholder
        field.isBordered = false
        field.focusRingType = .none
        field.drawsBackground = false
        field.font = .systemFont(ofSize: 12)
        field.delegate = context.coordinator
        field.setAccessibilityIdentifier("schemaCompare.searchField")
        return field
    }

    func updateNSView(_ nsView: NSTextField, context: Context) {
        context.coordinator.parent = self
        let editor = nsView.currentEditor() as? NSTextView
        if nsView.stringValue != text, !(editor?.hasMarkedText() ?? false) {
            nsView.stringValue = text
        }
    }

    @MainActor
    final class Coordinator: NSObject, NSTextFieldDelegate {
        var parent: SchemaCompareImeSearchField

        init(parent: SchemaCompareImeSearchField) {
            self.parent = parent
        }

        func controlTextDidChange(_ obj: Notification) {
            guard let field = obj.object as? NSTextField else { return }
            if (field.currentEditor() as? NSTextView)?.hasMarkedText() ?? false { return }
            parent.text = field.stringValue
        }

        func control(_ control: NSControl, textView: NSTextView, doCommandBy commandSelector: Selector) -> Bool {
            if textView.hasMarkedText() { return false }
            if commandSelector == #selector(NSResponder.cancelOperation(_:)) {
                parent.onEscape()
                control.window?.makeFirstResponder(nil)
                return true
            }
            return false
        }
    }
}
