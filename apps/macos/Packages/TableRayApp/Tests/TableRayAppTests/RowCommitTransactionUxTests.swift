import Foundation
import XCTest
@testable import TableRayApp

final class RowCommitTransactionUxTests: XCTestCase {
    private func makeTarget(
        connId: String = "conn_dev",
        database: String = "demo_db",
        schema: String? = nil,
        table: String = "orders"
    ) -> AppObjectIdentity {
        AppObjectIdentity(
            connectionId: connId,
            configRevision: 1,
            accountContext: "dev_user",
            database: database,
            schema: schema,
            objectType: .table,
            objectName: table
        )
    }

    private func makeVerification(
        id: String,
        scope: AppVerificationScope
    ) -> AppVerificationItem {
        AppVerificationItem(
            verificationId: id,
            sourceRefId: "plan_test",
            scope: scope,
            expectedSummaryJson: "{}",
            resolutionNote: nil,
            createdAt: "2026-12-28T00:00:00Z",
            resolvedAt: nil
        )
    }

    func testRowCommitRouterDirectApplyForStandardWithoutGates() {
        let target = makeTarget()
        let route = RowCommitRouter.decideRoute(
            safetyProfile: .standard,
            target: target,
            openVerifications: []
        )
        XCTAssertEqual(route, .directApply)
    }

    func testRowCommitRouterRequiresConfirmationForProtectedProfile() {
        let target = makeTarget()
        let route = RowCommitRouter.decideRoute(
            safetyProfile: .protected,
            target: target,
            openVerifications: []
        )
        XCTAssertEqual(route, .requireConfirmation(reason: .protectedProfile))
    }

    func testRowCommitRouterBlocksObjectVerificationBeforeDirectApply() {
        let target = makeTarget()
        let objVerif = makeVerification(id: "ver_obj_1", scope: .object(target: target))
        let route = RowCommitRouter.decideRoute(
            safetyProfile: .standard,
            target: target,
            openVerifications: [objVerif]
        )
        XCTAssertEqual(route, .requireConfirmation(reason: .objectVerificationBlocked))
    }

    func testRowCommitRouterRequiresConfirmationForOpenDatabaseVerification() {
        let target = makeTarget()
        let dbVerif = makeVerification(
            id: "ver_db_1",
            scope: .database(connectionId: "conn_dev", database: "demo_db")
        )
        let route = RowCommitRouter.decideRoute(
            safetyProfile: .standard,
            target: target,
            openVerifications: [dbVerif]
        )
        XCTAssertEqual(route, .requireConfirmation(reason: .databaseVerificationPending))
    }

    func testRowCommitRouterIgnoresUnrelatedTableOrDatabaseVerification() {
        let target = makeTarget(database: "demo_db", table: "orders")
        let otherTable = makeTarget(database: "demo_db", table: "customers")
        let otherDbVerif = makeVerification(
            id: "ver_db_other",
            scope: .database(connectionId: "conn_dev", database: "other_db")
        )
        let otherObjVerif = makeVerification(id: "ver_obj_other", scope: .object(target: otherTable))

        let route = RowCommitRouter.decideRoute(
            safetyProfile: .standard,
            target: target,
            openVerifications: [otherDbVerif, otherObjVerif]
        )
        XCTAssertEqual(route, .directApply)
    }

