use std::collections::HashMap;
use std::io::{Read, Write};
#[cfg(unix)]
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use tableray_domain::{
    BoxFuture, EngineError, EphemeralCredential, ErrorCategory, ExecutionPhase, KnownEffect,
    SshTunnelSpec, TunnelEndpoint, TunnelProvider,
};
use tokio::net::TcpStream;
use tokio::sync::Mutex;
use ulid::Ulid;

#[cfg(unix)]
mod unix_pgid {
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;
    use std::path::Path;

    const SIGTERM: i32 = 15;
    const SIGKILL: i32 = 9;

    unsafe extern "C" {
        fn setsid() -> i32;
        fn kill(pid: i32, sig: i32) -> i32;
        fn mkfifo(path: *const i8, mode: u32) -> i32;
    }

    pub(super) fn create_session() -> std::io::Result<()> {
        // SAFETY: `setsid` is async-signal-safe and takes no arguments.
        let rc = unsafe { setsid() };
        if rc == -1 {
            Err(std::io::Error::last_os_error())
        } else {
            Ok(())
        }
    }

    pub(super) fn terminate_process_group(pid: u32, force: bool) {
        let Ok(pgid) = i32::try_from(pid) else {
            return;
        };
        if pgid <= 0 {
            return;
        }
        let sig = if force { SIGKILL } else { SIGTERM };
        // SAFETY: Sending SIGTERM/SIGKILL to the dedicated process group `-pgid` created by `setsid`.
        unsafe {
            let _ = kill(-pgid, sig);
        }
    }

    pub(super) fn process_exists(pid: u32) -> bool {
        let Ok(raw_pid) = i32::try_from(pid) else {
            return false;
        };
        if raw_pid <= 0 {
            return false;
        }
        // SAFETY: Signal 0 checks whether the process or process group still exists.
        unsafe { kill(raw_pid, 0) == 0 }
    }

    pub(super) fn create_private_fifo(path: &Path) -> std::io::Result<()> {
        let c_path = CString::new(path.as_os_str().as_bytes()).map_err(|_| {
            std::io::Error::new(std::io::ErrorKind::InvalidInput, "FIFO path contains NUL")
        })?;
        // SAFETY: `c_path` is a valid NUL-terminated C string; mode 0600 restricts to owner only.
        let rc = unsafe { mkfifo(c_path.as_ptr(), 0o600) };
        if rc == -1 {
            Err(std::io::Error::last_os_error())
        } else {
            Ok(())
        }
    }
}

/// Canonical pool key ensuring sessions for the same `(connection_id, config_revision)` share one tunnel.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct TunnelPoolKey {
    connection_id: String,
    config_revision: u64,
    bastion_host: String,
    bastion_port: u16,
    bastion_user: String,
    identity_file: Option<String>,
    target_host: String,
    target_port: u16,
    known_hosts_path: Option<String>,
}

impl From<&SshTunnelSpec> for TunnelPoolKey {
    fn from(spec: &SshTunnelSpec) -> Self {
        Self {
            connection_id: spec.connection_id.0.clone(),
            config_revision: spec.config_revision,
            bastion_host: spec.bastion_host.clone(),
            bastion_port: spec.bastion_port,
            bastion_user: spec.bastion_user.clone(),
            identity_file: spec.identity_file.clone(),
            target_host: spec.target_host.clone(),
            target_port: spec.target_port,
            known_hosts_path: spec.known_hosts_path.clone(),
        }
    }
}

struct ActiveTunnel {
    local_port: u16,
    pid: u32,
    child: Child,
    ref_count: usize,
    _askpass_cleanup: Option<AskpassBundle>,
}

struct TunnelPoolState {
    tunnels: HashMap<TunnelPoolKey, ActiveTunnel>,
    lease_to_key: HashMap<String, TunnelPoolKey>,
}

