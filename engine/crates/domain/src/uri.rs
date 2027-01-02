use std::collections::BTreeMap;

use crate::{
    ConnectionEndpoint, DEFAULT_LOCAL_FILE_BUSY_TIMEOUT_MS, EngineError, EngineKind,
    EphemeralCredential, ErrorCategory, ExecutionPhase, KnownEffect, SshPolicy, TlsPolicy,
};

/// Result of parsing a standard database connection URI (`ADR-0015`).
///
/// Passwords are isolated inside `EphemeralCredential` (zeroized on drop, redacted in `Debug`).
#[derive(Clone)]
pub struct ParsedConnectionUri {
    pub engine_kind: EngineKind,
    pub endpoint: ConnectionEndpoint,
    pub suggested_name: String,
    pub default_database: Option<String>,
    pub password: Option<EphemeralCredential>,
}

impl std::fmt::Debug for ParsedConnectionUri {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ParsedConnectionUri")
            .field("engine_kind", &self.engine_kind)
            .field("endpoint", &self.endpoint)
            .field("suggested_name", &self.suggested_name)
            .field("default_database", &self.default_database)
            .field("password", &self.password.as_ref().map(|_| "[REDACTED]"))
            .finish()
    }
}

/// Parses standard database connection URIs into a typed engine, endpoint, and optional secret.
///
/// Supported schemes:
/// - `mysql://`, `mariadb://`
/// - `postgres://`, `postgresql://`, `cockroachdb://`, `redshift://`
/// - `sqlite://`, `sqlite3://`, `duckdb://`, `file://` (inferred from `.duckdb` vs `.sqlite/.db`)
/// - `libsql://`
/// - `clickhouse://`, `clickhouses://`
/// - `mssql://`, `sqlserver://`
pub fn parse_connection_uri(raw: &str) -> Result<ParsedConnectionUri, EngineError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(uri_err(
            "连接 URI 不能为空。",
            "请粘贴有效的数据库连接 URI（例如 postgres://user:pass@host:5432/db）。",
        ));
    }
    if trimmed.contains('\n') || trimmed.contains('\r') || trimmed.contains('\0') {
        return Err(uri_err(
            "连接 URI 包含非法换行或空字节字符。",
            "请仅粘贴单行数据库连接 URI。",
        ));
    }

    let (scheme_raw, rest) = trimmed.split_once("://").ok_or_else(|| {
        uri_err(
            "连接 URI 缺少协议前缀（例如 mysql://、postgres://、sqlite://）。",
            "请补充完整协议前缀后再试。",
        )
    })?;
    let scheme = scheme_raw.trim().to_ascii_lowercase();

    match scheme.as_str() {
        "sqlite" | "sqlite3" => parse_local_file_uri(EngineKind::Sqlite, rest),
        "duckdb" => parse_local_file_uri(EngineKind::DuckDb, rest),
        "file" => {
            let lower = rest.to_ascii_lowercase();
            let engine = if lower.contains(".duckdb") || lower.contains(".ddb") {
                EngineKind::DuckDb
            } else {
                EngineKind::Sqlite
            };
            parse_local_file_uri(engine, rest)
        }
        "libsql" => parse_libsql_uri(rest),
        "clickhouse" | "clickhouses" => parse_clickhouse_uri(scheme == "clickhouses", rest),
        "mysql" => parse_tcp_uri(EngineKind::MySql, 3306, rest),
        "mariadb" => parse_tcp_uri(EngineKind::MariaDb, 3306, rest),
        "postgres" | "postgresql" => parse_tcp_uri(EngineKind::Postgres, 5432, rest),
        "cockroachdb" | "cockroach" => parse_tcp_uri(EngineKind::CockroachDb, 26257, rest),
        "redshift" => parse_tcp_uri(EngineKind::Redshift, 5439, rest),
        "mssql" | "sqlserver" => parse_tcp_uri(EngineKind::Mssql, 1433, rest),
        _ => Err(uri_err(
            format!("暂不支持的连接 URI 协议 `{scheme}://`。"),
            "当前支持 mysql://、mariadb://、postgres://、cockroachdb://、redshift://、sqlite://、duckdb://、libsql://、clickhouse://、mssql://。",
        )),
    }
}

