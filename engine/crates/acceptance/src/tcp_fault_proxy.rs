//! Real local TCP protocol-frame fault injection proxy embedded exclusively in
//! `tableray-acceptance` (`127.0.0.1:0` -> Docker MySQL 8.4.4 / PostgreSQL 17.2).
//!
//! Zero `#[cfg(test)]` hooks exist in production drivers (`tableray-mysql` / `tableray-postgres`).
//! Fault rules inject authentic kernel-level `TCP RST` (`SO_LINGER(0)`) at deterministic
//! protocol-frame boundaries (`COMMIT` before forward, `COMMIT` after forward before server ACK,
//! or mid-DML before ACK).

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use tableray_domain::EngineKind;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::Mutex;
use tokio::task::JoinHandle;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FaultRule {
    /// Clean pass-through without fault injection.
    PassThrough,
    /// Intercepts client `COMMIT` frame BEFORE forwarding to DB and injects `TCP RST` to client.
    /// Result: DB never committed; client is in `UnknownCommit` -> readback probe sees `StillAtOriginal`.
    DropBeforeForwardCommit,
    /// Forwards client `COMMIT` frame to DB, waits for DB's `OK`/`CommandComplete` frame,
    /// intercepts it and injects `TCP RST` to client.
    /// Result: DB 100% committed; client is in `UnknownCommit` -> readback probe sees `AllMatchedCommitted`.
    DropAfterCommitBeforeAck,
    /// Forwards a client SQL frame matching `sql_fragment` (case-insensitive) to DB, then intercepts
    /// server ACK with `TCP RST` (used to test mid-execution hand-written SQL `Database`-level verification).
    DropAfterQueryFragmentBeforeAck { sql_fragment: String },
}

pub struct LocalTcpFaultProxy {
    local_port: u16,
    rule: Arc<Mutex<FaultRule>>,
    fired: Arc<AtomicBool>,
    task: JoinHandle<()>,
}

impl LocalTcpFaultProxy {
    pub async fn start(
        dialect: EngineKind,
        upstream_host: String,
        upstream_port: u16,
        initial_rule: FaultRule,
    ) -> Result<Self, String> {
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .map_err(|e| format!("bind local fault proxy: {e}"))?;
        let local_port = listener
            .local_addr()
            .map_err(|e| format!("read local proxy addr: {e}"))?
            .port();

        let rule = Arc::new(Mutex::new(initial_rule));
        let fired = Arc::new(AtomicBool::new(false));
        let rule_clone = Arc::clone(&rule);
        let fired_clone = Arc::clone(&fired);

        let task = tokio::spawn(async move {
            loop {
                let Ok((client, _)) = listener.accept().await else {
                    break;
                };
                let up_host = upstream_host.clone();
                let r = Arc::clone(&rule_clone);
                let f = Arc::clone(&fired_clone);
                tokio::spawn(async move {
                    let _ = handle_connection(dialect, client, &up_host, upstream_port, r, f).await;
                });
            }
        });

        Ok(Self {
            local_port,
            rule,
            fired,
            task,
        })
    }

    #[must_use]
    pub const fn port(&self) -> u16 {
        self.local_port
    }

    pub async fn set_rule(&self, new_rule: FaultRule) {
        self.fired.store(false, Ordering::SeqCst);
        let mut guard = self.rule.lock().await;
        *guard = new_rule;
    }

    #[must_use]
    pub fn did_fire(&self) -> bool {
        self.fired.load(Ordering::SeqCst)
    }
}

impl Drop for LocalTcpFaultProxy {
    fn drop(&mut self) {
        self.task.abort();
    }
}

