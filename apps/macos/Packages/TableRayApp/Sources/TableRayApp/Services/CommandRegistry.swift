import Foundation

public enum CommandID: String, Sendable, CaseIterable, Identifiable {
    case quickOpen
    case toggleRowInspector
    case cancelActiveRun
    case refreshTable
    case copySelectedCell
    case saveLocalOnly
    case exportData
    case exportDatabaseSql
    case openTaskCenter
    case schemaCompare
    case dismissLayer

    public var id: String { rawValue }
}

/// Focus and runtime context used to evaluate command enablement identically across all entry points.
public struct CommandFocusContext: Sendable, Equatable {
    public let isEditingText: Bool
    public let hasActiveObject: Bool
    public let hasActiveDatabase: Bool
    public let hasSelectedCell: Bool
    public let isRunInFlight: Bool
    public let isQuickOpenPresented: Bool
    public let isInspectorOpen: Bool
    public let hasSavableLocalFile: Bool

    public init(
        isEditingText: Bool = false,
        hasActiveObject: Bool = false,
        hasActiveDatabase: Bool = false,
        hasSelectedCell: Bool = false,
        isRunInFlight: Bool = false,
        isQuickOpenPresented: Bool = false,
        isInspectorOpen: Bool = false,
        hasSavableLocalFile: Bool = false
    ) {
        self.isEditingText = isEditingText
        self.hasActiveObject = hasActiveObject
        self.hasActiveDatabase = hasActiveDatabase
        self.hasSelectedCell = hasSelectedCell
        self.isRunInFlight = isRunInFlight
        self.isQuickOpenPresented = isQuickOpenPresented
        self.isInspectorOpen = isInspectorOpen
        self.hasSavableLocalFile = hasSavableLocalFile
    }
}

/// Unified descriptor driving menus, toolbar buttons, shortcuts, and `⌘K` search (DESIGN.md §6.1).
public struct CommandDescriptor: Sendable, Equatable, Identifiable {
    public let id: CommandID
    public let title: String
    public let shortcutDisplay: String
    public let isEnabled: Bool
    public let disabledReason: String?
    public let mutatesDatabase: Bool

    public init(
        id: CommandID,
        title: String,
        shortcutDisplay: String,
        isEnabled: Bool,
        disabledReason: String?,
        mutatesDatabase: Bool = false
    ) {
        self.id = id
        self.title = title
        self.shortcutDisplay = shortcutDisplay
        self.isEnabled = isEnabled
        self.disabledReason = disabledReason
        self.mutatesDatabase = mutatesDatabase
    }
}

/// Single source of truth for command resolution across the entire macOS shell.
public enum CommandRegistry {
    public static func resolveAll(context: CommandFocusContext) -> [CommandDescriptor] {
        CommandID.allCases.map { resolve($0, context: context) }
    }

    public static func resolve(_ commandId: CommandID, context: CommandFocusContext) -> CommandDescriptor {
        switch commandId {
        case .quickOpen:
            CommandDescriptor(
                id: .quickOpen,
                title: "快速打开对象与命令",
                shortcutDisplay: "⌘K",
                isEnabled: true,
                disabledReason: nil
            )
        case .toggleRowInspector:
            resolveToggleInspector(context: context)
        case .cancelActiveRun:
            CommandDescriptor(
                id: .cancelActiveRun,
                title: "停止当前查询",
                shortcutDisplay: "⌘.",
                isEnabled: context.isRunInFlight,
                disabledReason: context.isRunInFlight ? nil : "当前无正在运行的查询。"
            )
        case .refreshTable:
            CommandDescriptor(
                id: .refreshTable,
                title: "刷新当前对象",
                shortcutDisplay: "⌘R",
                isEnabled: context.hasActiveObject && !context.isRunInFlight,
                disabledReason: context.hasActiveObject ? nil : "请先打开一个数据对象。"
            )
        case .copySelectedCell:
            CommandDescriptor(
                id: .copySelectedCell,
                title: "精确复制单元格原始值",
                shortcutDisplay: "⌘C",
                isEnabled: context.hasSelectedCell,
                disabledReason: context.hasSelectedCell ? nil : "请先选中单元格。"
            )
        case .saveLocalOnly, .exportData, .exportDatabaseSql, .openTaskCenter, .schemaCompare:
            resolveTransferOrFileCommand(commandId, context: context)
        case .dismissLayer:
            resolveDismissLayer(context: context)
        }
    }

