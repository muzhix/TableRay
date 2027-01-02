//! Lightweight pure-Rust HTTP/1.1 + `rustls` client shared by CloudHttp drivers
//! (`tableray-clickhouse`, `tableray-libsql`) reusing `tableray-transport`'s 4-tier TLS verifier.

use std::pin::Pin;
use std::task::{Context, Poll};
use std::time::Duration;

use rustls::pki_types::ServerName;
use tableray_domain::{EngineError, ErrorCategory, ExecutionPhase, KnownEffect, TlsPolicy};
use tokio::io::{
    AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader, ReadBuf,
};
use tokio::net::TcpStream;
use tokio_rustls::TlsConnector;
use tokio_rustls::client::TlsStream;

use crate::{TlsClientPlan, build_tls_client_plan, validate_tls_policy_for_host};

/// Parsed HTTP/HTTPS endpoint normalized from user-configured `CloudHttp.endpoint_url`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedHttpEndpoint {
    pub is_tls: bool,
    pub host: String,
    pub port: u16,
    pub base_path: String,
}

impl ParsedHttpEndpoint {
    #[must_use]
    pub fn host_header(&self) -> String {
        let is_default = (self.is_tls && self.port == 443) || (!self.is_tls && self.port == 80);
        if is_default {
            self.host.clone()
        } else {
            format!("{}:{}", self.host, self.port)
        }
    }

    #[must_use]
    pub fn join_path(&self, suffix: &str) -> String {
        let base = self.base_path.trim_end_matches('/');
        if suffix.is_empty() {
            if base.is_empty() {
                "/".to_owned()
            } else {
                base.to_owned()
            }
        } else if suffix.starts_with('?') {
            if base.is_empty() {
                format!("/{suffix}")
            } else {
                format!("{base}{suffix}")
            }
        } else if suffix.starts_with('/') {
            format!("{base}{suffix}")
        } else {
            format!("{base}/{suffix}")
        }
    }
}

/// Parses an HTTP/HTTPS/ClickHouse/LibSQL endpoint URL into host, port, TLS flag, and base path.
pub fn parse_http_endpoint(
    raw_url: &str,
    default_https_port: u16,
    default_http_port: u16,
) -> Result<ParsedHttpEndpoint, EngineError> {
    let trimmed = raw_url.trim();
    let (scheme, rest) = trimmed.split_once("://").ok_or_else(|| {
        EngineError::new(
            ErrorCategory::Protocol,
            ExecutionPhase::Connect,
            KnownEffect::None,
            false,
            format!("无效的 HTTP 端点 URL：`{trimmed}`"),
            "请使用包含协议前缀的完整 URL（例如 https://host:8443）。",
        )
    })?;
    let scheme_lower = scheme.to_ascii_lowercase();
    let is_tls = match scheme_lower.as_str() {
        "https" | "clickhouses" | "libsql" | "wss" => true,
        "http" | "clickhouse" | "ws" => false,
        other => {
            return Err(EngineError::new(
                ErrorCategory::Protocol,
                ExecutionPhase::Connect,
                KnownEffect::None,
                false,
                format!("不支持的 CloudHttp 协议前缀：`{other}://`"),
                "请使用 https://、http:// 或引擎标准协议前缀。",
            ));
        }
    };

    // Strip any query string from the base endpoint URL.
    let without_query = rest.split('?').next().unwrap_or(rest);
    let (authority, path_part) = match without_query.find('/') {
        Some(idx) => (&without_query[..idx], &without_query[idx..]),
        None => (without_query, ""),
    };
    // Reject embedded credentials in endpoint_url (credentials belong exclusively in Keychain/headers).
    let host_port = authority.rsplit('@').next().unwrap_or(authority);
    let (host, port) = split_host_port(
        host_port,
        if is_tls {
            default_https_port
        } else {
            default_http_port
        },
    )?;

    Ok(ParsedHttpEndpoint {
        is_tls,
        host,
        port,
        base_path: path_part.trim_end_matches('/').to_owned(),
    })
}