async fn handle_connection(
    dialect: EngineKind,
    mut client: TcpStream,
    upstream_host: &str,
    upstream_port: u16,
    rule: Arc<Mutex<FaultRule>>,
    fired: Arc<AtomicBool>,
) -> std::io::Result<()> {
    let mut upstream = TcpStream::connect((upstream_host, upstream_port)).await?;
    let _ = client.set_nodelay(true);
    let _ = upstream.set_nodelay(true);

    let mut c_buf = vec![0_u8; 64 * 1024];
    let mut s_buf = vec![0_u8; 64 * 1024];
    let mut drop_next_server_ack = false;

    loop {
        tokio::select! {
            res = client.read(&mut c_buf) => {
                let n = res?;
                if n == 0 {
                    let _ = upstream.shutdown().await;
                    break;
                }
                let chunk = &c_buf[..n];
                let active_rule = rule.lock().await.clone();

                match &active_rule {
                    FaultRule::DropBeforeForwardCommit
                        if !fired.load(Ordering::SeqCst)
                            && client_chunk_contains_commit(dialect, chunk) =>
                    {
                        fired.store(true, Ordering::SeqCst);
                        send_tcp_rst(client);
                        drop(upstream);
                        break;
                    }
                    FaultRule::DropAfterCommitBeforeAck
                        if !fired.load(Ordering::SeqCst)
                            && client_chunk_contains_commit(dialect, chunk) =>
                    {
                        upstream.write_all(chunk).await?;
                        upstream.flush().await?;
                        drop_next_server_ack = true;
                        continue;
                    }
                    FaultRule::DropAfterQueryFragmentBeforeAck { sql_fragment }
                        if !fired.load(Ordering::SeqCst)
                            && client_chunk_contains_fragment(dialect, chunk, sql_fragment) =>
                    {
                        upstream.write_all(chunk).await?;
                        upstream.flush().await?;
                        drop_next_server_ack = true;
                        continue;
                    }
                    _ => {}
                }

                upstream.write_all(chunk).await?;
            }
            res = upstream.read(&mut s_buf) => {
                let n = res?;
                if n == 0 {
                    let _ = client.shutdown().await;
                    break;
                }
                let chunk = &s_buf[..n];
                if drop_next_server_ack && server_chunk_contains_ack(dialect, chunk) {
                    fired.store(true, Ordering::SeqCst);
                    send_tcp_rst(client);
                    drop(upstream);
                    break;
                }
                client.write_all(chunk).await?;
            }
        }
    }
    Ok(())
}

/// Triggers an immediate kernel-level `TCP RST` on the client socket (`SO_LINGER(0)`).
fn send_tcp_rst(stream: TcpStream) {
    #[allow(deprecated)]
    let _ = stream.set_linger(Some(Duration::ZERO));
    drop(stream);
}

/// Inspects a plaintext MySQL 8.4 or PostgreSQL 17 client wire chunk for a `COMMIT` command.
pub(crate) fn client_chunk_contains_commit(dialect: EngineKind, chunk: &[u8]) -> bool {
    extract_client_sql_queries(dialect, chunk)
        .into_iter()
        .any(|sql| {
            let trimmed = sql.trim().trim_end_matches(';').trim();
            trimmed.eq_ignore_ascii_case("COMMIT")
        })
}

pub(crate) fn client_chunk_contains_fragment(
    dialect: EngineKind,
    chunk: &[u8],
    fragment: &str,
) -> bool {
    let needle = fragment.to_ascii_lowercase();
    extract_client_sql_queries(dialect, chunk)
        .into_iter()
        .any(|sql| sql.to_ascii_lowercase().contains(&needle))
}

fn extract_client_sql_queries(dialect: EngineKind, chunk: &[u8]) -> Vec<String> {
    match dialect {
        EngineKind::MySql | EngineKind::MariaDb => extract_mysql_com_queries(chunk),
        EngineKind::Postgres | EngineKind::CockroachDb | EngineKind::Redshift => {
            extract_pg_client_queries(chunk)
        }
        _ => Vec::new(),
    }
}

/// Parses MySQL client packet stream (`3-byte len LE + 1-byte seq + payload`) for `0x03 COM_QUERY`.
fn extract_mysql_com_queries(chunk: &[u8]) -> Vec<String> {
    let mut out = Vec::new();
    let mut pos = 0;
    while pos + 4 <= chunk.len() {
        let len = (chunk[pos] as usize)
            | ((chunk[pos + 1] as usize) << 8)
            | ((chunk[pos + 2] as usize) << 16);
        let payload_start = pos + 4;
        let payload_end = payload_start.saturating_add(len);
        if len == 0 || payload_end > chunk.len() {
            break;
        }
        let payload = &chunk[payload_start..payload_end];
        if payload.first() == Some(&0x03)
            && let Ok(sql) = std::str::from_utf8(&payload[1..])
        {
            out.push(sql.to_owned());
        }
        pos = payload_end;
    }
    out
}

