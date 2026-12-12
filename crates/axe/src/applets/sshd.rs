use std::collections::HashMap;
use std::ffi::{OsStr, OsString};
use std::io;
#[cfg(unix)]
use std::os::fd::OwnedFd;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use axe_relay::Transport;
use axe_relay::client::{Credentials, QuicIdentity};
use clap::Parser;
use russh::keys::{
    Certificate, PrivateKey,
    ssh_key::{self, certificate::CertType},
};
use russh::server::{Auth, Msg, Server as _, Session};
use russh::{Channel, ChannelId, ChannelOpenFailure, server};
use tokio::io::{AsyncRead, AsyncWrite, AsyncWriteExt};
use tokio::sync::{Mutex, mpsc, oneshot};
use tokio::sync::{Notify, watch};
use tokio::task::JoinSet;

#[cfg(unix)]
mod agent;
mod environment;
mod supervisor;
#[cfg(unix)]
mod terminal;

const NO_SHELL_EXECUTABLE: &str = "sshd: cannot locate AXE executable for shell sessions";
const DEFAULT_SSH_PATH: &str = "/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin";
const SSH_HOME_DIRECTORY: &str = ".axe-home";

const SHELL_WELCOME: &[u8] = b"AXE shell | agent context: skill://axe | runtime: doctor --json | host evidence: vzik capabilities\r\n---\r\n";

#[derive(Parser)]
#[command(
    name = "sshd",
    version,
    about = "Serve the bundled Brush shell over SSH"
)]
struct Options {
    #[arg(short = 'p', long = "listen", default_value = "[::]:6969")]
    listen: String,
    #[arg(long, env = "AXE_WORK_DIR")]
    workdir: Option<PathBuf>,
    #[arg(skip)]
    home_dir: Option<PathBuf>,

    #[arg(long, env = "AXE_STORE_DIR")]
    store_dir: Option<PathBuf>,
    /// AXE Store policy inherited by SSH shell and exec sessions.
    #[arg(long, env = "AXE_STORE_MODE", default_value_t)]
    store_mode: crate::registry::StoreMode,
    /// Allowed SSH certificate principals, separated by commas.
    #[arg(long, env = "AXE_SSHD_PRINCIPALS", value_delimiter = ',')]
    principals: Option<Vec<String>>,
    /// Accepted client environment patterns ('*' and '?'), separated by commas.
    #[arg(long, value_delimiter = ',', default_value = environment::DEFAULT_ACCEPT_ENV)]
    accept_env: Vec<String>,
    #[arg(long)]
    daemon: bool,
    #[arg(long)]
    log_file: Option<OsString>,
    #[arg(long, value_enum, default_value_t)]
    relay_transport: Transport,
    #[arg(
        long,
        conflicts_with = "no_relay",
        value_parser = clap::builder::NonEmptyStringValueParser::new()
    )]
    relay: Option<String>,
    #[arg(long, conflicts_with = "relay")]
    no_relay: bool,
    #[arg(long, default_value = "")]
    relay_target: String,
    #[arg(long, default_value = "")]
    relay_id: String,
    #[arg(
        long,
        env = "AXE_RELAY_TOKEN",
        default_value = crate::embedded::INPUTS.relay.token,
        hide_default_value = true
    )]
    relay_token: String,
    #[arg(long, env = "AXE_RELAY_QUIC_SERVER_CERT_FILE", value_name = "FILE")]
    relay_quic_server_cert: Option<PathBuf>,
    #[arg(long, env = "AXE_RELAY_QUIC_CLIENT_CERT_FILE", value_name = "FILE")]
    relay_quic_client_cert: Option<PathBuf>,
    #[arg(long, env = "AXE_RELAY_QUIC_CLIENT_KEY_FILE", value_name = "FILE")]
    relay_quic_client_key: Option<PathBuf>,
    #[arg(long, hide = true)]
    axe_supervisor: bool,
    #[arg(long, hide = true)]
    axe_worker: bool,
}

pub fn sshd(args: Vec<OsString>) -> i32 {
    let mut options = match Options::try_parse_from(&args) {
        Ok(options) => options,
        Err(error) => {
            let code = if error.use_stderr() { 2 } else { 0 };
            let _ = error.print();
            return code;
        }
    };
    if let Some(principals) = &options.principals
        && let Err(error) = validate_principals(principals, "principals override")
    {
        eprintln!("sshd: {error}");
        return 2;
    }

    if let Err(error) = prepare(&mut options) {
        eprintln!("sshd: {error}");
        return 1;
    }

    if options.daemon && !options.axe_supervisor && !options.axe_worker {
        match supervisor::daemonize(&args[1..], options.log_file.as_deref()) {
            Ok(pid) => {
                println!("sshd: started supervisor pid {pid}");
                return 0;
            }
            Err(error) => {
                eprintln!("sshd: cannot daemonize: {error}");
                return 1;
            }
        }
    }

    if options.axe_supervisor {
        return supervisor::supervise(&args[1..]);
    }
    if options.relay.is_some() && options.relay_id.is_empty() {
        options.relay_id = default_relay_id();
    }
    let ready = match supervisor::take_ready_notifier() {
        Ok(ready) => ready,
        Err(error) => {
            eprintln!("sshd: readiness channel: {error}");
            return 1;
        }
    };
    start_server(options, crate::executable::current(), ready)
}

fn start_server(
    options: Options,
    executable: Arc<crate::executable::Executable>,
    ready: Option<supervisor::ReadyNotifier>,
) -> i32 {
    normalize_session_path();

    if let Err(error) = require_shell_executable(&executable) {
        eprintln!("{error}");
        return 1;
    }

    // Publish the applet bridge from the serving process. Proc-backed targets
    // survive replacement or unlinking; filesystem targets are revalidated by
    // the shared executable capability before publication.
    let bridge_path = executable.bridge_path();
    if let Some(workdir) = options.workdir.as_deref()
        && let Err(error) =
            publish_applet_bridge(workdir, bridge_path.as_deref(), options.store_mode)
    {
        eprintln!("sshd: applet PATH bridge unavailable: {error}");
    }

    let runtime = match build_runtime() {
        Ok(runtime) => runtime,
        Err(error) => {
            eprintln!("sshd: create runtime: {error}");
            return 1;
        }
    };

    match runtime.block_on(run(options, executable, ready)) {
        Ok(()) => 0,
        Err(error) => {
            eprintln!("sshd: {error}");
            1
        }
    }
}

fn build_runtime() -> io::Result<tokio::runtime::Runtime> {
    let workers = runtime_worker_threads();
    let mut builder = if workers == 1 {
        tokio::runtime::Builder::new_current_thread()
    } else {
        let mut builder = tokio::runtime::Builder::new_multi_thread();
        builder.worker_threads(workers);
        builder
    };
    builder.enable_all().build()
}

fn runtime_worker_threads() -> usize {
    let available = std::thread::available_parallelism().map_or(1, usize::from);
    #[cfg(target_os = "linux")]
    {
        cgroup_quota_workers()
            .map(|quota| quota.min(available))
            .unwrap_or(available)
    }
    #[cfg(not(target_os = "linux"))]
    {
        available
    }
}

#[cfg(target_os = "linux")]
fn cgroup_quota_workers() -> Option<usize> {
    let membership = std::fs::read_to_string("/proc/self/cgroup").ok()?;
    let relative = membership
        .lines()
        .find_map(|line| line.strip_prefix("0::"))?;
    let root = Path::new("/sys/fs/cgroup");
    let mut current = root.join(relative.trim_start_matches('/'));
    let mut effective = None;

    loop {
        if let Ok(cpu_max) = std::fs::read_to_string(current.join("cpu.max"))
            && let Some(workers) = cpu_max_workers(&cpu_max)
        {
            effective = Some(effective.map_or(workers, |limit: usize| limit.min(workers)));
        }
        if current == root {
            break;
        }
        let parent = current.parent()?;
        if !parent.starts_with(root) {
            break;
        }
        current = parent.to_path_buf();
    }
    effective
}

#[cfg(target_os = "linux")]
fn cpu_max_workers(cpu_max: &str) -> Option<usize> {
    let mut fields = cpu_max.split_ascii_whitespace();
    let quota = fields.next()?;
    if quota == "max" {
        return None;
    }
    let quota = quota.parse::<u64>().ok()?;
    let period = fields.next()?.parse::<u64>().ok()?;
    if quota == 0 || period == 0 || fields.next().is_some() {
        return None;
    }
    Some(usize::try_from(quota.div_ceil(period)).unwrap_or(usize::MAX))
}

fn require_shell_executable(
    executable: &crate::executable::Executable,
) -> Result<(), &'static str> {
    executable
        .can_reexec()
        .then_some(())
        .ok_or(NO_SHELL_EXECUTABLE)
}

fn validate_principals(principals: &[String], source: &str) -> Result<(), String> {
    if principals.is_empty() {
        return Err(format!("{source} must not be empty"));
    }
    for (index, principal) in principals.iter().enumerate() {
        if principal.is_empty() {
            return Err(format!("{source} must not contain empty names"));
        }
        if principals[..index].contains(principal) {
            return Err(format!(
                "{source} contains duplicate principal '{principal}'"
            ));
        }
    }
    Ok(())
}

fn prepare(options: &mut Options) -> io::Result<()> {
    let inherited_store_mode = crate::registry::StoreMode::from_environment()
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))?;
    options.store_mode = inherited_store_mode.restrict(options.store_mode);

    let workdir = match options.workdir.take() {
        Some(path) => path.canonicalize()?,
        None => crate::executable::current()
            .runtime_root()
            .map(Path::to_owned)
            .map_err(|failure| {
                io::Error::other(format!("{}: {}", failure.operation, failure.message))
            })?,
    };
    let store_dir = if options.store_mode == crate::registry::StoreMode::Off {
        None
    } else {
        match options.store_dir.take() {
            Some(path) => {
                std::fs::create_dir_all(&path)?;
                Some(path.canonicalize()?)
            }
            None => prepare_derived_store(&workdir),
        }
    };
    let home_dir = prepare_session_home(&workdir)?;

    options.workdir = Some(workdir);
    options.home_dir = Some(home_dir);
    options.store_dir = store_dir;

    // SAFETY: preparation finishes before daemonization, the Tokio runtime, or
    // any other SSH worker threads start. The daemon-owned Store client and
    // every session child must resolve the same normalized roots and policy.
    unsafe {
        std::env::set_var(
            "AXE_WORK_DIR",
            options
                .workdir
                .as_deref()
                .expect("sshd workdir was prepared above"),
        );
        std::env::set_var("AXE_STORE_MODE", options.store_mode.as_str());
        match options.store_dir.as_deref() {
            Some(store_dir) => std::env::set_var("AXE_STORE_DIR", store_dir),
            None => std::env::remove_var("AXE_STORE_DIR"),
        }
    }

    // Connection and authentication state remain memory-only.
    if options.no_relay {
        options.relay = None;
    } else if options.relay.is_none() && crate::embedded::INPUTS.relay.enabled_by_default {
        options.relay = Some(
            match options.relay_transport {
                Transport::Tcp => crate::embedded::INPUTS.relay.tcp_endpoint,
                Transport::Quic => crate::embedded::INPUTS.relay.quic_endpoint,
            }
            .ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::InvalidInput,
                    format!(
                        "relay is enabled by default but config/edition.json has no {} endpoint",
                        options.relay_transport
                    ),
                )
            })?
            .to_owned(),
        );
    }
    if options.relay.is_some()
        && options.relay_transport == Transport::Tcp
        && options.relay_token.len() < 32
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "TCP relay requires AXE_RELAY_TOKEN or an embedded token with at least 32 bytes",
        ));
    }
    Ok(())
}

fn prepare_session_home(workdir: &Path) -> io::Result<PathBuf> {
    let home = workdir.join(SSH_HOME_DIRECTORY);
    let result = {
        #[cfg(unix)]
        {
            crate::path_bridge::ensure_private_directory(&home)
        }
        #[cfg(not(unix))]
        {
            std::fs::create_dir_all(&home)
        }
    }
    .and_then(|()| home.canonicalize());

    match result {
        Ok(home) => Ok(home),
        Err(error) => {
            eprintln!(
                "sshd: private session home unavailable at {}: {error}; using workdir as read-only home",
                home.display()
            );
            Ok(workdir.to_owned())
        }
    }
}

fn normalize_session_path() {
    if let Some(path) = fallback_session_path(std::env::var_os("PATH").as_deref()) {
        // SAFETY: the SSH runtime and worker tasks are created after this
        // process-wide environment normalization.
        unsafe {
            std::env::set_var("PATH", path);
        }
    }
}

fn fallback_session_path(path: Option<&OsStr>) -> Option<&'static OsStr> {
    path.is_none_or(OsStr::is_empty)
        .then_some(OsStr::new(DEFAULT_SSH_PATH))
}

fn default_relay_id() -> String {
    let username = whoami::username().ok();
    let hostname = whoami::hostname().ok();
    // SAFETY: geteuid has no pointer arguments and returns the current process identity.
    let uid = unsafe { libc::geteuid() };
    format_relay_id(
        pid_namespace_id(),
        uid,
        username.as_deref(),
        hostname.as_deref(),
    )
}

/// Returns the inode of the calling process's PID namespace.
///
/// Every process in the same PID namespace — typically one container —
/// reports the same value across restarts, so it distinguishes containers
/// rather than individual processes. The inode is not globally unique: two
/// hosts can reuse it after a container is removed, and without a visible
/// procfs the namespace cannot be identified at all; the `-1` fallback marks
/// that case instead of pretending a process-scoped value is unique.
fn pid_namespace_id() -> i64 {
    std::fs::metadata("/proc/self/ns/pid")
        .ok()
        .and_then(|metadata| {
            use std::os::unix::fs::MetadataExt as _;
            i64::try_from(metadata.ino()).ok()
        })
        .unwrap_or(-1)
}

fn format_relay_id(
    pidns: i64,
    uid: libc::uid_t,
    username: Option<&str>,
    hostname: Option<&str>,
) -> String {
    let hostname = hostname
        .filter(|value| !value.is_empty())
        .unwrap_or("unknown");
    match username.filter(|value| !value.is_empty()) {
        Some(username) => format!("{pidns}@{username}@{hostname}"),
        None => format!("{pidns}@{uid}@{hostname}"),
    }
}

fn prepare_derived_store(workdir: &std::path::Path) -> Option<PathBuf> {
    let store = workdir.join(".axe-store");
    axe_paths::ensure_writable_root(&store, 0).ok()?;
    if axe_paths::path_is_noexec(&store) {
        // On-demand tools must execute from their storage root; without exec
        // permission the AXE Store client selects a usable root on its own.
        return None;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;

        std::fs::set_permissions(&store, std::fs::Permissions::from_mode(0o700)).ok()?;
    }
    store.canonicalize().ok().or(Some(store))
}

fn publish_applet_bridge(
    workdir: &Path,
    executable: Option<&Path>,
    store_mode: crate::registry::StoreMode,
) -> io::Result<()> {
    #[cfg(unix)]
    {
        let names = crate::registry::bridge_command_names(store_mode);
        match executable {
            Some(executable) => {
                crate::path_bridge::publish_server_bridge(workdir, &names, executable)?;
            }
            None => crate::path_bridge::clear_environment()?,
        }
    }
    #[cfg(not(unix))]
    let _ = (workdir, executable, store_mode);
    Ok(())
}

