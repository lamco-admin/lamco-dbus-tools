//! `dbussee audit collect`: Everything a policy and exposure audit reads,
//! from files under a root, and what a live bus adds.
//!
//! Layer 0: The bus's policy as each implementation reads it, service
//! files, units and their hardening scores, polkit's actions and rules,
//! `AppArmor`'s D-Bus rules, whether `SELinux` is on. Layer 1 when a bus is
//! there: Who owns each name, and the process and unit behind it.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::audit::polkit::{self, Action, RulesFile, Unreadable};
use crate::audit::services::{self, ServiceFile, Unit};
use crate::policy::eval::{self, Message, Peer, Type};
use crate::policy::grammar::{self, Files, Implementation, Kind, Policy};

/// Which bus.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Which {
    System,
    Session,
}

/// One profile's D-Bus rules.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Profile {
    pub path: PathBuf,
    pub rules: Vec<String>,
}

/// A name's owner on the live bus.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Owner {
    pub name: String,
    pub unique: String,
    pub pid: Option<u32>,
    /// The unit its process is in, from `/proc/PID/cgroup`.
    pub unit: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct Collection {
    pub root: PathBuf,
    pub bus: Which,
    pub policies: Vec<Policy>,
    pub services: Vec<ServiceFile>,
    pub units: Vec<Unit>,
    pub analyze_version: Option<String>,
    pub actions: Vec<Action>,
    pub rules: Vec<RulesFile>,
    pub unreadable: Vec<Unreadable>,
    pub apparmor: Vec<Profile>,
    pub selinux: bool,
    pub live: Option<Vec<Owner>>,
    pub live_not: Option<String>,
}

/// The configuration file a bus starts from.
fn root_config(root: &Path, bus: Which) -> PathBuf {
    let name = match bus {
        Which::System => "system.conf",
        Which::Session => "session.conf",
    };
    let usr = root.join("usr/share/dbus-1").join(name);
    if usr.exists() {
        usr
    } else {
        root.join("etc/dbus-1").join(name)
    }
}

fn apparmor(root: &Path) -> Vec<Profile> {
    fn walk(dir: &Path, out: &mut Vec<Profile>, depth: u32) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        let mut paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
        paths.sort();
        for p in paths {
            if p.is_dir() {
                if depth < 3 {
                    walk(&p, out, depth + 1);
                }
            } else if let Ok(text) = std::fs::read_to_string(&p) {
                let rules: Vec<String> = crate::sandbox::snap::rules(&text)
                    .into_iter()
                    .map(|r| r.text)
                    .collect();
                if !rules.is_empty() {
                    out.push(Profile { path: p, rules });
                }
            }
        }
    }
    let mut out = Vec::new();
    walk(&root.join("etc/apparmor.d"), &mut out, 0);
    out
}

fn unit_of_pid(pid: u32) -> Option<String> {
    let text = std::fs::read_to_string(format!("/proc/{pid}/cgroup")).ok()?;
    let path = text.lines().find_map(|l| l.strip_prefix("0::"))?;
    path.rsplit('/')
        .find(|s| {
            std::path::Path::new(s)
                .extension()
                .is_some_and(|x| x == "service" || x == "scope")
        })
        .map(str::to_owned)
}

async fn live(bus: Which) -> Result<Vec<Owner>, String> {
    let target = match bus {
        Which::System => crate::transport::bus::Target::System,
        Which::Session => crate::transport::bus::Target::Session,
    };
    let b = crate::transport::bus::Bus::connect(target)
        .await
        .map_err(|f| f.to_string())?;
    let mut out = Vec::new();
    for n in b.names().await.map_err(|f| f.to_string())? {
        if n.starts_with(':') || n == "org.freedesktop.DBus" {
            continue;
        }
        let Ok(unique) = b.owner(&n).await else {
            continue;
        };
        let pid = b.pid(&unique).await.ok();
        out.push(Owner {
            unit: pid.and_then(unit_of_pid),
            name: n,
            unique,
            pid,
        });
    }
    Ok(out)
}