/// Parses PostgreSQL v3 client message stream (`1-byte tag + 4-byte len BE + body`)
/// for `'Q'` (Simple Query) and `'P'` (Extended Parse).
fn extract_pg_client_queries(chunk: &[u8]) -> Vec<String> {
    let mut out = Vec::new();
    let mut pos = 0;
    while pos + 5 <= chunk.len() {
        let tag = chunk[pos];
        let len = u32::from_be_bytes([
            chunk[pos + 1],
            chunk[pos + 2],
            chunk[pos + 3],
            chunk[pos + 4],
        ]) as usize;
        if len < 4 || pos + 1 + len > chunk.len() {
            break;
        }
        let body = &chunk[pos + 5..pos + 1 + len];
        match tag {
            b'Q' => {
                let s = body.split(|&b| b == 0).next().unwrap_or(&[]);
                if let Ok(sql) = std::str::from_utf8(s) {
                    out.push(sql.to_owned());
                }
            }
            b'P' => {
                // Parse body: statement_name\0 query_string\0 ...
                let mut parts = body.split(|&b| b == 0);
                let _stmt_name = parts.next();
                if let Some(q_bytes) = parts.next()
                    && let Ok(sql) = std::str::from_utf8(q_bytes)
                {
                    out.push(sql.to_owned());
                }
            }
            _ => {}
        }
        pos += 1 + len;
    }
    out
}

/// Detects server acknowledgement packets (`OK 0x00` in MySQL; `C` CommandComplete / `Z` ReadyForQuery in PG).
pub(crate) fn server_chunk_contains_ack(dialect: EngineKind, chunk: &[u8]) -> bool {
    match dialect {
        EngineKind::MySql | EngineKind::MariaDb => {
            chunk.len() >= 5 && (chunk[4] == 0x00 || chunk[4] == 0xfe)
        }
        EngineKind::Postgres | EngineKind::CockroachDb | EngineKind::Redshift => {
            let mut pos = 0;
            while pos + 5 <= chunk.len() {
                let tag = chunk[pos];
                let len = u32::from_be_bytes([
                    chunk[pos + 1],
                    chunk[pos + 2],
                    chunk[pos + 3],
                    chunk[pos + 4],
                ]) as usize;
                if len < 4 || pos + 1 + len > chunk.len() {
                    break;
                }
                if tag == b'C' || tag == b'Z' {
                    return true;
                }
                pos += 1 + len;
            }
            false
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_mysql_com_query_commit_and_ok_ack_frames() {
        // MySQL COM_QUERY packet for "COMMIT" (payload len = 7: 0x03 + "COMMIT")
        let mut pkt = vec![7, 0, 0, 0, 0x03];
        pkt.extend_from_slice(b"COMMIT");
        assert!(client_chunk_contains_commit(EngineKind::MySql, &pkt));

        let ok_pkt = vec![7, 0, 0, 1, 0x00, 0, 0, 2, 0, 0, 0];
        assert!(server_chunk_contains_ack(EngineKind::MySql, &ok_pkt));
    }

    #[test]
    fn detects_pg_simple_and_extended_commit_and_command_complete_frames() {
        // Simple Query 'Q' "COMMIT\0"
        let body = b"COMMIT\0";
        let mut q_pkt = vec![b'Q'];
        q_pkt.extend_from_slice(&((body.len() + 4) as u32).to_be_bytes());
        q_pkt.extend_from_slice(body);
        assert!(client_chunk_contains_commit(EngineKind::Postgres, &q_pkt));

        // Extended Parse 'P' "\0COMMIT\0\0\0"
        let p_body = b"\0COMMIT\0\0\0";
        let mut p_pkt = vec![b'P'];
        p_pkt.extend_from_slice(&((p_body.len() + 4) as u32).to_be_bytes());
        p_pkt.extend_from_slice(p_body);
        assert!(client_chunk_contains_commit(EngineKind::Postgres, &p_pkt));

        // CommandComplete 'C' "COMMIT\0"
        let c_body = b"COMMIT\0";
        let mut c_pkt = vec![b'C'];
        c_pkt.extend_from_slice(&((c_body.len() + 4) as u32).to_be_bytes());
        c_pkt.extend_from_slice(c_body);
        assert!(server_chunk_contains_ack(EngineKind::Postgres, &c_pkt));
    }
}