    private static func resolveTransferOrFileCommand(
        _ commandId: CommandID,
        context: CommandFocusContext
    ) -> CommandDescriptor {
        switch commandId {
        case .saveLocalOnly: resolveSaveLocalOnly(context: context)
        case .exportData: resolveExportData(context: context)
        case .exportDatabaseSql: resolveExportDatabaseSql(context: context)
        case .openTaskCenter: resolveOpenTaskCenter()
        default: resolveSchemaCompare()
        }
    }

    private static func resolveSaveLocalOnly(context: CommandFocusContext) -> CommandDescriptor {
        CommandDescriptor(
            id: .saveLocalOnly,
            title: "保存本地文件",
            shortcutDisplay: "⌘S",
            isEnabled: context.hasSavableLocalFile,
            disabledReason: context.hasSavableLocalFile
                ? nil
                : "⌘S 仅保存本地 SQL 文件或草稿，绝不向数据库提交写入。",
            mutatesDatabase: false
        )
    }

    private static func resolveExportData(context: CommandFocusContext) -> CommandDescriptor {
        CommandDescriptor(
            id: .exportData,
            title: "导出数据 / SQL 脚本…",
            shortcutDisplay: "⌘⇧E",
            isEnabled: context.hasActiveObject,
            disabledReason: context.hasActiveObject ? nil : "请先打开一个表或查询结果标签。",
            mutatesDatabase: false
        )
    }

    private static func resolveExportDatabaseSql(context: CommandFocusContext) -> CommandDescriptor {
        CommandDescriptor(
            id: .exportDatabaseSql,
            title: "批量导出当前库多表 SQL…",
            shortcutDisplay: "",
            isEnabled: context.hasActiveDatabase,
            disabledReason: context.hasActiveDatabase ? nil : "请先选择或连接到目标数据库。",
            mutatesDatabase: false
        )
    }

    private static func resolveOpenTaskCenter() -> CommandDescriptor {
        CommandDescriptor(
            id: .openTaskCenter,
            title: "打开任务中心与待核实项",
            shortcutDisplay: "⌘⇧J",
            isEnabled: true,
            disabledReason: nil,
            mutatesDatabase: false
        )
    }

    private static func resolveSchemaCompare() -> CommandDescriptor {
        CommandDescriptor(
            id: .schemaCompare,
            title: "跨环境结构比较…",
            shortcutDisplay: "⌘⇧D",
            isEnabled: true,
            disabledReason: nil,
            mutatesDatabase: false
        )
    }

    private static func resolveToggleInspector(context: CommandFocusContext) -> CommandDescriptor {
        let enabled = context.hasSelectedCell && !context.isEditingText
        let reason: String? = if context.isEditingText {
            "输入状态下空格键用于输入空格，不切换行检查器。"
        } else if !context.hasSelectedCell {
            "请先在数据网格中选中一行。"
        } else {
            nil
        }
        return CommandDescriptor(
            id: .toggleRowInspector,
            title: context.isInspectorOpen ? "收起行检查器" : "展开整行检查器",
            shortcutDisplay: "Space",
            isEnabled: enabled,
            disabledReason: reason
        )
    }

    private static func resolveDismissLayer(context: CommandFocusContext) -> CommandDescriptor {
        let canDismiss = context.isQuickOpenPresented || context.isInspectorOpen || context.isEditingText
        return CommandDescriptor(
            id: .dismissLayer,
            title: "退出当前层",
            shortcutDisplay: "Esc",
            isEnabled: canDismiss,
            disabledReason: canDismiss ? nil : "当前无可退出的弹层。"
        )
    }
}