fn parse_local_file_uri(
    engine_kind: EngineKind,
    rest: &str,
) -> Result<ParsedConnectionUri, EngineError> {
    let (path_part, query_part) = split_query(rest);
    let params = parse_query_params(query_part);

    let decoded_path = percent_decode(path_part)?;
    let normalized = if let Some(stripped) = decoded_path.strip_prefix("localhost/") {
        format!("/{stripped}")
    } else {
        decoded_path
    };

    if normalized.trim().is_empty() {
        return Err(uri_err(
            "本地数据库 URI 未指定文件路径。",
            "例如：sqlite:///Users/dev/sample.sqlite 或 duckdb:///path/to/analytics.duckdb。",
        ));
    }

    let open_read_only = params
        .get("mode")
        .is_some_and(|v| v.eq_ignore_ascii_case("ro") || v.eq_ignore_ascii_case("readonly"))
        || params
            .get("read_only")
            .or_else(|| params.get("readonly"))
            .is_some_and(|v| is_truthy(v));

    let suggested_name = normalized
        .rsplit('/')
        .next()
        .filter(|s| !s.is_empty())
        .unwrap_or(engine_kind.display_name())
        .to_owned();

    Ok(ParsedConnectionUri {
        engine_kind,
        endpoint: ConnectionEndpoint::LocalFile {
            file_path: normalized,
            open_read_only,
            create_if_missing: false,
            enable_foreign_keys: true,
            busy_timeout_ms: DEFAULT_LOCAL_FILE_BUSY_TIMEOUT_MS,
        },
        suggested_name,
        default_database: None,
        password: None,
    })
}

fn parse_libsql_uri(rest: &str) -> Result<ParsedConnectionUri, EngineError> {
    let (path_and_auth, query_part) = split_query(rest);
    let params = parse_query_params(query_part);
    let (authority, _path) = split_authority_and_path(path_and_auth);
    let (user_info, host_port) = split_userinfo(authority);

    if host_port.trim().is_empty() {
        return Err(uri_err(
            "LibSQL URI 缺少主机地址。",
            "例如：libsql://my-db-org.turso.io?authToken=...",
        ));
    }

    let (username, mut password) = parse_userinfo(user_info)?;
    if password.is_none()
        && let Some(token) = params
            .get("authtoken")
            .or_else(|| params.get("auth_token"))
            .or_else(|| params.get("token"))
            .filter(|t| !t.is_empty())
    {
        password = Some(EphemeralCredential::new(token.clone()));
    }

    let host_only = split_host_port(host_port, 443)?.0;
    let tls_policy = resolve_tls_policy(&host_only, params.get("sslmode").map(String::as_str));

    Ok(ParsedConnectionUri {
        engine_kind: EngineKind::LibSql,
        endpoint: ConnectionEndpoint::CloudHttp {
            endpoint_url: format!("libsql://{host_port}"),
            username,
            tls_policy,
            credential_ref: None,
            extra_params: BTreeMap::new(),
        },
        suggested_name: format!("LibSQL · {host_only}"),
        default_database: None,
        password,
    })
}

fn parse_clickhouse_uri(use_https: bool, rest: &str) -> Result<ParsedConnectionUri, EngineError> {
    let (path_and_auth, query_part) = split_query(rest);
    let params = parse_query_params(query_part);
    let (authority, path) = split_authority_and_path(path_and_auth);
    let (user_info, host_port) = split_userinfo(authority);

    let default_port = if use_https { 8443 } else { 8123 };
    let (host, port) = split_host_port(host_port, default_port)?;
    let (username, password) = parse_userinfo(user_info)?;
    let scheme = if use_https { "https" } else { "http" };
    let default_db = path
        .trim_matches('/')
        .split('/')
        .next()
        .filter(|s| !s.is_empty())
        .map(percent_decode)
        .transpose()?
        .or_else(|| params.get("database").cloned());

    let tls_policy = if use_https {
        resolve_tls_policy(&host, params.get("sslmode").map(String::as_str))
    } else if is_local_host(&host) {
        TlsPolicy::Disabled
    } else {
        resolve_tls_policy(&host, params.get("sslmode").map(String::as_str))
    };

    Ok(ParsedConnectionUri {
        engine_kind: EngineKind::ClickHouse,
        endpoint: ConnectionEndpoint::CloudHttp {
            endpoint_url: format!("{scheme}://{host}:{port}"),
            username: username.or_else(|| Some("default".to_owned())),
            tls_policy,
            credential_ref: None,
            extra_params: BTreeMap::new(),
        },
        suggested_name: format!("ClickHouse · {host}"),
        default_database: default_db,
        password,
    })
}