/// Collects under `root`, and from the live bus when `ask_bus`.
pub(crate) fn collect(root: &Path, bus: Which, ask_bus: bool, score: bool) -> Collection {
    let accounts = Files(root.to_owned());
    let config = root_config(root, bus);
    let policies = [Implementation::Daemon, Implementation::Broker]
        .map(|i| grammar::read(&config, i, &accounts, root))
        .to_vec();
    let dirs = match bus {
        Which::System => services::SYSTEM_SERVICE_DIRS,
        Which::Session => services::SESSION_SERVICE_DIRS,
    };
    let services = services::service_files(root, dirs);
    let wanted: Vec<String> = services
        .iter()
        .filter_map(|s| s.systemd_service.clone())
        .collect();
    let mut units = if bus == Which::System {
        services::units(root, &wanted)
    } else {
        Vec::new()
    };
    if score {
        services::score(&mut units, root);
    }
    let (actions, mut unreadable) = polkit::actions(root);
    let (rules, u2) = polkit::rules(root);
    unreadable.extend(u2);
    let (live, live_not) = if ask_bus && root == Path::new("/") {
        match tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|e| e.to_string())
            .and_then(|rt| rt.block_on(live(bus)))
        {
            Ok(v) => (Some(v), None),
            Err(why) => (None, Some(why)),
        }
    } else {
        (
            None,
            Some(
                if ask_bus {
                    "a copy of a machine was read, not this one"
                } else {
                    "asked not to ask the bus"
                }
                .to_owned(),
            ),
        )
    };
    Collection {
        root: root.to_owned(),
        bus,
        policies,
        services,
        analyze_version: if score {
            services::analyze_version()
        } else {
            None
        },
        units,
        actions,
        rules,
        unreadable,
        apparmor: apparmor(root),
        selinux: root.join("sys/fs/selinux/enforce").exists()
            || (root == Path::new("/") && Path::new("/sys/fs/selinux/enforce").exists()),
        live,
        live_not,
    }
}

/// What every user may do with a name, as an implementation decides.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Reach {
    pub implementation: Implementation,
    /// Every method of every interface.
    pub call_whole: bool,
    /// The interfaces a rule opens to every user, when not the whole name.
    pub call_interfaces: Vec<String>,
    pub own: bool,
    /// The rule that decided the whole-name call, by place.
    pub call_rule: Option<String>,
}

/// One row of the per-name table.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct Row {
    pub name: String,
    pub service_file: Option<PathBuf>,
    pub exec: Option<String>,
    /// As whom it runs: The service file's or the unit's user, `root`
    /// otherwise, `dynamic` for a unit with `DynamicUser=`.
    pub runs_as: Option<String>,
    pub unit: Option<String>,
    pub exposure: Option<f64>,
    pub exposure_label: Option<String>,
    pub policy_files: Vec<PathBuf>,
    pub reach: Vec<Reach>,
    pub actions: Vec<String>,
    /// The loosest implicit authorization for an active local user among
    /// its actions.
    pub loosest_active: Option<String>,
    pub owner: Option<Owner>,
}

impl Row {
    /// Whether the two implementations give every user different reach.
    pub(crate) fn differs(&self) -> bool {
        match self.reach.as_slice() {
            [a, b] => {
                a.call_whole != b.call_whole
                    || a.own != b.own
                    || a.call_interfaces != b.call_interfaces
            }
            _ => false,
        }
    }
}

/// A user no rule names, for what every user may do.
pub(crate) fn anyone() -> Peer {
    Peer {
        user: "lamco-audit-anyone".to_owned(),
        groups: Vec::new(),
        at_console: Some(false),
        names: Vec::new(),
    }
}

fn names_in(p: &Policy) -> BTreeSet<String> {
    p.blocks
        .iter()
        .flat_map(|b| &b.rules)
        .flat_map(|r| {
            ["own", "own_prefix", "send_destination", "receive_sender"]
                .into_iter()
                .filter_map(|k| r.get(k))
        })
        .filter(|n| *n != "*" && !n.starts_with(':'))
        .map(str::to_owned)
        .collect()
}