async fn run(
    options: Options,
    executable: Arc<crate::executable::Executable>,
    ready: Option<supervisor::ReadyNotifier>,
) -> io::Result<()> {
    let relay_credentials = match options.relay {
        Some(_) => Some(relay_credentials(&options).await?),
        None => None,
    };
    let mut shutdown = supervisor::ShutdownSignals::new()?;
    let host_key = load_host_key()?;
    let principals: Arc<[String]> = options
        .principals
        .unwrap_or_else(|| {
            crate::embedded::INPUTS
                .ssh_principals
                .iter()
                .map(|principal| (*principal).to_owned())
                .collect()
        })
        .into();
    let ca_fingerprints = crate::embedded::INPUTS
        .ssh_ca_fingerprints
        .iter()
        .map(|fingerprint| {
            fingerprint
                .parse()
                .expect("CA fingerprint was generated at build time")
        })
        .collect();

    let config = Arc::new(server::Config {
        inactivity_timeout: Some(Duration::from_secs(3600)),
        auth_rejection_time: Duration::from_secs(1),
        channel_input_flow_control: true,
        auth_rejection_time_initial: Some(Duration::ZERO),
        server_id: russh::SshId::Standard("SSH-2.0-axe".into()),
        keys: vec![host_key],
        ..Default::default()
    });

    let listener = tokio::net::TcpListener::bind(&options.listen).await?;
    let local = listener.local_addr()?;

    let workdir = Arc::new(
        options
            .workdir
            .expect("sshd options were prepared before starting the server"),
    );
    let home_dir = Arc::new(
        options
            .home_dir
            .expect("sshd home directory was prepared before starting the server"),
    );

    let index_refresher =
        (options.store_mode == crate::registry::StoreMode::Auto).then(IdleIndexRefresher::start);
    let shell_tasks = Arc::new(ShellTasks::new());
    let mut factory = SshServer {
        principals,
        accept_env: options.accept_env.into(),
        ca_fingerprints: Arc::new(ca_fingerprints),
        workdir,
        home_dir,
        store_dir: Arc::new(options.store_dir),

        store_mode: options.store_mode,
        index_activity: index_refresher.as_ref().map(IdleIndexRefresher::activity),
        shell_tasks: shell_tasks.clone(),
        channels: Arc::default(),
        tcp_forwards: HashMap::new(),
        #[cfg(unix)]
        unix_forwards: HashMap::new(),
        forwarding: JoinSet::new(),
        executable,
        active_connections: Arc::new(AtomicUsize::new(0)),
        welcome_sent: false,
        connection: None,
    };

    let mut server = factory.run_on_socket(config, &listener);
    let handle = server.handle();

    ready.map(supervisor::ReadyNotifier::notify).transpose()?;

    println!("sshd: serving on {local}");
    if let Some(refresher) = &index_refresher {
        refresher.refresh_if_idle();
    }

    let relay_task = if let Some(relay) = options.relay.filter(|relay| !relay.is_empty())
        && let Some(credentials) = relay_credentials
    {
        let client = axe_relay::client::Client {
            relay,
            target: if options.relay_target.is_empty() {
                default_relay_target(local)
            } else {
                options.relay_target
            },
            client_id: options.relay_id,
            credentials,
        };
        let (shutdown, shutdown_receiver) = oneshot::channel();
        let task = tokio::spawn(async move { client.run(shutdown_receiver).await });
        Some((shutdown, task))
    } else {
        None
    };

    let result = tokio::select! {
        result = &mut server => result,
        result = shutdown.recv() => {
            handle.shutdown("server shutting down".into());
            result.and(server.await)
        }
    };
    shell_tasks.shutdown().await;

    if let Some((shutdown, mut relay_task)) = relay_task {
        let _ = shutdown.send(());
        if tokio::time::timeout(Duration::from_secs(2), &mut relay_task)
            .await
            .is_err()
        {
            relay_task.abort();
            let _ = relay_task.await;
        }
    }

    if let Some(refresher) = index_refresher {
        refresher.shutdown().await;
    }

    result
}

/// Builds relay credentials from CLI/environment overrides or the embedded
/// edition identity; the relay library never reads edition material itself.
async fn relay_credentials(options: &Options) -> io::Result<Credentials> {
    match options.relay_transport {
        Transport::Tcp => Ok(Credentials::Token(options.relay_token.clone())),
        Transport::Quic => Credentials::quic(relay_quic_identity(options).await?),
    }
}

async fn relay_quic_identity(options: &Options) -> io::Result<QuicIdentity> {
    match (
        options.relay_quic_server_cert.as_deref(),
        options.relay_quic_client_cert.as_deref(),
        options.relay_quic_client_key.as_deref(),
    ) {
        (None, None, None) => {
            if crate::embedded::INPUTS
                .relay
                .quic_server_cert_der
                .is_empty()
                || crate::embedded::INPUTS
                    .relay
                    .quic_client_cert_der
                    .is_empty()
                || crate::embedded::INPUTS.relay.quic_client_key_der.is_empty()
            {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "relay QUIC credentials are not embedded; set AXE_RELAY_QUIC_SERVER_CERT_FILE, AXE_RELAY_QUIC_CLIENT_CERT_FILE, and AXE_RELAY_QUIC_CLIENT_KEY_FILE",
                ));
            }
            Ok(QuicIdentity::from_der(
                crate::embedded::INPUTS.relay.quic_server_cert_der,
                crate::embedded::INPUTS.relay.quic_client_cert_der,
                crate::embedded::INPUTS.relay.quic_client_key_der,
            ))
        }
        (Some(server), Some(client), Some(key)) => QuicIdentity::from_pem(
            &read_relay_file(server, "QUIC server certificate").await?,
            &read_relay_file(client, "QUIC client certificate").await?,
            &read_relay_file(key, "QUIC client private key").await?,
        ),
        _ => Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "QUIC relay credentials require server certificate, client certificate, and client private key files",
        )),
    }
}

async fn read_relay_file(path: &Path, name: &str) -> io::Result<Vec<u8>> {
    tokio::fs::read(path).await.map_err(|error| {
        io::Error::new(
            error.kind(),
            format!("read {name} {}: {error}", path.display()),
        )
    })
}

type ProcessInput = Box<dyn AsyncWrite + Send + Unpin>;
type ProcessOutput = Box<dyn AsyncRead + Send + Unpin>;

/// Everything one SSH channel owns. Dropping the state terminates the channel's
/// child process and SFTP task.
#[derive(Default)]
struct ChannelState {
    /// Session channel not yet claimed by a shell, exec, or subsystem request.
    unclaimed: Option<Channel<Msg>>,
    started: bool,
    environment: HashMap<String, String>,
    environment_bytes: usize,
    signals: Option<mpsc::Sender<i32>>,
    #[cfg(unix)]
    agent: Option<agent::AgentForward>,
    /// Asks the task that owns the child to kill and reap it.
    child: Option<oneshot::Sender<()>>,
    sftp: Option<tokio::task::JoinHandle<()>>,
    #[cfg(unix)]
    pty: Option<PtyState>,
}

impl ChannelState {
    fn session(channel: Channel<Msg>) -> Self {
        let mut state = Self::default();
        state.unclaimed = Some(channel);
        state
    }
}

impl Drop for ChannelState {
    fn drop(&mut self) {
        if let Some(child) = self.child.take() {
            let _ = child.send(());
        }
        if let Some(sftp) = &self.sftp {
            sftp.abort();
        }
    }
}

type Channels = Arc<Mutex<HashMap<ChannelId, ChannelState>>>;

#[cfg(unix)]
struct PtyRequest {
    term: String,
    size: PtySize,
    modes: Vec<(russh::Pty, u32)>,
}

#[cfg(unix)]
#[derive(Clone, Copy)]
struct PtySize {
    columns: u32,
    rows: u32,
    pixel_width: u32,
    pixel_height: u32,
}

#[cfg(unix)]
enum PtyState {
    Requested(PtyRequest),
    Active(OwnedFd),
}

struct SpawnedShell {
    child: tokio::process::Child,
    input: ProcessInput,
    stdout: ProcessOutput,
    stderr: Option<ProcessOutput>,
    #[cfg(unix)]
    pty: Option<OwnedFd>,
}

struct ForwardListener {
    stop: oneshot::Sender<()>,
    released: oneshot::Receiver<io::Result<()>>,
}

struct ListenerLifetime {
    stop: oneshot::Receiver<()>,
    released: oneshot::Sender<io::Result<()>>,
}

impl ForwardListener {
    fn new() -> (Self, ListenerLifetime) {
        let (stop, stopped) = oneshot::channel();
        let (release, released) = oneshot::channel();
        (
            Self { stop, released },
            ListenerLifetime {
                stop: stopped,
                released: release,
            },
        )
    }

    async fn cancel(self) -> bool {
        let _ = self.stop.send(());
        match self.released.await {
            Ok(Ok(())) => true,
            Ok(Err(error)) => {
                eprintln!("sshd: release forward listener: {error}");
                false
            }
            Err(_) => false,
        }
    }
}

#[derive(Default)]
struct SessionActivity {
    active: AtomicUsize,
    idle: Notify,
}

impl SessionActivity {
    fn start(self: &Arc<Self>) -> ActiveSession {
        self.active.fetch_add(1, Ordering::AcqRel);
        ActiveSession {
            activity: Arc::clone(self),
        }
    }

    fn notify_if_idle(&self) {
        if self.active.load(Ordering::Acquire) == 0 {
            self.idle.notify_one();
        }
    }
}

struct ActiveSession {
    activity: Arc<SessionActivity>,
}

impl Drop for ActiveSession {
    fn drop(&mut self) {
        let previous = self.activity.active.fetch_sub(1, Ordering::AcqRel);
        debug_assert!(previous > 0, "active SSH session count underflowed");
        if previous == 1 {
            self.activity.idle.notify_one();
        }
    }
}

struct IdleIndexRefresher {
    activity: Arc<SessionActivity>,
    shutdown: watch::Sender<bool>,
    task: tokio::task::JoinHandle<()>,
}

impl IdleIndexRefresher {
    fn start() -> Self {
        let activity = Arc::new(SessionActivity::default());
        let (shutdown, receiver) = watch::channel(false);
        let task = tokio::spawn(refresh_index_while_idle(Arc::clone(&activity), receiver));

        Self {
            activity,
            shutdown,
            task,
        }
    }

    fn activity(&self) -> Arc<SessionActivity> {
        Arc::clone(&self.activity)
    }

    fn refresh_if_idle(&self) {
        self.activity.notify_if_idle();
    }

    async fn shutdown(self) {
        let _ = self.shutdown.send(true);
        if let Err(error) = self.task.await {
            eprintln!("sshd: Index refresher task failed: {error}");
        }
    }
}

async fn refresh_index_while_idle(
    activity: Arc<SessionActivity>,
    mut shutdown: watch::Receiver<bool>,
) {
    loop {
        tokio::select! {
            biased;
            changed = shutdown.changed() => {
                if changed.is_err() || *shutdown.borrow() {
                    return;
                }
                continue;
            }
            () = activity.idle.notified() => {}
        }

        if activity.active.load(Ordering::Acquire) != 0 {
            continue;
        }

        match tokio::task::spawn_blocking(crate::ondemand::revalidate_index_if_stale).await {
            Ok(Ok(())) => {}
            Ok(Err(error)) => eprintln!("sshd: Index refresh failed: {error}"),
            Err(error) => eprintln!("sshd: Index refresh task failed: {error}"),
        }
    }
}

struct ConnectionLifecycle {
    peer: String,
    pending_user: Option<String>,
    user: Option<String>,
    active_connections: Arc<AtomicUsize>,
    connected_at: Instant,
}

impl ConnectionLifecycle {
    fn open(peer: Option<std::net::SocketAddr>, active_connections: Arc<AtomicUsize>) -> Self {
        let peer = peer.map_or_else(|| "<unknown>".to_owned(), |peer| peer.to_string());
        // This atomic is an observability counter and does not publish other state.
        let active = active_connections.fetch_add(1, Ordering::Relaxed) + 1;
        eprintln!("sshd: connection from {peer}; active_connections={active}");
        Self {
            peer,
            pending_user: None,
            user: None,
            active_connections,
            connected_at: Instant::now(),
        }
    }

    fn remember_user(&mut self, user: &str) {
        self.pending_user = Some(user.to_owned());
    }

    fn authenticated(&mut self) {
        if self.user.is_some() {
            return;
        }
        let Some(user) = self.pending_user.take() else {
            return;
        };
        eprintln!("sshd: authenticated user={user:?} from {}", self.peer);
        self.user = Some(user);
    }
}

fn write_disconnect_log(
    writer: &mut impl io::Write,
    peer: &str,
    user: Option<&str>,
    connected_seconds: u64,
    active_connections: usize,
) -> io::Result<()> {
    match user {
        Some(user) => writeln!(
            writer,
            "sshd: disconnected {peer} user={user:?}; connected={connected_seconds}s; active_connections={active_connections}"
        ),
        None => writeln!(
            writer,
            "sshd: disconnected {peer} unauthenticated; connected={connected_seconds}s; active_connections={active_connections}"
        ),
    }
}

fn write_session_error(writer: &mut impl io::Write, error: &russh::Error) -> io::Result<()> {
    if matches!(
        error,
        russh::Error::IO(source) if source.kind() == io::ErrorKind::UnexpectedEof
    ) {
        return Ok(());
    }
    writeln!(writer, "sshd: session error: {error}")
}

impl Drop for ConnectionLifecycle {
    fn drop(&mut self) {
        let previous = self.active_connections.fetch_sub(1, Ordering::Relaxed);
        debug_assert!(previous > 0, "active SSH connection count underflowed");
        let stderr = io::stderr();
        let _ = write_disconnect_log(
            &mut stderr.lock(),
            &self.peer,
            self.user.as_deref(),
            self.connected_at.elapsed().as_secs(),
            previous.saturating_sub(1),
        );
    }
}

struct ShellTasks {
    // Taking the set closes admission before shutdown signals active commands.
    tasks: std::sync::Mutex<Option<JoinSet<()>>>,
    stopping: watch::Sender<bool>,
}

impl ShellTasks {
    fn new() -> Self {
        Self {
            tasks: std::sync::Mutex::new(Some(JoinSet::new())),
            stopping: watch::channel(false).0,
        }
    }

    async fn shutdown(&self) {
        let tasks = self.tasks.lock().unwrap().take();
        self.stopping.send_replace(true);
        if let Some(mut tasks) = tasks {
            while let Some(result) = tasks.join_next().await {
                if let Err(error) = result {
                    eprintln!("sshd: shell supervisor failed: {error}");
                }
            }
        }
    }
}

struct SshServer {
    principals: Arc<[String]>,
    accept_env: Arc<[String]>,
    ca_fingerprints: Arc<Vec<ssh_key::Fingerprint>>,
    workdir: Arc<PathBuf>,
    home_dir: Arc<PathBuf>,

    store_dir: Arc<Option<PathBuf>>,
    store_mode: crate::registry::StoreMode,
    index_activity: Option<Arc<SessionActivity>>,
    shell_tasks: Arc<ShellTasks>,
    channels: Channels,
    tcp_forwards: HashMap<(String, u32), ForwardListener>,
    #[cfg(unix)]
    unix_forwards: HashMap<PathBuf, ForwardListener>,
    /// Forwarding tasks that must not outlive this connection's handler.
    forwarding: JoinSet<()>,
    executable: Arc<crate::executable::Executable>,
    active_connections: Arc<AtomicUsize>,
    welcome_sent: bool,
    connection: Option<ConnectionLifecycle>,
}

