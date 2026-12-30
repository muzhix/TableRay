import Foundation
import Testing
@testable import TableRayApp

@Suite("M4: SSH Badges, CreateTable FFI, SQL Completion IME Guard & Window Close Guard")
struct M4FeaturesTests {
    @Test("AppConnectionProfile distinguishes remote plaintext vs SSH-encrypted tunnel plaintext")
    func sshAndTlsWarningLabels() {
        let base = AppConnectionProfile(
            connectionId: "conn_1",
            name: "Prod DB",
            groupName: "Prod",
            environmentTag: .prod,
            safetyProfile: .protected,
            dialect: .mysql84,
            host: "10.0.0.5",
            port: 3306,
            username: "app_ro",
            defaultDatabase: "sales",
            timezonePolicy: nil,
            tlsPolicy: .disabled,
            sshPolicy: .none,
            credentialRef: nil,
            configRevision: 1,
            updatedAt: "2026-12-29T00:00:00Z"
        )
        #expect(base.tlsWarningLabel == "明文传输")

        let overSsh = AppConnectionProfile(
            connectionId: "conn_2",
            name: "Prod via Bastion",
            groupName: "Prod",
            environmentTag: .prod,
            safetyProfile: .protected,
            dialect: .mysql84,
            host: "10.0.0.5",
            port: 3306,
            username: "app_ro",
            defaultDatabase: "sales",
            timezonePolicy: nil,
            tlsPolicy: .disabled,
            sshPolicy: .openSsh(
                bastionHost: "bastion.example.com",
                bastionPort: 22,
                bastionUser: "ops",
                identityFile: nil,
                credentialRef: nil
            ),
            credentialRef: nil,
            configRevision: 1,
            updatedAt: "2026-12-29T00:00:00Z"
        )
        #expect(overSsh.tlsWarningLabel == "SSH 隧道加密，隧道内明文")
    }

    @Test("SqlCompletionEngine suggests tables after FROM, resolves alias columns, and respects Chinese IME guard")
    func sqlCompletionAndImeGuard() {
        let tables = ["orders", "order_items", "users"]
        let cols: [String: [String]] = [
            "orders": ["id", "status", "total_amount", "created_at"],
            "users": ["id", "email"],
        ]

        // 1. After FROM -> table priority
        let sql1 = "SELECT * FROM ord"
        let items1 = SqlCompletionEngine.suggest(
            in: sql1,
            cursorUTF16: sql1.utf16.count,
            dialect: .mysql84,
            hasMarkedText: false,
            tables: tables,
            columnsByTable: cols
        )
        #expect(items1.first?.label == "orders")
        #expect(items1.first?.kind == .table)

        // 2. Alias column completion (`o.sta` with `FROM orders o`)
        let sql2 = "SELECT o.sta FROM orders o"
        let cursor2 = ("SELECT o.sta" as NSString).length
        let items2 = SqlCompletionEngine.suggest(
            in: sql2,
            cursorUTF16: cursor2,
            dialect: .postgres17,
            hasMarkedText: false,
            tables: tables,
            columnsByTable: cols
        )
        #expect(items2.map(\.label) == ["status"])
        #expect(items2.first?.detail == "orders")

        // 3. Chinese IME markedText active -> MUST return empty so IME Enter/Space is never hijacked
        let itemsIme = SqlCompletionEngine.suggest(
            in: sql1,
            cursorUTF16: sql1.utf16.count,
            dialect: .mysql84,
            hasMarkedText: true,
            tables: tables,
            columnsByTable: cols
        )
        #expect(itemsIme.isEmpty)
    }

    @Test("WindowCloseGuardSummary aggregates drafts and active transactions without offering silent commit")
    func windowCloseGuardAggregation() {
        let target = AppObjectIdentity(
            connectionId: "conn_1",
            configRevision: 1,
            accountContext: "dev@127.0.0.1",
            database: "sales",
            schema: nil,
            objectType: .table,
            objectName: "orders"
        )
        var tableState = TableTabDocumentState(target: target)
        tableState.schemaDraft.dropColumns.append("legacy_col")

        var sqlState = SqlTabDocumentState(title: "SQL 1", databaseName: "sales")
        sqlState.transactionState = .inTransactionAborted

        let summary = WindowCloseGuardSummary.evaluate(tabs: [.table(tableState), .sql(sqlState)])
        #expect(summary.requiresBlockingDecision)
        #expect(summary.hasActiveTransaction)
        #expect(summary.schemaDraftTables == ["orders"])
        #expect(summary.activeTransactionTabs == ["SQL 1"])
        #expect(summary.primaryConfirmActionTitle.contains("回滚"))
    }

