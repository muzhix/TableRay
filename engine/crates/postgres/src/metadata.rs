use std::collections::HashSet;
use std::time::Instant;

use futures_util::TryStreamExt;
use tableray_domain::{
    BrowsePageResult, BrowseSpec, CapabilityMatrix, ColumnEditInfo, ColumnEditMode, ColumnMeta,
    ConnectionId, DatabaseEntry, EngineError, EngineFeatureFlags, EngineKind, ErrorCategory,
    ExecutionPhase, FilterOperator, KnownEffect, MultiResultExecutionReport, ObjectIdentity,
    ObjectSummary, ObjectType, PaginationStability, ResultSetSummary, SafetyProfile,
    SchemaNamespaceEntry, ServerFlavor, ServerVersion, SqlStatementSpan, SupportTier,
    TableEditCapability, TableKeyInfo, TransactionState, compute_table_schema_digest,
    validate_sql_identifier,
};
use tokio_postgres::Client;
use tokio_postgres::types::ToSql;

use crate::decode::{columns_to_meta, decode_row_with_threshold};
use crate::session::{PgParamValue, map_pg_error, quote_pg_ident, typed_value_to_pg_param};

pub(crate) async fn inspect_capabilities(
    client: &Client,
    safety_profile: SafetyProfile,
    cached_short_version: &str,
    cached_parsed: Option<&ServerVersion>,
    cached_account_context: &str,
) -> Result<CapabilityMatrix, EngineError> {
    let (account_context, server_read_only) = match client
        .query_one(
            "SELECT current_user, current_setting('default_transaction_read_only')",
            &[],
        )
        .await
    {
        Ok(row) => {
            let acct: String = row.get(0);
            let ro: String = row.get(1);
            (acct, ro.eq_ignore_ascii_case("on"))
        }
        Err(_) => (cached_account_context.to_owned(), false),
    };

    Ok(CapabilityMatrix::derive_from_probe(
        EngineKind::Postgres,
        cached_short_version.to_owned(),
        cached_parsed.cloned(),
        account_context,
        safety_profile,
        server_read_only,
        Vec::new(),
    ))
}

pub(crate) async fn list_databases(client: &Client) -> Result<Vec<DatabaseEntry>, EngineError> {
    let rows = client
        .query(
            "SELECT datname, has_database_privilege(datname, 'CONNECT')
             FROM pg_catalog.pg_database
             WHERE NOT datistemplate
             ORDER BY datname ASC",
            &[],
        )
        .await
        .map_err(|err| map_pg_error(&err, ExecutionPhase::Execute, KnownEffect::None))?;

    Ok(rows
        .into_iter()
        .map(|row| {
            let name: String = row.get(0);
            let accessible: bool = row.get(1);
            let is_system = matches!(name.as_str(), "postgres" | "template0" | "template1");
            DatabaseEntry {
                name,
                is_system,
                accessible,
            }
        })
        .collect())
}

pub(crate) async fn list_schemas(
    client: &Client,
) -> Result<Vec<SchemaNamespaceEntry>, EngineError> {
    let default_row = client
        .query_one("SELECT current_schemas(false)", &[])
        .await
        .map_err(|err| map_pg_error(&err, ExecutionPhase::Execute, KnownEffect::None))?;
    let search_schemas: Vec<String> = default_row.get(0);
    let default_schema = search_schemas
        .first()
        .cloned()
        .unwrap_or_else(|| "public".to_owned());

    let rows = client
        .query(
            "SELECT nspname
             FROM pg_catalog.pg_namespace
             WHERE nspname NOT LIKE 'pg_temp_%' AND nspname NOT LIKE 'pg_toast_temp_%'
             ORDER BY nspname ASC",
            &[],
        )
        .await
        .map_err(|err| map_pg_error(&err, ExecutionPhase::Execute, KnownEffect::None))?;

    Ok(rows
        .into_iter()
        .map(|row| {
            let name: String = row.get(0);
            let is_system = name == "pg_catalog"
                || name == "information_schema"
                || name.starts_with("pg_toast");
            let is_default = name == default_schema;
            SchemaNamespaceEntry {
                name,
                is_system,
                is_default,
            }
        })
        .collect())
}

