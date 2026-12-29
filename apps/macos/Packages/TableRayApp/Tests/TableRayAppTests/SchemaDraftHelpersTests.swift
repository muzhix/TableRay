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

    func testSchemaCharsetCatalogStringDetectionAndLinkedCollations() {
        XCTAssertTrue(SchemaCharsetCatalog.supportsCharsetOrCollation(dataType: "varchar(64)", dialect: .mysql84))
        XCTAssertTrue(SchemaCharsetCatalog.supportsCharsetOrCollation(dataType: "mediumtext", dialect: .mysql84))
        XCTAssertFalse(SchemaCharsetCatalog.supportsCharsetOrCollation(dataType: "bigint unsigned", dialect: .mysql84))
        XCTAssertFalse(SchemaCharsetCatalog.supportsCharsetOrCollation(dataType: "datetime(6)", dialect: .mysql84))
        XCTAssertTrue(
            SchemaCharsetCatalog.supportsCharsetOrCollation(dataType: "character varying(64)", dialect: .postgres17)
        )
        XCTAssertFalse(SchemaCharsetCatalog.supportsCharsetOrCollation(dataType: "numeric(20,6)", dialect: .postgres17))

        XCTAssertEqual(SchemaCharsetCatalog.mysqlDefaultCollation(forCharset: "utf8mb4"), "utf8mb4_0900_ai_ci")
        XCTAssertEqual(SchemaCharsetCatalog.mysqlDefaultCollation(forCharset: "ascii"), "ascii_general_ci")
        XCTAssertTrue(SchemaCharsetCatalog.mysqlCollations(forCharset: "ascii").contains("ascii_bin"))
        XCTAssertFalse(SchemaCharsetCatalog.mysqlCollations(forCharset: "ascii").contains("utf8mb4_bin"))

        let tableMeta = AppDialectTableMeta.mysql(
            engine: "InnoDB",
            charset: "utf8mb4",
            collation: "utf8mb4_0900_ai_ci",
            rowFormat: "Dynamic",
            autoIncrement: 10,
            isPartitioned: false
        )
        XCTAssertTrue(
            SchemaCharsetCatalog.isColumnCharsetInherited(
                colCharset: "utf8mb4",
                colCollation: "utf8mb4_0900_ai_ci",
                tableMeta: tableMeta
            )
        )
        XCTAssertFalse(
            SchemaCharsetCatalog.isColumnCharsetInherited(
                colCharset: "utf8mb4",
                colCollation: "utf8mb4_bin",
                tableMeta: tableMeta
            )
        )
    }

    private func sampleMysqlSnapshot() -> AppTableSchemaSnapshot {
        AppTableSchemaSnapshot(
            identity: AppObjectIdentity(
                connectionId: "conn_1",
                configRevision: 1,
                accountContext: "dev",
                database: "sales_dev",
                schema: nil,
                objectType: .table,
                objectName: "orders"
            ),
            dialect: .mysql84,
            dialectVersion: "8.4.4",
            snapshotRevision: 1,
            schemaDigest: "0123456789abcdef0123456789abcdef",
            capturedAt: "2026-12-29T00:00:00Z",
            comment: "旧注释",
            columns: [],
            indexes: [],
            foreignKeys: [],
            checkConstraints: [],
            triggers: [],
            tableMeta: .mysql(
                engine: "InnoDB",
                charset: "utf8mb4",
                collation: "utf8mb4_0900_ai_ci",
                rowFormat: "Dynamic",
                autoIncrement: 10,
                isPartitioned: false
            ),
            rawDdl: "",
            uncoveredItems: []
        )
    }

    func testBuildTableAlterDraftProducesMinimalDiff() {
        let snapshot = sampleMysqlSnapshot()

        let noOp = SchemaCharsetCatalog.buildTableAlterDraft(
            snapshot: snapshot,
            input: TablePropertiesFormInput(
                newName: "orders",
                comment: "旧注释",
                engine: "InnoDB",
                charset: "utf8mb4",
                collation: "utf8mb4_0900_ai_ci",
                convertExistingColumns: false,
                rowFormat: "DYNAMIC",
                autoIncrementText: "10"
            )
        )
        XCTAssertNil(noOp)

        let changed = SchemaCharsetCatalog.buildTableAlterDraft(
            snapshot: snapshot,
            input: TablePropertiesFormInput(
                newName: "orders_v2",
                comment: "新注释",
                engine: "InnoDB",
                charset: "utf8mb4",
                collation: "utf8mb4_unicode_ci",
                convertExistingColumns: true,
                rowFormat: "DYNAMIC",
                autoIncrementText: "500"
            )
        )
        XCTAssertEqual(changed?.newName, "orders_v2")
        XCTAssertEqual(changed?.commentChanged, true)
        XCTAssertEqual(changed?.comment, "新注释")
        XCTAssertNil(changed?.engine)
        XCTAssertEqual(changed?.charset, "utf8mb4")
        XCTAssertEqual(changed?.collation, "utf8mb4_unicode_ci")
        XCTAssertEqual(changed?.convertExistingColumns, true)
        XCTAssertNil(changed?.rowFormat)
        XCTAssertEqual(changed?.autoIncrement, 500)
    }
}