/// Ephemeral `0700` directory + `0600` FIFO + POSIX `/bin/sh` helper for zero-leak `SSH_ASKPASS`.
struct AskpassBundle {
    dir: PathBuf,
    fifo_path: PathBuf,
    script_path: PathBuf,
    writer_task: Option<tokio::task::JoinHandle<()>>,
}

impl AskpassBundle {
    fn create(credential: EphemeralCredential) -> Result<Self, EngineError> {
        let dir = std::env::temp_dir().join(format!("tableray-askpass-{}", Ulid::new()));
        std::fs::create_dir_all(&dir).map_err(|err| {
            EngineError::new(
                ErrorCategory::Internal,
                ExecutionPhase::Connect,
                KnownEffect::None,
                false,
                format!("Failed to create private SSH askpass directory: {err}"),
                "Check temporary directory permissions and retry.",
            )
        })?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700));
        }

        let fifo_path = dir.join("secret.fifo");
        #[cfg(unix)]
        unix_pgid::create_private_fifo(&fifo_path).map_err(|err| {
            let _ = std::fs::remove_dir_all(&dir);
            EngineError::new(
                ErrorCategory::Internal,
                ExecutionPhase::Connect,
                KnownEffect::None,
                false,
                format!("Failed to create private SSH askpass FIFO: {err}"),
                "Check temporary directory permissions and retry.",
            )
        })?;

        let script_path = dir.join("askpass.sh");
        let script = "#!/bin/sh\nexec /bin/cat \"$TABLERAY_ASKPASS_FIFO\"\n";
        std::fs::write(&script_path, script).map_err(|err| {
            let _ = std::fs::remove_dir_all(&dir);
            EngineError::new(
                ErrorCategory::Internal,
                ExecutionPhase::Connect,
                KnownEffect::None,
                false,
                format!("Failed to write SSH askpass helper: {err}"),
                "Check temporary directory permissions and retry.",
            )
        })?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&script_path, std::fs::Permissions::from_mode(0o700));
        }

        let writer_fifo = fifo_path.clone();
        let writer_task = tokio::task::spawn_blocking(move || {
            // Opening a FIFO for write blocks until `askpass.sh` opens the read end.
            // We hold `credential` in memory and immediately drop (zeroize) it once written.
            if let Ok(mut file) = std::fs::OpenOptions::new().write(true).open(&writer_fifo) {
                let mut payload = credential.expose_secret().as_bytes().to_vec();
                payload.push(b'\n');
                let _ = file.write_all(&payload);
                let _ = file.flush();
                // Zeroize temporary byte buffer immediately after writing to the kernel pipe.
                payload.fill(0);
            }
            drop(credential);
        });

        Ok(Self {
            dir,
            fifo_path,
            script_path,
            writer_task: Some(writer_task),
        })
    }

    fn script_path(&self) -> &Path {
        &self.script_path
    }

    fn fifo_path(&self) -> &Path {
        &self.fifo_path
    }
}