fn split_host_port(host_port: &str, default_port: u16) -> Result<(String, u16), EngineError> {
    let trimmed = host_port.trim();
    if trimmed.is_empty() {
        return Err(EngineError::new(
            ErrorCategory::Protocol,
            ExecutionPhase::Connect,
            KnownEffect::None,
            false,
            "HTTP 端点缺少主机名。",
            "请输入有效的主机名或 IP 地址。",
        ));
    }
    if let Some(rest) = trimmed.strip_prefix('[') {
        let (host, after) = rest.split_once(']').ok_or_else(|| {
            EngineError::new(
                ErrorCategory::Protocol,
                ExecutionPhase::Connect,
                KnownEffect::None,
                false,
                "IPv6 地址缺少闭合括号。",
                "请使用 [::1]:8123 格式。",
            )
        })?;
        let port = if let Some(p_str) = after.strip_prefix(':') {
            p_str.parse::<u16>().map_err(|_| invalid_port_err(p_str))?
        } else {
            default_port
        };
        return Ok((host.to_owned(), port));
    }
    if let Some((h, p_str)) = trimmed.rsplit_once(':')
        && !h.contains(':')
    {
        let port = p_str.parse::<u16>().map_err(|_| invalid_port_err(p_str))?;
        return Ok((h.to_owned(), port));
    }
    Ok((trimmed.to_owned(), default_port))
}

fn invalid_port_err(raw: &str) -> EngineError {
    EngineError::new(
        ErrorCategory::Protocol,
        ExecutionPhase::Connect,
        KnownEffect::None,
        false,
        format!("无效的 HTTP 端口号：`{raw}`"),
        "端口必须为 1–65535 之间的整数。",
    )
}

/// Complete buffered HTTP/1.1 response.
#[derive(Debug, Clone)]
pub struct HttpResponse {
    pub status_code: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl HttpResponse {
    #[must_use]
    pub fn body_text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }
}

/// Unified async stream supporting plaintext TCP or `tokio-rustls` TLS.
pub enum HttpStream {
    Plain(TcpStream),
    Tls(Box<TlsStream<TcpStream>>),
}

impl AsyncRead for HttpStream {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        match self.get_mut() {
            Self::Plain(s) => Pin::new(s).poll_read(cx, buf),
            Self::Tls(s) => Pin::new(s).poll_read(cx, buf),
        }
    }
}

impl AsyncWrite for HttpStream {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<std::io::Result<usize>> {
        match self.get_mut() {
            Self::Plain(s) => Pin::new(s).poll_write(cx, buf),
            Self::Tls(s) => Pin::new(s).poll_write(cx, buf),
        }
    }

    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        match self.get_mut() {
            Self::Plain(s) => Pin::new(s).poll_flush(cx),
            Self::Tls(s) => Pin::new(s).poll_flush(cx),
        }
    }

    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        match self.get_mut() {
            Self::Plain(s) => Pin::new(s).poll_shutdown(cx),
            Self::Tls(s) => Pin::new(s).poll_shutdown(cx),
        }
    }
}

/// Streaming line reader handling both `Transfer-Encoding: chunked` and plain EOF/Content-Length bodies.
pub struct HttpLineReader {
    reader: BufReader<HttpStream>,
    chunked: bool,
    remaining_in_chunk: usize,
    chunk_eof: bool,
    pending_buf: Vec<u8>,
}