    private func makeMySqlMixedPlan() -> AppRowChangePlan {
        let mysqlTarget = makeTarget(database: "sales", schema: nil, table: "orders")
        let rowId = AppRowIdentity(
            target: mysqlTarget,
            pkValues: [AppNamedTypedValue(columnName: "id", value: .int64(1001))]
        )
        let insertStep = AppRowPlanStep.insert(
            AppRowInsertDraft(
                clientRowKey: "ins_1",
                cells: [
                    AppNamedTypedValue(columnName: "id", value: .dbDefault),
                    AppNamedTypedValue(columnName: "order_no", value: .text("O'Reilly-01")),
                    AppNamedTypedValue(columnName: "amount", value: .decimal(raw: "128.50", scale: 2)),
                    AppNamedTypedValue(columnName: "note", value: .null),
                ]
            )
        )
        let updateStep = AppRowPlanStep.update(
            AppRowUpdateDraft(
                rowIdentity: rowId,
                loadedOriginalCells: [AppNamedTypedValue(columnName: "status", value: .text("pending"))],
                changedCells: [AppNamedTypedValue(columnName: "status", value: .text("paid"))]
            )
        )
        let deleteStep = AppRowPlanStep.delete(
            AppRowDeleteDraft(rowIdentity: rowId, loadedOriginalCells: [])
        )
        return AppRowChangePlan(
            planId: "preview_only",
            target: mysqlTarget,
            baseSchemaDigest: "digest",
            steps: [insertStep, updateStep, deleteStep],
            insertCount: 1,
            updateCount: 1,
            deleteCount: 1,
            changedCellCount: 4,
            previewSql: [
                "INSERT INTO `sales`.`orders` (`order_no`, `amount`, `note`) VALUES (?, ?, NULL);",
                "UPDATE `sales`.`orders` SET `status` = ? WHERE `id` = ?;",
                "DELETE FROM `sales`.`orders` WHERE `id` = ?;",
            ],
            readablePreviewSql: [
                "INSERT INTO `sales`.`orders` (`order_no`, `amount`, `note`) VALUES ('O''Reilly-01', 128.50, NULL);",
                "UPDATE `sales`.`orders` SET `status` = 'paid' WHERE `id` = 1001;",
                "DELETE FROM `sales`.`orders` WHERE `id` = 1001;",
            ],
            requiresProtectedConfirmation: false,
            protectedTargetLabel: "sales",
            unacknowledgedDbVerifications: [],
            createdAt: "2026-12-28T00:00:00Z"
        )
    }

    func testSqlPreviewFormatterRendersMySqlReadableAndParameterizedSql() {
        let plan = makeMySqlMixedPlan()
        let readable = RowChangeSqlPreviewFormatter.renderSql(
            plan: plan,
            mode: .readableValues
        )
        let expectedInsert =
            "INSERT INTO `sales`.`orders` (`order_no`, `amount`, `note`) "
                + "VALUES ('O''Reilly-01', 128.50, NULL);"
        XCTAssertTrue(readable.contains(expectedInsert))
        XCTAssertTrue(readable.contains("UPDATE `sales`.`orders` SET `status` = 'paid' WHERE `id` = 1001;"))
        XCTAssertTrue(readable.contains("DELETE FROM `sales`.`orders` WHERE `id` = 1001;"))

        let parameterized = RowChangeSqlPreviewFormatter.renderSql(
            plan: plan,
            mode: .parameterized
        )
        XCTAssertEqual(parameterized, plan.previewSql.joined(separator: "\n"))
    }

    func testSqlPreviewFormatterRendersPostgresDefaultValuesInsert() {
        let pgTarget = makeTarget(database: "sales", schema: "public", table: "orders")
        let pgPlan = AppRowChangePlan(
            planId: "preview_only",
            target: pgTarget,
            baseSchemaDigest: "digest",
            steps: [
                .insert(
                    AppRowInsertDraft(
                        clientRowKey: "ins_pg",
                        cells: [AppNamedTypedValue(columnName: "id", value: .dbDefault)]
                    )
                ),
            ],
            insertCount: 1,
            updateCount: 0,
            deleteCount: 0,
            changedCellCount: 0,
            previewSql: ["INSERT INTO \"public\".\"orders\" DEFAULT VALUES;"],
            readablePreviewSql: ["INSERT INTO \"public\".\"orders\" DEFAULT VALUES;"],
            requiresProtectedConfirmation: false,
            protectedTargetLabel: "sales",
            unacknowledgedDbVerifications: [],
            createdAt: "2026-12-28T00:00:00Z"
        )
        let pgReadable = RowChangeSqlPreviewFormatter.renderSql(
            plan: pgPlan,
            mode: .readableValues
        )
        XCTAssertEqual(pgReadable, "INSERT INTO \"public\".\"orders\" DEFAULT VALUES;")
    }

    func testHighlightedSqlProducesNonEmptyAttributedString() {
        let sql = "UPDATE `sales`.`orders` SET `status` = 'paid' WHERE `id` = 1001;"
        let highlighted = RowChangeSqlPreviewFormatter.highlightedSql(sql, engineKind: .mysql)
        XCTAssertEqual(String(highlighted.characters), sql)
    }
}