pub(crate) async fn list_objects(
    client: &Client,
    connection_id: &ConnectionId,
    config_revision: u64,
    account_context: &str,
    database: &str,
    schema: &str,
    flavor: &ServerFlavor,
) -> Result<Vec<ObjectSummary>, EngineError> {
    validate_sql_identifier(schema, "schema")?;

    if *flavor != ServerFlavor::PostgresOfficial {
        // Standard `information_schema` fallback for PG-wire derivative flavors (Redshift, CRDB, etc.).
        let rows = client
            .query(
                "SELECT table_name, table_type
                 FROM information_schema.tables
                 WHERE table_schema = $1
                 ORDER BY table_type ASC, table_name ASC",
                &[&schema],
            )
            .await
            .map_err(|err| map_pg_error(&err, ExecutionPhase::Execute, KnownEffect::None))?;
        return Ok(rows
            .into_iter()
            .map(|row| {
                let name: String = row.get(0);
                let tbl_type: String = row.get(1);
                let object_type = if tbl_type.eq_ignore_ascii_case("VIEW") {
                    ObjectType::View
                } else {
                    ObjectType::Table
                };
                ObjectSummary {
                    identity: ObjectIdentity {
                        connection_id: connection_id.clone(),
                        config_revision,
                        account_context: account_context.to_owned(),
                        database: database.to_owned(),
                        schema: Some(schema.to_owned()),
                        object_type,
                        object_name: name,
                    },
                    estimated_rows: None,
                    comment: None,
                    is_accessible: true,
                }
            })
            .collect());
    }

    let rows = client
        .query(
            "SELECT c.relname,
                    c.relkind::text,
                    GREATEST(c.reltuples, 0)::bigint,
                    pg_catalog.obj_description(c.oid, 'pg_class'),
                    has_table_privilege(c.oid, 'SELECT')
             FROM pg_catalog.pg_class c
             JOIN pg_catalog.pg_namespace n ON n.oid = c.relnamespace
             WHERE n.nspname = $1
               AND c.relkind IN ('r', 'p', 'v', 'm', 'f')
             ORDER BY c.relkind ASC, c.relname ASC",
            &[&schema],
        )
        .await
        .map_err(|err| map_pg_error(&err, ExecutionPhase::Execute, KnownEffect::None))?;

    Ok(rows
        .into_iter()
        .map(|row| {
            let name: String = row.get(0);
            let relkind: String = row.get(1);
            let est_rows: i64 = row.get(2);
            let comment: Option<String> = row.get(3);
            let accessible: bool = row.get(4);
            let object_type = if relkind == "v" || relkind == "m" {
                ObjectType::View
            } else {
                ObjectType::Table
            };
            ObjectSummary {
                identity: ObjectIdentity {
                    connection_id: connection_id.clone(),
                    config_revision,
                    account_context: account_context.to_owned(),
                    database: database.to_owned(),
                    schema: Some(schema.to_owned()),
                    object_type,
                    object_name: name,
                },
                estimated_rows: Some(est_rows.max(0) as u64),
                comment: comment.filter(|c| !c.is_empty()),
                is_accessible: accessible,
            }
        })
        .collect())
}

