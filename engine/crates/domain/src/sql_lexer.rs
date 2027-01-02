use serde::{Deserialize, Serialize};

use crate::{EngineError, EngineKind, ErrorCategory, ExecutionPhase, KnownEffect};

/// Pure lexical configuration driving `split_sql_statements_with_profile` (`ADR-0014`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(clippy::struct_excessive_bools)]
pub struct SqlLexerProfile {
    pub supports_backtick_ident: bool,
    pub supports_hash_line_comment: bool,
    pub supports_mysql_conditional_comment: bool,
    pub supports_nested_block_comments: bool,
    pub supports_dollar_quoting: bool,
    pub supports_e_escape_string: bool,
    pub allow_backslash_escape_in_single_quotes: bool,
    pub allow_backslash_escape_in_double_quotes: bool,
    pub reject_mysql_delimiter_meta: bool,
    pub reject_psql_backslash_meta: bool,
    pub require_whitespace_after_dash_comment: bool,
}

impl SqlLexerProfile {
    #[must_use]
    pub const fn mysql_default() -> Self {
        Self {
            supports_backtick_ident: true,
            supports_hash_line_comment: true,
            supports_mysql_conditional_comment: true,
            supports_nested_block_comments: false,
            supports_dollar_quoting: false,
            supports_e_escape_string: false,
            allow_backslash_escape_in_single_quotes: true,
            allow_backslash_escape_in_double_quotes: true,
            reject_mysql_delimiter_meta: true,
            reject_psql_backslash_meta: false,
            require_whitespace_after_dash_comment: true,
        }
    }

    #[must_use]
    pub const fn postgres_default() -> Self {
        Self {
            supports_backtick_ident: false,
            supports_hash_line_comment: false,
            supports_mysql_conditional_comment: false,
            supports_nested_block_comments: true,
            supports_dollar_quoting: true,
            supports_e_escape_string: true,
            allow_backslash_escape_in_single_quotes: false,
            allow_backslash_escape_in_double_quotes: false,
            reject_mysql_delimiter_meta: false,
            reject_psql_backslash_meta: true,
            require_whitespace_after_dash_comment: false,
        }
    }

    #[must_use]
    pub const fn sqlite_default() -> Self {
        Self {
            supports_backtick_ident: true,
            supports_hash_line_comment: false,
            supports_mysql_conditional_comment: false,
            supports_nested_block_comments: false,
            supports_dollar_quoting: false,
            supports_e_escape_string: false,
            allow_backslash_escape_in_single_quotes: false,
            allow_backslash_escape_in_double_quotes: false,
            reject_mysql_delimiter_meta: false,
            reject_psql_backslash_meta: false,
            require_whitespace_after_dash_comment: false,
        }
    }

    #[must_use]
    pub const fn clickhouse_default() -> Self {
        Self {
            supports_backtick_ident: true,
            supports_hash_line_comment: false,
            supports_mysql_conditional_comment: false,
            supports_nested_block_comments: false,
            supports_dollar_quoting: false,
            supports_e_escape_string: false,
            allow_backslash_escape_in_single_quotes: true,
            allow_backslash_escape_in_double_quotes: true,
            reject_mysql_delimiter_meta: false,
            reject_psql_backslash_meta: false,
            require_whitespace_after_dash_comment: false,
        }
    }

    #[must_use]
    pub const fn mssql_default() -> Self {
        Self {
            supports_backtick_ident: false,
            supports_hash_line_comment: false,
            supports_mysql_conditional_comment: false,
            supports_nested_block_comments: true,
            supports_dollar_quoting: false,
            supports_e_escape_string: false,
            allow_backslash_escape_in_single_quotes: false,
            allow_backslash_escape_in_double_quotes: false,
            reject_mysql_delimiter_meta: false,
            reject_psql_backslash_meta: false,
            require_whitespace_after_dash_comment: false,
        }
    }

