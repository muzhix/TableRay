import Foundation

/// Aggregated window/application close protection summary (`blueprint.md §5.2, §9.1`, `M4-09`).
/// Prevents nested AppKit sheets when multiple tabs have uncommitted drafts or active transactions.
public struct WindowCloseGuardSummary: Sendable, Equatable {
    public let editDraftTables: [String]
    public let schemaDraftTables: [String]
    public let activeTransactionTabs: [String]
    public let dirtySqlTabs: [String]

    public var requiresBlockingDecision: Bool {
        !editDraftTables.isEmpty
            || !schemaDraftTables.isEmpty
            || !activeTransactionTabs.isEmpty
            || !dirtySqlTabs.isEmpty
    }

    /// True when any SQL tab holds an open or aborted transaction (`InTransaction` / `InTransactionAborted`).
    /// Under this state, TableRay MUST only offer "回滚并关闭" or "取消", NEVER silent commit.
    public var hasActiveTransaction: Bool {
        !activeTransactionTabs.isEmpty
    }

    public var primaryConfirmActionTitle: String {
        if hasActiveTransaction {
            return "回滚活动事务并放弃暂存关闭"
        }
        return "放弃未提交内容并关闭"
    }

    public var detailLines: [String] {
        var lines: [String] = []
        if !activeTransactionTabs.isEmpty {
            let names = activeTransactionTabs.joined(separator: "、")
            lines.append(
                "• 活动/中止事务标签（\(activeTransactionTabs.count)）：\(names) — 关闭将执行 ROLLBACK，绝不静默提交。"
            )
        }
        if !editDraftTables.isEmpty {
            lines.append("• 未提交行编辑草稿（\(editDraftTables.count)）：\(editDraftTables.joined(separator: "、"))")
        }
        if !schemaDraftTables.isEmpty {
            lines.append("• 未执行表结构草稿（\(schemaDraftTables.count)）：\(schemaDraftTables.joined(separator: "、"))")
        }
        if !dirtySqlTabs.isEmpty {
            lines.append("• 未保存 SQL 标签（\(dirtySqlTabs.count)）：\(dirtySqlTabs.joined(separator: "、"))")
        }
        return lines
    }

    /// Inspects all open tabs in a workspace window and summarizes every close-blocking hazard.
    public static func evaluate(tabs: [WorkspaceTabItem]) -> WindowCloseGuardSummary {
        var editDrafts: [String] = []
        var schemaDrafts: [String] = []
        var activeTxs: [String] = []
        var dirtySqls: [String] = []

        for tab in tabs {
            switch tab {
            case let .table(tableTab):
                if tableTab.editDraft.hasChanges {
                    editDrafts.append(tableTab.target.objectName)
                }
                if tableTab.schemaDraft.hasChanges {
                    schemaDrafts.append(tableTab.target.objectName)
                }
            case let .sql(sqlTab):
                if sqlTab.transactionState == .inTransaction || sqlTab.transactionState == .inTransactionAborted {
                    activeTxs.append(sqlTab.title)
                } else if sqlTab.isDirty {
                    dirtySqls.append(sqlTab.title)
                }
            }
        }

        return WindowCloseGuardSummary(
            editDraftTables: editDrafts,
            schemaDraftTables: schemaDrafts,
            activeTransactionTabs: activeTxs,
            dirtySqlTabs: dirtySqls
        )
    }
}