pub(crate) async fn describe_table_keys(
    client: &Client,
    target: &ObjectIdentity,
    flavor: &ServerFlavor,
) -> Result<TableKeyInfo, EngineError> {
    let schema = target.schema.as_deref().unwrap_or("public");
    validate_sql_identifier(schema, "schema")?;
    validate_sql_identifier(&target.object_name, "table")?;

    if *flavor != ServerFlavor::PostgresOfficial {
        let col_rows = client
            .query(
                "SELECT column_name, data_type, is_nullable
                 FROM information_schema.columns
                 WHERE table_schema = $1 AND table_name = $2
                 ORDER BY ordinal_position ASC",
                &[&schema, &target.object_name],
            )
            .await
            .map_err(|err| map_pg_error(&err, ExecutionPhase::Prepare, KnownEffect::None))?;
        let columns: Vec<ColumnMeta> = col_rows
            .into_iter()
            .enumerate()
            .map(|(idx, row)| {
                let name: String = row.get(0);
                let data_type: String = row.get(1);
                let is_null: String = row.get(2);
                ColumnMeta {
                    ordinal: idx as u32,
                    name,
                    dialect_type: data_type,
                    nullable: is_null.eq_ignore_ascii_case("YES"),
                }
            })
            .collect();
        return Ok(TableKeyInfo {
            primary_key_columns: Vec::new(),
            columns,
            is_partitioned_parent: false,
            is_foreign_table: false,
        });
    }

    let rel_row = client
        .query_opt(
            "SELECT c.oid, c.relkind::text
             FROM pg_catalog.pg_class c
             JOIN pg_catalog.pg_namespace n ON n.oid = c.relnamespace
             WHERE n.nspname = $1 AND c.relname = $2",
            &[&schema, &target.object_name],
        )
        .await
        .map_err(|err| map_pg_error(&err, ExecutionPhase::Prepare, KnownEffect::None))?;

    let Some(rel) = rel_row else {
        return Err(EngineError::new(
            ErrorCategory::Protocol,
            ExecutionPhase::Prepare,
            KnownEffect::None,
            false,
            format!("未找到目标对象 \"{schema}\".\"{}\"", target.object_name),
            "请刷新对象树后再试。",
        ));
    };
    let table_oid: u32 = rel.get(0);
    let relkind: String = rel.get(1);

    let col_rows = client
        .query(
            "SELECT a.attname,
                    pg_catalog.format_type(a.atttypid, a.atttypmod),
                    NOT a.attnotnull
             FROM pg_catalog.pg_attribute a
             WHERE a.attrelid = $1 AND a.attnum > 0 AND NOT a.attisdropped
             ORDER BY a.attnum ASC",
            &[&table_oid],
        )
        .await
        .map_err(|err| map_pg_error(&err, ExecutionPhase::Prepare, KnownEffect::None))?;

    let columns: Vec<ColumnMeta> = col_rows
        .into_iter()
        .enumerate()
        .map(|(idx, row)| ColumnMeta {
            ordinal: idx as u32,
            name: row.get(0),
            dialect_type: row.get(1),
            nullable: row.get(2),
        })
        .collect();

    let pk_rows = client
        .query(
            "SELECT a.attname
             FROM pg_catalog.pg_index i
             JOIN LATERAL unnest(i.indkey) WITH ORDINALITY AS k(attnum, ord) ON true
             JOIN pg_catalog.pg_attribute a ON a.attrelid = i.indrelid AND a.attnum = k.attnum
             WHERE i.indrelid = $1 AND i.indisprimary
             ORDER BY k.ord ASC",
            &[&table_oid],
        )
        .await
        .map_err(|err| map_pg_error(&err, ExecutionPhase::Prepare, KnownEffect::None))?;

    let primary_key_columns: Vec<String> = pk_rows.into_iter().map(|r| r.get(0)).collect();

    Ok(TableKeyInfo {
        primary_key_columns,
        columns,
        is_partitioned_parent: relkind == "p",
        is_foreign_table: relkind == "f",
    })
}

