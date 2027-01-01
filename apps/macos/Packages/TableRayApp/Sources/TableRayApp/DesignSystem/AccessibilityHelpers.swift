import Foundation

/// Deterministic VoiceOver accessibility label builders shared across AppKit grids,
/// menu bar status item, and the cross-environment Schema Compare workspace (`DESIGN.md §8.1`, `M5-09`).
public enum AccessibilityHelpers {
    /// Builds a VoiceOver label for a data-grid cell:
    /// `"列名 <name>，值 <NULL / 空字符串 / 已省略 / raw>，草稿 <state>"`.
    public static func gridCellDescription(
        columnName: String,
        value: AppTypedValue,
        draftBadge: DraftCellBadgeKind?
    ) -> String {
        let spokenValue = spokenTypedValue(value)
        if let draftBadge {
            return "列 \(columnName)，\(spokenValue)，草稿状态 \(spokenDraftBadge(draftBadge))"
        }
        return "列 \(columnName)，\(spokenValue)"
    }

    /// Builds a VoiceOver label for the Schema Compare direction lock bar.
    public static func schemaCompareDirectionDescription(
        desiredName: String,
        targetName: String
    ) -> String {
        "期望结构 \(desiredName) 到 准备修改 \(targetName)"
    }

    /// Builds a VoiceOver label for a Schema Compare diff item row.
    public static func schemaCompareDiffRowDescription(
        tableName: String,
        category: AppDiffCategory,
        summary: String,
        riskLevel: AppSchemaRiskLevel,
        isSelected: Bool
    ) -> String {
        let categoryWord = switch category {
        case .addition: "新增"
        case .modification: "修改"
        case .deletion: "删除"
        }
        let riskWord = switch riskLevel {
        case .low: "低风险"
        case .medium: "中风险"
        case .high: "高风险"
        }
        let checkedWord = isSelected ? "已勾选" : "未勾选"
        return "表 \(tableName)，\(categoryWord)，\(summary)，\(riskWord)，\(checkedWord)"
    }

    /// Builds a zero-secret VoiceOver description for the macOS menu bar status icon.
    public static func menuBarStatusDescription(for state: MenuBarStatusState) -> String {
        switch state {
        case .idle:
            "TableRay 菜单栏：空闲"
        case .busy:
            "TableRay 菜单栏：有查询或导出任务正在运行"
        case .attention:
            "TableRay 菜单栏：有待核实项或需要注意的状态"
        }
    }

    private static func spokenTypedValue(_ value: AppTypedValue) -> String {
        switch value {
        case .null:
            return "空值 NULL"
        case let .text(str) where str.isEmpty:
            return "空字符串"
        case let .unloaded(byteLen, _):
            return "已省略长内容，共 \(byteLen) 字节，按空格展开查看"
        default:
            let display = TypedValueFormatter.gridDisplay(for: value).text
            return "值 \(display)"
        }
    }

    private static func spokenDraftBadge(_ badge: DraftCellBadgeKind) -> String {
        switch badge {
        case .added: "新增行"
        case .addedEdited: "新增并已编辑"
        case .requiredMissing: "缺少必填项"
        case .modified: "已修改未提交"
        case .deleted: "标记待删除"
        case .conflict: "存在并发冲突"
        }
    }
}