impl HttpLineReader {
    /// Reads the next `\n`-terminated line (without trailing `\r\n`), returning `Ok(None)` at EOF.
    pub async fn next_line(&mut self) -> Result<Option<String>, EngineError> {
        loop {
            if let Some(pos) = self.pending_buf.iter().position(|&b| b == b'\n') {
                let mut line_bytes: Vec<u8> = self.pending_buf.drain(..=pos).collect();
                if line_bytes.ends_with(b"\n") {
                    line_bytes.pop();
                }
                if line_bytes.ends_with(b"\r") {
                    line_bytes.pop();
                }
                let line = String::from_utf8_lossy(&line_bytes).into_owned();
                return Ok(Some(line));
            }

            if self.chunk_eof {
                if self.pending_buf.is_empty() {
                    return Ok(None);
                }
                let rest = std::mem::take(&mut self.pending_buf);
                let line = String::from_utf8_lossy(&rest)
                    .trim_end_matches('\r')
                    .to_owned();
                return Ok(Some(line));
            }

            if self.chunked {
                if self.remaining_in_chunk == 0 {
                    let mut size_line = String::new();
                    let n = self.reader.read_line(&mut size_line).await.map_err(|e| {
                        http_io_err("读取 chunked 块头失败", e, ExecutionPhase::Stream)
                    })?;
                    if n == 0 {
                        self.chunk_eof = true;
                        continue;
                    }
                    let size_hex = size_line.split(';').next().unwrap_or("").trim();
                    let chunk_size = usize::from_str_radix(size_hex, 16).map_err(|_| {
                        EngineError::new(
                            ErrorCategory::Protocol,
                            ExecutionPhase::Stream,
                            KnownEffect::None,
                            false,
                            format!("无效的 HTTP chunked 块长度：`{size_hex}`"),
                            "请检查代理或服务端 HTTP/1.1 响应。",
                        )
                    })?;
                    if chunk_size == 0 {
                        self.chunk_eof = true;
                        continue;
                    }
                    self.remaining_in_chunk = chunk_size;
                }

                let to_read = self.remaining_in_chunk.min(8192);
                let mut tmp = vec![0u8; to_read];
                self.reader.read_exact(&mut tmp).await.map_err(|e| {
                    http_io_err("读取 chunked 响应体失败", e, ExecutionPhase::Stream)
                })?;
                self.pending_buf.extend_from_slice(&tmp);
                self.remaining_in_chunk -= to_read;
                if self.remaining_in_chunk == 0 {
                    // Consume trailing CRLF after each chunk
                    let mut crlf = [0u8; 2];
                    let _ = self.reader.read_exact(&mut crlf).await;
                }
            } else {
                let mut line = Vec::new();
                let n = self
                    .reader
                    .read_until(b'\n', &mut line)
                    .await
                    .map_err(|e| http_io_err("读取 HTTP 流式行失败", e, ExecutionPhase::Stream))?;
                if n == 0 {
                    self.chunk_eof = true;
                    continue;
                }
                self.pending_buf.extend_from_slice(&line);
            }
        }
    }

    /// Reads the entire remaining stream into bytes (capped at `max_bytes`).
    pub async fn read_all_capped(mut self, max_bytes: usize) -> Result<Vec<u8>, EngineError> {
        let mut out = Vec::new();
        while let Some(line) = self.next_line().await? {
            if !out.is_empty() {
                out.push(b'\n');
            }
            out.extend_from_slice(line.as_bytes());
            if out.len() >= max_bytes {
                out.truncate(max_bytes);
                break;
            }
        }
        Ok(out)
    }
}