fn reach_of(p: &Policy, name: &str) -> Reach {
    let who = anyone();
    let owns = [name.to_owned()];
    let probe = Message {
        kind: Type::MethodCall,
        destination: Some(name.to_owned()),
        path: Some("/io/lamco/Audit/Any".to_owned()),
        interface: Some("io.lamco.Audit.Any".to_owned()),
        member: Some("Any".to_owned()),
        fds: 0,
    };
    let whole = eval::may_send(p, &who, &probe, Some(&owns));
    let mut interfaces: BTreeSet<String> = BTreeSet::new();
    if !whole.allowed {
        for r in p
            .blocks
            .iter()
            .filter(|b| b.dropped.is_none())
            .flat_map(|b| &b.rules)
        {
            if r.allow
                && r.kind == Kind::Send
                && r.get("send_destination") == Some(name)
                && let Some(i) = r.get("send_interface")
            {
                let m = Message {
                    interface: Some(i.to_owned()),
                    member: Some(r.get("send_member").unwrap_or("Any").to_owned()),
                    path: r.get("send_path").map(str::to_owned).or(probe.path.clone()),
                    ..probe.clone()
                };
                if eval::may_send(p, &who, &m, Some(&owns)).allowed {
                    interfaces.insert(i.to_owned());
                }
            }
        }
    }
    Reach {
        implementation: p.implementation,
        call_whole: whole.allowed,
        call_interfaces: interfaces.into_iter().collect(),
        own: eval::may_own(p, &who, name).allowed,
        call_rule: whole.by.map(|r| r.place()),
    }
}

/// The per-name table: Every name a service file, a unit, a policy rule or
/// the live bus gives.
pub(crate) fn table(c: &Collection) -> Vec<Row> {
    let mut names: BTreeSet<String> = BTreeSet::new();
    names.extend(c.services.iter().filter_map(|s| s.name.clone()));
    names.extend(c.units.iter().filter_map(|u| u.bus_name.clone()));
    for p in &c.policies {
        names.extend(names_in(p));
    }
    if let Some(l) = &c.live {
        names.extend(l.iter().map(|o| o.name.clone()));
    }
    names
        .into_iter()
        .map(|name| {
            let svc = c
                .services
                .iter()
                .find(|s| s.name.as_deref() == Some(name.as_str()));
            let unit = svc
                .and_then(|s| s.systemd_service.as_deref())
                .and_then(|u| services::unit_for(&c.units, u))
                .or_else(|| {
                    c.units
                        .iter()
                        .find(|u| u.bus_name.as_deref() == Some(name.as_str()))
                });
            let runs_as = svc.and_then(|s| s.user.clone()).or_else(|| {
                unit.map(|u| {
                    if u.dynamic_user {
                        "dynamic".to_owned()
                    } else {
                        u.user.clone().unwrap_or_else(|| "root".to_owned())
                    }
                })
            });
            let policy_files: BTreeSet<PathBuf> = c
                .policies
                .first()
                .into_iter()
                .flat_map(|p| p.blocks.iter().flat_map(|b| &b.rules))
                .filter(|r| {
                    ["own", "own_prefix", "send_destination", "receive_sender"]
                        .iter()
                        .any(|k| r.get(k) == Some(name.as_str()))
                })
                .map(|r| r.file.clone())
                .collect();
            let prefix = format!("{}.", name.to_lowercase());
            let actions: Vec<&Action> = c
                .actions
                .iter()
                .filter(|a| a.id.to_lowercase().starts_with(&prefix))
                .collect();
            let loosest_active = actions
                .iter()
                .map(|a| a.allow_active.as_deref())
                .max_by_key(|v| polkit::looseness(*v))
                .flatten()
                .map(str::to_owned);
            Row {
                service_file: svc.map(|s| s.path.clone()),
                exec: svc.and_then(|s| s.exec.clone()),
                runs_as,
                unit: unit.map(|u| u.name.clone()),
                exposure: unit.and_then(|u| u.exposure),
                exposure_label: unit.and_then(|u| u.exposure_label.clone()),
                policy_files: policy_files.into_iter().collect(),
                reach: c.policies.iter().map(|p| reach_of(p, &name)).collect(),
                actions: actions.iter().map(|a| a.id.clone()).collect(),
                loosest_active,
                owner: c
                    .live
                    .as_ref()
                    .and_then(|l| l.iter().find(|o| o.name == name).cloned()),
                name,
            }
        })
        .collect()
}
