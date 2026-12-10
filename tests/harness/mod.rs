//! A private bus for one test, of either implementation, with an echo
//! service on it.
//!
//! No test of this toolkit touches the session or system bus of the machine
//! it runs on. Each starts its own bus on a socket under the build's
//! temporary directory and stops it when the test ends.
//!
//! dbus-broker's launcher starts the broker from a fixed path, `/usr/bin`. On
//! a machine where the package is not installed (installing it on Debian
//! makes it the machine's own bus at the next boot), the two programs can be
//! unpacked anywhere and named with `LAMCO_DBUS_BROKER_DIR`: The harness then
//! runs the launcher in a mount namespace of its own, made by `bwrap` with no
//! privilege, in which the two programs appear at that path.
//!
//! An implementation that is not installed is never passed over in silence.
//! A test of it fails unless `LAMCO_DBUS_TOOLS_ALLOW_MISSING` names it, and
//! then it prints that it was not run: The gate script repeats that line.

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use zbus::{Connection, connection, interface};

/// The name of the one service each private bus can start.
pub(crate) const STARTER: &str = "com.example.Starter";

/// Which program is the bus.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BusKind {
    Daemon,
    Broker,
}

impl BusKind {
    /// The name the gate and `LAMCO_DBUS_TOOLS_ALLOW_MISSING` use.
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Daemon => "dbus-daemon",
            Self::Broker => "dbus-broker",
        }
    }

    fn program(self) -> &'static str {
        match self {
            Self::Daemon => "dbus-daemon",
            Self::Broker => "dbus-broker-launch",
        }
    }
}

/// A bus started for one test. Dropping it stops the bus.
pub(crate) struct PrivateBus {
    pub(crate) kind: BusKind,
    pub(crate) address: String,
    dir: PathBuf,
    child: Child,
    /// `dbuskeep` keeping this bus, when `LAMCO_DBUS_TOOLS_TEST_KEEP` is set:
    /// Then every program that finds it reads through it.
    keeper: Option<Child>,
}