    #[must_use]
    pub const fn for_engine(engine_kind: EngineKind) -> Self {
        match engine_kind {
            EngineKind::MySql | EngineKind::MariaDb => Self::mysql_default(),
            EngineKind::Postgres | EngineKind::CockroachDb | EngineKind::Redshift => {
                Self::postgres_default()
            }
            EngineKind::Sqlite | EngineKind::DuckDb | EngineKind::LibSql => Self::sqlite_default(),
            EngineKind::ClickHouse => Self::clickhouse_default(),
            EngineKind::Mssql => Self::mssql_default(),
        }
    }
}

/// Execution scope requested by the SQL editor (`blueprint.md §5.2`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ExecScope {
    Selection { start_byte: usize, end_byte: usize },
    CurrentStatement { cursor_byte: usize },
    AllStatements,
}

/// 1-based line and UTF-8 character column paired with UTF-8 byte offset.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SqlLocation {
    pub byte_offset: usize,
    pub line: u32,
    pub column: u32,
}

/// Single deterministically split SQL statement with exact source span and top-level keyword hint.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SqlStatementSpan {
    pub text: String,
    pub start: SqlLocation,
    pub end: SqlLocation,
    pub leading_keyword: Option<String>,
    pub is_read_only_hint: bool,
}

/// Deterministically splits SQL using the engine's default `SqlLexerProfile`.
pub fn split_sql_statements(
    engine_kind: EngineKind,
    sql: &str,
    scope: ExecScope,
) -> Result<Vec<SqlStatementSpan>, EngineError> {
    split_sql_statements_with_profile(SqlLexerProfile::for_engine(engine_kind), sql, scope)
}

/// Deterministically splits SQL according to an explicit `SqlLexerProfile` and requested `ExecScope`.
pub fn split_sql_statements_with_profile(
    profile: SqlLexerProfile,
    sql: &str,
    scope: ExecScope,
) -> Result<Vec<SqlStatementSpan>, EngineError> {
    match scope {
        ExecScope::Selection {
            start_byte,
            end_byte,
        } => {
            if start_byte > end_byte
                || end_byte > sql.len()
                || !sql.is_char_boundary(start_byte)
                || !sql.is_char_boundary(end_byte)
            {
                return Err(EngineError::new(
                    ErrorCategory::Protocol,
                    ExecutionPhase::Prepare,
                    KnownEffect::None,
                    false,
                    "Invalid SQL selection byte range.",
                    "Re-select the SQL text and run again.",
                ));
            }
            let slice = &sql[start_byte..end_byte];
            let base = location_at_byte(sql, start_byte);
            let spans = split_slice(profile, slice, base)?;
            if spans.is_empty() {
                return Err(empty_sql_error());
            }
            Ok(spans)
        }
        ExecScope::AllStatements => {
            let spans = split_slice(
                profile,
                sql,
                SqlLocation {
                    byte_offset: 0,
                    line: 1,
                    column: 1,
                },
            )?;
            if spans.is_empty() {
                return Err(empty_sql_error());
            }
            Ok(spans)
        }
        ExecScope::CurrentStatement { cursor_byte } => {
            let clamped = clamp_to_char_boundary(sql, cursor_byte);
            let spans = split_slice(
                profile,
                sql,
                SqlLocation {
                    byte_offset: 0,
                    line: 1,
                    column: 1,
                },
            )?;
            if spans.is_empty() {
                return Err(empty_sql_error());
            }
            if let Some(found) = spans
                .iter()
                .find(|s| clamped >= s.start.byte_offset && clamped <= s.end.byte_offset)
            {
                return Ok(vec![found.clone()]);
            }
            if let Some(prev) = spans.iter().rev().find(|s| s.end.byte_offset <= clamped) {
                return Ok(vec![prev.clone()]);
            }
            Ok(vec![spans[0].clone()])
        }
    }
}