impl Drop for AskpassBundle {
    fn drop(&mut self) {
        if let Some(handle) = self.writer_task.take() {
            handle.abort();
        }
        let _ = std::fs::remove_file(&self.fifo_path);
        let _ = std::fs::remove_file(&self.script_path);
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// Process-wide OpenSSH tunnel manager implementing `tableray_domain::TunnelProvider` (`S5`).
pub struct OpenSshTunnelProvider {
    ssh_binary: PathBuf,
    pool: Arc<Mutex<TunnelPoolState>>,
}

impl Default for OpenSshTunnelProvider {
    fn default() -> Self {
        Self::new(PathBuf::from("/usr/bin/ssh"))
    }
}

impl OpenSshTunnelProvider {
    #[must_use]
    pub fn new(ssh_binary: PathBuf) -> Self {
        Self {
            ssh_binary,
            pool: Arc::new(Mutex::new(TunnelPoolState {
                tunnels: HashMap::new(),
                lease_to_key: HashMap::new(),
            })),
        }
    }

    /// Returns the count of currently active SSH child processes in the pool (for tests/diagnostics).
    pub async fn active_tunnel_count(&self) -> usize {
        self.pool.lock().await.tunnels.len()
    }

    /// Acquires a RAII `TunnelLease` that automatically releases on drop.
    pub async fn acquire_raii_lease(
        self: &Arc<Self>,
        spec: SshTunnelSpec,
        credential: Option<EphemeralCredential>,
    ) -> Result<TunnelLease, EngineError> {
        let endpoint = self.acquire_lease_inner(spec, credential).await?;
        Ok(TunnelLease {
            endpoint,
            provider: Arc::clone(self),
            released: false,
        })
    }

    async fn acquire_lease_inner(
        &self,
        spec: SshTunnelSpec,
        credential: Option<EphemeralCredential>,
    ) -> Result<TunnelEndpoint, EngineError> {
        validate_ssh_tunnel_spec(&spec)?;
        let key = TunnelPoolKey::from(&spec);

        // Fast path: reuse an existing healthy tunnel for the same `(connection_id, config_revision)`.
        {
            let mut guard = self.pool.lock().await;
            if let Some(existing) = guard.tunnels.get_mut(&key) {
                let alive = matches!(existing.child.try_wait(), Ok(None));
                if alive {
                    existing.ref_count += 1;
                    let local_port = existing.local_port;
                    let lease_id = format!("tun_{}", Ulid::new());
                    guard.lease_to_key.insert(lease_id.clone(), key);
                    return Ok(TunnelEndpoint {
                        local_host: "127.0.0.1".to_owned(),
                        local_port,
                        lease_id,
                    });
                }
                // Stale dead process: clean it up before spawning a fresh tunnel.
                if let Some(mut dead) = guard.tunnels.remove(&key) {
                    terminate_and_reap(&mut dead.child, dead.pid).await;
                }
            }
        }

        // Allocate an ephemeral local loopback port.
        let local_port = reserve_ephemeral_loopback_port()?;

        let has_secret = credential
            .as_ref()
            .is_some_and(|c| !c.expose_secret().is_empty());
        let askpass = if has_secret {
            Some(AskpassBundle::create(
                credential.unwrap_or_else(|| EphemeralCredential::new(String::new())),
            )?)
        } else {
            None
        };

        let mut cmd = Command::new(&self.ssh_binary);
        cmd.stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped());

        #[cfg(unix)]
        {
            // Place `ssh` in its own session/process group so we can cleanly reap the whole group.
            unsafe {
                cmd.pre_exec(unix_pgid::create_session);
            }
        }

        // Mandatory hardened OpenSSH flags (`dev-landing.md §8.7`).
        cmd.arg("-N")
            .arg("-T")
            .arg("-o")
            .arg("StrictHostKeyChecking=yes")
            .arg("-o")
            .arg("ExitOnForwardFailure=yes")
            .arg("-o")
            .arg("ServerAliveInterval=15")
            .arg("-o")
            .arg("ServerAliveCountMax=3")
            .arg("-o")
            .arg("ConnectTimeout=10")
            .arg("-p")
            .arg(spec.bastion_port.to_string())
            .arg("-L")
            .arg(format!(
                "127.0.0.1:{local_port}:{}:{}",
                spec.target_host, spec.target_port
            ));

        if let Some(known_hosts) = &spec.known_hosts_path {
            cmd.arg("-o")
                .arg(format!("UserKnownHostsFile={known_hosts}"))
                .arg("-o")
                .arg("GlobalKnownHostsFile=/dev/null");
        }

        if let Some(identity_file) = spec
            .identity_file
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            cmd.arg("-i")
                .arg(identity_file)
                .arg("-o")
                .arg("IdentitiesOnly=yes");
        }

        if let Some(bundle) = &askpass {
            cmd.env("SSH_ASKPASS", bundle.script_path())
                .env("SSH_ASKPASS_REQUIRE", "force")
                .env("DISPLAY", "none")
                .env("TABLERAY_ASKPASS_FIFO", bundle.fifo_path());
        } else {
            cmd.arg("-o").arg("BatchMode=yes");
        }

        cmd.arg(format!("{}@{}", spec.bastion_user, spec.bastion_host));

        let mut child = cmd.spawn().map_err(|err| {
            EngineError::new(
                ErrorCategory::Network,
                ExecutionPhase::Connect,
                KnownEffect::None,
                false,
                format!("Failed to launch OpenSSH client: {err}"),
                "Ensure /usr/bin/ssh is installed and executable.",
            )
        })?;
        let pid = child.id();

        // Wait until `127.0.0.1:<local_port>` accepts TCP or the `ssh` process exits with an error.
        let ready =
            wait_for_tunnel_ready(&mut child, pid, local_port, Duration::from_secs(10)).await;
        if let Err(err) = ready {
            terminate_and_reap(&mut child, pid).await;
            return Err(err);
        }

        // Once tunnel is ready, drop askpass artifacts immediately (FIFO & script removed).
        drop(askpass);

        let lease_id = format!("tun_{}", Ulid::new());
        let mut guard = self.pool.lock().await;
        guard.tunnels.insert(
            key.clone(),
            ActiveTunnel {
                local_port,
                pid,
                child,
                ref_count: 1,
                _askpass_cleanup: None,
            },
        );
        guard.lease_to_key.insert(lease_id.clone(), key);

        tracing::info!(
            connection_id = %spec.connection_id.0,
            config_revision = spec.config_revision,
            phase = "ssh_tunnel_acquired",
            "SSH tunnel lease acquired"
        );

        Ok(TunnelEndpoint {
            local_host: "127.0.0.1".to_owned(),
            local_port,
            lease_id,
        })
    }