impl server::Server for SshServer {
    type Handler = Self;

    fn new_client(&mut self, peer: Option<std::net::SocketAddr>) -> Self {
        let active_connections = Arc::clone(&self.active_connections);
        let connection = Some(ConnectionLifecycle::open(
            peer,
            Arc::clone(&active_connections),
        ));
        Self {
            principals: self.principals.clone(),
            accept_env: self.accept_env.clone(),
            ca_fingerprints: self.ca_fingerprints.clone(),
            workdir: self.workdir.clone(),
            home_dir: self.home_dir.clone(),

            store_dir: self.store_dir.clone(),
            store_mode: self.store_mode,
            index_activity: self.index_activity.clone(),
            shell_tasks: self.shell_tasks.clone(),
            executable: self.executable.clone(),
            channels: Arc::default(),
            tcp_forwards: HashMap::new(),
            #[cfg(unix)]
            unix_forwards: HashMap::new(),
            forwarding: JoinSet::new(),
            active_connections,
            welcome_sent: false,
            connection,
        }
    }

    fn handle_session_error(&mut self, error: <Self::Handler as server::Handler>::Error) {
        let stderr = io::stderr();
        let _ = write_session_error(&mut stderr.lock(), &error);
    }
}

impl server::Handler for SshServer {
    type Error = russh::Error;

    async fn auth_publickey(
        &mut self,
        _: &str,
        _: server::VerifiedPublicKey<'_>,
    ) -> Result<Auth, Self::Error> {
        Ok(Auth::reject())
    }

    async fn auth_openssh_certificate(
        &mut self,
        user: &str,
        certificate: &Certificate,
    ) -> Result<Auth, Self::Error> {
        let trusted = self.principals.iter().any(|principal| principal == user)
            && certificate.cert_type() == CertType::User
            && certificate.critical_options().is_empty()
            && certificate
                .valid_principals()
                .iter()
                .any(|principal| principal == user)
            && certificate.validate(self.ca_fingerprints.iter()).is_ok();

        if trusted && let Some(connection) = &mut self.connection {
            connection.remember_user(user);
        }

        Ok(if trusted {
            Auth::Accept
        } else {
            Auth::reject()
        })
    }

    async fn auth_succeeded(&mut self, _: &mut Session) -> Result<(), Self::Error> {
        if let Some(connection) = &mut self.connection {
            connection.authenticated();
        }
        Ok(())
    }

    async fn channel_open_session(
        &mut self,
        channel: Channel<Msg>,
        reply: server::ChannelOpenHandle,
        _: &mut Session,
    ) -> Result<(), Self::Error> {
        self.channels
            .lock()
            .await
            .insert(channel.id(), ChannelState::session(channel));

        reply.accept().await;

        Ok(())
    }

    async fn agent_request(
        &mut self,
        channel: ChannelId,
        session: &mut Session,
    ) -> Result<bool, Self::Error> {
        #[cfg(unix)]
        {
            let mut channels = self.channels.lock().await;
            let Some(state) = channels.get_mut(&channel) else {
                return Ok(false);
            };
            if state.started || state.agent.is_some() {
                return Ok(false);
            }
            match agent::AgentForward::start(session.handle()) {
                Ok(agent) => {
                    state.agent = Some(agent);
                    Ok(true)
                }
                Err(error) => {
                    eprintln!("sshd: create forwarded agent socket: {error}");
                    Ok(false)
                }
            }
        }
        #[cfg(not(unix))]
        {
            let _ = (channel, session);
            Ok(false)
        }
    }

    async fn env_request(
        &mut self,
        channel: ChannelId,
        name: &str,
        value: &str,
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        let mut channels = self.channels.lock().await;
        let accepted = if let Some(state) = channels.get_mut(&channel) {
            let previous = state.environment.get(name);
            let bytes = state.environment_bytes - previous.map_or(0, |old| name.len() + old.len())
                + name.len()
                + value.len();
            if !state.started
                && environment::accepts(&self.accept_env, name, value)
                && (previous.is_some() || state.environment.len() < environment::MAX_VARIABLES)
                && bytes <= environment::MAX_ENVIRONMENT_BYTES
            {
                state.environment.insert(name.to_owned(), value.to_owned());
                state.environment_bytes = bytes;
                true
            } else {
                false
            }
        } else {
            false
        };
        drop(channels);
        if accepted {
            let _ = session.channel_success(channel);
        } else {
            let _ = session.channel_failure(channel);
        }
        Ok(())
    }

    async fn signal(
        &mut self,
        channel: ChannelId,
        signal: russh::Sig,
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        #[cfg(unix)]
        let accepted = {
            let channels = self.channels.lock().await;
            channels
                .get(&channel)
                .and_then(|state| state.signals.as_ref())
                .zip(signal_number(&signal))
                .is_some_and(|(sender, signal)| sender.try_send(signal).is_ok())
        };
        #[cfg(not(unix))]
        let accepted = {
            let _ = signal;
            false
        };
        if accepted {
            let _ = session.channel_success(channel);
        } else {
            let _ = session.channel_failure(channel);
        }
        Ok(())
    }

    async fn channel_open_direct_tcpip(
        &mut self,
        channel: Channel<Msg>,
        host_to_connect: &str,
        port_to_connect: u32,
        _: &str,
        _: u32,
        reply: server::ChannelOpenHandle,
        _: &mut Session,
    ) -> Result<(), Self::Error> {
        let Ok(port) = u16::try_from(port_to_connect) else {
            reply.reject(ChannelOpenFailure::ConnectFailed).await;
            return Ok(());
        };

        let host = host_to_connect.to_owned();
        self.spawn_forwarding(async move {
            accept_direct_forward(
                channel,
                reply,
                tokio::net::TcpStream::connect((host.as_str(), port)),
                "direct-tcpip",
            )
            .await;
        });

        Ok(())
    }

    async fn pty_request(
        &mut self,
        channel: ChannelId,
        term: &str,
        columns: u32,
        rows: u32,
        pixel_width: u32,
        pixel_height: u32,
        modes: &[(russh::Pty, u32)],
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        #[cfg(unix)]
        {
            let requested = match self.channels.lock().await.get_mut(&channel) {
                Some(state)
                    if !state.started
                        && state.pty.is_none()
                        && term.len() <= 256
                        && !term.contains('\0') =>
                {
                    state.pty = Some(PtyState::Requested(PtyRequest {
                        term: term.to_owned(),
                        modes: modes.to_vec(),
                        size: PtySize {
                            columns,
                            rows,
                            pixel_width,
                            pixel_height,
                        },
                    }));
                    true
                }
                _ => false,
            };
            if requested {
                let _ = session.channel_success(channel);
            } else {
                let _ = session.channel_failure(channel);
            }
        }
        #[cfg(not(unix))]
        {
            let _ = (term, columns, rows, pixel_width, pixel_height, modes);
            let _ = session.channel_failure(channel);
        }
        Ok(())
    }

    async fn window_change_request(
        &mut self,
        channel: ChannelId,
        columns: u32,
        rows: u32,
        pixel_width: u32,
        pixel_height: u32,
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        #[cfg(unix)]
        {
            let size = PtySize {
                columns,
                rows,
                pixel_width,
                pixel_height,
            };
            let mut channels = self.channels.lock().await;
            let result = match channels
                .get_mut(&channel)
                .and_then(|state| state.pty.as_mut())
            {
                Some(PtyState::Requested(request)) => {
                    request.size = size;
                    Ok(())
                }
                Some(PtyState::Active(pty)) => resize_pty(pty, size),
                None => Err(io::Error::new(
                    io::ErrorKind::NotFound,
                    "channel has no pseudo-terminal",
                )),
            };
            drop(channels);
            if result.is_ok() {
                let _ = session.channel_success(channel);
            } else {
                let _ = session.channel_failure(channel);
            }
        }
        #[cfg(not(unix))]
        {
            let _ = (channel, columns, rows, pixel_width, pixel_height);
            let _ = session.channel_failure(channel);
        }
        Ok(())
    }

    async fn subsystem_request(
        &mut self,
        channel: ChannelId,
        name: &str,
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        let mut channels = self.channels.lock().await;
        let ssh_channel = channels
            .get_mut(&channel)
            .filter(|state| name == "sftp" && !state.started)
            .and_then(|state| state.unclaimed.take());

        if let Some(ssh_channel) = ssh_channel {
            let filesystem = super::sftp::Filesystem::with_home(
                (*self.workdir).clone(),
                (*self.home_dir).clone(),
            );

            let channel_states = Arc::downgrade(&self.channels);
            let task = tokio::spawn(async move {
                let (input, writer) = ssh_channel
                    .into_windowed_parts()
                    .expect("sshd channel input");
                let closed = input.closed();
                let stream = tokio::io::join(input, writer.make_writer());
                let status = tokio::select! {
                    biased;
                    () = closed => return,
                    result = super::sftp::run(stream, filesystem) => match result {
                        Ok(()) => 0,
                        Err(error) => {
                            eprintln!("sshd: SFTP subsystem: {error}");
                            1
                        }
                    }
                };
                let _ = writer.exit_status(status).await;
                let _ = writer.eof().await;
                let _ = writer.close().await;
                if let Some(channels) = channel_states.upgrade() {
                    channels.lock().await.remove(&channel);
                }
            });
            if let Some(state) = channels.get_mut(&channel) {
                state.started = true;
                state.sftp = Some(task);
            }
            drop(channels);
            let _ = session.channel_success(channel);
        } else {
            drop(channels);
            let _ = session.channel_failure(channel);
        }

        Ok(())
    }

    async fn shell_request(
        &mut self,
        channel: ChannelId,
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        #[cfg(unix)]
        let show_welcome = !self.welcome_sent
            && matches!(
                self.channels
                    .lock()
                    .await
                    .get(&channel)
                    .and_then(|state| state.pty.as_ref()),
                Some(PtyState::Requested(_))
            );
        #[cfg(not(unix))]
        let show_welcome = false;
        let handle = session.handle();

        match self.spawn_shell(channel, None, handle, show_welcome).await {
            Ok(()) => {
                self.welcome_sent |= show_welcome;
                let _ = session.channel_success(channel);
            }
            Err(error) => {
                eprintln!("sshd: launch shell: {error}");
                let _ = session.channel_failure(channel);
            }
        }
        Ok(())
    }

    async fn exec_request(
        &mut self,
        channel: ChannelId,
        data: &[u8],
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        let command = match std::str::from_utf8(data) {
            Ok(command) => command,
            Err(_) => {
                let _ = session.channel_failure(channel);
                return Ok(());
            }
        };

        let handle = session.handle();

        match self
            .spawn_shell(channel, Some(command), handle, false)
            .await
        {
            Ok(()) => {
                let _ = session.channel_success(channel);
            }
            Err(error) => {
                eprintln!("sshd: launch command: {error}");
                let _ = session.channel_failure(channel);
            }
        }
        Ok(())
    }

    async fn channel_close(
        &mut self,
        channel: ChannelId,
        _: &mut Session,
    ) -> Result<(), Self::Error> {
        let state = self.channels.lock().await.remove(&channel);
        drop(state);
        Ok(())
    }

    async fn tcpip_forward(
        &mut self,
        address: &str,
        port: &mut u32,
        session: &mut Session,
    ) -> Result<bool, Self::Error> {
        match self
            .start_tcp_forward(address, *port, session.handle())
            .await
        {
            Ok(assigned_port) => {
                *port = assigned_port;
                Ok(true)
            }
            Err(error) => {
                eprintln!("sshd: cannot forward {address}:{port}: {error}");
                Ok(false)
            }
        }
    }

    async fn cancel_tcpip_forward(
        &mut self,
        address: &str,
        port: u32,
        _: &mut Session,
    ) -> Result<bool, Self::Error> {
        match self.tcp_forwards.remove(&(address.to_owned(), port)) {
            Some(listener) => Ok(listener.cancel().await),
            None => Ok(false),
        }
    }

    async fn channel_open_direct_streamlocal(
        &mut self,
        channel: Channel<Msg>,
        socket_path: &str,
        reply: server::ChannelOpenHandle,
        _: &mut Session,
    ) -> Result<(), Self::Error> {
        #[cfg(unix)]
        {
            let socket_path = socket_path.to_owned();
            self.spawn_forwarding(async move {
                accept_direct_forward(
                    channel,
                    reply,
                    tokio::net::UnixStream::connect(socket_path),
                    "direct-streamlocal",
                )
                .await;
            });
        }
        #[cfg(not(unix))]
        {
            let _ = (channel, socket_path);
            reply
                .reject(ChannelOpenFailure::AdministrativelyProhibited)
                .await;
        }
        Ok(())
    }

    async fn streamlocal_forward(
        &mut self,
        socket_path: &str,
        session: &mut Session,
    ) -> Result<bool, Self::Error> {
        #[cfg(unix)]
        {
            if let Err(error) =
                self.start_unix_forward(PathBuf::from(socket_path), session.handle())
            {
                eprintln!("sshd: cannot forward Unix socket {socket_path}: {error}");
                return Ok(false);
            }
            Ok(true)
        }
        #[cfg(not(unix))]
        {
            let _ = (socket_path, session);
            Ok(false)
        }
    }

    async fn cancel_streamlocal_forward(
        &mut self,
        socket_path: &str,
        _: &mut Session,
    ) -> Result<bool, Self::Error> {
        #[cfg(unix)]
        if let Some(listener) = self.unix_forwards.remove(Path::new(socket_path)) {
            return Ok(listener.cancel().await);
        }
        Ok(false)
    }
}