/// Stops a `dbuskeep` as its service manager would, with SIGTERM, so it
/// removes its socket, and kills it if it hasn't ended in a few seconds.
pub(crate) fn stop_keeper(mut keeper: Child) {
    if let Ok(pid) = i32::try_from(keeper.id()) {
        let _ = rustix::process::kill_process(
            rustix::process::Pid::from_raw(pid).expect("a pid"),
            rustix::process::Signal::TERM,
        );
    }
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline {
        if keeper.try_wait().ok().flatten().is_some() {
            return;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let _ = keeper.kill();
    let _ = keeper.wait();
}

/// Starts `dbuskeep` on the bus at `address`, and waits until it answers.
pub(crate) fn start_keeper(address: &str, dir: &Path) -> Child {
    use std::io::BufRead;
    let mut child = Command::new(env!("CARGO_BIN_EXE_dbuskeep"))
        .args(["--address", address, "run", "--window", "120"])
        .stdout(Stdio::piped())
        .stderr(std::fs::File::create(dir.join("keep.log")).expect("the service's log"))
        .spawn()
        .expect("dbuskeep runs");
    let stdout = child.stdout.take().expect("its output");
    let mut line = String::new();
    std::io::BufReader::new(stdout)
        .read_line(&mut line)
        .expect("dbuskeep says where it answers");
    assert!(
        line.contains("answering at"),
        "dbuskeep didn't start: {line} {}",
        std::fs::read_to_string(dir.join("keep.log")).unwrap_or_default()
    );
    child
}

/// Why a private bus could not be had: The implementation is not installed,
/// and the environment allows that. The line that says so was printed.
#[derive(Debug)]
pub(crate) struct NotInstalled;

/// dbus-broker starts every service through the user's systemd manager.
/// Where there's none (a container without systemd), a test that has the bus
/// start a service can't run, and says so rather than failing, when
/// `LAMCO_DBUS_TOOLS_ALLOW_MISSING` names `dbus-broker-activation`.
fn services_can_start(
    kind: BusKind,
    name: &str,
    startable: &[(&str, &str)],
) -> Result<(), NotInstalled> {
    if kind != BusKind::Broker || startable.is_empty() || user_manager_running() {
        return Ok(());
    }
    let allowed = std::env::var("LAMCO_DBUS_TOOLS_ALLOW_MISSING").unwrap_or_default();
    assert!(
        allowed
            .split(',')
            .any(|a| a.trim() == "dbus-broker-activation"),
        "dbus-broker starts services through the user's systemd manager, which isn't running here, and \
         LAMCO_DBUS_TOOLS_ALLOW_MISSING does not name dbus-broker-activation"
    );
    println!(
        "NOT RUN: {name} on dbus-broker: no user systemd manager here, which dbus-broker starts services through"
    );
    Err(NotInstalled)
}

/// Whether a test that reads what a bus or a service logged can run: The
/// journal is read, so systemd's journal daemon has to be running. Where it
/// isn't (a container without systemd), the test says NOT RUN with the reason
/// when `LAMCO_DBUS_TOOLS_ALLOW_MISSING` names `journal`, and fails otherwise.
pub(crate) fn journal_for(name: &str) -> bool {
    let running = std::fs::read_dir("/proc").is_ok_and(|entries| {
        entries.flatten().any(|e| {
            std::fs::read_to_string(e.path().join("comm"))
                .is_ok_and(|c| c.trim() == "systemd-journal")
        })
    });
    if running {
        return true;
    }
    let allowed = std::env::var("LAMCO_DBUS_TOOLS_ALLOW_MISSING").unwrap_or_default();
    assert!(
        allowed.split(',').any(|a| a.trim() == "journal"),
        "{name} reads the journal, and systemd's journal daemon isn't running here, and \
         LAMCO_DBUS_TOOLS_ALLOW_MISSING does not name journal"
    );
    println!("NOT RUN: {name}: no journal here, and the test reads what was logged");
    false
}

/// Where a test makes its bus's directory, and so its socket: Cargo's own
/// directory for test files, or `LAMCO_DBUS_TOOLS_TEST_DIR` when it names one.
/// A socket's path is limited to about a hundred bytes and dbus-daemon is
/// stricter than dbus-broker, so a deep checkout, as a CI runner's can be,
/// names a shorter directory here.
pub(crate) fn scratch_root() -> PathBuf {
    std::env::var_os("LAMCO_DBUS_TOOLS_TEST_DIR")
        .map_or_else(|| PathBuf::from(env!("CARGO_TARGET_TMPDIR")), PathBuf::from)
}

/// Whether the user's systemd manager is running: Its private socket is in
/// the user's runtime directory.
fn user_manager_running() -> bool {
    std::env::var_os("XDG_RUNTIME_DIR")
        .is_some_and(|dir| Path::new(&dir).join("systemd/private").exists())
}

fn on_path(program: &str) -> bool {
    std::env::var_os("PATH")
        .is_some_and(|paths| std::env::split_paths(&paths).any(|dir| dir.join(program).is_file()))
}

/// The command that starts a bus of `kind` on `socket` with `config`. `unpacked`
/// is the directory of a dbus-broker that is not installed.
fn bus_command(kind: BusKind, unpacked: Option<&Path>, socket: &Path, config: &Path) -> Command {
    match kind {
        BusKind::Daemon => {
            let mut c = Command::new("dbus-daemon");
            c.arg("--nofork")
                .arg(format!("--config-file={}", config.display()));
            c
        }
        BusKind::Broker => {
            // The broker's launcher takes its socket from its parent, and
            // reaches the service manager through the user's own bus.
            let mut c = Command::new("systemd-socket-activate");
            c.args([
                "-E",
                "XDG_RUNTIME_DIR",
                "-E",
                "DBUS_SESSION_BUS_ADDRESS",
                "-l",
            ])
            .arg(socket);
            if let Some(dir) = unpacked {
                // The launcher takes the socket only when LISTEN_PID is
                // its own process id, which the shell sets before it
                // becomes the launcher.
                c.args(["bwrap", "--dev-bind", "/", "/"]);
                c.args(["--overlay-src", "/usr/bin", "--tmp-overlay", "/usr/bin"]);
                for program in ["dbus-broker", "dbus-broker-launch"] {
                    c.arg("--ro-bind")
                        .arg(dir.join(program))
                        .arg(format!("/usr/bin/{program}"));
                }
                c.args(["/bin/sh", "-c"]).arg(format!(
                    "LISTEN_PID=$$ exec /usr/bin/dbus-broker-launch --scope user --config-file '{}'",
                    config.display()
                ));
            } else {
                c.args(["dbus-broker-launch", "--scope", "user", "--config-file"])
                    .arg(config);
            }
            c
        }
    }
}

impl PrivateBus {
    /// Starts a bus of `kind` that allows everything, for the test `name`.
    ///
    /// # Panics
    /// When the implementation is missing and not allowed to be, or when the
    /// bus does not come up.
    pub(crate) fn start(kind: BusKind, name: &str) -> Result<Self, NotInstalled> {
        Self::start_with_services(kind, name, &[])
    }

    /// Starts a bus as [`Self::start`] does, which can also start each
    /// service given as its name and the shell command it runs. `{dir}` in a
    /// command is the bus's own directory.
    pub(crate) fn start_with_services(
        kind: BusKind,
        name: &str,
        startable: &[(&str, &str)],
    ) -> Result<Self, NotInstalled> {
        Self::start_with_policy(kind, name, startable, "")
    }

    /// Starts a bus as [`Self::start_with_services`] does, with `policy`
    /// added to its default policy after the rules that allow everything.
    pub(crate) fn start_with_policy(
        kind: BusKind,
        name: &str,
        startable: &[(&str, &str)],
        policy: &str,
    ) -> Result<Self, NotInstalled> {
        let unpacked = match kind {
            BusKind::Broker => std::env::var_os("LAMCO_DBUS_BROKER_DIR")
                .map(PathBuf::from)
                .filter(|dir| {
                    dir.join("dbus-broker-launch").is_file()
                        && dir.join("dbus-broker").is_file()
                        && on_path("bwrap")
                }),
            BusKind::Daemon => None,
        };
        if unpacked.is_none() && !on_path(kind.program()) {
            let allowed = std::env::var("LAMCO_DBUS_TOOLS_ALLOW_MISSING").unwrap_or_default();
            assert!(
                allowed.split(',').any(|a| a.trim() == kind.name()),
                "{} is not installed, and LAMCO_DBUS_TOOLS_ALLOW_MISSING does not name it",
                kind.name()
            );
            let line = format!(
                "NOT RUN: {name} on {}: {} is not installed",
                kind.name(),
                kind.program()
            );
            println!("{line}");
            return Err(NotInstalled);
        }
        services_can_start(kind, name, startable)?;
        // A socket's path is limited to about a hundred bytes, and a checkout
        // can be deep, so the directory's own name is kept short.
        let short = match kind {
            BusKind::Daemon => 'd',
            BusKind::Broker => 'b',
        };
        let dir = scratch_root().join(format!(
            "{}-{short}-{}",
            name.chars().take(10).collect::<String>(),
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).expect("a directory for the private bus");
        let socket = dir.join("bus.sock");
        let _ = std::fs::remove_file(&socket);
        let address = format!("unix:path={}", socket.display());
        // One service the bus can start: Starting it leaves a file behind, so
        // a test can tell whether anything started it.
        let services = dir.join("services");
        std::fs::create_dir_all(&services).expect("a service directory");
        std::fs::write(
            services.join(format!("{STARTER}.service")),
            format!(
                "[D-BUS Service]\nName={STARTER}\nExec=/bin/sh -c 'touch {}'\n",
                dir.join("started").display()
            ),
        )
        .expect("the service file");
        for (service, exec) in startable {
            let exec = exec.replace("{dir}", &dir.display().to_string());
            std::fs::write(
                services_dir_of(&dir).join(format!("{service}.service")),
                format!("[D-BUS Service]\nName={service}\nExec=/bin/sh -c '{exec}'\n"),
            )
            .expect("a service file");
        }
        let config = dir.join("bus.conf");
        std::fs::write(
            &config,
            format!(
                "<!DOCTYPE busconfig PUBLIC \"-//freedesktop//DTD D-Bus Bus Configuration 1.0//EN\" \
                 \"http://www.freedesktop.org/standards/dbus/1.0/busconfig.dtd\">\n<busconfig>\n  <type>session</type>\n  \
                 <listen>{address}</listen>\n  <auth>EXTERNAL</auth><syslog/>\n  <servicedir>{}</servicedir>\n  \
                 <policy context=\"default\">\n    \
                 <allow send_destination=\"*\"/>\n    <allow receive_sender=\"*\"/>\n    <allow own=\"*\"/>\n    {policy}\n  </policy>\n</busconfig>\n",
                services.display()
            ),
        )
        .expect("the private bus's configuration");
        let mut command = bus_command(kind, unpacked.as_deref(), &socket, &config);
        // What the bus says of itself is kept beside it, for a failed start.
        let log = std::fs::File::create(dir.join("bus.log")).expect("the private bus's log");
        let child = command
            .stdout(Stdio::null())
            .stderr(log)
            .spawn()
            .unwrap_or_else(|e| panic!("starting {}: {e}", kind.program()));
        let started = Instant::now();
        while !socket.exists() {
            assert!(
                started.elapsed() < Duration::from_secs(5),
                "{} made no socket in 5 s; it said: {}",
                kind.program(),
                std::fs::read_to_string(dir.join("bus.log")).unwrap_or_default()
            );
            std::thread::sleep(Duration::from_millis(20));
        }
        let keeper =
            std::env::var_os("LAMCO_DBUS_TOOLS_TEST_KEEP").map(|_| start_keeper(&address, &dir));
        Ok(Self {
            kind,
            address,
            dir,
            child,
            keeper,
        })
    }

    /// Starts `dbuskeep` on this bus: Ended when the returned child is
    /// killed, or with the bus.
    pub(crate) fn keeper(&self) -> Child {
        start_keeper(&self.address, &self.dir)
    }

    /// The bus's processes: The one started and every process under it,
    /// such as dbus-broker's launcher and the broker.
    pub(crate) fn processes(&self) -> Vec<u32> {
        let mut found = vec![self.child.id()];
        let mut i = 0;
        while i < found.len() {
            let parent = found[i];
            if let Ok(dir) = std::fs::read_dir("/proc") {
                for entry in dir.flatten() {
                    let Ok(pid) = entry.file_name().to_string_lossy().parse::<u32>() else {
                        continue;
                    };
                    let stat =
                        std::fs::read_to_string(format!("/proc/{pid}/stat")).unwrap_or_default();
                    let parent_of = stat
                        .rsplit_once(") ")
                        .and_then(|(_, rest)| rest.split_whitespace().nth(1))
                        .and_then(|p| p.parse::<u32>().ok());
                    if parent_of == Some(parent) && !found.contains(&pid) {
                        found.push(pid);
                    }
                }
            }
            i += 1;
        }
        found
    }

    /// Whether `dbuskeep` keeps this bus for every test, as
    /// `LAMCO_DBUS_TOOLS_TEST_KEEP` asks.
    pub(crate) fn kept_for_every_test(&self) -> bool {
        self.keeper.is_some()
    }

    /// What the bus and its launcher have printed, for a connection that
    /// failed: A bus can make its socket and still not take a connection.
    pub(crate) fn said(&self) -> String {
        std::fs::read_to_string(self.dir.join("bus.log")).unwrap_or_default()
    }

    /// Whether the service [`STARTER`] was ever started on this bus.
    pub(crate) fn starter_was_started(&self) -> bool {
        self.dir.join("started").exists()
    }

    /// A new connection to this bus.
    pub(crate) async fn connect(&self) -> Connection {
        connection::Builder::address(self.address.as_str())
            .build()
            .await
            .unwrap_or_else(|e| {
                panic!(
                    "a connection to the private bus: {e}; the bus said: {}",
                    self.said()
                )
            })
    }

    /// A connection that owns `com.example.Relay` and serves [`Relay`] at `/relay`.
    pub(crate) async fn relay_service(&self) -> Connection {
        connection::Builder::address(self.address.as_str())
            .name("com.example.Relay")
            .serve_at("/relay", Relay)
            .build()
            .await
            .unwrap_or_else(|e| panic!("the relay service: {e}; the bus said: {}", self.said()))
    }

    /// Three services, `com.example.RingA`, `RingB` and `RingC`, each of which
    /// takes a lock and calls the next while holding it, C calling A: A call
    /// to any of them deadlocks the three.
    pub(crate) async fn ring_services(&self) -> Vec<Connection> {
        let mut out = Vec::new();
        for (name, next) in [("A", "B"), ("B", "C"), ("C", "A")] {
            let node = RingNode {
                next: format!("com.example.Ring{next}"),
                lock: std::sync::Arc::default(),
            };
            out.push(
                connection::Builder::address(self.address.as_str())
                    .name(format!("com.example.Ring{name}"))
                    .serve_at("/ring", node)
                    .build()
                    .await
                    .unwrap_or_else(|e| {
                        panic!("a ring service: {e}; the bus said: {}", self.said())
                    }),
            );
        }
        out
    }

    /// A connection that owns `com.example.Echo` and serves [`Echo`] at `/echo`.
    pub(crate) async fn echo_service(&self) -> Connection {
        connection::Builder::address(self.address.as_str())
            .name("com.example.Echo")
            .serve_at("/echo", Echo::default())
            .build()
            .await
            .unwrap_or_else(|e| panic!("the echo service: {e}; the bus said: {}", self.said()))
    }

    /// The echo service on a socket that asks for its peer's credentials
    /// before it connects, as sd-bus does: The kernel then gives the socket an
    /// abstract address of its own, which isn't the bus's.
    pub(crate) async fn echo_service_passing_credentials(&self) -> Connection {
        use rustix::net::{AddressFamily, SocketAddrUnix, SocketType};
        let fd =
            rustix::net::socket(AddressFamily::UNIX, SocketType::STREAM, None).expect("a socket");
        rustix::net::sockopt::set_socket_passcred(&fd, true).expect("SO_PASSCRED set");
        let at = SocketAddrUnix::new(self.dir.join("bus.sock")).expect("the bus's address");
        rustix::net::connect(&fd, &at).expect("connected to the bus");
        connection::Builder::unix_stream(std::os::unix::net::UnixStream::from(fd))
            .name("com.example.Echo")
            .serve_at("/echo", Echo::default())
            .build()
            .await
            .unwrap_or_else(|e| panic!("the echo service: {e}; the bus said: {}", self.said()))
    }
}

impl Drop for PrivateBus {
    fn drop(&mut self) {
        if let Some(keeper) = self.keeper.take() {
            stop_keeper(keeper);
        }
        // The broker runs as a child of its launcher.
        let _ = Command::new("pkill")
            .arg("-P")
            .arg(self.child.id().to_string())
            .status();
        let _ = self.child.kill();
        let _ = self.child.wait();
        if !std::thread::panicking() {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }
}

/// A connection that owns `org.a11y.Bus` and answers `GetAddress` with
/// `address`, as the launcher of the accessibility bus does.
pub(crate) async fn a11y_launcher(bus: &PrivateBus, address: &str) -> Connection {
    connection::Builder::address(bus.address.as_str())
        .name("org.a11y.Bus")
        .serve_at(
            "/org/a11y/bus",
            A11yLauncher {
                address: address.to_owned(),
            },
        )
        .build()
        .await
        .expect("the stand-in accessibility bus launcher")
}

struct A11yLauncher {
    address: String,
}

#[interface(name = "org.a11y.Bus")]
impl A11yLauncher {
    fn get_address(&self) -> String {
        self.address.clone()
    }
}

/// The service every test can call: It answers with what it was sent.
#[derive(Default)]
pub(crate) struct Echo {
    level: std::sync::atomic::AtomicU32,
}

#[interface(name = "com.example.Echo")]
impl Echo {
    /// A property a test can set.
    #[zbus(property)]
    fn level(&self) -> u32 {
        self.level.load(std::sync::atomic::Ordering::Relaxed)
    }

    #[zbus(property)]
    fn set_level(&self, value: u32) {
        self.level
            .store(value, std::sync::atomic::Ordering::Relaxed);
    }

    #[expect(
        clippy::unused_self,
        reason = "a D-Bus method is a method of its object"
    )]
    fn say(&self, text: &str) -> String {
        text.to_owned()
    }

    /// Replies after `ms` milliseconds: A service slow to answer.
    async fn slow(&self, ms: u64) -> u64 {
        tokio::time::sleep(Duration::from_millis(ms)).await;
        ms
    }

    /// Always fails, with an error of its own name.
    #[expect(
        clippy::unused_self,
        reason = "a D-Bus method is a method of its object"
    )]
    fn fail(&self) -> zbus::fdo::Result<()> {
        Err(zbus::fdo::Error::Failed("as asked".to_owned()))
    }
}