fn empty_sql_error() -> EngineError {
    EngineError::new(
        ErrorCategory::Syntax,
        ExecutionPhase::Prepare,
        KnownEffect::None,
        false,
        "未检测到可执行的 SQL 语句。",
        "请输入或选中至少一条有效 SQL 语句后再运行。",
    )
}

fn clamp_to_char_boundary(s: &str, byte_idx: usize) -> usize {
    let mut idx = byte_idx.min(s.len());
    while idx > 0 && !s.is_char_boundary(idx) {
        idx -= 1;
    }
    idx
}

/// Computes 1-based `(line, column)` at a UTF-8 byte boundary.
#[must_use]
pub fn location_at_byte(sql: &str, target_byte: usize) -> SqlLocation {
    let clamped = clamp_to_char_boundary(sql, target_byte);
    let mut line: u32 = 1;
    let mut column: u32 = 1;
    for ch in sql[..clamped].chars() {
        if ch == '\n' {
            line += 1;
            column = 1;
        } else {
            column += 1;
        }
    }
    SqlLocation {
        byte_offset: clamped,
        line,
        column,
    }
}

fn split_slice(
    profile: SqlLexerProfile,
    sql: &str,
    base: SqlLocation,
) -> Result<Vec<SqlStatementSpan>, EngineError> {
    let bytes = sql.as_bytes();
    let len = bytes.len();
    let mut idx = 0usize;
    let mut line = base.line;
    let mut col = base.column;

    let mut results = Vec::new();
    let mut stmt_start: Option<SqlLocation> = None;
    let mut last_non_ws_end: Option<SqlLocation> = None;
    let mut leading_kw: Option<String> = None;
    let mut has_modifying_keyword = false;

    while idx < len {
        let cur_loc = SqlLocation {
            byte_offset: base.byte_offset + idx,
            line,
            column: col,
        };
        let b = bytes[idx];

        // Whitespace
        if b.is_ascii_whitespace() {
            advance_one_char(sql, &mut idx, &mut line, &mut col);
            continue;
        }

        // Reject psql backslash meta-commands at statement start
        if profile.reject_psql_backslash_meta && b == b'\\' && stmt_start.is_none() {
            let cmd = read_until_whitespace(&sql[idx..]);
            return Err(EngineError::new(
                ErrorCategory::Protocol,
                ExecutionPhase::Prepare,
                KnownEffect::None,
                false,
                format!(
                    "第 {} 行第 {} 列检测到不支持的 psql 客户端元命令 `{cmd}`。",
                    cur_loc.line, cur_loc.column
                ),
                "TableRay 仅执行标准 PostgreSQL SQL，请移除 psql 元命令后重试。",
            ));
        }

        // Line comment `--`
        if b == b'-' && idx + 1 < len && bytes[idx + 1] == b'-' {
            let is_line_comment = if profile.require_whitespace_after_dash_comment {
                idx + 2 >= len
                    || bytes[idx + 2].is_ascii_whitespace()
                    || bytes[idx + 2].is_ascii_control()
            } else {
                true
            };
            if is_line_comment {
                advance_ascii_n(2, &mut idx, &mut col);
                while idx < len && bytes[idx] != b'\n' {
                    advance_one_char(sql, &mut idx, &mut line, &mut col);
                }
                continue;
            }
        }

        // `#` line comment
        if profile.supports_hash_line_comment && b == b'#' {
            advance_ascii_n(1, &mut idx, &mut col);
            while idx < len && bytes[idx] != b'\n' {
                advance_one_char(sql, &mut idx, &mut line, &mut col);
            }
            continue;
        }

        // Block comment `/* ... */` (optionally nested or MySQL conditional /*! ... */)
        if b == b'/' && idx + 1 < len && bytes[idx + 1] == b'*' {
            let start_loc = cur_loc;
            let is_mysql_conditional = profile.supports_mysql_conditional_comment
                && idx + 2 < len
                && bytes[idx + 2] == b'!';
            advance_ascii_n(2, &mut idx, &mut col);
            let mut depth: u32 = 1;
            while idx < len && depth > 0 {
                if profile.supports_nested_block_comments
                    && bytes[idx] == b'/'
                    && idx + 1 < len
                    && bytes[idx + 1] == b'*'
                {
                    depth += 1;
                    advance_ascii_n(2, &mut idx, &mut col);
                } else if bytes[idx] == b'*' && idx + 1 < len && bytes[idx + 1] == b'/' {
                    depth -= 1;
                    advance_ascii_n(2, &mut idx, &mut col);
                } else {
                    advance_one_char(sql, &mut idx, &mut line, &mut col);
                }
            }
            if depth > 0 {
                return Err(unclosed_delimiter_error("块注释 /* ... */", start_loc));
            }
            if is_mysql_conditional {
                if stmt_start.is_none() {
                    stmt_start = Some(start_loc);
                }
                last_non_ws_end = Some(SqlLocation {
                    byte_offset: base.byte_offset + idx,
                    line,
                    column: col,
                });
            }
            continue;
        }

        // Statement terminator `;`
        if b == b';' {
            if let (Some(start), Some(end)) = (stmt_start.take(), last_non_ws_end.take()) {
                let raw_start = start.byte_offset - base.byte_offset;
                let raw_end = end.byte_offset - base.byte_offset;
                let text = sql[raw_start..raw_end].trim().to_owned();
                if !text.is_empty() {
                    let kw = leading_kw.take();
                    let read_only = is_read_only_statement(kw.as_deref(), has_modifying_keyword);
                    results.push(SqlStatementSpan {
                        text,
                        start,
                        end,
                        leading_keyword: kw,
                        is_read_only_hint: read_only,
                    });
                }
            }
            leading_kw = None;
            has_modifying_keyword = false;
            advance_ascii_n(1, &mut idx, &mut col);
            continue;
        }

        // Start of a real SQL token
        if stmt_start.is_none() {
            stmt_start = Some(cur_loc);
        }

        // E'...' escape string
        if profile.supports_e_escape_string
            && (b == b'E' || b == b'e')
            && idx + 1 < len
            && bytes[idx + 1] == b'\''
        {
            let start_loc = cur_loc;
            advance_ascii_n(1, &mut idx, &mut col);
            scan_single_quoted(sql, &mut idx, &mut line, &mut col, true, start_loc)?;
            last_non_ws_end = Some(SqlLocation {
                byte_offset: base.byte_offset + idx,
                line,
                column: col,
            });
            continue;
        }

        // Single-quoted string
        if b == b'\'' {
            scan_single_quoted(
                sql,
                &mut idx,
                &mut line,
                &mut col,
                profile.allow_backslash_escape_in_single_quotes,
                cur_loc,
            )?;
            last_non_ws_end = Some(SqlLocation {
                byte_offset: base.byte_offset + idx,
                line,
                column: col,
            });
            continue;
        }

        // Dollar-quoted string `$$...$$` or `$tag$...$tag$`
        if profile.supports_dollar_quoting
            && b == b'$'
            && let Some(tag_len) = match_dollar_tag(&bytes[idx..])
        {
            let start_loc = cur_loc;
            let tag = &bytes[idx..idx + tag_len];
            advance_ascii_n(tag_len, &mut idx, &mut col);
            let mut closed = false;
            while idx + tag_len <= len {
                if &bytes[idx..idx + tag_len] == tag {
                    advance_ascii_n(tag_len, &mut idx, &mut col);
                    closed = true;
                    break;
                }
                advance_one_char(sql, &mut idx, &mut line, &mut col);
            }
            if !closed {
                return Err(unclosed_delimiter_error("美元引号 $$...$$", start_loc));
            }
            last_non_ws_end = Some(SqlLocation {
                byte_offset: base.byte_offset + idx,
                line,
                column: col,
            });
            continue;
        }

        // Quoted identifiers / strings: `"..."` or `` `...` ``
        if b == b'"' || (profile.supports_backtick_ident && b == b'`') {
            let quote = b;
            let start_loc = cur_loc;
            let allow_backslash_escape =
                profile.allow_backslash_escape_in_double_quotes && quote == b'"';
            advance_ascii_n(1, &mut idx, &mut col);
            let mut closed = false;
            while idx < len {
                if allow_backslash_escape && bytes[idx] == b'\\' {
                    advance_ascii_n(1, &mut idx, &mut col);
                    if idx < len {
                        advance_one_char(sql, &mut idx, &mut line, &mut col);
                    }
                    continue;
                }
                if bytes[idx] == quote {
                    advance_ascii_n(1, &mut idx, &mut col);
                    if idx < len && bytes[idx] == quote {
                        advance_ascii_n(1, &mut idx, &mut col);
                        continue;
                    }
                    closed = true;
                    break;
                }
                advance_one_char(sql, &mut idx, &mut line, &mut col);
            }
            if !closed {
                let label = if quote == b'`' {
                    "反引号标识符 `...`"
                } else {
                    "双引号标识符 \"...\""
                };
                return Err(unclosed_delimiter_error(label, start_loc));
            }
            last_non_ws_end = Some(SqlLocation {
                byte_offset: base.byte_offset + idx,
                line,
                column: col,
            });
            continue;
        }

        // Bare ASCII keyword/identifier
        if b.is_ascii_alphabetic() || b == b'_' {
            let word_start = idx;
            while idx < len && (bytes[idx].is_ascii_alphanumeric() || bytes[idx] == b'_') {
                advance_ascii_n(1, &mut idx, &mut col);
            }
            let word_upper = sql[word_start..idx].to_ascii_uppercase();
            if leading_kw.is_none() {
                if profile.reject_mysql_delimiter_meta
                    && matches!(word_upper.as_str(), "DELIMITER" | "SOURCE")
                {
                    return Err(EngineError::new(
                        ErrorCategory::Protocol,
                        ExecutionPhase::Prepare,
                        KnownEffect::None,
                        false,
                        format!(
                            "第 {} 行第 {} 列检测到不支持的 MySQL 客户端指令 `{word_upper}`。",
                            cur_loc.line, cur_loc.column
                        ),
                        "请移除客户端元命令，或手动框选需要执行的标准 SQL 语句。",
                    ));
                }
                leading_kw = Some(word_upper.clone());
            }
            if matches!(
                word_upper.as_str(),
                "INSERT"
                    | "UPDATE"
                    | "DELETE"
                    | "MERGE"
                    | "TRUNCATE"
                    | "DROP"
                    | "ALTER"
                    | "CREATE"
                    | "GRANT"
                    | "REVOKE"
                    | "CALL"
                    | "DO"
                    | "ANALYZE"
            ) {
                has_modifying_keyword = true;
            }
            last_non_ws_end = Some(SqlLocation {
                byte_offset: base.byte_offset + idx,
                line,
                column: col,
            });
            continue;
        }

        // Any other character / operator / multi-byte UTF-8 char
        advance_one_char(sql, &mut idx, &mut line, &mut col);
        last_non_ws_end = Some(SqlLocation {
            byte_offset: base.byte_offset + idx,
            line,
            column: col,
        });
    }

    if let (Some(start), Some(end)) = (stmt_start, last_non_ws_end) {
        let raw_start = start.byte_offset - base.byte_offset;
        let raw_end = end.byte_offset - base.byte_offset;
        let text = sql[raw_start..raw_end].trim().to_owned();
        if !text.is_empty() {
            let read_only = is_read_only_statement(leading_kw.as_deref(), has_modifying_keyword);
            results.push(SqlStatementSpan {
                text,
                start,
                end,
                leading_keyword: leading_kw,
                is_read_only_hint: read_only,
            });
        }
    }

    Ok(results)
}

