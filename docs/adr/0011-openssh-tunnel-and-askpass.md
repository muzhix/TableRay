# ADR-0011: OpenSSH 隧道、受控 `SSH_ASKPASS` 匿名管道与进程组回收（S5 尖刺结论）

- **状态**：已采纳（`2026-12-29`）
- **关联文档**：[blueprint.md](../../blueprint.md) §4.2、§12.4 · [dev-landing.md](../../dev-landing.md) §8.7、§13.2 (`S5`) · [plan-m4.md](../plan-m4.md) §3.1

## 背景

TableRay 1.0 需在 macOS 15+（Apple Silicon）上为 MySQL 8.4 与 PostgreSQL 17 提供 SSH 跳板机本地端口转发隧道，同时满足以下安全与可靠性硬约束：

1. 兼容开发者本机既有的 `~/.ssh/config`、`ssh-agent`、硬件密钥与 `known_hosts` 主机密钥校验；
2. Keychain 托管的私钥口令或 SSH 密码**严禁**写入命令行参数、持久环境变量或磁盘文件；
3. 主机密钥缺失或变更时 100% 阻断连接，绝不自动接受或静默降级；
4. 隧道按 `(connection_id, config_revision)` 引用计数复用，所有关联会话关闭或主进程异常退出时无孤儿 `ssh` 进程残留；
5. 经 SSH 隧道访问启用了 `TlsPolicy::VerifyFull` 的目标数据库时，TLS SNI 与证书主机名校验必须继续使用原始远端数据库主机名（而非 `127.0.0.1`）。

## 决策

采纳 **`tableray-domain::TunnelProvider` SPI + `tableray-transport::OpenSshTunnelProvider`（系统 `/usr/bin/ssh`）** 方案，并在 `M4-01 (S5)` 完成核心机制实测：

1. **认证双路径**：
   - 无托管口令（`ssh-agent` / 无口令私钥）：显式传入 `-o BatchMode=yes`；
   - Keychain 托管口令/密码：不传 `BatchMode=yes`，启用 `SSH_ASKPASS` + `SSH_ASKPASS_REQUIRE=force` + `DISPLAY=none`（macOS 15 预装 OpenSSH 10.0p2 原生支持）。口令经 `0700` 临时目录内的 `0600` 命名管道（FIFO）由内存 `EphemeralCredential` 单次写入内核管道，POSIX `/bin/sh` helper 仅执行 `cat "$TABLERAY_ASKPASS_FIFO"`，写入后立即清零缓冲、释放凭据并删除 FIFO/脚本/目录，实现**零命令行、零环境变量、零磁盘明文残留**；
   - 交互式 2FA / Keyboard-Interactive：检测 stderr 后立即终止子进程并归类 `ErrorCategory::Auth`，明确引导使用 `ssh-agent` 或外部跳板。
2. **强制主机密钥校验**：固定 `-o StrictHostKeyChecking=yes`、`-o ExitOnForwardFailure=yes`、`-o ServerAliveInterval=15`、`-o ServerAliveCountMax=3`、`-o ConnectTimeout=10`、`-N`、`-T`，并将 `REMOTE HOST IDENTIFICATION HAS CHANGED` / `Host key verification failed` 精确归类为 `ConnectionTestFailureKind::SshHostKey`。
3. **进程组隔离与零孤儿回收**：通过 `pre_exec` 调用 `setsid()` 将 `ssh` 置于独立进程组；释放租约时先对 `-pgid` 发送 `SIGTERM`（最多等 `500 ms`），超时升级 `SIGKILL` 并 `wait` 回收。`S5` 50 次连续进程组创建与销毁实测残余进程数为 `0`。
4. **远端 SNI 身份保持**：MySQL 驱动在隧道模式下通过 `with_danger_tls_hostname_override(Some(original_host))` 保持远端主机名校验；PostgreSQL 驱动通过 `TcpStream::connect(("127.0.0.1", local_port))` + `cfg.connect_raw(stream, tls)`（`cfg.host(&original_host)` 保持原主机名）保持远端主机名校验。

## 回退预案

全部隧道调用收敛在 `tableray-domain::TunnelProvider` SPI 之后；若后续在特定企业跳板或沙盒约束下系统 `/usr/bin/ssh` 出现不可控退化，可在 `tableray-transport` 内无缝替换为纯 Rust `russh` 实现，上层驱动与运行时零改动。