fn parse_tcp_uri(
    engine_kind: EngineKind,
    default_port: u16,
    rest: &str,
) -> Result<ParsedConnectionUri, EngineError> {
    let (path_and_auth, query_part) = split_query(rest);
    let params = parse_query_params(query_part);
    let (authority, path) = split_authority_and_path(path_and_auth);
    let (user_info, host_port) = split_userinfo(authority);

    let (host, port) = split_host_port(host_port, default_port)?;
    let (username, password) = parse_userinfo(user_info)?;
    let username = username.unwrap_or_default();

    let default_database = path
        .trim_matches('/')
        .split('/')
        .next()
        .filter(|s| !s.is_empty())
        .map(percent_decode)
        .transpose()?
        .or_else(|| params.get("database").cloned());

    let tls_mode = params
        .get("sslmode")
        .or_else(|| params.get("ssl-mode"))
        .or_else(|| params.get("tls"))
        .map(String::as_str);
    let tls_policy = resolve_tls_policy(&host, tls_mode);

    let suggested_name = match &default_database {
        Some(db) if !db.is_empty() => format!("{} · {db}", engine_kind.short_label()),
        _ => format!("{} · {host}", engine_kind.short_label()),
    };

    Ok(ParsedConnectionUri {
        engine_kind,
        endpoint: ConnectionEndpoint::Tcp {
            host,
            port,
            username,
            tls_policy,
            ssh_policy: SshPolicy::None,
            credential_ref: None,
        },
        suggested_name,
        default_database,
        password,
    })
}

fn split_query(input: &str) -> (&str, &str) {
    let without_fragment = input.split('#').next().unwrap_or(input);
    without_fragment
        .split_once('?')
        .unwrap_or((without_fragment, ""))
}

fn split_authority_and_path(input: &str) -> (&str, &str) {
    match input.find('/') {
        Some(idx) => (&input[..idx], &input[idx..]),
        None => (input, ""),
    }
}

fn split_userinfo(authority: &str) -> (Option<&str>, &str) {
    match authority.rsplit_once('@') {
        Some((user, host)) => (Some(user), host),
        None => (None, authority),
    }
}

fn parse_userinfo(
    userinfo: Option<&str>,
) -> Result<(Option<String>, Option<EphemeralCredential>), EngineError> {
    let Some(raw) = userinfo else {
        return Ok((None, None));
    };
    if raw.is_empty() {
        return Ok((None, None));
    }
    match raw.split_once(':') {
        Some((u, p)) => {
            let user = percent_decode(u)?;
            let pass = percent_decode(p)?;
            Ok((
                (!user.is_empty()).then_some(user),
                (!pass.is_empty()).then(|| EphemeralCredential::new(pass)),
            ))
        }
        None => {
            let user = percent_decode(raw)?;
            Ok(((!user.is_empty()).then_some(user), None))
        }
    }
}

fn split_host_port(host_port: &str, default_port: u16) -> Result<(String, u16), EngineError> {
    let trimmed = host_port.trim();
    if trimmed.is_empty() {
        return Err(uri_err(
            "连接 URI 缺少主机地址。",
            "请确认主机名与端口格式正确（例如 127.0.0.1:5432）。",
        ));
    }

    if let Some(rest) = trimmed.strip_prefix('[') {
        let (ipv6, tail) = rest.split_once(']').ok_or_else(|| {
            uri_err(
                "IPv6 主机地址缺少闭合方括号 `]`。",
                "请检查连接 URI 中的 IPv6 地址格式。",
            )
        })?;
        let port = if let Some(port_str) = tail.strip_prefix(':') {
            parse_port_str(port_str)?
        } else if tail.is_empty() {
            default_port
        } else {
            return Err(uri_err("主机端口格式无效。", "请检查连接 URI 格式。"));
        };
        return Ok((ipv6.to_owned(), port));
    }

    if let Some((host, port_str)) = trimmed.rsplit_once(':')
        && !host.contains(':')
    {
        if host.trim().is_empty() {
            return Err(uri_err(
                "连接 URI 缺少主机名。",
                "请确认主机名与端口格式正确。",
            ));
        }
        return Ok((host.trim().to_owned(), parse_port_str(port_str)?));
    }

    Ok((trimmed.to_owned(), default_port))
}