pub(crate) async fn describe_table_edit_capability(
    client: &Client,
    target: &ObjectIdentity,
    safety_profile: SafetyProfile,
    features: &EngineFeatureFlags,
    flavor: &ServerFlavor,
    support_tier: SupportTier,
) -> Result<TableEditCapability, EngineError> {
    let schema = target.schema.as_deref().unwrap_or("public");
    validate_sql_identifier(schema, "schema")?;
    validate_sql_identifier(&target.object_name, "table")?;

    if *flavor != ServerFlavor::PostgresOfficial {
        let keys = describe_table_keys(client, target, flavor).await?;
        let reason = format!(
            "当前服务端为 {}（只读兜底模式 Tier 3），已禁用图形行编辑。",
            flavor.display_label()
        );
        let columns: Vec<ColumnEditInfo> = keys
            .columns
            .into_iter()
            .map(|meta| ColumnEditInfo {
                meta,
                is_primary_key: false,
                is_generated: false,
                is_auto_increment_or_identity: false,
                has_default: false,
                edit_mode: ColumnEditMode::ReadOnly {
                    reason: reason.clone(),
                },
            })
            .collect();
        let schema_digest = compute_table_schema_digest(target, &[], &columns);
        return Ok(TableEditCapability {
            target: target.clone(),
            schema_digest,
            editable: false,
            read_only_reason: Some(reason),
            primary_key_columns: Vec::new(),
            columns,
        });
    }

    let rel_row = client
        .query_opt(
            "SELECT c.oid,
                    c.relkind::text,
                    has_table_privilege(c.oid, 'INSERT'),
                    has_table_privilege(c.oid, 'UPDATE'),
                    has_table_privilege(c.oid, 'DELETE')
             FROM pg_catalog.pg_class c
             JOIN pg_catalog.pg_namespace n ON n.oid = c.relnamespace
             WHERE n.nspname = $1 AND c.relname = $2",
            &[&schema, &target.object_name],
        )
        .await
        .map_err(|err| map_pg_error(&err, ExecutionPhase::Prepare, KnownEffect::None))?;

    let Some(rel) = rel_row else {
        return Err(EngineError::new(
            ErrorCategory::Protocol,
            ExecutionPhase::Prepare,
            KnownEffect::None,
            false,
            format!("未找到目标对象 \"{schema}\".\"{}\"", target.object_name),
            "请刷新对象树后再试。",
        ));
    };

    let table_oid: u32 = rel.get(0);
    let relkind: String = rel.get(1);
    let can_insert: bool = rel.get(2);
    let can_update: bool = rel.get(3);
    let can_delete: bool = rel.get(4);

    let ro_row = client
        .query_one(
            "SELECT current_setting('default_transaction_read_only')",
            &[],
        )
        .await
        .map_err(|err| map_pg_error(&err, ExecutionPhase::Prepare, KnownEffect::None))?;
    let ro_setting: String = ro_row.get(0);
    let server_read_only = ro_setting.eq_ignore_ascii_case("on");

    let attgenerated_expr = if features.supports_generated_columns {
        "a.attgenerated::text"
    } else {
        "''::text"
    };
    let attidentity_expr = if features.supports_identity_columns {
        "a.attidentity::text"
    } else {
        "''::text"
    };
    let col_sql = format!(
        "SELECT a.attname,
                pg_catalog.format_type(a.atttypid, a.atttypmod),
                NOT a.attnotnull,
                {attgenerated_expr},
                {attidentity_expr},
                a.atthasdef,
                t.typname,
                t.typtype::text
         FROM pg_catalog.pg_attribute a
         JOIN pg_catalog.pg_type t ON t.oid = a.atttypid
         WHERE a.attrelid = $1 AND a.attnum > 0 AND NOT a.attisdropped
         ORDER BY a.attnum ASC"
    );
    let col_rows = client
        .query(&col_sql, &[&table_oid])
        .await
        .map_err(|err| map_pg_error(&err, ExecutionPhase::Prepare, KnownEffect::None))?;

    let pk_rows = client
        .query(
            "SELECT a.attname
             FROM pg_catalog.pg_index i
             JOIN LATERAL unnest(i.indkey) WITH ORDINALITY AS k(attnum, ord) ON true
             JOIN pg_catalog.pg_attribute a ON a.attrelid = i.indrelid AND a.attnum = k.attnum
             WHERE i.indrelid = $1 AND i.indisprimary
             ORDER BY k.ord ASC",
            &[&table_oid],
        )
        .await
        .map_err(|err| map_pg_error(&err, ExecutionPhase::Prepare, KnownEffect::None))?;
    let primary_key_columns: Vec<String> = pk_rows.into_iter().map(|r| r.get(0)).collect();
    let pk_set: HashSet<&str> = primary_key_columns.iter().map(String::as_str).collect();

    let read_only_reason = if safety_profile == SafetyProfile::ReadOnlyGuard {
        Some("当前连接启用了 ReadOnlyGuard 只读护栏，禁止图形编辑。".to_owned())
    } else if support_tier == SupportTier::Tier3ReadOnlyFallback {
        Some("当前服务端处于只读兜底模式（Tier 3），已禁用图形行编辑。".to_owned())
    } else if server_read_only {
        Some("当前 PostgreSQL 会话为只读模式，禁止图形编辑。".to_owned())
    } else if relkind == "p" {
        Some("PostgreSQL 分区父表暂不支持原位图形编辑，请编辑具体分区子表。".to_owned())
    } else if relkind == "f" {
        Some("PostgreSQL 外部表不支持原位图形编辑。".to_owned())
    } else if relkind != "r" {
        Some("仅支持 PostgreSQL 普通实体表原位编辑，视图/物化视图不可图形编辑。".to_owned())
    } else if primary_key_columns.is_empty() {
        Some("当前表缺少主键，仅允许具备完整主键的单表原位编辑。".to_owned())
    } else if !can_insert && !can_update && !can_delete {
        Some("当前账号缺少该表的 INSERT / UPDATE / DELETE 写权限。".to_owned())
    } else {
        None
    };

    let table_editable = read_only_reason.is_none();
    let columns: Vec<ColumnEditInfo> = col_rows
        .into_iter()
        .enumerate()
        .map(|(idx, row)| {
            let name: String = row.get(0);
            let dialect_type: String = row.get(1);
            let nullable: bool = row.get(2);
            let attgenerated: String = row.get(3);
            let attidentity: String = row.get(4);
            let atthasdef: bool = row.get(5);
            let typname: String = row.get(6);
            let typtype: String = row.get(7);

            let is_primary_key = pk_set.contains(name.as_str());
            let trimmed_gen = attgenerated.trim();
            let is_generated = !trimmed_gen.is_empty();
            let is_identity_always = attidentity == "a";
            let is_auto_inc = attidentity == "a" || attidentity == "d";
            let has_default = atthasdef || is_auto_inc;

            let edit_mode = if !table_editable {
                ColumnEditMode::ReadOnly {
                    reason: read_only_reason
                        .clone()
                        .unwrap_or_else(|| "表不可编辑".to_owned()),
                }
            } else if is_generated {
                let gen_label = if trimmed_gen == "v" {
                    "虚拟生成列（GENERATED VIRTUAL）"
                } else {
                    "生成列（GENERATED）"
                };
                ColumnEditMode::ReadOnly {
                    reason: format!("PostgreSQL {gen_label}不可直接编辑或覆盖。"),
                }
            } else if is_identity_always {
                ColumnEditMode::ReadOnly {
                    reason: "GENERATED ALWAYS AS IDENTITY 列不可原位修改。".to_owned(),
                }
            } else if is_primary_key {
                ColumnEditMode::ReadOnly {
                    reason: "主键列不允许在已有行上原位修改。".to_owned(),
                }
            } else if is_pg_non_text_editable_type(&typname, &typtype) {
                ColumnEditMode::NullOnlyWhenNullable {
                    reason: format!(
                        "类型 {dialect_type} 不可原位文本编辑（可查看/导出；可空列允许置为 NULL）。"
                    ),
                }
            } else {
                ColumnEditMode::Editable
            };

            ColumnEditInfo {
                meta: ColumnMeta {
                    ordinal: idx as u32,
                    name,
                    dialect_type,
                    nullable,
                },
                is_primary_key,
                is_generated,
                is_auto_increment_or_identity: is_auto_inc,
                has_default,
                edit_mode,
            }
        })
        .collect();

    let schema_digest = compute_table_schema_digest(target, &primary_key_columns, &columns);
    Ok(TableEditCapability {
        target: target.clone(),
        schema_digest,
        editable: table_editable,
        read_only_reason,
        primary_key_columns,
        columns,
    })
}