/// A service that answers by calling another: Its caller waits on it, and it
/// waits on [`Echo`].
pub(crate) struct Relay;

#[interface(name = "com.example.Relay")]
impl Relay {
    /// Calls `com.example.Echo.Slow(ms)` and answers with its answer.
    async fn relay(
        &self,
        #[zbus(connection)] conn: &Connection,
        ms: u64,
    ) -> zbus::fdo::Result<u64> {
        let reply = conn
            .call_method(
                Some("com.example.Echo"),
                "/echo",
                Some("com.example.Echo"),
                "Slow",
                &(ms,),
            )
            .await
            .map_err(|e| zbus::fdo::Error::Failed(e.to_string()))?;
        reply
            .body()
            .deserialize()
            .map_err(|e| zbus::fdo::Error::Failed(e.to_string()))
    }
}

/// One of three services that call each other in a ring, each holding its
/// lock while it waits for the next.
pub(crate) struct RingNode {
    next: String,
    lock: std::sync::Arc<tokio::sync::Mutex<()>>,
}

#[interface(name = "com.example.Ring")]
impl RingNode {
    /// Takes the lock, then calls the next service's Forward.
    async fn forward(&self, #[zbus(connection)] conn: &Connection) -> zbus::fdo::Result<()> {
        let _held = self.lock.lock().await;
        conn.call_method(
            Some(self.next.as_str()),
            "/ring",
            Some("com.example.Ring"),
            "Forward",
            &(),
        )
        .await
        .map(|_| ())
        .map_err(|e| zbus::fdo::Error::Failed(e.to_string()))
    }
}