    async fn release_lease_inner(&self, lease_id: &str) -> Result<(), EngineError> {
        let to_terminate: Option<ActiveTunnel> = {
            let mut guard = self.pool.lock().await;
            let Some(key) = guard.lease_to_key.remove(lease_id) else {
                return Ok(());
            };
            if let Some(tunnel) = guard.tunnels.get_mut(&key) {
                tunnel.ref_count = tunnel.ref_count.saturating_sub(1);
                if tunnel.ref_count == 0 {
                    guard.tunnels.remove(&key)
                } else {
                    None
                }
            } else {
                None
            }
        };

        if let Some(mut tunnel) = to_terminate {
            terminate_and_reap(&mut tunnel.child, tunnel.pid).await;
        }
        Ok(())
    }
}

impl TunnelProvider for OpenSshTunnelProvider {
    fn acquire_lease<'a>(
        &'a self,
        spec: SshTunnelSpec,
        credential: Option<EphemeralCredential>,
    ) -> BoxFuture<'a, Result<TunnelEndpoint, EngineError>> {
        Box::pin(async move { self.acquire_lease_inner(spec, credential).await })
    }

    fn release_lease<'a>(&'a self, lease_id: &'a str) -> BoxFuture<'a, Result<(), EngineError>> {
        Box::pin(async move { self.release_lease_inner(lease_id).await })
    }
}

/// RAII lease handle held by `MySqlSession` / `PostgresSession` to guarantee tunnel cleanup on drop.
pub struct TunnelLease {
    endpoint: TunnelEndpoint,
    provider: Arc<OpenSshTunnelProvider>,
    released: bool,
}

impl TunnelLease {
    #[must_use]
    pub fn endpoint(&self) -> &TunnelEndpoint {
        &self.endpoint
    }

    pub async fn release(mut self) {
        if !self.released {
            self.released = true;
            let _ = self
                .provider
                .release_lease_inner(&self.endpoint.lease_id)
                .await;
        }
    }
}

