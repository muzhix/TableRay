pub(crate) mod apply;
pub(crate) mod plan;

#[cfg(test)]
mod tests {
    use tableray_domain::{
        ColumnDefaultKind, ColumnPosition, ConnectionId, DdlExecutionEligibility, Dialect,
        DraftAddColumn, DraftAddIndex, DraftAlterColumn, DraftIndexKeyPart, IndexKind,
        IndexSortDirection, ObjectIdentity, ObjectType, SafetyProfile, SchemaRiskLevel,
        TableSchemaDraft,
    };

    use super::plan::build_single_table_ddl_plan;

    fn sample_target(dialect: Dialect) -> ObjectIdentity {
        ObjectIdentity {
            connection_id: ConnectionId("conn_test".to_owned()),
            config_revision: 1,
            account_context: "dev".to_owned(),
            database: "sales_dev".to_owned(),
            schema: if dialect == Dialect::Postgres17 {
                Some("public".to_owned())
            } else {
                None
            },
            object_type: ObjectType::Table,
            object_name: "orders".to_owned(),
        }
    }

    #[test]
    fn mysql_whitelist_add_column_and_index_plan_is_executable() {
        let draft = TableSchemaDraft {
            target: sample_target(Dialect::MySql84),
            dialect: Dialect::MySql84,
            base_snapshot_revision: 1,
            base_schema_digest: "0123456789abcdef0123456789abcdef".to_owned(),
            add_columns: vec![DraftAddColumn {
                name: "remark".to_owned(),
                data_type: "varchar(255)".to_owned(),
                nullable: true,
                default_value: ColumnDefaultKind::Null,
                auto_increment_or_identity: false,
                charset: None,
                collation: None,
                comment: Some("订单备注".to_owned()),
                position: ColumnPosition::After("status".to_owned()),
            }],
            alter_columns: Vec::new(),
            drop_columns: Vec::new(),
            add_indexes: vec![DraftAddIndex {
                name: "idx_orders_status_remark".to_owned(),
                kind: IndexKind::Regular,
                method: "BTREE".to_owned(),
                key_parts: vec![
                    DraftIndexKeyPart {
                        column_name: "status".to_owned(),
                        direction: IndexSortDirection::Asc,
                        prefix_length: None,
                    },
                    DraftIndexKeyPart {
                        column_name: "remark".to_owned(),
                        direction: IndexSortDirection::Desc,
                        prefix_length: Some(32),
                    },
                ],
                comment: None,
                concurrently: false,
            }],
            drop_indexes: Vec::new(),
        };

        let plan = build_single_table_ddl_plan(&draft, SafetyProfile::Standard).expect("plan");
        assert_eq!(
            plan.eligibility,
            DdlExecutionEligibility::ExecutableWhitelist
        );
        assert_eq!(plan.overall_risk, SchemaRiskLevel::Low);
        assert_eq!(plan.steps.len(), 2);
        assert!(plan.steps[0].sql.contains(
            "ADD COLUMN `remark` varchar(255) NULL DEFAULT NULL COMMENT '订单备注' AFTER `status`"
        ));
        assert!(plan.steps[1].sql.contains(
            "ADD INDEX `idx_orders_status_remark` (`status`, `remark`(32) DESC) USING BTREE"
        ));
    }

    #[test]
    fn postgres_alter_column_is_plan_only_high_risk() {
        let draft = TableSchemaDraft {
            target: sample_target(Dialect::Postgres17),
            dialect: Dialect::Postgres17,
            base_snapshot_revision: 1,
            base_schema_digest: "0123456789abcdef0123456789abcdef".to_owned(),
            add_columns: Vec::new(),
            alter_columns: vec![DraftAlterColumn {
                original_name: "status".to_owned(),
                new_name: "order_status".to_owned(),
                data_type: "varchar(64)".to_owned(),
                nullable: false,
                default_value: ColumnDefaultKind::Literal("pending".to_owned()),
                charset: None,
                collation: None,
                comment: Some("新状态".to_owned()),
                data_type_changed: true,
                nullable_changed: true,
                default_changed: true,
                comment_changed: true,
                preserve_auto_increment: false,
                preserve_on_update: None,
                is_generated_column: false,
            }],
            drop_columns: Vec::new(),
            add_indexes: Vec::new(),
            drop_indexes: Vec::new(),
        };

        let plan = build_single_table_ddl_plan(&draft, SafetyProfile::Standard).expect("plan");
        assert_eq!(plan.eligibility, DdlExecutionEligibility::PlanOnlyHighRisk);
        assert_eq!(plan.overall_risk, SchemaRiskLevel::High);
        assert!(
            plan.combined_sql
                .contains("RENAME COLUMN \"status\" TO \"order_status\"")
        );
        assert!(
            plan.combined_sql
                .contains("COMMENT ON COLUMN \"public\".\"orders\".\"order_status\" IS '新状态'")
        );
    }

