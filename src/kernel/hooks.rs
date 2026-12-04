//! Loading the in-kernel programs, telling them which sockets are a bus's,
//! and reading what they report.
//!
//! The object is built from `kernel/dbus_hooks.bpf.c` by `build.rs` and
//! carried in the binary. Its types are relocated against the running
//! kernel's own (`/sys/kernel/btf/vmlinux`), so one object serves every
//! kernel and both architectures.
//!
//! Map keys are byte arrays laid out as the program's structs: aya reads and
//! writes a map's keys as plain bytes of a type it trusts, and byte arrays
//! are such a type without any declaration of our own.

use aya::Btf;
use aya::Ebpf;
use aya::maps::{Array, HashMap, MapData, PerCpuArray, RingBuf};
use aya::programs::{FEntry, FExit, Lsm};

use crate::fault::Fault;
use crate::kernel::Event;

/// The object `build.rs` compiled.
const OBJECT: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/dbus_hooks.bpf.o"));

/// `struct bus_path`: The address's length, then 108 bytes of it.
type BusKey = [u8; 112];
/// `struct refuse_key`: A cgroup's id, a bus's index, padding.
type RefuseKey = [u8; 16];

/// The four tracing programs: Their names in the object, the program kind
/// and the kernel function each is attached to.
const TRACING: [(&str, bool, &str); 4] = [
    ("send_entry", true, "unix_stream_sendmsg"),
    ("send_exit", false, "unix_stream_sendmsg"),
    ("recv_entry", true, "unix_stream_recvmsg"),
    ("recv_exit", false, "unix_stream_recvmsg"),
];

/// The LSM hook the refusal is attached to.
const REFUSE_HOOK: &str = "unix_stream_connect";

pub(crate) struct Hooks {
    ebpf: Ebpf,
    ring: RingBuf<MapData>,
    buses: Vec<String>,
    refusing: bool,
}

/// The key the program looks a socket's address up by, as the kernel keeps
/// the address: A path with its terminating NUL, which the kernel counts in
/// the length (`unix_mkname_bsd`), and an abstract name with its leading NUL
/// for the `@` and nothing after it.
fn bus_key(path: &str) -> Result<BusKey, Fault> {
    let bytes: Vec<u8> = match path.strip_prefix('@') {
        Some(name) => std::iter::once(0u8).chain(name.bytes()).collect(),
        None => path.bytes().chain(std::iter::once(0u8)).collect(),
    };
    if bytes.is_empty() || bytes.len() > 108 {
        return Err(Fault::refused(format!(
            "`{path}` can't be a socket's address: One is 1 to 108 bytes"
        )));
    }
    let mut key = [0u8; 112];
    let len = u32::try_from(bytes.len()).unwrap_or(0);
    key[..4].copy_from_slice(&len.to_ne_bytes());
    key[4..4 + bytes.len()].copy_from_slice(&bytes);
    Ok(key)
}

fn refuse_key(cgroup: u64, bus: u32) -> RefuseKey {
    let mut key = [0u8; 16];
    key[..8].copy_from_slice(&cgroup.to_ne_bytes());
    key[8..12].copy_from_slice(&bus.to_ne_bytes());
    key
}

/// A fault from aya's error and each error under it: Its top line alone
/// rarely says which program or relocation went wrong.
fn failed(what: &str, e: impl std::error::Error) -> Fault {
    let mut text = format!("{what}: {e}");
    let mut under = e.source();
    while let Some(cause) = under {
        text.push_str(": ");
        text.push_str(&cause.to_string());
        under = cause.source();
    }
    Fault::failed(text)
}

/// The kernel's active security modules.
const LSM_LIST: &str = "/sys/kernel/security/lsm";

/// A refusal runs only where bpf is an active security module. Elsewhere the
/// kernel may still let the program attach, as Ubuntu 24.04's 6.8 does, and
/// it's then never called: Every connection goes through while the service
/// says it refuses. So that's checked before anything is loaded.
fn refusal_can_run(active: &str) -> Result<(), Fault> {
    if active.trim().split(',').any(|m| m == "bpf") {
        return Ok(());
    }
    Err(Fault::refused(format!(
        "--refuse needs bpf among the kernel's active security modules, and {LSM_LIST} lists {}: A refusal would \
         attach and never run. Run without --refuse, or boot with bpf added to the lsm= list",
        if active.trim().is_empty() {
            "none that could be read".to_owned()
        } else {
            active.trim().to_owned()
        }
    )))
}

impl Hooks {
    /// Load and attach the tracing programs, and the refusal when asked.
    pub(crate) fn load(refuse: bool) -> Result<Self, Fault> {
        if refuse {
            let active = std::fs::read_to_string(LSM_LIST).unwrap_or_default();
            refusal_can_run(&active)?;
        }
        let btf = Btf::from_sys_fs().map_err(|e| {
            Fault::not_available(format!(
                "the kernel describes no types of its own at /sys/kernel/btf/vmlinux, which the hooks need: {e}"
            ))
        })?;
        let mut ebpf = Ebpf::load(OBJECT).map_err(|e| failed("loading the hooks", e))?;
        for (name, entry, function) in TRACING {
            let program = ebpf
                .program_mut(name)
                .ok_or_else(|| Fault::failed(format!("the object has no program {name}")))?;
            if entry {
                let p: &mut FEntry = program.try_into().map_err(|e| failed(name, e))?;
                p.load(function, &btf).map_err(|e| failed(name, e))?;
                p.attach().map_err(|e| failed(name, e))?;
            } else {
                let p: &mut FExit = program.try_into().map_err(|e| failed(name, e))?;
                p.load(function, &btf).map_err(|e| failed(name, e))?;
                p.attach().map_err(|e| failed(name, e))?;
            }
        }
        if refuse {
            let program = ebpf
                .program_mut("refuse")
                .ok_or_else(|| Fault::failed("the object has no program refuse"))?;
            let p: &mut Lsm = program.try_into().map_err(|e| failed("refuse", e))?;
            p.load(REFUSE_HOOK, &btf).map_err(|e| failed("refuse", e))?;
            p.attach().map_err(|e| failed("attaching the refusal", e))?;
        }
        let ring = RingBuf::try_from(
            ebpf.take_map("events")
                .ok_or_else(|| Fault::failed("the object has no map events"))?,
        )
        .map_err(|e| failed("the events map", e))?;
        Ok(Self {
            ebpf,
            ring,
            buses: Vec::new(),
            refusing: refuse,
        })
    }