fn scan_single_quoted(
    sql: &str,
    idx: &mut usize,
    line: &mut u32,
    col: &mut u32,
    backslash_escape: bool,
    start_loc: SqlLocation,
) -> Result<(), EngineError> {
    let bytes = sql.as_bytes();
    let len = bytes.len();
    advance_ascii_n(1, idx, col);
    while *idx < len {
        if backslash_escape && bytes[*idx] == b'\\' {
            advance_ascii_n(1, idx, col);
            if *idx < len {
                advance_one_char(sql, idx, line, col);
            }
            continue;
        }
        if bytes[*idx] == b'\'' {
            advance_ascii_n(1, idx, col);
            if *idx < len && bytes[*idx] == b'\'' {
                advance_ascii_n(1, idx, col);
                continue;
            }
            return Ok(());
        }
        advance_one_char(sql, idx, line, col);
    }
    Err(unclosed_delimiter_error("单引号字符串 '...'", start_loc))
}

fn match_dollar_tag(slice: &[u8]) -> Option<usize> {
    if slice.len() < 2 || slice[0] != b'$' {
        return None;
    }
    if slice[1] == b'$' {
        return Some(2);
    }
    if !(slice[1].is_ascii_alphabetic() || slice[1] == b'_') {
        return None;
    }
    let mut i = 2;
    while i < slice.len() && (slice[i].is_ascii_alphanumeric() || slice[i] == b'_') {
        i += 1;
    }
    if i < slice.len() && slice[i] == b'$' {
        Some(i + 1)
    } else {
        None
    }
}