impl Drop for TunnelLease {
    fn drop(&mut self) {
        if self.released {
            return;
        }
        self.released = true;
        let provider = Arc::clone(&self.provider);
        let lease_id = self.endpoint.lease_id.clone();
        if let Ok(handle) = tokio::runtime::Handle::try_current() {
            handle.spawn(async move {
                let _ = provider.release_lease_inner(&lease_id).await;
            });
        }
    }
}

/// Returns the process-wide shared OpenSSH tunnel provider used by MySQL and PostgreSQL drivers.
#[must_use]
pub fn shared_ssh_tunnel_provider() -> Arc<OpenSshTunnelProvider> {
    static PROVIDER: OnceLock<Arc<OpenSshTunnelProvider>> = OnceLock::new();
    Arc::clone(PROVIDER.get_or_init(|| Arc::new(OpenSshTunnelProvider::default())))
}

pub fn validate_ssh_tunnel_spec(spec: &SshTunnelSpec) -> Result<(), EngineError> {
    if spec.bastion_host.trim().is_empty() {
        return Err(EngineError::new(
            ErrorCategory::Network,
            ExecutionPhase::Connect,
            KnownEffect::None,
            false,
            "SSH 跳板机主机地址不能为空。",
            "请填写有效的 SSH 跳板机主机名或 IP 地址。",
        ));
    }
    if spec.bastion_port == 0 {
        return Err(EngineError::new(
            ErrorCategory::Network,
            ExecutionPhase::Connect,
            KnownEffect::None,
            false,
            "SSH 跳板机端口必须大于 0。",
            "请填写有效的 SSH 端口（通常为 22）。",
        ));
    }
    if spec.bastion_user.trim().is_empty() {
        return Err(EngineError::new(
            ErrorCategory::Auth,
            ExecutionPhase::Connect,
            KnownEffect::None,
            false,
            "SSH 用户名不能为空。",
            "请填写用于登录跳板机的 SSH 用户名。",
        ));
    }
    if spec.target_host.trim().is_empty() || spec.target_port == 0 {
        return Err(EngineError::new(
            ErrorCategory::Network,
            ExecutionPhase::Connect,
            KnownEffect::None,
            false,
            "SSH 隧道转发目标数据库地址或端口无效。",
            "请填写目标数据库主机与端口。",
        ));
    }
    Ok(())
}

/// Classifies OpenSSH stderr output into deterministic `EngineError` categories (`blueprint.md §4.2`).
#[must_use]
pub fn classify_ssh_stderr(stderr: &str) -> EngineError {
    let lower = stderr.to_ascii_lowercase();
    if lower.contains("remote host identification has changed")
        || lower.contains("host key verification failed")
        || lower.contains("offending")
        || lower.contains("no matching host key")
    {
        return EngineError::new(
            ErrorCategory::Auth,
            ExecutionPhase::Connect,
            KnownEffect::None,
            false,
            "SSH host key verification failed: 跳板机主机密钥缺失或已变更，已强制阻断连接。",
            "请核实跳板机指纹后手动更新 ~/.ssh/known_hosts，绝不自动忽略主机密钥变更。",
        );
    }

    if lower.contains("verification code")
        || lower.contains("one-time")
        || lower.contains("keyboard-interactive")
        || lower.contains("two-factor")
        || lower.contains("2fa")
    {
        return EngineError::new(
            ErrorCategory::Auth,
            ExecutionPhase::Connect,
            KnownEffect::None,
            false,
            "SSH 跳板机要求交互式双因素认证（2FA / Keyboard-Interactive），TableRay 1.0 不支持终端交互转发。",
            "请先在终端通过 ssh-agent 或外部跳板完成认证，或改用受控私钥认证。",
        );
    }

    if lower.contains("permission denied")
        || lower.contains("authentication failed")
        || lower.contains("too many authentication failures")
    {
        return EngineError::new(
            ErrorCategory::Auth,
            ExecutionPhase::Connect,
            KnownEffect::None,
            false,
            "SSH 跳板机认证失败，请检查用户名、私钥文件、ssh-agent 或托管口令。",
            "核对 SSH 凭据后重试。",
        );
    }

    if lower.contains("cannot listen to port")
        || lower.contains("port forwarding failed")
        || lower.contains("administratively prohibited")
    {
        return EngineError::new(
            ErrorCategory::Network,
            ExecutionPhase::Connect,
            KnownEffect::None,
            false,
            "SSH 本地端口转发失败，跳板机可能禁用了 AllowTcpForwarding 或目标不可达。",
            "请检查跳板机端口转发策略与目标数据库地址。",
        );
    }

    EngineError::new(
        ErrorCategory::Network,
        ExecutionPhase::Connect,
        KnownEffect::None,
        true,
        "无法建立 SSH 隧道连接，跳板机不可达或连接超时。",
        "请检查跳板机地址、端口及网络连通性。",
    )
}