fn parse_port_str(raw: &str) -> Result<u16, EngineError> {
    let port = raw.trim().parse::<u16>().map_err(|_| {
        uri_err(
            format!("无效端口号 `{raw}`。"),
            "端口必须为 1 – 65535 之间的整数。",
        )
    })?;
    if port == 0 {
        return Err(uri_err(
            "端口号不能为 0。",
            "端口必须为 1 – 65535 之间的整数。",
        ));
    }
    Ok(port)
}

fn parse_query_params(query: &str) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    for pair in query.split('&').filter(|s| !s.is_empty()) {
        let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
        if let (Ok(dk), Ok(dv)) = (percent_decode(k), percent_decode(v)) {
            map.insert(dk.to_ascii_lowercase(), dv);
        }
    }
    map
}

fn resolve_tls_policy(host: &str, mode: Option<&str>) -> TlsPolicy {
    match mode.map(|s| s.trim().to_ascii_lowercase()).as_deref() {
        Some("disable" | "disabled" | "false" | "0" | "off") => TlsPolicy::Disabled,
        Some("require" | "required" | "prefer" | "skip-verify") => TlsPolicy::RequiredNoVerify,
        Some("verify-ca" | "verify_ca") => TlsPolicy::VerifyCa {
            custom_ca_pem: None,
        },
        Some("verify-full" | "verify_full" | "verify-identity" | "true" | "1") => {
            TlsPolicy::VerifyFull {
                custom_ca_pem: None,
            }
        }
        _ => {
            if is_local_host(host) {
                TlsPolicy::Disabled
            } else {
                TlsPolicy::VerifyFull {
                    custom_ca_pem: None,
                }
            }
        }
    }
}

fn is_local_host(host: &str) -> bool {
    let lower = host.trim().to_ascii_lowercase();
    lower == "localhost" || lower == "127.0.0.1" || lower == "::1"
}

fn is_truthy(val: &str) -> bool {
    matches!(
        val.trim().to_ascii_lowercase().as_str(),
        "1" | "true" | "yes" | "on"
    )
}

fn percent_decode(input: &str) -> Result<String, EngineError> {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            if i + 2 >= bytes.len() {
                return Err(uri_err(
                    "连接 URI 中包含不完整的百分号转义序列。",
                    "请检查密码或路径中的特殊字符编码。",
                ));
            }
            let hi = hex_val(bytes[i + 1])?;
            let lo = hex_val(bytes[i + 2])?;
            out.push((hi << 4) | lo);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).map_err(|_| {
        uri_err(
            "连接 URI 解码后不是有效的 UTF-8 字符串。",
            "请确认连接 URI 使用标准 UTF-8 百分号编码。",
        )
    })
}

fn hex_val(b: u8) -> Result<u8, EngineError> {
    match b {
        b'0'..=b'9' => Ok(b - b'0'),
        b'a'..=b'f' => Ok(b - b'a' + 10),
        b'A'..=b'F' => Ok(b - b'A' + 10),
        _ => Err(uri_err(
            "连接 URI 包含无效的十六进制转义字符。",
            "请检查 URI 中的 `%XX` 编码。",
        )),
    }
}