/// Where a private bus finds the services it can start.
fn services_dir_of(dir: &Path) -> PathBuf {
    dir.join("services")
}

impl PrivateBus {
    /// The bus's own directory, where a test service can leave a file.
    pub(crate) fn dir(&self) -> &Path {
        &self.dir
    }
}

/// A recorder started from a command: [`Recorder::recording`].
pub(crate) trait Recorder {
    /// Spawns a recorder (`dbussee record` or `dbusdo`'s), and returns once it
    /// listens: It writes the file `LAMCO_DBUS_TOOLS_TEST_READY_FILE` names
    /// then. A test that called after a guessed wait lost calls when a full
    /// run left the recorder slower to start than the guess.
    ///
    /// # Panics
    /// When it can't start, ends before it listens, or doesn't listen in 30 s.
    async fn recording(&mut self) -> Child;
}

impl Recorder for Command {
    async fn recording(&mut self) -> Child {
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let ready = scratch_root().join(format!(
            "listening-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        let _ = std::fs::remove_file(&ready);
        let mut child = self
            .env("LAMCO_DBUS_TOOLS_TEST_READY_FILE", &ready)
            .spawn()
            .expect("the recorder runs");
        let started = Instant::now();
        while !ready.exists() {
            if let Ok(Some(status)) = child.try_wait() {
                panic!("the recorder ended before it listened: {status}");
            }
            assert!(
                started.elapsed() < Duration::from_secs(30),
                "the recorder didn't listen in 30 s"
            );
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        let _ = std::fs::remove_file(&ready);
        child
    }
}