fn reserve_ephemeral_loopback_port() -> Result<u16, EngineError> {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").map_err(|err| {
        EngineError::new(
            ErrorCategory::Network,
            ExecutionPhase::Connect,
            KnownEffect::None,
            true,
            format!("无法分配本地回环隧道端口: {err}"),
            "请检查本机网络接口状态后重试。",
        )
    })?;
    let port = listener
        .local_addr()
        .map_err(|err| {
            EngineError::new(
                ErrorCategory::Network,
                ExecutionPhase::Connect,
                KnownEffect::None,
                true,
                format!("无法读取分配的本地回环端口: {err}"),
                "请重试连接。",
            )
        })?
        .port();
    drop(listener);
    Ok(port)
}

async fn wait_for_tunnel_ready(
    child: &mut Child,
    _pid: u32,
    local_port: u16,
    timeout: Duration,
) -> Result<(), EngineError> {
    let deadline = Instant::now() + timeout;
    loop {
        if let Ok(Some(_status)) = child.try_wait() {
            let stderr = read_child_stderr(child).await;
            return Err(classify_ssh_stderr(&stderr));
        }

        if let Ok(stream) = TcpStream::connect(("127.0.0.1", local_port)).await {
            drop(stream);
            return Ok(());
        }

        if Instant::now() >= deadline {
            let stderr = read_child_stderr_nonblocking(child).await;
            if !stderr.trim().is_empty() {
                return Err(classify_ssh_stderr(&stderr));
            }
            return Err(EngineError::new(
                ErrorCategory::Network,
                ExecutionPhase::Connect,
                KnownEffect::None,
                true,
                "建立 SSH 隧道超时（超过 10 秒未就绪）。",
                "请检查跳板机连通性、主机密钥是否已录入 ~/.ssh/known_hosts 或认证配置。",
            ));
        }

        tokio::time::sleep(Duration::from_millis(25)).await;
    }
}

async fn read_child_stderr(child: &mut Child) -> String {
    let Some(mut stderr) = child.stderr.take() else {
        return String::new();
    };
    tokio::task::spawn_blocking(move || {
        let mut buf = Vec::new();
        let _ = stderr.read_to_end(&mut buf);
        String::from_utf8_lossy(&buf).into_owned()
    })
    .await
    .unwrap_or_default()
}

async fn read_child_stderr_nonblocking(_child: &mut Child) -> String {
    String::new()
}

async fn terminate_and_reap(child: &mut Child, pid: u32) {
    #[cfg(unix)]
    if pid > 0 {
        unix_pgid::terminate_process_group(pid, false);
    }

    let deadline = Instant::now() + Duration::from_millis(500);
    loop {
        if matches!(child.try_wait(), Ok(Some(_))) {
            return;
        }
        if Instant::now() >= deadline {
            break;
        }
        tokio::time::sleep(Duration::from_millis(15)).await;
    }

    #[cfg(unix)]
    if pid > 0 {
        unix_pgid::terminate_process_group(pid, true);
    }
    let _ = child.kill();
    let _ = child.wait();
}

