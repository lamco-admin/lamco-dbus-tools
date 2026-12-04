//! A private bus with stand-ins for a real bus's names, for probing a grant
//! without touching a real service.
//!
//! Each stand-in is one connection owning the names one connection owns on
//! the real bus, so names share an owner as they do there: The proxy lets a
//! client reach every name of a connection through any one it was granted,
//! and a probe has to meet that as the application would. A stand-in answers
//! every method call with an empty reply, emits broadcasts when told to, and
//! keeps what reached it.

use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crate::policy::grammar::Implementation;
use crate::transport::rawbus::RawBus;
use crate::transport::wire::{self, Field, Value};

fn on_path(program: &str) -> bool {
    std::env::var_os("PATH")
        .is_some_and(|paths| std::env::split_paths(&paths).any(|dir| dir.join(program).is_file()))
}

/// A private bus in a directory of its own: dbus-daemon, or dbus-broker
/// where that's what's installed.
pub(crate) struct PrivateBus {
    child: Child,
    pub socket: PathBuf,
}

impl PrivateBus {
    /// Starts one, with `dbus-daemon` when it's installed, otherwise with
    /// dbus-broker's launcher.
    pub(crate) fn start(dir: &Path) -> Result<Self, String> {
        let open = "  <policy context=\"default\">\n    <allow send_destination=\"*\" eavesdrop=\"true\"/>\n    \
                    <allow eavesdrop=\"true\"/>\n    <allow own=\"*\"/>\n  </policy>\n";
        let which = if on_path("dbus-daemon") {
            Implementation::Daemon
        } else {
            Implementation::Broker
        };
        Self::start_as(dir, open, which)
    }

