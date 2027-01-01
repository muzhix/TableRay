use std::collections::HashMap;
use std::io::{Read, Write};
#[cfg(unix)]
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use tableray_domain::{
    BoxFuture, EngineError, EphemeralCredential, ErrorCategory, ExecutionPhase, KnownEffect,
    SshTunnelSpec, TunnelEndpoint, TunnelProvider,
};
use tokio::net::TcpStream;
use tokio::sync::{Mutex, Notify};
use ulid::Ulid;

#[cfg(unix)]
mod unix_pgid {
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;
    use std::path::Path;

    const SIGTERM: i32 = 15;
    const SIGKILL: i32 = 9;

    const LOCK_EX: i32 = 2;

    unsafe extern "C" {
        fn setsid() -> i32;
        fn kill(pid: i32, sig: i32) -> i32;
        fn mkfifo(path: *const i8, mode: u32) -> i32;
        fn flock(fd: i32, operation: i32) -> i32;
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

    pub(super) fn open_fifo_write_nonblock(path: &Path) -> std::io::Result<std::fs::File> {
        use std::os::unix::fs::OpenOptionsExt;
        #[cfg(target_os = "macos")]
        const O_NONBLOCK: i32 = 0x0004;
        #[cfg(not(target_os = "macos"))]
        const O_NONBLOCK: i32 = 0o0004000;
        std::fs::OpenOptions::new()
            .write(true)
            .custom_flags(O_NONBLOCK)
            .open(path)
    }

    fn flock_exclusive(file: &std::fs::File) -> std::io::Result<()> {
        use std::os::unix::io::AsRawFd;
        // SAFETY: `fd` is a valid open descriptor owned by `file`; `LOCK_EX` is a documented flock op.
        let rc = unsafe { flock(file.as_raw_fd(), LOCK_EX) };
        if rc == -1 {
            Err(std::io::Error::last_os_error())
        } else {
            Ok(())
        }
    }

    /// Write a `0700` helper and wait until no process still holds a write fd to it.
    ///
    /// Linux returns `ETXTBSY` if any process has the inode open for write. In a multithreaded
    /// runtime, another thread's `fork` can inherit this process's write fd until that child
    /// `exec`s (`O_CLOEXEC`). BSD `flock` is held on the open file description, so locking
    /// before close and then locking a read-only reopen waits for those inherited writers.
    pub(super) fn write_private_executable(path: &Path, contents: &str) -> std::io::Result<()> {
        use std::io::Write;
        use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};

        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o700)
            .open(path)?;
        file.write_all(contents.as_bytes())?;
        file.sync_all()?;
        file.set_permissions(std::fs::Permissions::from_mode(0o700))?;
        flock_exclusive(&file)?;
        drop(file);

        let file = std::fs::File::open(path)?;
        flock_exclusive(&file)?;
        Ok(())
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
    reaped: bool,
}