impl SshServer {
    async fn spawn_shell(
        &self,
        channel: ChannelId,
        command: Option<&str>,
        handle: server::Handle,
        show_welcome: bool,
    ) -> io::Result<()> {
        let mut process = self.executable.tokio_command()?;

        process
            .arg("--noprofile")
            .arg("--no-config")
            .current_dir(&*self.workdir)
            .env_remove("SSH_AUTH_SOCK")
            .env_remove("SSH_AGENT_PID")
            .kill_on_drop(true);

        let mut channels = self.channels.lock().await;
        let state = channels
            .get_mut(&channel)
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "session channel is closed"))?;
        if state.started {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "session already started",
            ));
        }
        for (name, value) in &state.environment {
            process.env(name, value);
        }
        let has_locale = ["LC_ALL", "LC_CTYPE", "LANG"].into_iter().any(|name| {
            match state.environment.get(name) {
                Some(value) => !value.is_empty(),
                None => std::env::var_os(name).is_some_and(|value| !value.is_empty()),
            }
        });
        if !has_locale {
            process.env("LANG", "C.UTF-8");
        }
        #[cfg(unix)]
        if let Some(agent) = &state.agent {
            process.env("SSH_AUTH_SOCK", agent.socket());
        }

        // Session identity and Store policy remain server-owned even when all
        // client environment names are accepted.
        // The daemon owns Index freshness; sessions use the verified cache
        // while retaining online Store delivery.
        process
            .env("HOME", &*self.home_dir)
            .env("AXE", "true")
            .env("AXE_WORK_DIR", &*self.workdir)
            .env("AXE_STORE_MODE", self.store_mode.as_str())
            .env(crate::registry::INDEX_CACHE_ONLY_ENV, "1");
        if let Some(store_dir) = self.store_dir.as_ref() {
            process.env("AXE_STORE_DIR", store_dir);
        }

        if let Some(command) = command {
            process.arg("-c").arg(command);
        }

        let mut tasks = self.shell_tasks.tasks.lock().unwrap();
        let tasks = tasks.as_mut().ok_or_else(|| {
            io::Error::new(io::ErrorKind::Interrupted, "SSH server is shutting down")
        })?;
        while let Some(result) = tasks.try_join_next() {
            if let Err(error) = result {
                eprintln!("sshd: shell supervisor failed: {error}");
            }
        }
        let mut stopping = self.shell_tasks.stopping.subscribe();

        #[cfg(unix)]
        let requested_pty = match state.pty.take() {
            Some(PtyState::Requested(request)) => Some(request),
            _ => None,
        };
        #[cfg(unix)]
        let mut child_exit = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::child())?;
        #[cfg(unix)]
        let mut spawned = match requested_pty {
            Some(request) => spawn_pty_shell(process, request)?,
            None => spawn_pipe_shell(process)?,
        };
        #[cfg(not(unix))]
        let mut spawned = spawn_pipe_shell(process)?;
        #[cfg(unix)]
        let child_pid = spawned
            .child
            .id()
            .ok_or_else(|| io::Error::other("missing SSH child PID"))?;
        let active_session = self
            .index_activity
            .as_ref()
            .map(|activity| activity.start());

        let (cancel, mut cancelled) = oneshot::channel();
        let (signals, mut pending_signals) = mpsc::channel(16);
        state.started = true;
        state.signals = Some(signals);
        let (mut input, writer) = state
            .unclaimed
            .take()
            .and_then(Channel::into_windowed_parts)
            .expect("unstarted sshd session");
        state.child = Some(cancel);
        #[cfg(unix)]
        {
            state.pty = spawned.pty.take().map(PtyState::Active);
        }
        drop(channels);

        let mut pumps = JoinSet::new();
        pumps.spawn(pump(
            spawned.stdout,
            writer.make_writer(),
            show_welcome.then_some(SHELL_WELCOME),
        ));
        if let Some(pipe) = spawned.stderr {
            pumps.spawn(pump(pipe, writer.make_writer_ext(Some(1)), None));
        }

        let channels = Arc::downgrade(&self.channels);
        tasks.spawn(async move {
            let _active_session = active_session;
            let mut child = spawned.child;
            let shutdown = async {
                let _ = stopping.wait_for(|stop| *stop).await;
            };
            tokio::pin!(shutdown);

            let status = {
                let wait = async {
                    #[cfg(unix)]
                    loop {
                        tokio::select! {
                            ready = wait_for_child_exit(child_pid, &mut child_exit) => {
                                if let Err(error) = ready {
                                    eprintln!("sshd: observe child exit: {error}");
                                }
                                // The unreaped leader reserves the process group ID.
                                let _ = signal_process_group(child_pid, libc::SIGKILL);
                                break;
                            }
                            Some(signal) = pending_signals.recv() => {
                                if let Err(error) = signal_process_group(child_pid, signal) {
                                    eprintln!("sshd: deliver SSH signal: {error}");
                                }
                            }
                        }
                    }
                    child.wait().await
                };
                let pump_stdin = async {
                    let mut destination = spawned.input;
                    let _ = tokio::io::copy(&mut input, &mut destination).await;
                };
                let run = async {
                    tokio::pin!(wait);
                    tokio::select! {
                        status = &mut wait => status,
                        () = pump_stdin => wait.await,
                    }
                };
                tokio::select! {
                    biased;
                    _ = &mut shutdown => None,
                    _ = &mut cancelled => None,
                    status = run => Some(status),
                }
            };
            let Some(status) = status else {
                #[cfg(unix)]
                let _ = signal_process_group(child_pid, libc::SIGKILL);
                if let Err(error) = child.start_kill() {
                    eprintln!("sshd: child termination failed: {error}");
                }
                if let Err(error) = child.wait().await {
                    eprintln!("sshd: child wait failed: {error}");
                }
                return;
            };

            let finish = async {
                while let Some(result) = pumps.join_next().await {
                    if let Err(error) = result {
                        eprintln!("sshd: shell output forwarding task failed: {error}");
                    }
                }
                send_shell_status(&handle, channel, status).await;
            };
            tokio::select! {
                _ = &mut shutdown => {}
                _ = &mut cancelled => {}
                _ = finish => {}
            }

            if let Some(channels) = channels.upgrade() {
                let state = channels.lock().await.remove(&channel);
                drop(state);
            }
        });
        Ok(())
    }

    /// Runs `task` for as long as this connection's handler lives.
    fn spawn_forwarding(&mut self, task: impl Future<Output = ()> + Send + 'static) {
        while self.forwarding.try_join_next().is_some() {}
        self.forwarding.spawn(task);
    }

    async fn start_tcp_forward(
        &mut self,
        address: &str,
        port: u32,
        handle: server::Handle,
    ) -> io::Result<u32> {
        let port = u16::try_from(port)
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "TCP port exceeds 65535"))?;

        let bind_address = match address {
            "" | "*" => "::",
            address => address,
        };

        let listener = tokio::net::TcpListener::bind((bind_address, port)).await?;
        let assigned_port = u32::from(listener.local_addr()?.port());

        let key = (address.to_owned(), assigned_port);
        if self.tcp_forwards.contains_key(&key) {
            return Err(io::Error::new(
                io::ErrorKind::AddrInUse,
                "TCP forward is already active",
            ));
        }

        let (control, lifetime) = ForwardListener::new();
        self.tcp_forwards.insert(key, control);

        self.spawn_forwarding(serve_tcp_forward(
            listener,
            address.to_owned(),
            assigned_port,
            handle,
            lifetime,
        ));
        Ok(assigned_port)
    }

    #[cfg(unix)]
    fn start_unix_forward(
        &mut self,
        socket_path: PathBuf,
        handle: server::Handle,
    ) -> io::Result<()> {
        if self.unix_forwards.contains_key(&socket_path) {
            return Err(io::Error::new(
                io::ErrorKind::AddrInUse,
                "Unix forward is already active",
            ));
        }

        let listener = tokio::net::UnixListener::bind(&socket_path)?;
        let cleanup = UnixSocketPath(Some(socket_path.clone()));
        let (control, lifetime) = ForwardListener::new();
        self.unix_forwards.insert(socket_path.clone(), control);

        self.spawn_forwarding(serve_unix_forward(
            listener,
            socket_path,
            handle,
            lifetime,
            cleanup,
        ));
        Ok(())
    }
}

async fn send_shell_status(
    handle: &server::Handle,
    channel: ChannelId,
    status: io::Result<std::process::ExitStatus>,
) {
    match status {
        Ok(status) => {
            #[cfg(unix)]
            {
                use std::os::unix::process::ExitStatusExt;
                if let Some(signal) = status.signal() {
                    let _ = handle
                        .exit_signal_request(
                            channel,
                            signal_name(signal),
                            status.core_dumped(),
                            String::new(),
                            String::new(),
                        )
                        .await;
                } else {
                    let _ = handle
                        .exit_status_request(channel, status.code().unwrap_or(255) as u32)
                        .await;
                }
            }
            #[cfg(not(unix))]
            let _ = handle
                .exit_status_request(channel, status.code().unwrap_or(255) as u32)
                .await;
        }
        Err(error) => {
            eprintln!("sshd: child wait failed: {error}");
            let _ = handle.exit_status_request(channel, 255).await;
        }
    }
    let _ = handle.eof(channel).await;
    let _ = handle.close(channel).await;
}

#[cfg(unix)]
fn signal_number(signal: &russh::Sig) -> Option<libc::c_int> {
    use russh::Sig;
    Some(match signal {
        Sig::ABRT => libc::SIGABRT,
        Sig::ALRM => libc::SIGALRM,
        Sig::FPE => libc::SIGFPE,
        Sig::HUP => libc::SIGHUP,
        Sig::ILL => libc::SIGILL,
        Sig::INT => libc::SIGINT,
        Sig::KILL => libc::SIGKILL,
        Sig::PIPE => libc::SIGPIPE,
        Sig::QUIT => libc::SIGQUIT,
        Sig::SEGV => libc::SIGSEGV,
        Sig::TERM => libc::SIGTERM,
        Sig::USR1 => libc::SIGUSR1,
        Sig::Custom(name) => match name.as_str() {
            "USR2" => libc::SIGUSR2,
            "STOP" => libc::SIGSTOP,
            "CONT" => libc::SIGCONT,
            "TSTP" => libc::SIGTSTP,
            "TTIN" => libc::SIGTTIN,
            "TTOU" => libc::SIGTTOU,
            "WINCH" => libc::SIGWINCH,
            _ => return None,
        },
    })
}

#[cfg(unix)]
fn signal_name(signal: libc::c_int) -> russh::Sig {
    let name = nix::sys::signal::Signal::try_from(signal).map_or("UNKNOWN", |signal| {
        signal.as_str().strip_prefix("SIG").unwrap_or("UNKNOWN")
    });
    russh::Sig::Custom(name.to_owned())
}

#[cfg(unix)]
fn signal_process_group(pid: u32, signal: libc::c_int) -> io::Result<()> {
    let pid = libc::pid_t::try_from(pid)
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "child PID exceeds pid_t"))?;
    // SAFETY: pid is the positive PID of an owned, unreaped group leader.
    if unsafe { libc::kill(-pid, signal) } == -1 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

#[cfg(unix)]
async fn wait_for_child_exit(pid: u32, exited: &mut tokio::signal::unix::Signal) -> io::Result<()> {
    loop {
        // Darwin's siginfo_t contains pointers and must not cross an await.
        let ready = {
            let mut info = std::mem::MaybeUninit::<libc::siginfo_t>::zeroed();
            // SAFETY: info has storage for siginfo_t; WNOHANG requires zeroed si_signo
            // to distinguish no event, and WNOWAIT leaves the owned child unreaped.
            let result = unsafe {
                libc::waitid(
                    libc::P_PID,
                    pid as libc::id_t,
                    info.as_mut_ptr(),
                    libc::WEXITED | libc::WNOWAIT | libc::WNOHANG,
                )
            };
            if result == -1 {
                let error = io::Error::last_os_error();
                if error.kind() == io::ErrorKind::Interrupted {
                    continue;
                }
                return Err(error);
            }
            // SAFETY: waitid succeeded and siginfo_t contains only C scalar/union
            // fields; untouched bytes were initialized to zero before the call.
            unsafe { info.assume_init() }.si_signo != 0
        };
        if ready {
            return Ok(());
        }
        if exited.recv().await.is_none() {
            return Err(io::Error::new(
                io::ErrorKind::BrokenPipe,
                "SIGCHLD observer closed",
            ));
        }
    }
}

fn spawn_pipe_shell(
    mut process: crate::executable::TokioExecutableCommand,
) -> io::Result<SpawnedShell> {
    process
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    #[cfg(unix)]
    // SAFETY: setpgid is async-signal-safe and affects only the newly forked child.
    unsafe {
        process.pre_exec(|| {
            if libc::setpgid(0, 0) == -1 {
                return Err(io::Error::last_os_error());
            }
            Ok(())
        });
    }

    let mut child = process.spawn()?;
    let input = child
        .stdin
        .take()
        .ok_or_else(|| io::Error::other("missing child stdin"))?;
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| io::Error::other("missing child stdout"))?;
    let stderr = child
        .stderr
        .take()
        .ok_or_else(|| io::Error::other("missing child stderr"))?;

    Ok(SpawnedShell {
        child,
        input: Box::new(input),
        stdout: Box::new(stdout),
        stderr: Some(Box::new(stderr)),
        #[cfg(unix)]
        pty: None,
    })
}

#[cfg(unix)]
fn spawn_pty_shell(
    mut process: crate::executable::TokioExecutableCommand,
    request: PtyRequest,
) -> io::Result<SpawnedShell> {
    use nix::pty::OpenptyResult;

    let size = pty_winsize(request.size);
    let OpenptyResult { master, slave } =
        nix::pty::openpty(Some(&size), None::<&nix::sys::termios::Termios>)
            .map_err(io::Error::from)?;
    terminal::apply_modes(&slave, &request.modes)?;
    let input = nix::unistd::dup(&master).map_err(io::Error::from)?;
    let control = nix::unistd::dup(&master).map_err(io::Error::from)?;
    let child_stdin = nix::unistd::dup(&slave).map_err(io::Error::from)?;
    let child_stdout = nix::unistd::dup(&slave).map_err(io::Error::from)?;

    process
        .env("TERM", request.term)
        .stdin(std::process::Stdio::from(child_stdin))
        .stdout(std::process::Stdio::from(child_stdout))
        .stderr(std::process::Stdio::from(slave));

    // SAFETY: only async-signal-safe libc calls run after fork. Standard input
    // already refers to the PTY slave; setsid creates a new session before
    // TIOCSCTTY makes that slave the controlling terminal.
    unsafe {
        process.pre_exec(|| {
            if libc::setsid() == -1 {
                return Err(io::Error::last_os_error());
            }
            if libc::ioctl(libc::STDIN_FILENO, libc::TIOCSCTTY as _, 0) == -1 {
                return Err(io::Error::last_os_error());
            }
            Ok(())
        });
    }

    let child = process.spawn()?;
    let input = tokio::fs::File::from_std(std::fs::File::from(input));
    let stdout = tokio::fs::File::from_std(std::fs::File::from(master));

    Ok(SpawnedShell {
        child,
        input: Box::new(input),
        stdout: Box::new(stdout),
        stderr: None,
        pty: Some(control),
    })
}