fn is_pg_non_text_editable_type(typname: &str, typtype: &str) -> bool {
    let lower = typname.to_ascii_lowercase();
    if matches!(
        lower.as_str(),
        "bytea"
            | "geometry"
            | "geography"
            | "box"
            | "path"
            | "polygon"
            | "circle"
            | "line"
            | "lseg"
    ) {
        return true;
    }
    matches!(typtype, "c" | "p")
}

pub(crate) async fn browse_table(
    client: &Client,
    session_tz: &str,
    spec: &BrowseSpec,
    key_info: &TableKeyInfo,
    preview_threshold: usize,
) -> Result<BrowsePageResult, EngineError> {
    let schema = spec.target.schema.as_deref().unwrap_or("public");
    validate_sql_identifier(schema, "schema")?;
    validate_sql_identifier(&spec.target.object_name, "table")?;

    let page_size = spec.page_size.clamp(1, 1000);
    let mut where_parts: Vec<String> = Vec::new();
    let mut owned_params: Vec<PgParamValue> = Vec::new();

    for filter in &spec.filters {
        validate_sql_identifier(&filter.column_name, "filter column")?;
        let col_q = quote_pg_ident(&filter.column_name);
        match filter.operator {
            FilterOperator::IsNull => where_parts.push(format!("{col_q} IS NULL")),
            FilterOperator::IsNotNull => where_parts.push(format!("{col_q} IS NOT NULL")),
            op => {
                let Some(val) = &filter.value else {
                    return Err(EngineError::new(
                        ErrorCategory::Protocol,
                        ExecutionPhase::Prepare,
                        KnownEffect::None,
                        false,
                        format!("筛选列 \"{}\" 缺少比较值。", filter.column_name),
                        "请提供筛选值或选择 IS NULL / IS NOT NULL。",
                    ));
                };
                let (cast_suffix, param) = typed_value_to_pg_param(val)?;
                let param_idx = owned_params.len() + 1;
                let sql_op = match op {
                    FilterOperator::Eq => "=",
                    FilterOperator::NotEq => "<>",
                    FilterOperator::Lt => "<",
                    FilterOperator::Lte => "<=",
                    FilterOperator::Gt => ">",
                    FilterOperator::Gte => ">=",
                    FilterOperator::Like => "LIKE",
                    FilterOperator::ILike => "ILIKE",
                    FilterOperator::IsNull | FilterOperator::IsNotNull => unreachable!(),
                };
                where_parts.push(format!("{col_q} {sql_op} ${param_idx}{cast_suffix}"));
                owned_params.push(param);
            }
        }
    }

    let use_keyset = spec.sorts.is_empty()
        && !key_info.primary_key_columns.is_empty()
        && spec
            .cursor_pk_values
            .as_ref()
            .is_some_and(|c| c.len() == key_info.primary_key_columns.len());

    if use_keyset && let Some(cursor_vals) = &spec.cursor_pk_values {
        let mut lhs_cols = Vec::with_capacity(cursor_vals.len());
        let mut rhs_params = Vec::with_capacity(cursor_vals.len());
        for named in cursor_vals {
            validate_sql_identifier(&named.column_name, "cursor pk column")?;
            let (cast_suffix, param) = typed_value_to_pg_param(&named.value)?;
            let param_idx = owned_params.len() + 1;
            lhs_cols.push(quote_pg_ident(&named.column_name));
            rhs_params.push(format!("${param_idx}{cast_suffix}"));
            owned_params.push(param);
        }
        where_parts.push(format!(
            "({}) > ({})",
            lhs_cols.join(", "),
            rhs_params.join(", ")
        ));
    }

    let mut order_parts: Vec<String> = Vec::new();
    let mut seen_sort_cols: HashSet<String> = HashSet::new();
    for sort in &spec.sorts {
        validate_sql_identifier(&sort.column_name, "sort column")?;
        let dir = if sort.ascending { "ASC" } else { "DESC" };
        order_parts.push(format!("{} {dir}", quote_pg_ident(&sort.column_name)));
        seen_sort_cols.insert(sort.column_name.clone());
    }
    for pk in &key_info.primary_key_columns {
        if seen_sort_cols.insert(pk.clone()) {
            validate_sql_identifier(pk, "pk sort column")?;
            order_parts.push(format!("{} ASC", quote_pg_ident(pk)));
        }
    }

    let mut sql = format!(
        "SELECT * FROM {}.{}",
        quote_pg_ident(schema),
        quote_pg_ident(&spec.target.object_name)
    );
    if !where_parts.is_empty() {
        sql.push_str(" WHERE ");
        sql.push_str(&where_parts.join(" AND "));
    }
    if !order_parts.is_empty() {
        sql.push_str(" ORDER BY ");
        sql.push_str(&order_parts.join(", "));
    }

    let fetch_limit = u64::from(page_size) + 1;
    if use_keyset {
        sql.push_str(&format!(" LIMIT {fetch_limit}"));
    } else {
        sql.push_str(&format!(" LIMIT {fetch_limit} OFFSET {}", spec.page_offset));
    }

    let stmt = client
        .prepare(&sql)
        .await
        .map_err(|err| map_pg_error(&err, ExecutionPhase::Prepare, KnownEffect::None))?;
    let cols = columns_to_meta(stmt.columns());
    let param_refs: Vec<&(dyn ToSql + Sync)> =
        owned_params.iter().map(PgParamValue::as_to_sql).collect();
    let row_stream = client
        .query_raw(&stmt, param_refs)
        .await
        .map_err(|err| map_pg_error(&err, ExecutionPhase::Execute, KnownEffect::None))?;

    let mut rows = Vec::with_capacity(page_size as usize + 1);
    futures_util::pin_mut!(row_stream);
    while let Some(item) = row_stream.try_next().await.transpose() {
        let raw =
            item.map_err(|err| map_pg_error(&err, ExecutionPhase::Stream, KnownEffect::None))?;
        rows.push(decode_row_with_threshold(
            &raw,
            session_tz,
            preview_threshold,
        ));
    }

    let has_next = rows.len() > page_size as usize;
    if has_next {
        rows.truncate(page_size as usize);
    }

    let stability = if key_info.primary_key_columns.is_empty() {
        PaginationStability::UnstableNoPrimaryKey {
            notice: "当前表无主键，翻页期间如有并发写入可能导致行重复或遗漏。".to_owned(),
        }
    } else {
        PaginationStability::StablePrimaryKey {
            pk_columns: key_info.primary_key_columns.clone(),
        }
    };

    Ok(BrowsePageResult {
        columns: cols,
        rows,
        pk_columns: key_info.primary_key_columns.clone(),
        stability,
        has_next,
        has_prev: spec.page_offset > 0 || use_keyset,
        page_offset: spec.page_offset,
        session_tz: session_tz.to_owned(),
    })
}