fn is_read_only_statement(leading_kw: Option<&str>, has_modifying_keyword: bool) -> bool {
    match leading_kw {
        Some("SELECT" | "SHOW" | "DESCRIBE" | "DESC" | "VALUES" | "TABLE") => {
            !has_modifying_keyword
        }
        Some("WITH" | "EXPLAIN") => !has_modifying_keyword,
        _ => false,
    }
}

fn read_until_whitespace(s: &str) -> &str {
    s.split_whitespace().next().unwrap_or(s)
}

fn unclosed_delimiter_error(kind: &str, loc: SqlLocation) -> EngineError {
    EngineError::new(
        ErrorCategory::Syntax,
        ExecutionPhase::Prepare,
        KnownEffect::None,
        false,
        format!(
            "第 {} 行第 {} 列存在未闭合的{kind}，已停止自动语句拆分。",
            loc.line, loc.column
        ),
        "请补全闭合符号，或手动框选需要执行的语句后再运行。",
    )
}

fn advance_ascii_n(n: usize, idx: &mut usize, col: &mut u32) {
    *idx += n;
    *col += n as u32;
}

fn advance_one_char(sql: &str, idx: &mut usize, line: &mut u32, col: &mut u32) {
    if let Some(ch) = sql[*idx..].chars().next() {
        *idx += ch.len_utf8();
        if ch == '\n' {
            *line += 1;
            *col = 1;
        } else {
            *col += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_mysql_strings_escapes_backticks_and_hash_comments() {
        let sql = "\
# MySQL 注释含分号 ;
SELECT 'a\\'b;c', `col;1` FROM `sales`.`orders`; -- trailing ;
SELECT 2;
";
        let spans = split_sql_statements(EngineKind::MySql, sql, ExecScope::AllStatements)
            .expect("split mysql");
        assert_eq!(spans.len(), 2);
        assert_eq!(spans[0].leading_keyword.as_deref(), Some("SELECT"));
        assert!(spans[0].is_read_only_hint);
        assert_eq!(spans[0].start.line, 2);
        assert_eq!(spans[1].text, "SELECT 2");
        assert_eq!(spans[1].start.line, 3);
    }

    #[test]
    fn handles_pg_dollar_quotes_nested_comments_and_do_block_keyword() {
        let sql = "\
/* outer /* nested ; comment */ still outer */
DO $fn$
BEGIN
  PERFORM 'hello;world';
END;
$fn$;
SELECT $$semi;inside$$ AS val;
";
        let spans = split_sql_statements(EngineKind::Postgres, sql, ExecScope::AllStatements)
            .expect("split pg");
        assert_eq!(spans.len(), 2);
        assert_eq!(spans[0].leading_keyword.as_deref(), Some("DO"));
        assert!(!spans[0].is_read_only_hint);
        assert_eq!(spans[1].leading_keyword.as_deref(), Some("SELECT"));
        assert!(spans[1].is_read_only_hint);
    }

    #[test]
    fn rejects_unsupported_client_meta_commands() {
        let pg_err = split_sql_statements(
            EngineKind::Postgres,
            "\\dt public.*",
            ExecScope::AllStatements,
        )
        .expect_err("psql meta must fail");
        assert_eq!(pg_err.category, ErrorCategory::Protocol);
        assert!(pg_err.ui_detail.contains("\\dt"));

        let my_err = split_sql_statements(
            EngineKind::MySql,
            "DELIMITER //\nSELECT 1//",
            ExecScope::AllStatements,
        )
        .expect_err("DELIMITER must fail");
        assert_eq!(my_err.category, ErrorCategory::Protocol);
        assert!(my_err.ui_detail.contains("DELIMITER"));
    }

    #[test]
    fn stops_splitting_on_unclosed_delimiters_with_exact_location() {
        let err = split_sql_statements(
            EngineKind::Postgres,
            "SELECT 1;\nSELECT $$unclosed",
            ExecScope::AllStatements,
        )
        .expect_err("unclosed dollar quote must fail");
        assert_eq!(err.category, ErrorCategory::Syntax);
        assert!(err.ui_detail.contains("第 2 行第 8 列"));

        let err2 = split_sql_statements(
            EngineKind::Postgres,
            "/* outer /* inner */ still unclosed",
            ExecScope::AllStatements,
        )
        .expect_err("unclosed nested block comment must fail");
        assert_eq!(err2.category, ErrorCategory::Syntax);
    }

    #[test]
    fn selects_current_statement_with_multibyte_utf8_offsets() {
        let sql = "SELECT '中文订单';\nSELECT '第二条记录' AS title;\nSELECT 3;";
        let second_offset = sql.find("第二条").expect("utf8 offset");
        let spans = split_sql_statements(
            EngineKind::Postgres,
            sql,
            ExecScope::CurrentStatement {
                cursor_byte: second_offset,
            },
        )
        .expect("current statement");
        assert_eq!(spans.len(), 1);
        assert_eq!(spans[0].start.line, 2);
        assert_eq!(spans[0].text, "SELECT '第二条记录' AS title");
    }

    #[test]
    fn selection_scope_preserves_original_line_and_column() {
        let sql = "SELECT 1;\n  SELECT '选中' AS ok;\nSELECT 3;";
        let start = sql.find("SELECT '选中'").expect("start");
        let end = start + "SELECT '选中' AS ok".len();
        let spans = split_sql_statements(
            EngineKind::MySql,
            sql,
            ExecScope::Selection {
                start_byte: start,
                end_byte: end,
            },
        )
        .expect("selection");
        assert_eq!(spans.len(), 1);
        assert_eq!(spans[0].start.line, 2);
        assert_eq!(spans[0].start.column, 3);
        assert_eq!(spans[0].text, "SELECT '选中' AS ok");
    }

    #[test]
    fn detects_modifying_cte_as_non_read_only() {
        let sql = "WITH deleted AS (DELETE FROM orders RETURNING *) SELECT * FROM deleted;";
        let spans =
            split_sql_statements(EngineKind::Postgres, sql, ExecScope::AllStatements).expect("cte");
        assert_eq!(spans.len(), 1);
        assert!(!spans[0].is_read_only_hint);
    }
}