    /// The bus's index, from 1, adding it when it's new.
    pub(crate) fn add_bus(&mut self, path: &str) -> Result<u32, Fault> {
        if let Some(i) = self.buses.iter().position(|b| b == path) {
            return Ok(u32::try_from(i + 1).unwrap_or(u32::MAX));
        }
        let key = bus_key(path)?;
        let index = u32::try_from(self.buses.len() + 1).unwrap_or(u32::MAX);
        let mut map: HashMap<_, BusKey, u32> = HashMap::try_from(
            self.ebpf
                .map_mut("buses")
                .ok_or_else(|| Fault::failed("the object has no map buses"))?,
        )
        .map_err(|e| failed("the buses map", e))?;
        map.insert(key, index, 0)
            .map_err(|e| failed("adding a bus", e))?;
        // Its address's length, so the hooks look at addresses of that length.
        let len = u32::from_ne_bytes([key[0], key[1], key[2], key[3]]);
        let mut lengths: Array<_, u8> = Array::try_from(
            self.ebpf
                .map_mut("lengths")
                .ok_or_else(|| Fault::failed("the object has no map lengths"))?,
        )
        .map_err(|e| failed("the lengths map", e))?;
        lengths
            .set(len, 1, 0)
            .map_err(|e| failed("adding a bus's length", e))?;
        self.buses.push(path.to_owned());
        Ok(index)
    }

    pub(crate) fn buses(&self) -> &[String] {
        &self.buses
    }

    pub(crate) fn refusing(&self) -> bool {
        self.refusing
    }

    /// Refuse connections to the bus at `bus` from the cgroup `cgroup` and
    /// those under it.
    pub(crate) fn refuse(&mut self, cgroup: u64, bus: u32) -> Result<(), Fault> {
        let mut map: HashMap<_, RefuseKey, u32> = HashMap::try_from(
            self.ebpf
                .map_mut("refusals")
                .ok_or_else(|| Fault::failed("the object has no map refusals"))?,
        )
        .map_err(|e| failed("the refusals map", e))?;
        map.insert(refuse_key(cgroup, bus), 1, 0)
            .map_err(|e| failed("adding a refusal", e))
    }

    /// Every event waiting in the ring.
    pub(crate) fn drain(&mut self, mut each: impl FnMut(Event)) -> usize {
        let mut n = 0;
        while let Some(item) = self.ring.next() {
            if let Some(e) = Event::parse(&item) {
                each(e);
                n += 1;
            }
        }
        n
    }

    /// What the program counted: Events the ring had no room for, headers
    /// not found where one was due, and headers split across two buffers.
    pub(crate) fn counters(&self) -> [u64; 3] {
        let mut out = [0u64; 3];
        let Some(map) = self.ebpf.map("counters") else {
            return out;
        };
        let Ok(array) = PerCpuArray::<_, u64>::try_from(map) else {
            return out;
        };
        for (i, slot) in out.iter_mut().enumerate() {
            if let Ok(values) = array.get(&u32::try_from(i).unwrap_or(0), 0) {
                *slot = values.iter().sum();
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bus_key_holds_the_length_then_the_address() {
        let key = bus_key("/run/user/1000/bus").expect("a key");
        assert_eq!(u32::from_ne_bytes([key[0], key[1], key[2], key[3]]), 19);
        assert_eq!(&key[4..22], b"/run/user/1000/bus");
        assert!(key[22..].iter().all(|b| *b == 0));
        let abstract_key = bus_key("@/tmp/dbus-x").expect("a key");
        assert_eq!(
            u32::from_ne_bytes([
                abstract_key[0],
                abstract_key[1],
                abstract_key[2],
                abstract_key[3]
            ]),
            12
        );
        assert_eq!(abstract_key[4], 0);
        assert_eq!(&abstract_key[5..16], b"/tmp/dbus-x");
        assert!(bus_key(&"x".repeat(108)).is_err());
        assert!(bus_key(&format!("@{}", "x".repeat(107))).is_ok());
    }

    #[test]
    fn a_refusal_needs_bpf_among_the_active_security_modules() {
        // Debian 13's list, and Ubuntu 24.04's, where the refusal attached and
        // never ran.
        assert!(
            refusal_can_run("lockdown,capability,landlock,yama,apparmor,tomoyo,bpf,ipe,ima,evm\n")
                .is_ok()
        );
        let refused =
            refusal_can_run("lockdown,capability,landlock,yama,apparmor\n").expect_err("no bpf");
        assert!(
            refused
                .message
                .contains("lockdown,capability,landlock,yama,apparmor"),
            "{}",
            refused.message
        );
        assert!(refusal_can_run("").is_err());
        assert!(refusal_can_run("bpfx,lockdown").is_err());
    }
}