#[allow(clippy::too_many_arguments)]
pub(crate) async fn execute_statements_multi(
    client: &Client,
    session_tz: &str,
    statements: &[SqlStatementSpan],
    row_cap: Option<u64>,
    preview_threshold: usize,
    tx_state: &mut TransactionState,
    protocol_dirty: &mut bool,
    current_database: &str,
    current_search_path: &mut Option<String>,
) -> Result<MultiResultExecutionReport, EngineError> {
    let started = Instant::now();
    let mut result_sets: Vec<ResultSetSummary> = Vec::new();
    let mut failed_stmt: Option<u32> = None;
    let mut failed_line: Option<u32> = None;
    let mut failed_col: Option<u32> = None;
    let mut terminal_err: Option<EngineError> = None;
    let mut disconnected_unknown = false;

    for (stmt_idx, stmt) in statements.iter().enumerate() {
        let prepared = match client.prepare(&stmt.text).await {
            Ok(s) => s,
            Err(err) => {
                let mapped = map_pg_error(&err, ExecutionPhase::Prepare, KnownEffect::None);
                update_pg_tx_state_on_error(tx_state, &mapped);
                if mapped.category == ErrorCategory::Network {
                    *protocol_dirty = true;
                    if !stmt.is_read_only_hint || *tx_state == TransactionState::InTransaction {
                        disconnected_unknown = true;
                    }
                }
                failed_stmt = Some(stmt_idx as u32);
                failed_line = Some(stmt.start.line);
                failed_col = Some(stmt.start.column);
                terminal_err = Some(mapped);
                break;
            }
        };

        let cols = columns_to_meta(prepared.columns());
        let empty_params: [&(dyn ToSql + Sync); 0] = [];
        let mut rows = Vec::new();
        let mut truncated = false;
        let mut rows_affected: Option<u64> = None;

        if cols.is_empty() {
            match client.execute(&prepared, &empty_params).await {
                Ok(affected) => rows_affected = Some(affected),
                Err(err) => {
                    let mapped = map_pg_error(&err, ExecutionPhase::Execute, KnownEffect::Unknown);
                    update_pg_tx_state_on_error(tx_state, &mapped);
                    if mapped.category == ErrorCategory::Network {
                        *protocol_dirty = true;
                        if !stmt.is_read_only_hint || *tx_state == TransactionState::InTransaction {
                            disconnected_unknown = true;
                        }
                    }
                    failed_stmt = Some(stmt_idx as u32);
                    failed_line = Some(stmt.start.line);
                    failed_col = Some(stmt.start.column);
                    terminal_err = Some(mapped);
                    break;
                }
            }
        } else {
            let stream = match client.query_raw(&prepared, empty_params).await {
                Ok(s) => s,
                Err(err) => {
                    let mapped = map_pg_error(&err, ExecutionPhase::Execute, KnownEffect::Unknown);
                    update_pg_tx_state_on_error(tx_state, &mapped);
                    if mapped.category == ErrorCategory::Network {
                        *protocol_dirty = true;
                        if !stmt.is_read_only_hint || *tx_state == TransactionState::InTransaction {
                            disconnected_unknown = true;
                        }
                    }
                    failed_stmt = Some(stmt_idx as u32);
                    failed_line = Some(stmt.start.line);
                    failed_col = Some(stmt.start.column);
                    terminal_err = Some(mapped);
                    break;
                }
            };

            futures_util::pin_mut!(stream);
            while let Some(item) = stream.try_next().await.transpose() {
                match item {
                    Ok(raw) => {
                        if let Some(cap) = row_cap
                            && rows.len() as u64 >= cap
                        {
                            truncated = true;
                            break;
                        }
                        rows.push(decode_row_with_threshold(
                            &raw,
                            session_tz,
                            preview_threshold,
                        ));
                    }
                    Err(err) => {
                        let mapped =
                            map_pg_error(&err, ExecutionPhase::Stream, KnownEffect::Partial);
                        update_pg_tx_state_on_error(tx_state, &mapped);
                        if mapped.category == ErrorCategory::Network {
                            *protocol_dirty = true;
                            if !stmt.is_read_only_hint
                                || *tx_state == TransactionState::InTransaction
                            {
                                disconnected_unknown = true;
                            }
                        }
                        failed_stmt = Some(stmt_idx as u32);
                        failed_line = Some(stmt.start.line);
                        failed_col = Some(stmt.start.column);
                        terminal_err = Some(mapped);
                        break;
                    }
                }
            }
        }

        if terminal_err.is_some() {
            break;
        }

        update_pg_tx_state_on_success(tx_state, stmt);

        // Refresh search_path if the statement executed SET search_path.
        if stmt.leading_keyword.as_deref() == Some("SET")
            && stmt.text.to_ascii_lowercase().contains("search_path")
            && let Ok(sp_row) = client.query_one("SHOW search_path", &[]).await
        {
            *current_search_path = Some(sp_row.get::<_, String>(0));
        }

        result_sets.push(ResultSetSummary {
            result_set_index: stmt_idx as u32,
            statement_index: stmt_idx as u32,
            statement_start_line: stmt.start.line,
            statement_start_col: stmt.start.column,
            columns: cols,
            rows,
            rows_affected,
            truncated,
            warnings: Vec::new(),
        });
    }

    Ok(MultiResultExecutionReport {
        result_sets,
        failed_statement_index: failed_stmt,
        failed_line,
        failed_column: failed_col,
        error: terminal_err,
        transaction_state: *tx_state,
        current_database: Some(current_database.to_owned()),
        current_search_path: current_search_path.clone(),
        duration_ms: started.elapsed().as_millis() as u64,
        disconnected_unknown,
        created_verification_id: None,
    })
}