/// Helper used by `S5` tests to verify zero orphan processes remain after repeated process-group teardown.
#[cfg(unix)]
#[must_use]
pub fn is_process_alive(pid: u32) -> bool {
    unix_pgid::process_exists(pid)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tableray_domain::ConnectionId;

    #[test]
    fn ssh_stderr_classification_distinguishes_host_key_2fa_and_auth() {
        let hk = classify_ssh_stderr(
            "@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@\n\
             @    WARNING: REMOTE HOST IDENTIFICATION HAS CHANGED!     @\n\
             Host key verification failed.",
        );
        assert_eq!(hk.category, ErrorCategory::Auth);
        assert!(hk.ui_detail.to_ascii_lowercase().contains("ssh host key"));

        let twofa =
            classify_ssh_stderr("Permission denied (keyboard-interactive). Verification code:");
        assert_eq!(twofa.category, ErrorCategory::Auth);
        assert!(twofa.ui_detail.contains("2FA"));

        let auth = classify_ssh_stderr("Permission denied (publickey).");
        assert_eq!(auth.category, ErrorCategory::Auth);

        let fwd = classify_ssh_stderr("channel 1: open failed: administratively prohibited");
        assert_eq!(fwd.category, ErrorCategory::Network);
    }

    #[tokio::test]
    async fn askpass_fifo_delivers_secret_once_and_leaves_zero_disk_residue() {
        let secret = "s5-super-secret-passphrase-!@#";
        let bundle = AskpassBundle::create(EphemeralCredential::new(secret.to_owned()))
            .expect("create askpass bundle");
        let dir = bundle.dir.clone();
        let script_path = bundle.script_path().to_path_buf();
        let fifo_path = bundle.fifo_path().to_path_buf();

        // Execute the exact POSIX helper script that OpenSSH invokes via SSH_ASKPASS.
        let output = Command::new(&script_path)
            .env("TABLERAY_ASKPASS_FIFO", &fifo_path)
            .output()
            .expect("run askpass helper");
        assert!(output.status.success());
        let delivered = String::from_utf8(output.stdout).expect("utf8 secret");
        assert_eq!(delivered.trim_end_matches('\n'), secret);

        // Verify the script file on disk contains zero secret material.
        let script_contents = std::fs::read_to_string(&script_path).expect("read helper");
        assert!(!script_contents.contains(secret));

        // Drop removes FIFO, helper script, and the 0700 temp directory.
        drop(bundle);
        assert!(!dir.exists(), "askpass temp dir must be cleaned up on drop");
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn fifty_cycles_process_group_teardown_leaves_zero_orphan_processes() {
        let mut pids = Vec::with_capacity(50);
        for _ in 0..50 {
            let mut cmd = Command::new("/bin/sleep");
            cmd.arg("30")
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null());
            unsafe {
                cmd.pre_exec(unix_pgid::create_session);
            }
            let mut child = cmd.spawn().expect("spawn sleep child");
            let pid = child.id();
            pids.push(pid);
            terminate_and_reap(&mut child, pid).await;
            assert!(
                !is_process_alive(pid),
                "process {pid} must not survive process-group teardown"
            );
        }
        assert_eq!(pids.len(), 50);
    }

    #[test]
    fn validate_ssh_tunnel_spec_rejects_empty_bastion_fields() {
        let bad = SshTunnelSpec {
            connection_id: ConnectionId("conn_test".to_owned()),
            config_revision: 1,
            bastion_host: "  ".to_owned(),
            bastion_port: 22,
            bastion_user: "ops".to_owned(),
            identity_file: None,
            target_host: "127.0.0.1".to_owned(),
            target_port: 3306,
            known_hosts_path: None,
        };
        assert!(validate_ssh_tunnel_spec(&bad).is_err());
    }
}