#[cfg(unix)]
fn resize_pty(pty: &OwnedFd, size: PtySize) -> io::Result<()> {
    use std::os::fd::AsRawFd as _;

    let size = pty_winsize(size);
    // SAFETY: pty owns a valid master descriptor and size points to a fully
    // initialized winsize for the duration of the ioctl.
    if unsafe { libc::ioctl(pty.as_raw_fd(), libc::TIOCSWINSZ as _, &size) } == -1 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

#[cfg(unix)]
fn pty_winsize(size: PtySize) -> nix::pty::Winsize {
    let bounded = |value: u32| value.min(u32::from(u16::MAX)) as u16;
    nix::pty::Winsize {
        ws_row: bounded(size.rows),
        ws_col: bounded(size.columns),
        ws_xpixel: bounded(size.pixel_width),
        ws_ypixel: bounded(size.pixel_height),
    }
}

async fn forward_stream(
    channel: Channel<Msg>,
    stream: impl AsyncRead + AsyncWrite + Unpin,
    kind: &'static str,
) {
    let (mut input, writer) = channel.into_windowed_parts().expect("sshd channel input");
    let (mut read, mut write) = tokio::io::split(stream);
    let mut output = writer.make_writer();
    let stop_reading = input.closed();
    let start_draining = input.closed();
    let to_ssh = async {
        tokio::select! {
            biased;
            () = stop_reading => Ok(()),
            result = tokio::io::copy(&mut read, &mut output) => {
                result?;
                output.shutdown().await
            }
        }
    };
    let to_socket = async {
        // OpenSSH can send DATA, EOF and CLOSE in one burst. Finish the same
        // copy so neither its buffer nor the channel's queued bytes are lost.
        let drain = async {
            tokio::io::copy(&mut input, &mut write).await?;
            write.shutdown().await
        };
        tokio::pin!(drain);
        tokio::select! {
            result = &mut drain => result,
            () = start_draining => tokio::time::timeout(Duration::from_secs(5), drain).await?,
        }
    };
    if let Err(error) = tokio::try_join!(to_ssh, to_socket) {
        eprintln!("sshd: {kind} stream failed: {error}");
    }
    let _ = writer.close().await;
}

async fn accept_direct_forward<S: AsyncRead + AsyncWrite + Unpin>(
    channel: Channel<Msg>,
    reply: server::ChannelOpenHandle,
    connect: impl Future<Output = io::Result<S>>,
    kind: &'static str,
) {
    let error = match tokio::time::timeout(Duration::from_secs(10), connect).await {
        Ok(Ok(stream)) => {
            reply.accept().await;
            forward_stream(channel, stream, kind).await;
            return;
        }
        Ok(Err(error)) => error,
        Err(error) => error.into(),
    };
    eprintln!("sshd: {kind} connect: {error}");
    reply.reject(ChannelOpenFailure::ConnectFailed).await;
}

async fn serve_tcp_forward(
    listener: tokio::net::TcpListener,
    connected_address: String,
    connected_port: u32,
    handle: server::Handle,
    mut lifetime: ListenerLifetime,
) {
    let mut connections = JoinSet::new();
    loop {
        tokio::select! {
            biased;
            _ = &mut lifetime.stop => break,
            Some(_) = connections.join_next(), if !connections.is_empty() => {}
            accepted = listener.accept() => match accepted {
                Ok((stream, originator)) => {
                    let handle = handle.clone();
                    let connected_address = connected_address.clone();
                    connections.spawn(async move {
                        match handle
                            .channel_open_forwarded_tcpip(
                                connected_address,
                                connected_port,
                                originator.ip().to_string(),
                                u32::from(originator.port()),
                            )
                            .await
                        {
                            Ok(channel) => {
                                forward_stream(channel, stream, "forwarded-tcpip").await;
                            }
                            Err(error) => eprintln!("sshd: open forwarded-tcpip channel: {error}"),
                        }
                    });
                }
                Err(error) => {
                    eprintln!("sshd: accept forwarded TCP connection: {error}");
                    tokio::select! {
                        _ = &mut lifetime.stop => break,
                        _ = tokio::time::sleep(Duration::from_millis(100)) => {}
                    }
                }
            }
        }
    }

    // Cancellation stops new connections; established ones keep running.
    drop(listener);
    let _ = lifetime.released.send(Ok(()));
    while connections.join_next().await.is_some() {}
}

#[cfg(unix)]
struct UnixSocketPath(Option<PathBuf>);

#[cfg(unix)]
impl UnixSocketPath {
    fn unlink(&mut self) -> io::Result<()> {
        if let Some(path) = self.0.take() {
            match std::fs::remove_file(path) {
                Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
                result => result,
            }
        } else {
            Ok(())
        }
    }
}

#[cfg(unix)]
impl Drop for UnixSocketPath {
    fn drop(&mut self) {
        let _ = self.unlink();
    }
}

#[cfg(unix)]
async fn serve_unix_forward(
    listener: tokio::net::UnixListener,
    socket_path: PathBuf,
    handle: server::Handle,
    mut lifetime: ListenerLifetime,
    mut cleanup: UnixSocketPath,
) {
    let mut connections = JoinSet::new();
    loop {
        tokio::select! {
            biased;
            _ = &mut lifetime.stop => break,
            Some(_) = connections.join_next(), if !connections.is_empty() => {}
            accepted = listener.accept() => match accepted {
                Ok((stream, _)) => {
                    let handle = handle.clone();
                    let socket_path = socket_path.clone();

                    connections.spawn(async move {
                        match handle.channel_open_forwarded_streamlocal(
                            socket_path.to_string_lossy().into_owned(),
                        ).await {
                            Ok(channel) => {
                                forward_stream(channel, stream, "forwarded-streamlocal").await;
                            }
                            Err(error) => {
                                eprintln!("sshd: open forwarded-streamlocal channel: {error}");
                            }
                        }
                    });
                }
                Err(error) => {
                    eprintln!("sshd: accept forwarded Unix connection: {error}");
                    tokio::select! {
                        _ = &mut lifetime.stop => break,
                        _ = tokio::time::sleep(Duration::from_millis(100)) => {}
                    }
                }
            }
        }
    }

    // Cancellation stops new connections; established ones keep running.
    drop(listener);
    let _ = lifetime.released.send(cleanup.unlink());
    while connections.join_next().await.is_some() {}
}

async fn pump(
    mut reader: impl AsyncRead + Unpin,
    mut writer: impl AsyncWrite + Unpin,
    prefix: Option<&'static [u8]>,
) {
    if let Some(data) = prefix
        && writer.write_all(data).await.is_err()
    {
        return;
    }
    let _ = tokio::io::copy(&mut reader, &mut writer).await;
}

fn load_host_key() -> io::Result<PrivateKey> {
    PrivateKey::from_openssh(crate::embedded::INPUTS.ssh_host_key).map_err(io::Error::other)
}

fn default_relay_target(mut address: std::net::SocketAddr) -> String {
    use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr};

    address = match address {
        SocketAddr::V4(addr) if addr.ip().is_unspecified() => {
            SocketAddr::from((Ipv4Addr::LOCALHOST, addr.port()))
        }
        SocketAddr::V6(addr) if addr.ip().is_unspecified() => {
            SocketAddr::from((Ipv6Addr::LOCALHOST, addr.port()))
        }
        address => address,
    };
    address.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::CommandFactory as _;
    use russh::keys::HashAlg;
    use tokio::io::AsyncReadExt as _;

    #[test]
    fn help_hides_embedded_relay_token() {
        let help = Options::command().render_long_help().to_string();
        let token = crate::embedded::INPUTS.relay.token;
        assert!(token.is_empty() || !help.contains(token));
    }

    #[test]
    fn relay_enable_and_disable_flags_conflict() {
        let Err(error) =
            Options::try_parse_from(["sshd", "--relay", "relay.example:6999", "--no-relay"])
        else {
            panic!("relay overrides must conflict");
        };
        assert_eq!(error.kind(), clap::error::ErrorKind::ArgumentConflict);
    }

    #[test]
    fn default_relay_target_preserves_concrete_listener_addresses() {
        for (listen, target) in [
            ("0.0.0.0:12345", "127.0.0.1:12345"),
            ("192.0.2.10:12345", "192.0.2.10:12345"),
            ("[::]:12345", "[::1]:12345"),
            ("[2001:db8::10]:12345", "[2001:db8::10]:12345"),
        ] {
            assert_eq!(default_relay_target(listen.parse().unwrap()), target);
        }
    }

    #[test]
    fn default_relay_id_uses_pidns_and_degrades_without_os_identity() {
        assert_eq!(
            format_relay_id(402_653_258_612, 1001, Some("alice"), Some("node")),
            "402653258612@alice@node"
        );
        assert_eq!(format_relay_id(-1, 1001, None, None), "-1@1001@unknown");
        assert_eq!(
            format_relay_id(-1, 1001, Some(""), Some("")),
            "-1@1001@unknown"
        );
    }

    #[test]
    fn disconnect_log_distinguishes_authenticated_and_anonymous_connections() {
        let mut output = Vec::new();
        write_disconnect_log(&mut output, "[::1]:60810", Some("axe-user"), 14, 0)
            .expect("write authenticated disconnect");
        write_disconnect_log(&mut output, "[::1]:60811", None, 1, 0)
            .expect("write anonymous disconnect");

        assert_eq!(
            String::from_utf8(output).expect("disconnect log is UTF-8"),
            concat!(
                "sshd: disconnected [::1]:60810 user=\"axe-user\"; ",
                "connected=14s; active_connections=0\n",
                "sshd: disconnected [::1]:60811 unauthenticated; ",
                "connected=1s; active_connections=0\n",
            )
        );
    }

    #[test]
    fn routine_early_eof_is_not_logged_as_session_error() {
        let mut output = Vec::new();
        let eof = russh::Error::IO(io::Error::new(io::ErrorKind::UnexpectedEof, "early eof"));
        write_session_error(&mut output, &eof).expect("ignore routine EOF");
        assert!(output.is_empty());

        write_session_error(&mut output, &russh::Error::NotAuthenticated)
            .expect("write actionable session error");
        assert_eq!(output, b"sshd: session error: Not yet authenticated\n");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn cpu_quota_rounds_up_to_bounded_runtime_workers() {
        assert_eq!(cpu_max_workers("20000 100000"), Some(1));
        assert_eq!(cpu_max_workers("200000 100000"), Some(2));
        assert_eq!(cpu_max_workers("200001 100000"), Some(3));
        assert_eq!(cpu_max_workers("max 100000"), None);
        assert_eq!(cpu_max_workers("0 100000"), None);
        assert_eq!(cpu_max_workers("20000 0"), None);
        assert_eq!(cpu_max_workers("invalid"), None);
    }

    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn preserved_executable_survives_unlink() {
        const CHILD_MARKER: &str = "AXE_TEST_INHERITED_EXECUTABLE";
        if std::env::var_os(CHILD_MARKER).is_some() {
            let inherited = crate::executable::current();
            let output = inherited
                .tokio_command()
                .expect("locate inherited executable")
                .arg("--list")
                .output()
                .await
                .expect("launch second generation");
            assert!(output.status.success());
            return;
        }

        let current = std::env::current_exe().expect("locate test binary");
        let copy = current
            .parent()
            .expect("locate test executable directory")
            .join(format!("axe-preserved-executable-{}", std::process::id()));
        let _ = std::fs::remove_file(&copy);
        crate::executable::test_link_or_copy(&current, &copy).expect("link test binary");
        let executable = std::fs::File::open(&copy)
            .unwrap_or_else(|error| panic!("open copied executable {}: {error}", copy.display()));
        std::fs::remove_file(&copy).expect("unlink copied executable");

        use std::os::fd::AsRawFd as _;

        let output =
            tokio::process::Command::new(format!("/proc/self/fd/{}", executable.as_raw_fd()))
                .args([
                    "--exact",
                    "applets::sshd::tests::preserved_executable_survives_unlink",
                    "--nocapture",
                ])
                .env(CHILD_MARKER, "1")
                .output()
                .await
                .expect("execute unlinked binary");
        assert!(
            output.status.success(),
            "stderr: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }

    #[tokio::test]
    async fn index_refresh_waits_for_last_active_session() {
        let activity = Arc::new(SessionActivity::default());
        let first = activity.start();
        let second = activity.start();

        drop(first);
        assert!(
            tokio::time::timeout(Duration::from_millis(20), activity.idle.notified())
                .await
                .is_err()
        );

        drop(second);
        tokio::time::timeout(Duration::from_secs(1), activity.idle.notified())
            .await
            .expect("last completed SSH session did not request an Index refresh");
    }

    #[test]
    fn empty_session_path_uses_system_fallback() {
        assert_eq!(
            fallback_session_path(None),
            Some(OsStr::new(DEFAULT_SSH_PATH))
        );
        assert_eq!(
            fallback_session_path(Some(OsStr::new(""))),
            Some(OsStr::new(DEFAULT_SSH_PATH))
        );
        assert_eq!(fallback_session_path(Some(OsStr::new("/custom/bin"))), None);
    }

    #[test]
    fn unavailable_executable_is_rejected_before_bind() {
        let executable = crate::executable::Executable::unavailable();

        assert_eq!(
            require_shell_executable(&executable),
            Err("sshd: cannot locate AXE executable for shell sessions")
        );

        let options = Options::try_parse_from(["sshd"]).expect("parse defaults");
        assert_eq!(start_server(options, Arc::new(executable), None), 1);
    }

    #[tokio::test]
    async fn filesystem_executable_runs_bundled_exec_session() {
        let directory =
            std::env::temp_dir().join(format!("axe-sshd-filesystem-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir(&directory).expect("create SSH filesystem test directory");
        let axe = std::env::current_exe()
            .expect("locate test executable")
            .parent()
            .and_then(Path::parent)
            .expect("locate target directory")
            .join("axe")
            .canonicalize()
            .expect("locate built AXE binary");

        let (client, _, server) = test_connection_with_store_mode(
            directory.clone(),
            None,
            Some(axe.clone()),
            crate::registry::StoreMode::Auto,
        )
        .await;
        let mut channel = client
            .channel_open_session()
            .await
            .expect("open SSH exec channel");
        channel
            .exec(
                true,
                b"printf 'home:%s\\n' \"$HOME\"; printf 'tilde:%s\\n' ~/legacy; printf 'b\\na\\na\\n' | sort | uniq; printf 'x\\n' | xargs -n1 printf '<%s>\\n'; printf 'store:%s\\n' \"$AXE_STORE_MODE\"",

            )
            .await
            .expect("request bundled pipeline");

        let mut stdout = Vec::new();
        let exit_status = tokio::time::timeout(Duration::from_secs(10), async {
            loop {
                match channel.wait().await {
                    Some(russh::ChannelMsg::Data { data }) => stdout.extend_from_slice(&data),
                    Some(russh::ChannelMsg::ExitStatus { exit_status }) => break exit_status,
                    Some(_) => {}
                    None => panic!("SSH exec channel closed without exit status"),
                }
            }
        })
        .await
        .expect("bundled SSH exec did not exit");

        assert_eq!(exit_status, 0);
        assert_eq!(
            stdout,
            format!(
                "home:{}\ntilde:{}/legacy\na\nb\n<x>\nstore:auto\n",
                directory
                    .join(SSH_HOME_DIRECTORY)
                    .canonicalize()
                    .expect("canonicalize expected SSH home")
                    .display(),
                directory
                    .join(SSH_HOME_DIRECTORY)
                    .canonicalize()
                    .expect("canonicalize expected SSH home")
                    .display()
            )
            .as_bytes()
        );
        close_test_connection(client, server).await;
        std::fs::remove_dir_all(directory).expect("remove SSH filesystem test directory");
    }

    #[tokio::test]
    async fn session_locale_defaults_to_utf8_and_preserves_client_values() {
        let directory =
            std::env::temp_dir().join(format!("axe-sshd-locale-{}", std::process::id()));
        std::fs::create_dir_all(&directory).expect("create locale fixture directory");
        let axe = std::env::current_exe()
            .expect("locate test executable")
            .parent()
            .and_then(Path::parent)
            .expect("locate target directory")
            .join("axe")
            .canonicalize()
            .expect("locate AXE binary");
        let (client, _, server) = test_connection_with_store_mode(
            directory.clone(),
            None,
            Some(axe),
            crate::registry::StoreMode::Off,
        )
        .await;

        for (values, expected_lang) in [
            (["", "", ""], "C.UTF-8"),
            (["C", "", ""], "C"),
            (["", "C", ""], ""),
            (["", "", "C"], ""),
            (["ru_RU.UTF-8", "", ""], "ru_RU.UTF-8"),
            (["C.UTF-8", "", "C"], "C.UTF-8"),
        ] {
            let mut channel = client
                .channel_open_session()
                .await
                .expect("open locale session");
            for (name, value) in ["LANG", "LC_CTYPE", "LC_ALL"].into_iter().zip(values) {
                channel
                    .set_env(false, name, value)
                    .await
                    .expect("send client locale");
            }
            channel
                .exec(
                    true,
                    b"printf '<%s><%s><%s>' \"$LANG\" \"$LC_CTYPE\" \"$LC_ALL\"".as_slice(),
                )
                .await
                .expect("print session locale");
            let mut output = Vec::new();
            tokio::time::timeout(Duration::from_secs(10), async {
                loop {
                    match channel.wait().await {
                        Some(russh::ChannelMsg::Data { data }) => output.extend_from_slice(&data),
                        Some(russh::ChannelMsg::ExitStatus { exit_status }) => {
                            assert_eq!(exit_status, 0);
                            break;
                        }
                        Some(_) => {}
                        None => panic!("locale session closed without exit status"),
                    }
                }
            })
            .await
            .expect("locale session timeout");
            assert_eq!(
                output,
                format!("<{expected_lang}><{}><{}>", values[1], values[2]).as_bytes(),
                "client locale: {values:?}"
            );
        }
        close_test_connection(client, server).await;
        std::fs::remove_dir_all(directory).expect("remove locale fixture directory");
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn session_environment_and_signals_survive_stalled_stdin() {
        async fn environment_reply(
            channel: &mut Channel<russh::client::Msg>,
            name: &str,
            value: &str,
            accepted: bool,
        ) {
            channel
                .set_env(true, name, value)
                .await
                .expect("send environment request");
            let reply = tokio::time::timeout(Duration::from_secs(5), channel.wait())
                .await
                .expect("environment reply timeout");
            assert!(
                matches!(
                    (reply.as_ref(), accepted),
                    (Some(russh::ChannelMsg::Success), true)
                        | (Some(russh::ChannelMsg::Failure), false)
                ),
                "unexpected reply for {name}: {reply:?}"
            );
        }
        let directory =
            std::env::temp_dir().join(format!("axe-sshd-env-signal-{}", std::process::id()));
        std::fs::create_dir_all(&directory).expect("create session fixture directory");
        let axe = std::env::current_exe()
            .expect("locate test executable")
            .parent()
            .and_then(Path::parent)
            .expect("locate target directory")
            .join("axe")
            .canonicalize()
            .expect("locate AXE binary");
        let (client, _, server) = test_connection_with_store_mode(
            directory.clone(),
            None,
            Some(axe),
            crate::registry::StoreMode::Off,
        )
        .await;
        let mut channel = client
            .channel_open_session()
            .await
            .expect("open session channel");
        environment_reply(&mut channel, "LC_AXE_SESSION_TEST", "first", true).await;
        for name in ["PATH", "SSH_AUTH_SOCK", "LD_PRELOAD", "AXE_STORE_MODE"] {
            environment_reply(&mut channel, name, "denied", false).await;
        }
        channel
            .exec(
                true,
                b"printf '%s\\n' \"$LC_AXE_SESSION_TEST\"; sleep 30".as_slice(),
            )
            .await
            .expect("start blocking command");
        let mut output = Vec::new();
        let mut success = false;
        tokio::time::timeout(Duration::from_secs(5), async {
            while !success || !output.ends_with(b"first\n") {
                match channel.wait().await {
                    Some(russh::ChannelMsg::Success) => success = true,
                    Some(russh::ChannelMsg::Data { data }) => output.extend_from_slice(&data),
                    Some(_) => {}
                    None => panic!("session ended before environment was printed"),
                }
            }
        })
        .await
        .expect("command readiness timeout");
        assert_eq!(output, b"first\n");
        environment_reply(&mut channel, "LC_AXE_SESSION_TEST", "late", false).await;
        channel
            .data_bytes(bytes::Bytes::from(vec![b'x'; 128 * 1024]))
            .await
            .expect("queue input for the command that is not reading stdin");

        let mut other = tokio::time::timeout(Duration::from_secs(5), client.channel_open_session())
            .await
            .expect("stalled stdin blocked another session channel")
            .expect("open isolated session");
        other
            .exec(
                true,
                b"printf '%s' \"${LC_AXE_SESSION_TEST-unset}\"".as_slice(),
            )
            .await
            .expect("start isolated command");
        let mut output = Vec::new();
        tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                match other.wait().await {
                    Some(russh::ChannelMsg::Data { data }) => output.extend_from_slice(&data),
                    Some(russh::ChannelMsg::ExitStatus { exit_status }) => {
                        assert_eq!(exit_status, 0);
                        break;
                    }
                    Some(_) => {}
                    None => panic!("isolated session closed without exit status"),
                }
            }
        })
        .await
        .expect("isolated session timeout");
        assert_eq!(output, b"unset");
        channel
            .signal(russh::Sig::TERM)
            .await
            .expect("send SSH signal");
        tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                match channel.wait().await {
                    Some(russh::ChannelMsg::ExitSignal { signal_name, .. }) => {
                        assert!(
                            matches!(&signal_name, russh::Sig::TERM)
                                || matches!(&signal_name, russh::Sig::Custom(name) if name == "TERM")
                        );
                        break;
                    }
                    Some(russh::ChannelMsg::ExitStatus { exit_status }) => {
                        panic!("signal reported as exit status {exit_status}");
                    }
                    Some(_) => {}
                    None => panic!("session closed without exit-signal"),
                }
            }
        })
        .await
        .expect("SSH signal did not terminate command with stalled stdin");
        close_test_connection(client, server).await;
        std::fs::remove_dir_all(directory).expect("remove session fixture");
    }

    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn blocked_stdin_applies_wire_backpressure_without_dropping_bulk_upload() {
        use bytes::Bytes;
        use std::io::Write as _;

        let directory =
            std::env::temp_dir().join(format!("axe-sshd-stdin-credit-{}", std::process::id()));
        std::fs::create_dir(&directory).expect("create SSH upload fixture directory");
        let gate = directory.join("gate");
        nix::unistd::mkfifo(&gate, nix::sys::stat::Mode::S_IRWXU).expect("create upload gate");
        let mut gate = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(gate)
            .expect("open upload gate");
        let axe = std::env::current_exe()
            .expect("locate test executable")
            .parent()
            .expect("locate test binary directory")
            .with_file_name("axe");
        let (client, _, server) = test_connection_with_store_mode(
            directory.clone(),
            None,
            Some(axe),
            crate::registry::StoreMode::Off,
        )
        .await;

        let data = Bytes::from((0..6 * 1024 * 1024).map(|i| i as u8).collect::<Vec<_>>());
        tokio::time::timeout(Duration::from_secs(5), async {
            let channel = client
                .channel_open_session()
                .await
                .expect("open upload channel");
            channel
                .exec(true, "read -r ready < gate; cat > artifact")
                .await
                .expect("start gated stdin reader");
            let (mut reader, writer) = channel.split();

            let window = server::Config::default().window_size as usize;
            for i in 0..512 {
                writer
                    .data_bytes(data.slice(i..i + 1))
                    .await
                    .expect("send short packet");
            }
            writer
                .data_bytes(data.slice(512..window))
                .await
                .expect("fill receive window");
            assert_eq!(
                writer.writable_packet_size().await,
                0,
                "peer must wait for reads"
            );

            let mut sibling = client
                .channel_open_session()
                .await
                .expect("open sibling channel");
            sibling
                .exec(true, "exit 17")
                .await
                .expect("start sibling command");
            loop {
                match sibling.wait().await {
                    Some(russh::ChannelMsg::ExitStatus { exit_status }) => {
                        assert_eq!(exit_status, 17);
                        break;
                    }
                    Some(_) => {}
                    None => panic!("missing sibling exit status"),
                }
            }

            gate.write_all(b"start\n").expect("release stdin reader");
            writer
                .data_bytes(data.slice(window..))
                .await
                .expect("send rest of the upload");
            writer.eof().await.expect("half-close upload input");
            loop {
                match reader.wait().await {
                    Some(russh::ChannelMsg::ExitStatus { exit_status }) => {
                        assert_eq!(exit_status, 0);
                        break;
                    }
                    Some(_) => {}
                    None => panic!("missing upload exit status"),
                }
            }
        })
        .await
        .expect("SSH upload and its sibling make independent progress");
        assert_eq!(std::fs::read(directory.join("artifact")).unwrap(), data);

        close_test_connection(client, server).await;
        std::fs::remove_dir_all(directory).expect("remove SSH upload fixture directory");
    }

    enum ForwardedChannel {
        Tcp(Channel<russh::client::Msg>, String, u32),
        #[cfg(unix)]
        Unix(Channel<russh::client::Msg>),
    }

    struct TestClient {
        forwarded: tokio::sync::mpsc::UnboundedSender<ForwardedChannel>,
    }

    impl russh::client::Handler for TestClient {
        type Error = russh::Error;

        async fn check_server_key(
            &mut self,
            _: &russh::keys::PublicKeyOrCertificate,
        ) -> Result<bool, Self::Error> {
            Ok(true)
        }

        async fn server_channel_open_forwarded_tcpip(
            &mut self,
            channel: Channel<russh::client::Msg>,
            address: &str,
            port: u32,
            _: &str,
            _: u32,
            reply: russh::client::ChannelOpenHandle,
            _: &mut russh::client::Session,
        ) -> Result<(), Self::Error> {
            reply.accept().await;
            let _ = self
                .forwarded
                .send(ForwardedChannel::Tcp(channel, address.to_owned(), port));
            Ok(())
        }

        #[cfg(unix)]
        async fn server_channel_open_forwarded_streamlocal(
            &mut self,
            channel: Channel<russh::client::Msg>,
            _: &str,
            reply: russh::client::ChannelOpenHandle,
            _: &mut russh::client::Session,
        ) -> Result<(), Self::Error> {
            reply.accept().await;
            let _ = self.forwarded.send(ForwardedChannel::Unix(channel));
            Ok(())
        }
    }

    async fn test_connection(
        workdir: PathBuf,
        store_dir: Option<PathBuf>,
        executable: Option<PathBuf>,
    ) -> (
        russh::client::Handle<TestClient>,
        tokio::sync::mpsc::UnboundedReceiver<ForwardedChannel>,
        tokio::task::JoinHandle<()>,
    ) {
        test_connection_with_store_mode(
            workdir,
            store_dir,
            executable,
            crate::registry::StoreMode::Auto,
        )
        .await
    }

    async fn test_connection_with_store_mode(
        workdir: PathBuf,
        store_dir: Option<PathBuf>,
        executable: Option<PathBuf>,
        store_mode: crate::registry::StoreMode,
    ) -> (
        russh::client::Handle<TestClient>,
        tokio::sync::mpsc::UnboundedReceiver<ForwardedChannel>,
        tokio::task::JoinHandle<()>,
    ) {
        let (client, forwarded, server, _) = test_connection_as(
            workdir,
            store_dir,
            executable,
            store_mode,
            "axe-user",
            Arc::from([String::from("axe-user")]),
            None,
        )
        .await;
        (client, forwarded, server)
    }

    async fn test_connection_as(
        workdir: PathBuf,
        store_dir: Option<PathBuf>,
        executable: Option<PathBuf>,
        store_mode: crate::registry::StoreMode,
        principal: &str,
        principals: Arc<[String]>,
        keys: Option<(PrivateKey, PrivateKey)>,
    ) -> (
        russh::client::Handle<TestClient>,
        tokio::sync::mpsc::UnboundedReceiver<ForwardedChannel>,
        tokio::task::JoinHandle<()>,
        Arc<ShellTasks>,
    ) {
        use std::time::{SystemTime, UNIX_EPOCH};

        let (ca_key, user_key) = keys.unwrap_or_else(|| {
            let key = PrivateKey::from_openssh(crate::embedded::INPUTS.ssh_host_key)
                .expect("parse test SSH key");
            (key.clone(), key)
        });
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("system clock is after epoch")
            .as_secs();

        let mut builder = ssh_key::certificate::Builder::new(
            vec![7; 32],
            user_key.public_key(),
            now.saturating_sub(60),
            now + 3600,
        )
        .expect("create test certificate");
        builder
            .cert_type(CertType::User)
            .expect("set certificate type");
        builder
            .valid_principal(principal)
            .expect("set certificate principal");
        let certificate = builder.sign(&ca_key).expect("sign test certificate");

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind test SSH server");
        let address = listener.local_addr().expect("read SSH server address");

        let config = Arc::new(server::Config {
            channel_input_flow_control: true,
            auth_rejection_time: Duration::ZERO,
            auth_rejection_time_initial: Some(Duration::ZERO),
            keys: vec![
                PrivateKey::from_openssh(crate::embedded::INPUTS.ssh_host_key)
                    .expect("parse test host key"),
            ],
            ..Default::default()
        });

        let home_dir = if workdir == Path::new(".") {
            workdir.clone()
        } else {
            prepare_session_home(&workdir).expect("prepare SSH test home directory")
        };

        let shell_tasks = Arc::new(ShellTasks::new());
        let handler = SshServer {
            ca_fingerprints: Arc::new(vec![ca_key.public_key().fingerprint(HashAlg::Sha256)]),
            principals,
            accept_env: Arc::from([String::from("LANG"), String::from("LC_*")]),
            workdir: Arc::new(workdir),
            home_dir: Arc::new(home_dir),
            store_dir: Arc::new(store_dir),
            store_mode,
            index_activity: None,
            shell_tasks: shell_tasks.clone(),
            channels: Arc::default(),
            tcp_forwards: HashMap::new(),
            #[cfg(unix)]
            unix_forwards: HashMap::new(),
            forwarding: JoinSet::new(),
            executable: match executable {
                Some(path) => Arc::new(
                    crate::executable::Executable::from_filesystem_path(&path)
                        .expect("open fixture executable"),
                ),
                None => crate::executable::current(),
            },
            active_connections: Arc::new(AtomicUsize::new(0)),
            welcome_sent: false,
            connection: None,
        };

        let server = tokio::spawn(async move {
            let (stream, _) = listener.accept().await.expect("accept SSH client");
            let session = server::run_stream(config, stream, handler)
                .await
                .expect("start SSH session");
            let _ = session.await;
        });

        let (forwarded, receiver) = tokio::sync::mpsc::unbounded_channel();
        let mut client = russh::client::connect(
            Arc::new(russh::client::Config::default()),
            address,
            TestClient { forwarded },
        )
        .await
        .expect("connect SSH client");
        let user_key = Arc::new(user_key);
        let plain = client
            .authenticate_publickey(
                principal,
                russh::keys::PrivateKeyWithHashAlg::new(Arc::clone(&user_key), None),
            )
            .await
            .expect("try plain SSH public key");
        assert!(!plain.success(), "plain SSH public key authenticated");

        let auth = client
            .authenticate_openssh_cert(
                principal,
                russh::keys::PrivateKeyWithHashAlg::new(user_key, None),
                certificate,
            )
            .await
            .expect("authenticate SSH certificate");
        assert!(auth.success());

        (client, receiver, server, shell_tasks)
    }

    #[tokio::test]
    async fn cli_principals_replace_embedded_defaults() {
        const PRINCIPAL: &str = "axe-runtime-principal-test";

        assert!(!crate::embedded::INPUTS.ssh_principals.contains(&PRINCIPAL));
        let options =
            Options::try_parse_from(["sshd", "--principals", PRINCIPAL]).expect("parse CLI");
        let principals = Arc::from(options.principals.expect("CLI principals"));
        let (client, _, server, _) = test_connection_as(
            PathBuf::from("."),
            None,
            None,
            crate::registry::StoreMode::Auto,
            PRINCIPAL,
            principals,
            None,
        )
        .await;

        close_test_connection(client, server).await;
    }

    #[tokio::test]
    async fn ecdsa_user_certificates_authenticate() {
        let mut rng = russh::keys::key::safe_rng();
        for curve in [
            ssh_key::EcdsaCurve::NistP256,
            ssh_key::EcdsaCurve::NistP384,
            ssh_key::EcdsaCurve::NistP521,
        ] {
            let algorithm = ssh_key::Algorithm::Ecdsa { curve };
            let ca_key =
                PrivateKey::random(&mut rng, algorithm.clone()).expect("generate ECDSA CA");
            let user_key =
                PrivateKey::random(&mut rng, algorithm).expect("generate ECDSA user key");
            let (client, _, server, _) = test_connection_as(
                PathBuf::from("."),
                None,
                None,
                crate::registry::StoreMode::Off,
                "axe-user",
                Arc::from([String::from("axe-user")]),
                Some((ca_key, user_key)),
            )
            .await;

            close_test_connection(client, server).await;
        }
    }

    async fn close_test_connection(
        client: russh::client::Handle<TestClient>,
        server: tokio::task::JoinHandle<()>,
    ) {
        let _ = client
            .disconnect(russh::Disconnect::ByApplication, "test complete", "en")
            .await;
        tokio::time::timeout(Duration::from_secs(5), server)
            .await
            .expect("SSH server did not stop")
            .expect("SSH server task failed");
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn pty_shell_welcomes_once_per_connection() {
        async fn run_shell(client: &russh::client::Handle<TestClient>) -> Vec<u8> {
            let mut channel = client
                .channel_open_session()
                .await
                .expect("open PTY session channel");
            channel
                .request_pty(true, "xterm-axe", 91, 37, 0, 0, &[])
                .await
                .expect("request PTY");
            channel
                .request_shell(true)
                .await
                .expect("request interactive shell");
            channel
                .window_change(121, 44, 0, 0)
                .await
                .expect("resize PTY");
            channel.data(&b"x\n"[..]).await.expect("write PTY input");

            let mut stdout = Vec::new();
            let exit_status = tokio::time::timeout(Duration::from_secs(5), async {
                loop {
                    match channel.wait().await {
                        Some(russh::ChannelMsg::Data { data }) => stdout.extend_from_slice(&data),
                        Some(russh::ChannelMsg::ExitStatus { exit_status }) => break exit_status,
                        Some(_) => {}
                        None => panic!("PTY channel closed without exit status"),
                    }
                }
            })
            .await
            .expect("PTY shell did not exit");
            assert_eq!(exit_status, 0);
            stdout
        }

        let directory = std::env::temp_dir().join(format!("axe-sshd-pty-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir(&directory).expect("create PTY test directory");
        let source = directory.join("pty-fixture.c");
        let executable = directory.join("pty-fixture");
        std::fs::write(
            &source,
            b"#include <stdio.h>\n#include <stdlib.h>\n#include <sys/ioctl.h>\n#include <unistd.h>\nint main(void) {\n if (!isatty(0) || !isatty(1)) return 2;\n if (getchar() == EOF) return 3;\n struct winsize size;\n if (ioctl(0, TIOCGWINSZ, &size) < 0) return 4;\n const char *term = getenv(\"TERM\");\n printf(\"PTY %u %u %s\\n\", size.ws_col, size.ws_row, term ? term : \"\");\n return 0;\n}\n",
        )
        .expect("write PTY fixture source");
        let compiled = std::process::Command::new("cc")
            .arg("-Os")
            .arg(&source)
            .arg("-o")
            .arg(&executable)
            .status()
            .expect("compile PTY fixture");
        assert!(compiled.success(), "compile PTY fixture");

        let (client, _, server) = test_connection(directory.clone(), None, Some(executable)).await;
        let first = run_shell(&client).await;
        let second = run_shell(&client).await;

        let mut expected_first = SHELL_WELCOME.to_vec();
        expected_first.extend_from_slice(b"x\r\nPTY 121 44 xterm-axe\r\n");
        assert_eq!(first, expected_first);
        assert_eq!(second, b"x\r\nPTY 121 44 xterm-axe\r\n");

        close_test_connection(client, server).await;
        std::fs::remove_dir_all(directory).expect("remove PTY test directory");
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn pty_shell_keeps_accepting_input_past_channel_buffer() {
        let directory = std::env::temp_dir().join(format!("axe-sshd-input-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir(&directory).expect("create PTY input test directory");
        let source = directory.join("input-fixture.c");
        let executable = directory.join("input-fixture");
        std::fs::write(
            &source,
            b"#include <stdio.h>\n#include <termios.h>\n#include <unistd.h>\nint main(void) {\n struct termios mode;\n if (tcgetattr(0, &mode) < 0) return 2;\n cfmakeraw(&mode);\n if (tcsetattr(0, TCSANOW, &mode) < 0) return 3;\n for (int i = 0; i < 128; i++) {\n  char ch;\n  if (read(0, &ch, 1) != 1 || ch != 'x') return 4;\n }\n puts(\"INPUT_OK\");\n return 0;\n}\n",
        )
        .expect("write PTY input fixture source");
        let compiled = std::process::Command::new("cc")
            .arg("-Os")
            .arg(&source)
            .arg("-o")
            .arg(&executable)
            .status()
            .expect("compile PTY input fixture");
        assert!(compiled.success(), "compile PTY input fixture");

        let (client, _, server) = test_connection(directory.clone(), None, Some(executable)).await;
        let mut channel = client
            .channel_open_session()
            .await
            .expect("open PTY session channel");
        channel
            .request_pty(true, "xterm", 80, 24, 0, 0, &[])
            .await
            .expect("request PTY");
        channel.request_shell(true).await.expect("start PTY shell");

        let output = tokio::time::timeout(Duration::from_secs(5), async {
            for _ in 0..128 {
                channel.data(&b"x"[..]).await.expect("send one keystroke");
            }

            let mut output = Vec::new();
            loop {
                match channel.wait().await {
                    Some(russh::ChannelMsg::Data { data }) => output.extend_from_slice(&data),
                    Some(russh::ChannelMsg::ExitStatus { exit_status }) => {
                        assert_eq!(exit_status, 0);
                        return output;
                    }
                    Some(_) => {}
                    None => panic!("PTY session closed without exit status"),
                }
            }
        })
        .await
        .expect("PTY shell stopped consuming keystrokes");
        assert!(output.ends_with(b"INPUT_OK\n"), "PTY output: {output:?}");

        close_test_connection(client, server).await;
        std::fs::remove_dir_all(directory).expect("remove PTY input test directory");
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn closing_session_channel_kills_and_reaps_child() {
        let directory = std::env::temp_dir().join(format!("axe-sshd-close-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir(&directory).expect("create channel close test directory");
        let source = directory.join("close-fixture.c");
        let executable = directory.join("close-fixture");
        std::fs::write(
            &source,
            b"#include <stdio.h>\n#include <unistd.h>\nint main(void) {\n printf(\"%d\\n\", (int)getpid());\n fflush(stdout);\n for (;;) pause();\n}\n",
        )
        .expect("write channel close fixture source");
        let compiled = std::process::Command::new("cc")
            .arg("-Os")
            .arg(&source)
            .arg("-o")
            .arg(&executable)
            .status()
            .expect("compile channel close fixture");
        assert!(compiled.success(), "compile channel close fixture");

        let (client, _, server) = test_connection(directory.clone(), None, Some(executable)).await;
        let mut channel = client
            .channel_open_session()
            .await
            .expect("open session channel");
        channel
            .exec(true, &b"ignored"[..])
            .await
            .expect("start session child");

        let mut stdout = Vec::new();
        let pid = tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                match channel.wait().await {
                    Some(russh::ChannelMsg::Data { data }) => {
                        stdout.extend_from_slice(&data);
                        if let Some(line) = stdout.strip_suffix(b"\n") {
                            break std::str::from_utf8(line)
                                .expect("fixture PID is UTF-8")
                                .parse::<libc::pid_t>()
                                .expect("parse fixture PID");
                        }
                    }
                    Some(_) => {}
                    None => panic!("session channel closed before the child started"),
                }
            }
        })
        .await
        .expect("session child did not report its PID");

        channel.close().await.expect("close session channel");

        // A zombie still answers signal 0, so ESRCH proves kill and reap.
        let error = tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                // SAFETY: signal 0 only checks whether the fixture PID still exists.
                if unsafe { libc::kill(pid, 0) } == -1 {
                    break io::Error::last_os_error();
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await
        .expect("closed session channel left its child running or unreaped");
        assert_eq!(error.raw_os_error(), Some(libc::ESRCH));

        close_test_connection(client, server).await;
        std::fs::remove_dir_all(directory).expect("remove channel close test directory");
    }

    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn shutdown_kills_the_active_command_group_and_reaps_its_leader() {
        let directory = std::env::temp_dir().join(format!("axe-sshd-stop-{}", std::process::id()));
        std::fs::create_dir(&directory).expect("create shutdown fixture directory");
        let source = directory.join("fixture.c");
        let executable = directory.join("fixture");
        std::fs::write(
            &source,
            b"#include <stdio.h>\n#include <unistd.h>\nint main(void) {\n\
              pid_t child = fork();\n if (child < 0) return 2;\n\
              if (child > 0) { printf(\"%d %d\\n\", (int)getpid(), (int)child); fflush(stdout); }\n\
              for (;;) pause();\n}\n",
        )
        .expect("write shutdown fixture");
        assert!(
            std::process::Command::new("cc")
                .arg(&source)
                .arg("-o")
                .arg(&executable)
                .status()
                .expect("compile shutdown fixture")
                .success()
        );

        let (client, _, server, tasks) = test_connection_as(
            directory.clone(),
            None,
            Some(executable),
            crate::registry::StoreMode::Off,
            "axe-user",
            Arc::from([String::from("axe-user")]),
            None,
        )
        .await;
        let mut channel = client.channel_open_session().await.expect("open session");
        channel.exec(true, "fixture").await.expect("start command");
        let pids = tokio::time::timeout(Duration::from_secs(5), async {
            let mut stdout = Vec::new();
            while let Some(message) = channel.wait().await {
                if let russh::ChannelMsg::Data { data } = message {
                    stdout.extend_from_slice(&data);
                    if stdout.ends_with(b"\n") {
                        return String::from_utf8(stdout).expect("read fixture PIDs");
                    }
                }
            }
            panic!("command did not report its process group");
        })
        .await
        .expect("wait for command process group");
        let (leader, descendant) = pids.trim().split_once(' ').expect("split fixture PIDs");
        let leader = PathBuf::from(format!("/proc/{leader}"));
        let descendant = PathBuf::from(format!("/proc/{descendant}/stat"));
        assert!(leader.exists() && descendant.exists());

        tokio::time::timeout(Duration::from_secs(5), tasks.shutdown())
            .await
            .expect("shutdown waits for the active shell supervisor");
        assert!(!leader.exists(), "shell leader was not reaped");
        tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                match std::fs::read_to_string(&descendant) {
                    Err(error) if error.kind() == io::ErrorKind::NotFound => break,
                    Ok(stat) if stat.rsplit_once(") ").unwrap().1.starts_with('Z') => break,
                    Ok(_) => tokio::time::sleep(Duration::from_millis(5)).await,
                    Err(error) => panic!("inspect command descendant: {error}"),
                }
            }
        })
        .await
        .expect("shutdown left the command descendant running");

        close_test_connection(client, server).await;
        std::fs::remove_dir_all(directory).expect("remove shutdown fixture directory");
    }

    #[cfg(unix)]
    #[tokio::test]
    #[ignore = "requires a Docker-compatible container runtime"]
    async fn vanilla_openssh_client_observes_pinned_storage_environment() {
        use std::os::unix::fs::PermissionsExt;
        use std::time::{SystemTime, UNIX_EPOCH};
        use testcontainers::{
            GenericImage, ImageExt,
            core::{ExecCommand, Host, Mount, WaitFor},
            runners::AsyncRunner,
        };

        let directory =
            std::env::temp_dir().join(format!("axe-openssh-client-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&directory);
        let keys = directory.join("keys");
        let workdir = directory.join("work");
        let store_dir = directory.join("store");
        std::fs::create_dir_all(&keys).expect("create OpenSSH key directory");
        std::fs::create_dir(&workdir).expect("create SSH workdir");
        std::fs::create_dir(&store_dir).expect("create SSH AXE Store");
        let directory = directory
            .canonicalize()
            .expect("canonicalize OpenSSH test directory");
        let keys = keys
            .canonicalize()
            .expect("canonicalize OpenSSH key directory");
        let workdir = workdir.canonicalize().expect("canonicalize SSH workdir");
        let store_dir = store_dir
            .canonicalize()
            .expect("canonicalize SSH AXE Store");
        let home_dir = prepare_session_home(&workdir).expect("prepare OpenSSH test home");

        let ca_key = PrivateKey::from_openssh(crate::embedded::INPUTS.ssh_host_key)
            .expect("parse test CA key");
        let user_key = PrivateKey::from_openssh(crate::embedded::INPUTS.ssh_host_key)
            .expect("parse test user key");
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("system clock is after epoch")
            .as_secs();
        let mut builder = ssh_key::certificate::Builder::new(
            vec![11; 32],
            user_key.public_key(),
            now.saturating_sub(60),
            now + 3600,
        )
        .expect("create OpenSSH test certificate");
        builder
            .cert_type(CertType::User)
            .expect("set certificate type");
        builder
            .valid_principal("axe-user")
            .expect("set certificate principal");
        let certificate = builder
            .sign(&ca_key)
            .expect("sign OpenSSH test certificate");
        let private_key_path = keys.join("id_ed25519");
        user_key
            .write_openssh_file(&private_key_path, ssh_key::LineEnding::LF)
            .expect("write OpenSSH private key");
        certificate
            .write_file(&keys.join("id_ed25519-cert.pub"))
            .expect("write OpenSSH certificate");
        std::fs::set_permissions(&private_key_path, std::fs::Permissions::from_mode(0o600))
            .expect("secure OpenSSH private key");

        let source = directory.join("session-fixture.c");
        let executable = directory.join("session-fixture");
        std::fs::write(
            &source,
            b"#include <stdio.h>\n#include <stdlib.h>\n#include <unistd.h>\nint main(void) {\n char cwd[4096];\n if (!getcwd(cwd, sizeof(cwd))) return 2;\n const char *axe = getenv(\"AXE\");\n const char *work = getenv(\"AXE_WORK_DIR\");\n const char *store = getenv(\"AXE_STORE_DIR\");\n const char *mode = getenv(\"AXE_STORE_MODE\");\n if (!axe || !work || !store || !mode) return 3;\n printf(\"%s\\n%s\\n%s\\n%s\\n%s\\n\", cwd, axe, work, store, mode);\n return 0;\n}\n",
        )
        .expect("write SSH session fixture source");
        let compiled = std::process::Command::new("cc")
            .arg("-Os")
            .arg(&source)
            .arg("-o")
            .arg(&executable)
            .status()
            .expect("compile SSH session fixture");
        assert!(compiled.success(), "compile SSH session fixture");

        let listener = tokio::net::TcpListener::bind("0.0.0.0:0")
            .await
            .expect("bind test SSH server");
        let address = listener.local_addr().expect("read SSH server address");
        let config = Arc::new(server::Config {
            channel_input_flow_control: true,
            auth_rejection_time: Duration::ZERO,
            auth_rejection_time_initial: Some(Duration::ZERO),
            keys: vec![
                PrivateKey::from_openssh(crate::embedded::INPUTS.ssh_host_key)
                    .expect("parse test host key"),
            ],
            ..Default::default()
        });
        let handler = SshServer {
            ca_fingerprints: Arc::new(vec![ca_key.public_key().fingerprint(HashAlg::Sha256)]),
            principals: Arc::from([String::from("axe-user")]),
            accept_env: Arc::from([String::from("LANG"), String::from("LC_*")]),
            workdir: Arc::new(workdir.clone()),
            home_dir: Arc::new(home_dir.clone()),
            store_dir: Arc::new(Some(store_dir.clone())),
            store_mode: crate::registry::StoreMode::CacheOnly,
            index_activity: None,
            shell_tasks: Arc::new(ShellTasks::new()),
            channels: Arc::default(),
            tcp_forwards: HashMap::new(),
            unix_forwards: HashMap::new(),
            forwarding: JoinSet::new(),
            executable: Arc::new(
                crate::executable::Executable::from_filesystem_path(&executable)
                    .expect("open SSH session fixture"),
            ),
            active_connections: Arc::new(AtomicUsize::new(0)),
            welcome_sent: false,
            connection: None,
        };
        let server = tokio::spawn(async move {
            let (stream, _) = listener.accept().await.expect("accept OpenSSH client");
            let session = server::run_stream(config, stream, handler)
                .await
                .expect("start OpenSSH session");
            let _ = session.await;
        });

        let container = GenericImage::new("alpine", "3.22.1")
            .with_wait_for(WaitFor::message_on_stdout("OPENSSH_READY"))
            .with_cmd([
                "sh",
                "-c",
                "apk add --no-cache openssh-client >/dev/null && echo OPENSSH_READY && sleep 600",
            ])
            .with_mount(Mount::bind_mount(
                keys.to_string_lossy().into_owned(),
                "/keys",
            ))
            .with_host("host.testcontainers.internal", Host::HostGateway)
            .start()
            .await
            .expect("start vanilla OpenSSH client container");
        let mut result = container
            .exec(ExecCommand::new([
                "ssh",
                "-F",
                "/dev/null",
                "-o",
                "BatchMode=yes",
                "-o",
                "IdentitiesOnly=yes",
                "-o",
                "StrictHostKeyChecking=no",
                "-o",
                "UserKnownHostsFile=/dev/null",
                "-o",
                "LogLevel=ERROR",
                "-i",
                "/keys/id_ed25519",
                "-p",
                &address.port().to_string(),
                "axe-user@host.testcontainers.internal",
                "true",
            ]))
            .await
            .expect("execute vanilla OpenSSH client");
        let stdout = result.stdout_to_vec().await.expect("read OpenSSH stdout");
        let stderr = result.stderr_to_vec().await.expect("read OpenSSH stderr");
        assert_eq!(
            result.exit_code().await.expect("read OpenSSH exit code"),
            Some(0),
            "OpenSSH stderr: {}",
            String::from_utf8_lossy(&stderr)
        );
        assert_eq!(
            String::from_utf8_lossy(&stdout),
            format!(
                "{}\ntrue\n{}\n{}\ncache-only\n",
                workdir.display(),
                workdir.display(),
                store_dir.display()
            )
        );

        drop(container);
        tokio::time::timeout(Duration::from_secs(5), server)
            .await
            .expect("SSH server did not stop")
            .expect("SSH server task failed");
        std::fs::remove_dir_all(&directory).expect("remove OpenSSH test directory");
    }

    #[tokio::test]
    async fn direct_tcpip_preserves_the_response_after_a_half_close() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind TCP echo server");
        let target = listener.local_addr().expect("read TCP echo address");

        let echo = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.expect("accept TCP forward");
            let mut request = Vec::new();
            stream
                .read_to_end(&mut request)
                .await
                .expect("read request");
            stream
                .write_all(&request)
                .await
                .expect("echo request after EOF");
        });

        let (client, _, server) = test_connection(PathBuf::from("."), None, None).await;

        let channel = client
            .channel_open_direct_tcpip(
                target.ip().to_string(),
                u32::from(target.port()),
                "127.0.0.1",
                12345,
            )
            .await
            .expect("open direct-tcpip channel");

        let mut stream = channel.into_stream();
        stream
            .write_all(b"through direct-tcpip")
            .await
            .expect("send");
        stream
            .shutdown()
            .await
            .expect("half-close direct channel input");
        let mut response = [0; 20];
        tokio::time::timeout(Duration::from_secs(5), stream.read_exact(&mut response))
            .await
            .expect("SSH EOF closed the reverse direction")
            .expect("receive");
        assert_eq!(&response, b"through direct-tcpip");

        echo.await.expect("TCP echo task failed");

        close_test_connection(client, server).await;
    }

    #[tokio::test]
    async fn reverse_tcpip_drains_buffered_data_when_close_follows_eof() {
        let (client, mut forwarded, server) = test_connection(PathBuf::from("."), None, None).await;
        tokio::time::timeout(Duration::from_secs(10), async {
            let port = client.tcpip_forward("127.0.0.1", 0).await.unwrap();
            let mut socket = tokio::net::TcpStream::connect(("127.0.0.1", port as u16))
                .await
                .unwrap();
            let ForwardedChannel::Tcp(channel, _, _) = forwarded.recv().await.unwrap() else {
                panic!("expected forwarded TCP channel");
            };
            let (mut reader, writer) = channel.split();
            socket.shutdown().await.unwrap();
            assert_eq!(reader.make_reader().read(&mut [0]).await.unwrap(), 0);

            let response = (0..=255).cycle().take(327_936).collect::<Vec<u8>>();
            writer.make_writer().write_all(&response).await.unwrap();
            writer.eof().await.unwrap();
            writer.close().await.unwrap();

            let mut received = Vec::new();
            socket.read_to_end(&mut received).await.unwrap();
            assert_eq!(received.len(), response.len());
            assert_eq!(received, response);
        })
        .await
        .expect("reverse forward did not finish after CLOSE");
        close_test_connection(client, server).await;
    }

    #[tokio::test]
    async fn reverse_tcpip_cancel_releases_listener_but_not_active_channel() {
        let (client, mut forwarded, server) = test_connection(PathBuf::from("."), None, None).await;
        let port = client
            .tcpip_forward("localhost", 0)
            .await
            .expect("request reverse TCP forward");
        assert_ne!(port, 0);

        let mut socket = tokio::net::TcpStream::connect(("localhost", port as u16))
            .await
            .expect("connect reverse TCP listener");
        let ForwardedChannel::Tcp(channel, address, connected_port) =
            tokio::time::timeout(Duration::from_secs(5), forwarded.recv())
                .await
                .expect("forwarded TCP channel timed out")
                .expect("forwarded TCP channel missing")
        else {
            panic!("received Unix channel for TCP forward");
        };
        assert_eq!(address, "localhost");
        assert_eq!(connected_port, port);

        let (mut reader, writer) = channel.split();
        let mut channel = tokio::io::join(reader.make_reader(), writer.make_writer());
        socket.write_all(b"request").await.expect("send request");
        let mut request = [0; 7];
        channel
            .read_exact(&mut request)
            .await
            .expect("read request");
        assert_eq!(&request, b"request");

        tokio::time::timeout(
            Duration::from_secs(5),
            client.cancel_tcpip_forward("localhost", port),
        )
        .await
        .expect("cancel must not wait for active tunnels")
        .expect("cancel reverse TCP forward");
        client
            .tcpip_forward("localhost", port)
            .await
            .expect("cancel acknowledged before the TCP listener released its port");

        channel.write_all(b"response").await.expect("send response");
        let mut response = [0; 8];
        socket
            .read_exact(&mut response)
            .await
            .expect("read response");
        assert_eq!(&response, b"response");

        writer.close().await.expect("full SSH channel close");
        let mut byte = [0];
        let read = tokio::time::timeout(Duration::from_secs(5), socket.read(&mut byte))
            .await
            .expect("channel close left the forwarded socket open")
            .expect("read EOF on forwarded socket");
        assert_eq!(read, 0);

        close_test_connection(client, server).await;
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn unix_socket_forwarding_works_in_both_directions() {
        let directory =
            std::env::temp_dir().join(format!("axe-ssh-forward-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir(&directory).expect("create Unix socket directory");

        let direct_path = directory.join("direct.sock");
        let reverse_path = directory.join("reverse.sock");
        let listener = tokio::net::UnixListener::bind(&direct_path).expect("bind Unix echo server");
        let echo = tokio::spawn(async move {
            let (stream, _) = listener.accept().await.expect("accept Unix forward");
            let (mut read, mut write) = tokio::io::split(stream);
            tokio::io::copy(&mut read, &mut write)
                .await
                .expect("echo Unix stream");
        });

        let (client, mut forwarded, server) = test_connection(PathBuf::from("."), None, None).await;

        let channel = client
            .channel_open_direct_streamlocal(direct_path.to_string_lossy())
            .await
            .expect("open direct-streamlocal channel");
        let mut direct = channel.into_stream();
        direct.write_all(b"direct").await.expect("send direct");
        let mut response = [0; 6];
        direct.read_exact(&mut response).await.expect("read direct");
        assert_eq!(&response, b"direct");
        direct.shutdown().await.expect("close direct Unix channel");
        echo.await.expect("Unix echo task failed");

        client
            .streamlocal_forward(reverse_path.to_string_lossy())
            .await
            .expect("request reverse Unix forward");

        let mut socket = tokio::net::UnixStream::connect(&reverse_path)
            .await
            .expect("connect reverse Unix listener");
        let ForwardedChannel::Unix(channel) =
            tokio::time::timeout(Duration::from_secs(5), forwarded.recv())
                .await
                .expect("forwarded Unix channel timed out")
                .expect("forwarded Unix channel missing")
        else {
            panic!("received TCP channel for Unix forward");
        };

        let mut channel = channel.into_stream();
        socket.write_all(b"unix").await.expect("send Unix request");
        let mut request = [0; 4];
        channel
            .read_exact(&mut request)
            .await
            .expect("read Unix request");
        assert_eq!(&request, b"unix");

        channel.write_all(b"ok").await.expect("send Unix response");
        let mut response = [0; 2];
        socket
            .read_exact(&mut response)
            .await
            .expect("read Unix response");
        assert_eq!(&response, b"ok");

        tokio::time::timeout(
            Duration::from_secs(5),
            client.cancel_streamlocal_forward(reverse_path.to_string_lossy()),
        )
        .await
        .expect("cancel must not wait for active Unix tunnels")
        .expect("cancel reverse Unix forward");
        assert!(
            !reverse_path
                .try_exists()
                .expect("inspect cancelled socket path")
        );
        client
            .streamlocal_forward(reverse_path.to_string_lossy())
            .await
            .expect("rebind the cancelled Unix forward");

        close_test_connection(client, server).await;
        let _ = std::fs::remove_file(direct_path);
        let _ = std::fs::remove_dir_all(directory);
    }

    #[tokio::test]
    async fn sftp_eof_drains_queued_requests_and_reports_the_stream_result() {
        use bytes::Bytes;
        use russh_sftp::protocol::{Init, Packet, RealPath};

        let (client, _, server) = test_connection(PathBuf::from("."), None, None).await;
        let init = Bytes::try_from(Packet::Init(Init {
            version: 3,
            extensions: Default::default(),
        }))
        .expect("encode SFTP init");
        let realpath = Bytes::try_from(Packet::RealPath(RealPath {
            id: 42,
            path: ".".into(),
        }))
        .expect("encode SFTP realpath");

        for (last, expected_status) in [(realpath.clone(), 0), (realpath.slice(..2), 1)] {
            let mut channel = client.channel_open_session().await.expect("open SFTP");
            channel
                .request_subsystem(true, "sftp")
                .await
                .expect("request SFTP");
            channel.data_bytes(init.clone()).await.expect("send init");
            channel.data_bytes(last).await.expect("send final request");
            channel.eof().await.expect("half-close SFTP input");

            let mut replies = Vec::new();
            let mut status = None;
            tokio::time::timeout(Duration::from_secs(5), async {
                while let Some(message) = channel.wait().await {
                    match message {
                        russh::ChannelMsg::Data { data } => replies.extend_from_slice(&data),
                        russh::ChannelMsg::ExitStatus { exit_status } => {
                            status = Some(exit_status);
                        }
                        russh::ChannelMsg::Close => break,
                        _ => {}
                    }
                }
            })
            .await
            .expect("finish SFTP after EOF");
            assert_eq!(status, Some(expected_status));

            let mut replies = Bytes::from(replies);
            let mut packets = std::iter::from_fn(|| {
                use bytes::Buf as _;
                if replies.is_empty() {
                    return None;
                }
                let length = replies.get_u32() as usize;
                Some(Packet::try_from(&mut replies.split_to(length)).expect("decode reply"))
            });
            assert!(matches!(packets.next(), Some(Packet::Version(_))));
            if expected_status == 0 {
                assert!(matches!(packets.next(), Some(Packet::Name(reply)) if reply.id == 42));
            }
            assert!(packets.next().is_none());
        }

        close_test_connection(client, server).await;
    }

    #[tokio::test]
    async fn sftp_subsystem_transfers_files() {
        let directory = std::env::temp_dir().join(format!("axe-ssh-sftp-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir(&directory).expect("create SFTP directory");

        let (client, _, server) = test_connection(directory.clone(), None, None).await;

        let channel = client
            .channel_open_session()
            .await
            .expect("open SFTP session channel");
        channel
            .request_subsystem(true, "sftp")
            .await
            .expect("request SFTP subsystem");
        let sftp = russh_sftp::client::SftpSession::new(channel.into_stream())
            .await
            .expect("start SFTP subsystem");

        let payload = (0..6 * 1024 * 1024).map(|i| i as u8).collect::<Vec<_>>();
        std::fs::write(directory.join("artifact"), b"previous").expect("create existing artifact");
        let mut file = sftp
            .create("artifact.part")
            .await
            .expect("create SFTP file");
        file.write_all(&payload).await.unwrap_or_else(|error| {
            panic!(
                "write SFTP file {}: {error}",
                directory.join("artifact.part").display()
            )
        });
        file.close().await.unwrap_or_else(|error| {
            panic!(
                "close SFTP file {}: {error}",
                directory.join("artifact.part").display()
            )
        });

        assert!(
            sftp.posix_rename("artifact.part", "artifact")
                .await
                .expect("replace SFTP artifact"),
            "server did not advertise posix-rename@openssh.com"
        );
        assert!(!directory.join("artifact.part").exists());
        assert_eq!(
            sftp.read("artifact").await.expect("read SFTP file"),
            payload
        );

        drop(sftp);
        close_test_connection(client, server).await;

        assert_eq!(
            std::fs::read(directory.join("artifact")).expect("read transferred artifact"),
            payload
        );
        std::fs::remove_dir_all(directory).expect("remove SFTP directory");
    }
}