/// Opens a streaming HTTP/1.1 POST request returning `(status_code, headers, HttpLineReader)`.
pub async fn http_post_streaming(
    endpoint: &ParsedHttpEndpoint,
    path_and_query: &str,
    headers: &[(&str, &str)],
    body: &[u8],
    tls_policy: &TlsPolicy,
    connect_timeout: Duration,
) -> Result<(u16, Vec<(String, String)>, HttpLineReader), EngineError> {
    validate_tls_policy_for_host(tls_policy, &endpoint.host)?;
    let tcp = tokio::time::timeout(
        connect_timeout,
        TcpStream::connect((endpoint.host.as_str(), endpoint.port)),
    )
    .await
    .map_err(|_| {
        EngineError::new(
            ErrorCategory::Network,
            ExecutionPhase::Connect,
            KnownEffect::None,
            true,
            format!("连接 HTTP 端点 {}:{} 超时。", endpoint.host, endpoint.port),
            "请检查网络连通性、端口与防火墙设置。",
        )
    })?
    .map_err(|e| http_io_err("无法连接 HTTP 端点", e, ExecutionPhase::Connect))?;

    let mut stream = if endpoint.is_tls {
        let effective_policy = if matches!(tls_policy, TlsPolicy::Disabled) {
            TlsPolicy::VerifyFull {
                custom_ca_pem: None,
            }
        } else {
            tls_policy.clone()
        };
        let plan = build_tls_client_plan(&effective_policy)?;
        let TlsClientPlan::Enabled { client_config, .. } = plan else {
            return Err(EngineError::new(
                ErrorCategory::Auth,
                ExecutionPhase::Connect,
                KnownEffect::None,
                false,
                "HTTPS 端点必须启用 TLS。",
                "请选择有效的 TLS 校验策略。",
            ));
        };
        let server_name = ServerName::try_from(endpoint.host.clone()).map_err(|_| {
            EngineError::new(
                ErrorCategory::Auth,
                ExecutionPhase::Connect,
                KnownEffect::None,
                false,
                format!("无效的 TLS 目标主机名：`{}`", endpoint.host),
                "请检查端点 URL 中的主机名。",
            )
        })?;
        let connector = TlsConnector::from(client_config);
        let tls_stream = tokio::time::timeout(connect_timeout, connector.connect(server_name, tcp))
            .await
            .map_err(|_| {
                EngineError::new(
                    ErrorCategory::Network,
                    ExecutionPhase::Connect,
                    KnownEffect::None,
                    true,
                    "HTTPS TLS 握手超时。",
                    "请检查端点是否支持 TLS 及证书链配置。",
                )
            })?
            .map_err(|e| {
                EngineError::new(
                    ErrorCategory::Auth,
                    ExecutionPhase::Connect,
                    KnownEffect::None,
                    false,
                    format!("HTTPS TLS 证书校验或握手失败：{e}"),
                    "请检查自定义 CA 证书或 TLS 校验档位。",
                )
            })?;
        HttpStream::Tls(Box::new(tls_stream))
    } else {
        HttpStream::Plain(tcp)
    };

    let target_path = endpoint.join_path(path_and_query);
    let mut req_head = format!(
        "POST {target_path} HTTP/1.1\r\nHost: {}\r\nConnection: close\r\nContent-Length: {}\r\n",
        endpoint.host_header(),
        body.len()
    );
    for (k, v) in headers {
        // Guard against CRLF header injection
        if k.contains(['\r', '\n']) || v.contains(['\r', '\n']) {
            return Err(EngineError::new(
                ErrorCategory::Protocol,
                ExecutionPhase::Prepare,
                KnownEffect::None,
                false,
                "HTTP 请求头包含非法换行字符。",
                "请检查认证参数或请求头配置。",
            ));
        }
        req_head.push_str(k);
        req_head.push_str(": ");
        req_head.push_str(v);
        req_head.push_str("\r\n");
    }
    req_head.push_str("\r\n");

    if body.len() <= 64 * 1024 {
        let mut combined = req_head.into_bytes();
        combined.extend_from_slice(body);
        stream
            .write_all(&combined)
            .await
            .map_err(|e| http_io_err("发送 HTTP 请求失败", e, ExecutionPhase::Execute))?;
    } else {
        stream
            .write_all(req_head.as_bytes())
            .await
            .map_err(|e| http_io_err("发送 HTTP 请求头失败", e, ExecutionPhase::Execute))?;
        stream
            .write_all(body)
            .await
            .map_err(|e| http_io_err("发送 HTTP 请求体失败", e, ExecutionPhase::Execute))?;
    }
    stream
        .flush()
        .await
        .map_err(|e| http_io_err("刷新 HTTP 请求流失败", e, ExecutionPhase::Execute))?;

    let mut reader = BufReader::new(stream);
    let mut status_line = String::new();
    reader
        .read_line(&mut status_line)
        .await
        .map_err(|e| http_io_err("读取 HTTP 响应状态行失败", e, ExecutionPhase::Execute))?;
    let status_code = status_line
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse::<u16>().ok())
        .ok_or_else(|| {
            EngineError::new(
                ErrorCategory::Protocol,
                ExecutionPhase::Execute,
                KnownEffect::Unknown,
                false,
                format!("无法解析 HTTP 响应状态行：`{}`", status_line.trim()),
                "请确认目标端点提供标准 HTTP/1.1 服务。",
            )
        })?;

    let mut resp_headers = Vec::new();
    let mut is_chunked = false;
    loop {
        let mut line = String::new();
        let n = reader
            .read_line(&mut line)
            .await
            .map_err(|e| http_io_err("读取 HTTP 响应头失败", e, ExecutionPhase::Execute))?;
        if n == 0 || line == "\r\n" || line == "\n" {
            break;
        }
        if let Some((k, v)) = line.split_once(':') {
            let key = k.trim().to_owned();
            let val = v.trim().to_owned();
            if key.eq_ignore_ascii_case("transfer-encoding")
                && val.to_ascii_lowercase().contains("chunked")
            {
                is_chunked = true;
            }
            resp_headers.push((key, val));
        }
    }

    Ok((
        status_code,
        resp_headers,
        HttpLineReader {
            reader,
            chunked: is_chunked,
            remaining_in_chunk: 0,
            chunk_eof: false,
            pending_buf: Vec::new(),
        },
    ))
}