    @Test("EngineClient M4 previewCreateTablePlan generates dialect-accurate DDL for MySQL 8.4 and PG 17")
    func createTableFfiPreviewRoundtrip() throws {
        let tempDir = FileManager.default.temporaryDirectory
            .appendingPathComponent("tableray-m4-test-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: tempDir, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: tempDir) }

        let client = try EngineClient(dataDir: tempDir)
        let draft = AppCreateTableDraft(
            target: AppObjectIdentity(
                connectionId: "conn_1",
                configRevision: 1,
                accountContext: "dev@127.0.0.1",
                database: "sales",
                schema: "public",
                objectType: .table,
                objectName: "m4_events"
            ),
            dialect: .postgres17,
            comment: "M4 事件表",
            columns: [
                AppDraftCreateColumn(
                    name: "id",
                    dataType: "bigint",
                    nullable: false,
                    isPrimaryKey: true,
                    autoIncrementOrIdentity: true
                ),
                AppDraftCreateColumn(
                    name: "code",
                    dataType: "varchar(32)",
                    nullable: false,
                    defaultValue: .literal("1")
                ),
            ]
        )

        let plan = try client.previewCreateTablePlan(draft: draft)
        #expect(plan.overallRisk == .low)
        #expect(plan.eligibility == AppDdlExecutionEligibility.directLowRisk)
        #expect(plan.combinedSql.contains("CREATE TABLE \"public\".\"m4_events\""))
        #expect(plan.combinedSql.contains("GENERATED BY DEFAULT AS IDENTITY"))
        #expect(plan.combinedSql.contains("DEFAULT '1'"))
        #expect(plan.combinedSql.contains("COMMENT ON TABLE"))
    }

    @Test("AppChannelPosture distinguishes SSH-encrypted inner plaintext from remote plaintext danger")
    func channelPostureDistinguishesSshFromRemotePlaintext() {
        let remotePlain = AppChannelPosture.evaluate(
            tlsPolicy: .disabled,
            sshPolicy: .none,
            isLocalHost: false
        )
        #expect(remotePlain == .remotePlaintext)
        #expect(remotePlain.label == "明文传输")

        let sshInnerPlain = AppChannelPosture.evaluate(
            tlsPolicy: .disabled,
            sshPolicy: .openSsh(
                bastionHost: "bastion.internal",
                bastionPort: 22,
                bastionUser: "ops",
                identityFile: nil,
                credentialRef: nil
            ),
            isLocalHost: false
        )
        #expect(sshInnerPlain == .sshEncryptedInnerPlaintext)
        #expect(sshInnerPlain.label == "SSH 隧道加密，隧道内明文")
        #expect(sshInnerPlain.compactLabel == "SSH 隧道")
    }

    @Test("ImportWizardSheet quoted header parser preserves embedded delimiters and escaped quotes")
    func importHeaderParserRespectsQuotes() {
        let cols = ImportWizardSheet.parseCsvLineRespectingQuotes(
            #"id,"order, title","note ""vip""",amount"#,
            delimiter: ","
        )
        #expect(cols == ["id", "order, title", #"note "vip""#, "amount"])
    }

    @Test("WindowCloseGuardSummary aggregates running background import/script jobs across windows")
    func windowCloseGuardIncludesRunningBackgroundJobs() {
        let runningImport = AppTaskJobRecord(
            taskId: "task_1",
            taskKind: .importData,
            connectionId: "conn_1",
            planId: nil,
            scopeSummary: "CSV 导入 → sales.orders",
            status: .running,
            progress: AppTaskProgress(
                rowsProcessed: 500,
                totalRowsEstimate: 2000,
                bytesWritten: 0,
                elapsedMs: 120,
                phaseLabel: "已提交第 1 批"
            ),
            startedAt: "2026-12-29T00:00:00Z",
            finishedAt: nil
        )
        let summary = WindowCloseGuardSummary.evaluate(tabs: [], runningTasks: [runningImport])
        #expect(summary.requiresBlockingDecision)
        #expect(summary.runningBackgroundTasks == ["CSV 导入 → sales.orders"])

        let combined = WindowCloseGuardSummary.aggregate([summary])
        #expect(combined.requiresBlockingDecision)
        #expect(combined.primaryConfirmActionTitle.contains("取消运行中任务"))
    }

    @Test("AppEngineError localizedDescription surfaces uiDetail instead of NSError fallback")
    func appEngineErrorLocalizedDescriptionSurfacesUiDetail() {
        let error: Error = AppEngineError(
            category: .conflict,
            uiDetail: "目标表 sales_dev.test_table 已存在，无法重复创建。",
            nextAction: "请更换新表名或直接打开已有表进行结构修改。"
        )
        #expect(error.localizedDescription.contains("目标表 sales_dev.test_table 已存在"))
        #expect(!error.localizedDescription.contains("TableRayApp.AppEngineError"))
    }

    @Test("AppDraftCreateColumn aligns NOT NULL toggle semantics with structure grid")
    func createTableColumnNotNullSemantics() {
        var col = AppDraftCreateColumn(name: "age", dataType: "int")
        #expect(col.nullable)
        #expect(!col.isNotNull)
        #expect(!col.isNotNullLocked)

        col.isNotNull = true
        #expect(!col.nullable)
        #expect(col.isNotNull)

        col.isNotNull = false
        #expect(col.nullable)
        #expect(!col.isNotNull)

        col.isPrimaryKey = true
        #expect(col.isNotNullLocked)
        #expect(col.isNotNull)
        col.isNotNull = false
        #expect(!col.nullable)
        #expect(col.isNotNull)

        var autoCol = AppDraftCreateColumn(name: "seq", dataType: "bigint", autoIncrementOrIdentity: true)
        #expect(autoCol.isNotNullLocked)
        #expect(autoCol.isNotNull)
        autoCol.isNotNull = false
        #expect(!autoCol.nullable)
        #expect(autoCol.isNotNull)
    }
}