final class SchemaRenameAndDdlDetectorTests: XCTestCase {
    func testUniqueTabRegistryRenameTableTabUpdatesIdTargetAndActiveTab() {
        var registry = UniqueTabRegistry()
        let oldTarget = AppObjectIdentity(
            connectionId: "conn_1",
            configRevision: 1,
            accountContext: "dev",
            database: "sales_dev",
            schema: nil,
            objectType: .table,
            objectName: "orders"
        )
        let (oldTabId, _) = registry.openOrFocusTable(oldTarget)
        XCTAssertEqual(registry.activeTabId, oldTabId)

        let newTarget = AppObjectIdentity(
            connectionId: "conn_1",
            configRevision: 1,
            accountContext: "dev",
            database: "sales_dev",
            schema: nil,
            objectType: .table,
            objectName: "orders_v2"
        )
        let newTabId = registry.renameTableTab(oldTabId: oldTabId, newTarget: newTarget)
        XCTAssertEqual(newTabId, "table:\(newTarget.id)")
        XCTAssertEqual(registry.activeTabId, newTabId)
        XCTAssertEqual(registry.tabs.count, 1)
        if case let .table(state) = registry.tabs[0] {
            XCTAssertEqual(state.target.objectName, "orders_v2")
            XCTAssertEqual(state.tabTitle, "orders_v2")
        } else {
            XCTFail("Expected table tab")
        }
    }

    func testSqlDdlChangeDetectorRecognizesSchemaMutationsOnly() {
        XCTAssertTrue(SqlDdlChangeDetector.containsSchemaMutation("ALTER TABLE `orders` ADD COLUMN note text;"))
        XCTAssertTrue(SqlDdlChangeDetector.containsSchemaMutation("create\n  unique\tindex idx_a on orders(a);"))
        XCTAssertTrue(SqlDdlChangeDetector.containsSchemaMutation("COMMENT ON COLUMN public.orders.id IS 'pk';"))
        XCTAssertFalse(SqlDdlChangeDetector.containsSchemaMutation("SELECT * FROM orders WHERE id = 1;"))
        XCTAssertFalse(SqlDdlChangeDetector.containsSchemaMutation("UPDATE orders SET status = 'paid';"))
        XCTAssertTrue(SqlDdlChangeDetector.containsTableCatalogMutation("RENAME TABLE orders TO orders_v2;"))
        XCTAssertTrue(SqlDdlChangeDetector.containsTableCatalogMutation("ALTER TABLE orders RENAME TO orders_v2;"))
        XCTAssertFalse(SqlDdlChangeDetector.containsTableCatalogMutation("ALTER TABLE orders ADD COLUMN x int;"))
    }
}