/// Sends a buffered HTTP/1.1 POST request and collects the response body.
pub async fn http_post(
    endpoint: &ParsedHttpEndpoint,
    path_and_query: &str,
    headers: &[(&str, &str)],
    body: &[u8],
    tls_policy: &TlsPolicy,
    connect_timeout: Duration,
) -> Result<HttpResponse, EngineError> {
    let (status_code, resp_headers, reader) = http_post_streaming(
        endpoint,
        path_and_query,
        headers,
        body,
        tls_policy,
        connect_timeout,
    )
    .await?;
    let resp_body = reader.read_all_capped(32 * 1024 * 1024).await?;
    Ok(HttpResponse {
        status_code,
        headers: resp_headers,
        body: resp_body,
    })
}

fn http_io_err(prefix: &str, err: std::io::Error, phase: ExecutionPhase) -> EngineError {
    EngineError::new(
        ErrorCategory::Network,
        phase,
        KnownEffect::None,
        true,
        format!("{prefix}：{err}"),
        "请检查服务端状态与网络连接后重试。",
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::net::TcpListener;

    #[test]
    fn parses_http_https_and_driver_schemes() {
        let ch = parse_http_endpoint("clickhouses://ch.internal:8443/api/", 8443, 8123)
            .expect("clickhouses");
        assert!(ch.is_tls);
        assert_eq!(ch.host, "ch.internal");
        assert_eq!(ch.port, 8443);
        assert_eq!(ch.join_path("?database=logs"), "/api?database=logs");

        let libsql = parse_http_endpoint("libsql://my-db.turso.io", 443, 8080).expect("libsql");
        assert!(libsql.is_tls);
        assert_eq!(libsql.port, 443);
        assert_eq!(libsql.join_path("/v2/pipeline"), "/v2/pipeline");
    }

    #[tokio::test]
    async fn streams_chunked_http_lines_cleanly() {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let addr = listener.local_addr().expect("addr");
        let srv = tokio::spawn(async move {
            let (mut sock, _) = listener.accept().await.expect("accept");
            let mut buf = [0u8; 1024];
            let _ = sock.read(&mut buf).await;
            let c1 = "[\"a\",\"b\"]\n";
            let c2 = "[1,\"hi\"]\n";
            let resp = format!(
                "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n{:x}\r\n{c1}\r\n{:x}\r\n{c2}\r\n0\r\n\r\n",
                c1.len(),
                c2.len()
            );
            sock.write_all(resp.as_bytes()).await.expect("write");
        });

        let ep = parse_http_endpoint(&format!("http://127.0.0.1:{}", addr.port()), 8443, 8123)
            .expect("ep");
        let (status, _, mut reader) = http_post_streaming(
            &ep,
            "/?query=1",
            &[("X-Test", "ok")],
            b"SELECT 1",
            &TlsPolicy::Disabled,
            Duration::from_secs(3),
        )
        .await
        .expect("post");
        assert_eq!(status, 200);
        assert_eq!(
            reader.next_line().await.expect("l1").as_deref(),
            Some("[\"a\",\"b\"]")
        );
        assert_eq!(
            reader.next_line().await.expect("l2").as_deref(),
            Some("[1,\"hi\"]")
        );
        assert_eq!(reader.next_line().await.expect("eof"), None);
        srv.await.expect("srv");
    }
}