impl Drop for ActiveTunnel {
    fn drop(&mut self) {
        if self.reaped {
            return;
        }
        self.reaped = true;
        #[cfg(unix)]
        if self.pid > 0 {
            unix_pgid::terminate_process_group(self.pid, false);
            unix_pgid::terminate_process_group(self.pid, true);
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

struct TunnelPoolState {
    tunnels: HashMap<TunnelPoolKey, ActiveTunnel>,
    lease_to_key: HashMap<String, TunnelPoolKey>,
    in_flight: HashMap<TunnelPoolKey, Arc<Notify>>,
}

/// Ensures an `in_flight` pool slot is always removed and waiters notified, even on error or cancel.
struct InFlightGuard {
    pool: Arc<Mutex<TunnelPoolState>>,
    key: Option<TunnelPoolKey>,
    notify: Arc<Notify>,
}

impl InFlightGuard {
    fn disarm(&mut self) {
        self.key = None;
    }
}

impl Drop for InFlightGuard {
    fn drop(&mut self) {
        let Some(key) = self.key.take() else {
            return;
        };
        let pool = Arc::clone(&self.pool);
        let notify = Arc::clone(&self.notify);
        if let Ok(mut guard) = pool.try_lock() {
            guard.in_flight.remove(&key);
            notify.notify_waiters();
        } else if let Ok(handle) = tokio::runtime::Handle::try_current() {
            handle.spawn(async move {
                let mut guard = pool.lock().await;
                guard.in_flight.remove(&key);
                notify.notify_waiters();
            });
        } else {
            notify.notify_waiters();
        }
    }
}

/// Ephemeral `0700` directory + `0600` FIFO + POSIX `/bin/sh` helper for zero-leak `SSH_ASKPASS`.
struct AskpassBundle {
    dir: PathBuf,
    fifo_path: PathBuf,
    script_path: PathBuf,
    cancelled: Arc<AtomicBool>,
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
        // Check `-p` first so a second prompt (e.g. 2FA / wrong password) fails fast instead of hanging.
        let script = "#!/bin/sh\n[ -p \"$TABLERAY_ASKPASS_FIFO\" ] || exit 1\nexec /bin/cat \"$TABLERAY_ASKPASS_FIFO\"\n";
        #[cfg(unix)]
        let write_result = unix_pgid::write_private_executable(&script_path, script);
        #[cfg(not(unix))]
        let write_result = std::fs::write(&script_path, script);
        write_result.map_err(|err| {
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

        let writer_fifo = fifo_path.clone();
        let cancelled = Arc::new(AtomicBool::new(false));
        let writer_cancelled = Arc::clone(&cancelled);
        let writer_task = tokio::task::spawn_blocking(move || {
            // Non-blocking `O_WRONLY | O_NONBLOCK` loop guarantees zero stuck kernel threads if
            // `ssh` exits early, times out, or authenticates via `ssh-agent` without calling askpass.
            let deadline = Instant::now() + Duration::from_secs(15);
            loop {
                if writer_cancelled.load(Ordering::SeqCst) || Instant::now() >= deadline {
                    break;
                }
                #[cfg(unix)]
                let open_res = unix_pgid::open_fifo_write_nonblock(&writer_fifo);
                #[cfg(not(unix))]
                let open_res = std::fs::OpenOptions::new().write(true).open(&writer_fifo);

                match open_res {
                    Ok(mut file) => {
                        if !writer_cancelled.load(Ordering::SeqCst) {
                            let mut payload = credential.expose_secret().as_bytes().to_vec();
                            payload.push(b'\n');
                            let _ = file.write_all(&payload);
                            let _ = file.flush();
                            payload.fill(0);
                        }
                        drop(file);
                        // Immediately unlink FIFO after single delivery so a second askpass call fails fast.
                        let _ = std::fs::remove_file(&writer_fifo);
                        break;
                    }
                    Err(err) if err.raw_os_error() == Some(6) => {
                        // ENXIO (6 on both macOS & Linux): no reader has opened the FIFO yet.
                        std::thread::sleep(Duration::from_millis(10));
                    }
                    Err(_) => break,
                }
            }
            drop(credential);
        });

        Ok(Self {
            dir,
            fifo_path,
            script_path,
            cancelled,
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
        self.cancelled.store(true, Ordering::SeqCst);
        let _ = std::fs::remove_file(&self.fifo_path);
        let _ = std::fs::remove_file(&self.script_path);
        let _ = std::fs::remove_dir_all(&self.dir);
        let _ = self.writer_task.take();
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
                in_flight: HashMap::new(),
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

        // Coalesce concurrent tunnel establishments for the same `(connection_id, config_revision)`
        // so we never spawn duplicate `ssh` processes or corrupt `ref_count`.
        let in_flight_notify = loop {
            let waiter = {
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
                    // Stale dead process: remove and reap outside the lock.
                    if let Some(mut dead) = guard.tunnels.remove(&key) {
                        drop(guard);
                        terminate_and_reap(&mut dead.child, dead.pid).await;
                        dead.reaped = true;
                        continue;
                    }
                }
                if let Some(existing_notify) = guard.in_flight.get(&key) {
                    Some(Arc::clone(existing_notify))
                } else {
                    let notify = Arc::new(Notify::new());
                    guard.in_flight.insert(key.clone(), Arc::clone(&notify));
                    break notify;
                }
            };
            if let Some(notify) = waiter {
                notify.notified().await;
            }
        };

        let mut in_flight_guard = InFlightGuard {
            pool: Arc::clone(&self.pool),
            key: Some(key.clone()),
            notify: Arc::clone(&in_flight_notify),
        };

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

        // Terminate option parsing with `--` to prevent option injection via user/host fields.
        cmd.arg("--")
            .arg(format!("{}@{}", spec.bastion_user, spec.bastion_host));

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
        let stderr_buf = spawn_stderr_collector(&mut child);

        // Wait until `127.0.0.1:<local_port>` accepts TCP or the `ssh` process exits with an error.
        let ready = wait_for_tunnel_ready(
            &mut child,
            pid,
            local_port,
            Duration::from_secs(10),
            &stderr_buf,
        )
        .await;
        if let Err(err) = ready {
            terminate_and_reap(&mut child, pid).await;
            return Err(err);
        }

        // Once tunnel is ready, drop askpass artifacts immediately (FIFO & script removed).
        drop(askpass);

        let lease_id = format!("tun_{}", Ulid::new());
        {
            let mut guard = self.pool.lock().await;
            guard.tunnels.insert(
                key.clone(),
                ActiveTunnel {
                    local_port,
                    pid,
                    child,
                    ref_count: 1,
                    reaped: false,
                },
            );
            guard.lease_to_key.insert(lease_id.clone(), key.clone());
            guard.in_flight.remove(&key);
        }
        in_flight_guard.disarm();
        in_flight_notify.notify_waiters();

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
            tunnel.reaped = true;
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
    let host = spec.bastion_host.trim();
    if host.is_empty()
        || host.starts_with('-')
        || host.chars().any(|c| c.is_whitespace() || c.is_control())
    {
        return Err(EngineError::new(
            ErrorCategory::Network,
            ExecutionPhase::Connect,
            KnownEffect::None,
            false,
            "SSH 跳板机主机地址无效（不能为空、不能以 '-' 开头或含空白字符）。",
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
    let user = spec.bastion_user.trim();
    if user.is_empty()
        || user.starts_with('-')
        || user.chars().any(|c| c.is_whitespace() || c.is_control())
    {
        return Err(EngineError::new(
            ErrorCategory::Auth,
            ExecutionPhase::Connect,
            KnownEffect::None,
            false,
            "SSH 用户名无效（不能为空、不能以 '-' 开头或含空白字符）。",
            "请填写用于登录跳板机的 SSH 用户名。",
        ));
    }
    let target_host = spec.target_host.trim();
    if target_host.is_empty()
        || target_host.starts_with('-')
        || target_host
            .chars()
            .any(|c| c.is_whitespace() || c.is_control())
        || spec.target_port == 0
    {
        return Err(EngineError::new(
            ErrorCategory::Network,
            ExecutionPhase::Connect,
            KnownEffect::None,
            false,
            "SSH 隧道转发目标数据库地址或端口无效。",
            "请填写目标数据库主机与端口。",
        ));
    }
    for path_opt in [&spec.identity_file, &spec.known_hosts_path] {
        if let Some(p) = path_opt
            && p.chars().any(|c| c == '\0' || c == '\n' || c == '\r')
        {
            return Err(EngineError::new(
                ErrorCategory::Auth,
                ExecutionPhase::Connect,
                KnownEffect::None,
                false,
                "SSH 密钥或 known_hosts 文件路径包含非法控制字符。",
                "请重新选择有效的本地文件路径。",
            ));
        }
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

fn spawn_stderr_collector(child: &mut Child) -> Arc<std::sync::Mutex<String>> {
    let buf = Arc::new(std::sync::Mutex::new(String::new()));
    if let Some(mut stderr) = child.stderr.take() {
        let sink = Arc::clone(&buf);
        tokio::task::spawn_blocking(move || {
            let mut chunk = [0_u8; 1024];
            loop {
                match stderr.read(&mut chunk) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        let text = String::from_utf8_lossy(&chunk[..n]);
                        if let Ok(mut guard) = sink.lock()
                            && guard.len() < 16_384
                        {
                            guard.push_str(&text);
                        }
                    }
                }
            }
        });
    }
    buf
}

fn snapshot_stderr(buf: &Arc<std::sync::Mutex<String>>) -> String {
    buf.lock().map(|g| g.clone()).unwrap_or_default()
}

fn stderr_indicates_fatal_auth_or_hostkey(stderr: &str) -> bool {
    let lower = stderr.to_ascii_lowercase();
    lower.contains("remote host identification has changed")
        || lower.contains("host key verification failed")
        || lower.contains("verification code")
        || lower.contains("one-time")
        || lower.contains("keyboard-interactive")
        || lower.contains("two-factor")
}

async fn wait_for_tunnel_ready(
    child: &mut Child,
    _pid: u32,
    local_port: u16,
    timeout: Duration,
    stderr_buf: &Arc<std::sync::Mutex<String>>,
) -> Result<(), EngineError> {
    let deadline = Instant::now() + timeout;
    loop {
        if let Ok(Some(_status)) = child.try_wait() {
            // Brief yield so the stderr collector drains remaining bytes after EOF.
            tokio::time::sleep(Duration::from_millis(20)).await;
            let stderr = snapshot_stderr(stderr_buf);
            return Err(classify_ssh_stderr(&stderr));
        }

        let live_stderr = snapshot_stderr(stderr_buf);
        if stderr_indicates_fatal_auth_or_hostkey(&live_stderr) {
            return Err(classify_ssh_stderr(&live_stderr));
        }

        if let Ok(stream) = TcpStream::connect(("127.0.0.1", local_port)).await {
            drop(stream);
            return Ok(());
        }

        if Instant::now() >= deadline {
            let stderr = snapshot_stderr(stderr_buf);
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
    #[test]
    fn freshly_written_askpass_helper_execs_under_concurrent_process_spawns() {
        let stop = Arc::new(AtomicBool::new(false));
        let mut spawners = Vec::new();
        for _ in 0..4 {
            let stop = Arc::clone(&stop);
            spawners.push(std::thread::spawn(move || {
                while !stop.load(Ordering::Relaxed) {
                    let _ = Command::new("/bin/true").status();
                }
            }));
        }

        let dir = std::env::temp_dir().join(format!("tableray-askpass-exec-{}", Ulid::new()));
        std::fs::create_dir_all(&dir).expect("temp dir");
        let script_path = dir.join("askpass.sh");
        let script = "#!/bin/sh\nexit 0\n";
        for _ in 0..80 {
            unix_pgid::write_private_executable(&script_path, script)
                .expect("write sealed askpass helper");
            let status = Command::new(&script_path)
                .status()
                .expect("exec sealed askpass helper while other threads spawn");
            assert!(status.success());
        }

        stop.store(true, Ordering::Relaxed);
        for handle in spawners {
            handle.join().expect("join spawn thread");
        }
        let _ = std::fs::remove_dir_all(&dir);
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
    fn validate_ssh_tunnel_spec_rejects_empty_and_option_injection_fields() {
        let bad_empty = SshTunnelSpec {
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
        assert!(validate_ssh_tunnel_spec(&bad_empty).is_err());

        let bad_flag = SshTunnelSpec {
            connection_id: ConnectionId("conn_test".to_owned()),
            config_revision: 1,
            bastion_host: "-oProxyCommand=id".to_owned(),
            bastion_port: 22,
            bastion_user: "ops".to_owned(),
            identity_file: None,
            target_host: "127.0.0.1".to_owned(),
            target_port: 3306,
            known_hosts_path: None,
        };
        assert!(validate_ssh_tunnel_spec(&bad_flag).is_err());
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn dropping_unused_askpass_bundle_unblocks_writer_thread_immediately() {
        let mut bundle = AskpassBundle::create(EphemeralCredential::new(
            "unused-secret-must-zeroize".to_owned(),
        ))
        .expect("create askpass bundle");
        let writer_handle = bundle.writer_task.take().expect("writer handle");
        let dir = bundle.dir.clone();

        // Simulate early ssh exit without ever invoking askpass.sh.
        drop(bundle);

        tokio::time::timeout(Duration::from_secs(2), writer_handle)
            .await
            .expect("writer thread must unblock and exit promptly on drop")
            .expect("writer task join");
        assert!(!dir.exists());
    }
}
