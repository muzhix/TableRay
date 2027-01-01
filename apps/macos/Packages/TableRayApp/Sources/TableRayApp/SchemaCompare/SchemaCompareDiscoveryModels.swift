import SwiftUI

/// Per-endpoint discovery cache & loading state powering dropdown selectors in `SchemaCompareEndpointSheet`.
public struct SchemaCompareEndpointDiscoveryState: Equatable, Sendable {
    public var loadedConnectionId: String?
    public var loadedDatabaseForSchemas: String?
    public var loadedKeyForTables: String?

    public var databases: [AppDatabaseEntry] = []
    public var schemas: [AppSchemaNamespaceEntry] = []
    public var tables: [AppObjectSummary] = []

    public var isLoadingDatabases = false
    public var isLoadingSchemas = false
    public var isLoadingTables = false

    public var needsPassword = false
    public var errorMessage: String?

    public var useManualDatabaseInput = false
    public var useManualSchemaInput = false

    public init() {}

    public mutating func resetForConnectionChange() {
        loadedConnectionId = nil
        loadedDatabaseForSchemas = nil
        loadedKeyForTables = nil
        databases = []
        schemas = []
        tables = []
        isLoadingDatabases = false
        isLoadingSchemas = false
        isLoadingTables = false
        needsPassword = false
        errorMessage = nil
        useManualDatabaseInput = false
        useManualSchemaInput = false
    }

    public mutating func resetForDatabaseChange() {
        loadedDatabaseForSchemas = nil
        loadedKeyForTables = nil
        schemas = []
        tables = []
        isLoadingSchemas = false
        isLoadingTables = false
        errorMessage = nil
    }

    public var selectableDatabases: [AppDatabaseEntry] {
        let userDbs = databases.filter { !$0.isSystem && $0.accessible }
        if !userDbs.isEmpty { return userDbs }
        return databases.filter(\.accessible)
    }

    public var selectableSchemas: [AppSchemaNamespaceEntry] {
        schemas.filter { !$0.isSystem }
    }
}

/// Unified table candidate displayed in the single-table quick-compare picker.
public struct SchemaCompareTableChoice: Identifiable, Hashable, Sendable {
    public let id: String
    public let schemaName: String?
    public let tableName: String
    public let presenceLabel: String

    public var displayName: String {
        if let schemaName, !schemaName.isEmpty {
            return "\(schemaName).\(tableName)"
        }
        return tableName
    }
}

/// Full-width macOS menu dropdown control ensuring strict left/right edge alignment with `TextField`s.
struct SchemaCompareFullWidthMenuPicker<MenuContent: View>: View {
    let title: String
    let isPlaceholder: Bool
    let isMonospaced: Bool
    @ViewBuilder let menuContent: () -> MenuContent

    var body: some View {
        Menu {
            menuContent()
        } label: {
            HStack(spacing: 6) {
                Text(title)
                    .font(
                        isMonospaced
                            ? .system(size: 12, design: .monospaced)
                            : .system(size: 12)
                    )
                    .foregroundStyle(isPlaceholder ? SemanticTokens.tertiaryText : SemanticTokens.primaryText)
                    .lineLimit(1)
                    .truncationMode(.middle)
                Spacer(minLength: 4)
                Image(systemName: "chevron.up.chevron.down")
                    .font(.system(size: 9.5, weight: .semibold))
                    .foregroundStyle(SemanticTokens.secondaryText)
            }
            .padding(.horizontal, 9)
            .padding(.vertical, 5)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(SemanticTokens.controlSurface, in: RoundedRectangle(cornerRadius: 6))
            .overlay(
                RoundedRectangle(cornerRadius: 6)
                    .strokeBorder(SemanticTokens.borderDefault, lineWidth: 0.75)
            )
            .contentShape(Rectangle())
        }
        .menuStyle(.borderlessButton)
        .menuIndicator(.hidden)
        .frame(maxWidth: .infinity)
    }
}
