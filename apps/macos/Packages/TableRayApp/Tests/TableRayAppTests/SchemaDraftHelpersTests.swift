import XCTest
@testable import TableRayApp

final class SchemaDraftHelpersTests: XCTestCase {
    private func sampleMysqlColumn(
        name: String = "updated_at",
        dataType: String = "datetime(6)",
        nullable: Bool = false,
        defaultValue: AppColumnDefaultKind = .expression("CURRENT_TIMESTAMP(6)"),
        isPrimaryKey: Bool = false,
        autoIncrement: Bool = false,
        onUpdate: String? = "CURRENT_TIMESTAMP(6)",
        comment: String? = "更新时间"
    ) -> AppColumnSchemaSpec {
        AppColumnSchemaSpec(
            ordinal: 1,
            name: name,
            dataType: dataType,
            nullable: nullable,
            defaultValue: defaultValue,
            isPrimaryKey: isPrimaryKey,
            comment: comment,
            dialectMeta: .mysql(
                charset: nil,
                collation: nil,
                autoIncrement: autoIncrement,
                onUpdateExpression: onUpdate,
                generationExpression: nil,
                generationKind: nil,
                extraRaw: ""
            )
        )
    }

    func testParseDefaultValueDistinguishesNullLiteralsAndExpressions() {
        XCTAssertEqual(SchemaDraftHelpers.parseDefaultValue("", dialect: .mysql84), .none)
        XCTAssertEqual(SchemaDraftHelpers.parseDefaultValue("  NULL ", dialect: .mysql84), .null)
        XCTAssertEqual(
            SchemaDraftHelpers.parseDefaultValue("CURRENT_TIMESTAMP(6)", dialect: .mysql84),
            .expression("CURRENT_TIMESTAMP(6)")
        )
        XCTAssertEqual(
            SchemaDraftHelpers.parseDefaultValue("gen_random_uuid()", dialect: .postgres17),
            .expression("gen_random_uuid()")
        )
        XCTAssertEqual(
            SchemaDraftHelpers.parseDefaultValue("'active'::text", dialect: .postgres17),
            .expression("'active'::text")
        )
        XCTAssertEqual(
            SchemaDraftHelpers.parseDefaultValue("pending", dialect: .mysql84),
            .literal("pending")
        )
    }

    func testApplyColumnAlterSetsDiffFlagsPreservesMysqlExtrasAndCleansNoOp() {
        let orig = sampleMysqlColumn(autoIncrement: true, onUpdate: "CURRENT_TIMESTAMP(6)")
        var draft = TableSchemaDraftState()

        SchemaDraftHelpers.applyColumnAlter(in: &draft, original: orig) { alter in
            alter.comment = "修改后的注释"
        }

        XCTAssertEqual(draft.alterColumns.count, 1)
        let alter = draft.alterColumns[0]
        XCTAssertTrue(alter.commentChanged)
        XCTAssertFalse(alter.dataTypeChanged)
        XCTAssertFalse(alter.nullableChanged)
        XCTAssertFalse(alter.defaultChanged)
        XCTAssertTrue(alter.preserveAutoIncrement)
        XCTAssertEqual(alter.preserveOnUpdate, "CURRENT_TIMESTAMP(6)")

        // Reverting back to original comment must drop the no-op alter entry
        SchemaDraftHelpers.applyColumnAlter(in: &draft, original: orig) { alter in
            alter.comment = "更新时间"
        }
        XCTAssertTrue(draft.alterColumns.isEmpty)
        XCTAssertFalse(draft.hasChanges)
    }

    func testDropAndRemoveColumnReconcilesDraftIndexesAndBlocksPrimaryKey() {
        let pkCol = sampleMysqlColumn(name: "id", dataType: "bigint unsigned", isPrimaryKey: true)
        let normalCol = sampleMysqlColumn(name: "email", dataType: "varchar(128)", isPrimaryKey: false)
        var draft = TableSchemaDraftState()
        let added = AppDraftAddColumn(name: "tenant_id", dataType: "bigint")
        draft.addColumns.append(added)
        draft.addIndexes.append(
            AppDraftAddIndex(
                name: "idx_mixed",
                keyParts: [
                    AppDraftIndexKeyPart(columnName: "email"),
                    AppDraftIndexKeyPart(columnName: "tenant_id"),
                ]
            )
        )

        XCTAssertFalse(SchemaDraftHelpers.toggleDropColumn(in: &draft, column: pkCol))
        XCTAssertTrue(SchemaDraftHelpers.toggleDropColumn(in: &draft, column: normalCol))
        XCTAssertEqual(draft.addIndexes[0].keyParts.map(\.columnName), ["tenant_id"])

        SchemaDraftHelpers.removeAddedColumn(in: &draft, id: added.id)
        XCTAssertTrue(draft.addIndexes[0].keyParts.isEmpty)
    }

    func testRevertStepClearsSpecificColumnOrIndexChange() {
        var draft = TableSchemaDraftState()
        draft.addColumns.append(AppDraftAddColumn(name: "note", dataType: "text"))
        draft.dropIndexes.append("idx_old")

        draft.revertStep(kind: .addColumn, targetName: "note")
        XCTAssertTrue(draft.addColumns.isEmpty)
        XCTAssertEqual(draft.dropIndexes, ["idx_old"])

        draft.revertStep(kind: .dropIndex, targetName: "idx_old")
        XCTAssertFalse(draft.hasChanges)
    }

    func testCloseProtectionDistinguishesSchemaDraftFromRowEditDraft() {
        var schemaDraft = TableSchemaDraftState()
        schemaDraft.addColumns.append(AppDraftAddColumn(name: "tag", dataType: "varchar(32)"))

        let decision = CloseProtectionGuard.evaluateTableTabClose(
            tabTitle: "orders",
            editDraft: TableEditDraft(),
            schemaDraft: schemaDraft
        )
        XCTAssertEqual(
            decision,
            .requireSchemaDraftDecision(tabTitle: "orders", changeSummary: "+1 列")
        )
    }
}