    /// One with the given policy, the part of the configuration after its
    /// address and its authentication, on the given implementation.
    /// dbus-broker that isn't installed is run from `LAMCO_DBUS_BROKER_DIR`,
    /// unpacked, as the tests run it.
    pub(crate) fn start_as(
        dir: &Path,
        policy: &str,
        which: Implementation,
    ) -> Result<Self, String> {
        std::fs::create_dir_all(dir).map_err(|e| format!("making {}: {e}", dir.display()))?;
        let socket = dir.join("bus");
        let _ = std::fs::remove_file(&socket);
        let config = dir.join("bus.conf");
        std::fs::write(
            &config,
            format!(
                "<!DOCTYPE busconfig PUBLIC \"-//freedesktop//DTD D-Bus Bus Configuration 1.0//EN\" \
                 \"http://www.freedesktop.org/standards/dbus/1.0/busconfig.dtd\">\n<busconfig>\n  <type>session</type>\n  \
                 <listen>unix:path={}</listen>\n  <auth>EXTERNAL</auth>\n{policy}</busconfig>\n",
                socket.display()
            ),
        )
        .map_err(|e| e.to_string())?;
        let child = match which {
            Implementation::Daemon if on_path("dbus-daemon") => Command::new("dbus-daemon")
                .arg(format!("--config-file={}", config.display()))
                .arg("--nofork")
                .process_group(0)
                .stdout(Stdio::null())
                .stderr(Stdio::piped())
                .spawn()
                .map_err(|e| format!("starting dbus-daemon for a private bus: {e}"))?,
            Implementation::Daemon => return Err("dbus-daemon isn't installed here".to_owned()),
            Implementation::Broker => broker(&socket, &config)?,
        };
        let mut me = Self { child, socket };
        let deadline = Instant::now() + Duration::from_secs(5);
        while !me.socket.exists() {
            if Instant::now() > deadline || me.child.try_wait().ok().flatten().is_some() {
                let mut why = String::new();
                if let Some(mut e) = me.child.stderr.take() {
                    let _ = std::io::Read::read_to_string(&mut e, &mut why);
                }
                return Err(format!(
                    "the private bus didn't start{}",
                    if why.trim().is_empty() {
                        String::new()
                    } else {
                        format!(": {}", why.trim())
                    }
                ));
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        // dbus-broker's launcher hands the socket over before the broker
        // answers; a moment lets it.
        if which == Implementation::Broker {
            std::thread::sleep(Duration::from_millis(300));
        }
        Ok(me)
    }

    /// Whether this implementation can be started here.
    pub(crate) fn available(which: Implementation) -> bool {
        match which {
            Implementation::Daemon => on_path("dbus-daemon"),
            Implementation::Broker => {
                on_path("systemd-socket-activate")
                    && (on_path("dbus-broker-launch")
                        || std::env::var_os("LAMCO_DBUS_BROKER_DIR")
                            .is_some_and(|d| Path::new(&d).join("dbus-broker-launch").is_file()))
            }
        }
    }
}

/// dbus-broker's launcher takes its listening socket from its parent, as
/// the service manager would hand it over.
fn broker(socket: &Path, config: &Path) -> Result<Child, String> {
    let mut c = Command::new("systemd-socket-activate");
    c.args([
        "-E",
        "XDG_RUNTIME_DIR",
        "-E",
        "DBUS_SESSION_BUS_ADDRESS",
        "-l",
    ])
    .arg(socket);
    let unpacked = std::env::var_os("LAMCO_DBUS_BROKER_DIR")
        .map(PathBuf::from)
        .filter(|d| d.join("dbus-broker-launch").is_file());
    match unpacked {
        // Named, it's used even with its launcher on PATH: That launcher
        // still runs the broker from /usr/bin, which may have none.
        Some(dir) => {
            // The launcher runs the broker from /usr/bin, so the unpacked
            // programs are laid over it; LISTEN_PID has to be the launcher's
            // own pid, which the shell's is before it becomes the launcher.
            c.args([
                "bwrap",
                "--dev-bind",
                "/",
                "/",
                "--overlay-src",
                "/usr/bin",
                "--tmp-overlay",
                "/usr/bin",
            ]);
            for program in ["dbus-broker", "dbus-broker-launch"] {
                c.arg("--ro-bind")
                    .arg(dir.join(program))
                    .arg(format!("/usr/bin/{program}"));
            }
            c.args(["/bin/sh", "-c"]).arg(format!(
                "LISTEN_PID=$$ exec /usr/bin/dbus-broker-launch --scope user --config-file '{}'",
                config.display()
            ));
        }
        _ if on_path("dbus-broker-launch") => {
            c.args(["dbus-broker-launch", "--scope", "user", "--config-file"])
                .arg(config);
        }
        _ => return Err("dbus-broker isn't installed here".to_owned()),
    }
    c.process_group(0)
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("starting dbus-broker for a private bus: {e}"))
}

impl Drop for PrivateBus {
    fn drop(&mut self) {
        // The bus is a process group of its own: dbus-broker runs as its
        // launcher's child, and the launcher as bwrap's, and killing the
        // first process alone leaves the others running under init.
        let _ = rustix::process::kill_process_group(
            rustix::process::Pid::from_child(&self.child),
            rustix::process::Signal::KILL,
        );
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// What a stand-in is told to do.
enum Order {
    /// Broadcast a signal with no body.
    Emit {
        path: String,
        interface: String,
        member: String,
    },
    /// Call a method of `to` and expect a reply, and say its serial.
    Call {
        to: String,
        path: String,
        interface: String,
        member: String,
        serial: Sender<u32>,
    },
    Stop,
}

/// A message that reached a stand-in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Reached {
    pub kind: u8,
    pub sender: Option<String>,
    pub interface: Option<String>,
    pub member: Option<String>,
    pub path: Option<String>,
}

pub(crate) struct StandIn {
    pub names: Vec<String>,
    pub unique: String,
    orders: Sender<Order>,
    pub reached: Arc<Mutex<Vec<Reached>>>,
    thread: Option<JoinHandle<()>>,
}

/// An empty method return to the message `got`.
fn reply_to(bus: &mut RawBus, got: &wire::Header) -> Result<Vec<u8>, String> {
    let sender = got.text(7).ok_or("a call without a sender")?.to_owned();
    let template = bus.signal(None, "/", "io.lamco.DbusTools.Probe", "Reply", &())?;
    let mut h = wire::parse(&template)?;
    h.kind = 2;
    h.fields = vec![
        Field {
            code: 5,
            signature: "u".to_owned(),
            value: Value::U32(got.serial),
        },
        Field {
            code: 6,
            signature: "s".to_owned(),
            value: Value::Text(sender),
        },
    ];
    wire::build(&h, &[]).map(|(b, _)| b)
}

fn serve(mut bus: RawBus, orders: &Receiver<Order>, reached: &Mutex<Vec<Reached>>) {
    loop {
        match orders.try_recv() {
            Ok(Order::Stop) | Err(std::sync::mpsc::TryRecvError::Disconnected) => return,
            Ok(Order::Emit {
                path,
                interface,
                member,
            }) => {
                if let Ok(bytes) = bus.signal(None, &path, &interface, &member, &()) {
                    let _ = bus.send(&bytes);
                }
            }
            Ok(Order::Call {
                to,
                path,
                interface,
                member,
                serial,
            }) => {
                if let Ok(bytes) = bus.method_call(Some(&to), &path, Some(&interface), &member, &())
                    && let Ok(s) = bus.send(&bytes)
                {
                    let _ = serial.send(s);
                }
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => {}
        }
        let Ok(Some(got)) = bus.read(Instant::now() + Duration::from_millis(5)) else {
            continue;
        };
        let h = &got.header;
        reached.lock().expect("not poisoned").push(Reached {
            kind: h.kind,
            sender: h.text(7).map(str::to_owned),
            interface: h.text(2).map(str::to_owned),
            member: h.text(3).map(str::to_owned),
            path: h.text(1).map(str::to_owned),
        });
        // A method call that expects a reply gets an empty one.
        if h.kind == 1
            && h.flags & 1 == 0
            && let Ok(bytes) = reply_to(&mut bus, h)
        {
            let _ = bus.send(&bytes);
        }
    }
}

impl StandIn {
    /// Connects to `socket` and takes `names`.
    pub(crate) fn start(socket: &Path, names: &[String]) -> Result<Self, String> {
        let mut bus = RawBus::connect(socket, Duration::from_secs(5))?;
        for n in names {
            // Flags 4: Don't queue. The bus is private, so every name is free.
            let ask = bus.method_call(
                Some("org.freedesktop.DBus"),
                "/org/freedesktop/DBus",
                Some("org.freedesktop.DBus"),
                "RequestName",
                &(n.as_str(), 4_u32),
            )?;
            let got = bus.call(&ask, Duration::from_secs(5))?;
            if let Some(e) = got.error_name() {
                return Err(format!("a stand-in couldn't take {n}: {e}"));
            }
        }
        let unique = bus.unique.clone();
        let (tx, rx) = channel();
        let reached = Arc::new(Mutex::new(Vec::new()));
        let r = Arc::clone(&reached);
        let thread = std::thread::spawn(move || serve(bus, &rx, &r));
        Ok(Self {
            names: names.to_vec(),
            unique,
            orders: tx,
            reached,
            thread: Some(thread),
        })
    }

    pub(crate) fn emit(&self, path: &str, interface: &str, member: &str) {
        let _ = self.orders.send(Order::Emit {
            path: path.to_owned(),
            interface: interface.to_owned(),
            member: member.to_owned(),
        });
    }

    /// Calls `to` and gives the call's serial once it's sent.
    pub(crate) fn call(&self, to: &str, path: &str, interface: &str, member: &str) -> Option<u32> {
        let (tx, rx) = channel();
        let _ = self.orders.send(Order::Call {
            to: to.to_owned(),
            path: path.to_owned(),
            interface: interface.to_owned(),
            member: member.to_owned(),
            serial: tx,
        });
        rx.recv_timeout(Duration::from_secs(5)).ok()
    }

    /// The method calls that reached it, by member.
    pub(crate) fn calls_reached(&self, member: &str) -> usize {
        self.reached
            .lock()
            .expect("not poisoned")
            .iter()
            .filter(|r| r.kind == 1 && r.member.as_deref() == Some(member))
            .count()
    }
}

impl Drop for StandIn {
    fn drop(&mut self) {
        let _ = self.orders.send(Order::Stop);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}