pub(crate) fn update_pg_tx_state_on_success(
    tx_state: &mut TransactionState,
    stmt: &SqlStatementSpan,
) {
    // Uses sql_lexer's top-level `leading_keyword` so `DO $$ BEGIN ... END $$;` NEVER falsely sets InTransaction!
    match stmt.leading_keyword.as_deref() {
        Some("BEGIN") => *tx_state = TransactionState::InTransaction,
        Some("START") => {
            if stmt.text.to_ascii_uppercase().contains("TRANSACTION") {
                *tx_state = TransactionState::InTransaction;
            }
        }
        Some("COMMIT" | "END") => *tx_state = TransactionState::AutoCommit,
        Some("ROLLBACK" | "ABORT") => {
            let upper = stmt.text.to_ascii_uppercase();
            if upper.contains("TO SAVEPOINT") || upper.contains("TO ") {
                if *tx_state == TransactionState::InTransactionAborted {
                    *tx_state = TransactionState::InTransaction;
                }
            } else {
                *tx_state = TransactionState::AutoCommit;
            }
        }
        _ => {}
    }
}

pub(crate) fn update_pg_tx_state_on_error(tx_state: &mut TransactionState, err: &EngineError) {
    if err.sqlstate.as_deref() == Some("25P02") || *tx_state == TransactionState::InTransaction {
        *tx_state = TransactionState::InTransactionAborted;
    }
}