    #[test]
    fn read_only_guard_blocks_ddl_execution() {
        let draft = TableSchemaDraft {
            target: sample_target(Dialect::Postgres17),
            dialect: Dialect::Postgres17,
            base_snapshot_revision: 1,
            base_schema_digest: "0123456789abcdef0123456789abcdef".to_owned(),
            add_columns: vec![DraftAddColumn {
                name: "tag".to_owned(),
                data_type: "text".to_owned(),
                nullable: true,
                default_value: ColumnDefaultKind::None,
                auto_increment_or_identity: false,
                charset: None,
                collation: None,
                comment: None,
                position: ColumnPosition::End,
            }],
            alter_columns: Vec::new(),
            drop_columns: Vec::new(),
            add_indexes: Vec::new(),
            drop_indexes: Vec::new(),
        };
        let plan = build_single_table_ddl_plan(&draft, SafetyProfile::ReadOnlyGuard).expect("plan");
        assert_eq!(plan.eligibility, DdlExecutionEligibility::BlockedByPolicy);
    }

    #[test]
    fn postgres_alter_column_emits_only_changed_clauses() {
        // Fixes A6: changing only a column comment must NOT emit TYPE / NOT NULL / DROP DEFAULT.
        let draft = TableSchemaDraft {
            target: sample_target(Dialect::Postgres17),
            dialect: Dialect::Postgres17,
            base_snapshot_revision: 1,
            base_schema_digest: "0123456789abcdef0123456789abcdef".to_owned(),
            add_columns: Vec::new(),
            alter_columns: vec![DraftAlterColumn {
                original_name: "id".to_owned(),
                new_name: "id".to_owned(),
                data_type: "bigint".to_owned(),
                nullable: false,
                default_value: ColumnDefaultKind::Expression(
                    "nextval('orders_id_seq'::regclass)".to_owned(),
                ),
                charset: None,
                collation: None,
                comment: Some("主键 ID".to_owned()),
                data_type_changed: false,
                nullable_changed: false,
                default_changed: false,
                comment_changed: true,
                preserve_auto_increment: false,
                preserve_on_update: None,
                is_generated_column: false,
            }],
            drop_columns: Vec::new(),
            add_indexes: Vec::new(),
            drop_indexes: Vec::new(),
        };

        let plan = build_single_table_ddl_plan(&draft, SafetyProfile::Standard).expect("plan");
        assert_eq!(plan.steps.len(), 1);
        assert_eq!(
            plan.steps[0].sql,
            "COMMENT ON COLUMN \"public\".\"orders\".\"id\" IS '主键 ID'"
        );
        assert!(!plan.combined_sql.contains("DROP DEFAULT"));
        assert!(!plan.combined_sql.contains("ALTER COLUMN \"id\" TYPE"));
    }

    #[test]
    fn mysql_alter_column_preserves_auto_increment_on_update_and_warns_generated() {
        // Fixes A7: preserve AUTO_INCREMENT & ON UPDATE and warn for GENERATED columns.
        let draft = TableSchemaDraft {
            target: sample_target(Dialect::MySql84),
            dialect: Dialect::MySql84,
            base_snapshot_revision: 1,
            base_schema_digest: "0123456789abcdef0123456789abcdef".to_owned(),
            add_columns: Vec::new(),
            alter_columns: vec![
                DraftAlterColumn {
                    original_name: "id".to_owned(),
                    new_name: "id".to_owned(),
                    data_type: "bigint unsigned".to_owned(),
                    nullable: false,
                    default_value: ColumnDefaultKind::None,
                    charset: None,
                    collation: None,
                    comment: Some("主键".to_owned()),
                    data_type_changed: false,
                    nullable_changed: false,
                    default_changed: false,
                    comment_changed: true,
                    preserve_auto_increment: true,
                    preserve_on_update: None,
                    is_generated_column: false,
                },
                DraftAlterColumn {
                    original_name: "updated_at".to_owned(),
                    new_name: "updated_at".to_owned(),
                    data_type: "datetime(6)".to_owned(),
                    nullable: false,
                    default_value: ColumnDefaultKind::Expression("CURRENT_TIMESTAMP(6)".to_owned()),
                    charset: None,
                    collation: None,
                    comment: None,
                    data_type_changed: false,
                    nullable_changed: false,
                    default_changed: false,
                    comment_changed: true,
                    preserve_auto_increment: false,
                    preserve_on_update: Some("CURRENT_TIMESTAMP(6)".to_owned()),
                    is_generated_column: true,
                },
            ],
            drop_columns: Vec::new(),
            add_indexes: Vec::new(),
            drop_indexes: Vec::new(),
        };

        let plan = build_single_table_ddl_plan(&draft, SafetyProfile::Standard).expect("plan");
        assert_eq!(plan.steps.len(), 2);
        assert!(
            plan.steps[0].sql.contains(
                "MODIFY COLUMN `id` bigint unsigned NOT NULL AUTO_INCREMENT COMMENT '主键'"
            )
        );
        assert!(
            plan.steps[1]
                .sql
                .contains("DEFAULT CURRENT_TIMESTAMP(6) ON UPDATE CURRENT_TIMESTAMP(6)")
        );
        assert_eq!(plan.uncovered_warnings.len(), 1);
        assert!(plan.uncovered_warnings[0].contains("updated_at"));
    }
}