fn uri_err(ui_detail: impl Into<String>, next_action: impl Into<String>) -> EngineError {
    EngineError::new(
        ErrorCategory::Constraint,
        ExecutionPhase::Prepare,
        KnownEffect::None,
        false,
        ui_detail,
        next_action,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_postgres_mysql_mariadb_mssql_cockroach_redshift_uris() {
        let pg = parse_connection_uri(
            "postgresql://alice:p%40ss%2Fword@db.example.internal:5433/orders?sslmode=verify-ca",
        )
        .expect("pg");
        assert_eq!(pg.engine_kind, EngineKind::Postgres);
        assert_eq!(pg.default_database.as_deref(), Some("orders"));
        assert_eq!(
            pg.password.as_ref().map(EphemeralCredential::expose_secret),
            Some("p@ss/word")
        );
        assert!(matches!(
            pg.endpoint,
            ConnectionEndpoint::Tcp {
                ref host,
                port: 5433,
                ref username,
                tls_policy: TlsPolicy::VerifyCa { custom_ca_pem: None },
                ..
            } if host == "db.example.internal" && username == "alice"
        ));

        let my = parse_connection_uri("mysql://root@127.0.0.1/sales").expect("mysql");
        assert_eq!(my.engine_kind, EngineKind::MySql);
        assert!(matches!(
            my.endpoint,
            ConnectionEndpoint::Tcp {
                port: 3306,
                tls_policy: TlsPolicy::Disabled,
                ..
            }
        ));

        let maria = parse_connection_uri("mariadb://dev:123@localhost:3307/app").expect("mariadb");
        assert_eq!(maria.engine_kind, EngineKind::MariaDb);

        let crdb = parse_connection_uri("cockroachdb://root@127.0.0.1/defaultdb").expect("crdb");
        assert_eq!(crdb.engine_kind, EngineKind::CockroachDb);
        assert!(matches!(
            crdb.endpoint,
            ConnectionEndpoint::Tcp { port: 26257, .. }
        ));

        let rs = parse_connection_uri("redshift://bi@rs.cluster.aws/analytics").expect("rs");
        assert_eq!(rs.engine_kind, EngineKind::Redshift);
        assert!(matches!(
            rs.endpoint,
            ConnectionEndpoint::Tcp {
                port: 5439,
                tls_policy: TlsPolicy::VerifyFull { .. },
                ..
            }
        ));

        let ms = parse_connection_uri("mssql://sa:Secret!@127.0.0.1/master").expect("mssql");
        assert_eq!(ms.engine_kind, EngineKind::Mssql);
        assert!(matches!(
            ms.endpoint,
            ConnectionEndpoint::Tcp { port: 1433, .. }
        ));
    }

    #[test]
    fn parses_local_file_and_cloud_http_uris_with_secret_redaction() {
        let sl =
            parse_connection_uri("sqlite:///tmp/demo%20db/app.sqlite?mode=ro").expect("sqlite");
        assert_eq!(sl.engine_kind, EngineKind::Sqlite);
        assert!(matches!(
            sl.endpoint,
            ConnectionEndpoint::LocalFile {
                ref file_path,
                open_read_only: true,
                ..
            } if file_path == "/tmp/demo db/app.sqlite"
        ));

        let dk = parse_connection_uri("duckdb:///tmp/metrics.duckdb").expect("duckdb");
        assert_eq!(dk.engine_kind, EngineKind::DuckDb);

        let ch = parse_connection_uri("clickhouses://analyst:tok123@ch.example.com/logs")
            .expect("clickhouse");
        assert_eq!(ch.engine_kind, EngineKind::ClickHouse);
        assert_eq!(ch.default_database.as_deref(), Some("logs"));
        assert!(!format!("{ch:?}").contains("tok123"));

        let ls = parse_connection_uri("libsql://my-db-org.turso.io?authToken=eyJsecret")
            .expect("libsql");
        assert_eq!(ls.engine_kind, EngineKind::LibSql);
        assert_eq!(
            ls.password.as_ref().map(EphemeralCredential::expose_secret),
            Some("eyJsecret")
        );
        assert!(!format!("{ls:?}").contains("eyJsecret"));
    }

    #[test]
    fn rejects_invalid_uris() {
        assert!(parse_connection_uri("").is_err());
        assert!(parse_connection_uri("redis://localhost:6379").is_err());
        assert!(parse_connection_uri("postgres://user@host:0/db").is_err());
        assert!(parse_connection_uri("mysql://user:pass\n@host/db").is_err());
    }
}
