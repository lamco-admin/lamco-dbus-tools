//! Flatpak's grants, read from its files: Each installation's applications,
//! their metadata and their runtime's, and the overrides, merged in the
//! order Flatpak merges them, then the proxy options Flatpak builds from
//! the result when it runs the application.

use std::collections::BTreeMap;
use std::path::PathBuf;

use serde::Serialize;

use crate::sandbox::keyfile::KeyFile;

/// A name's level in a bus policy group: `none`, `see`, `talk` or `own`.
pub(crate) type Policy = BTreeMap<String, String>;

/// What one layer, or the merge of them, says about the buses.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub(crate) struct Context {
    /// Each socket a layer named, granted or, written `!socket`, taken away.
    pub sockets: BTreeMap<String, bool>,
    pub session: Policy,
    pub system: Policy,
}

impl Context {
    pub(crate) fn of(kf: &KeyFile) -> Self {
        let mut c = Self::default();
        for s in kf.list("Context", "sockets") {
            match s.strip_prefix('!') {
                Some(off) => c.sockets.insert(off.to_owned(), false),
                None => c.sockets.insert(s, true),
            };
        }
        for (group, into) in [
            ("Session Bus Policy", &mut c.session),
            ("System Bus Policy", &mut c.system),
        ] {
            for (k, v) in kf.group(group).unwrap_or_default() {
                into.insert(k.clone(), v.clone());
            }
        }
        c
    }

    /// `later` merged over this one: A later layer's word on a socket or a
    /// name wins.
    pub(crate) fn merge(&mut self, later: &Self) {
        self.sockets
            .extend(later.sockets.iter().map(|(k, v)| (k.clone(), *v)));
        self.session
            .extend(later.session.iter().map(|(k, v)| (k.clone(), v.clone())));
        self.system
            .extend(later.system.iter().map(|(k, v)| (k.clone(), v.clone())));
    }

    pub(crate) fn socket(&self, name: &str) -> bool {
        self.sockets.get(name).copied().unwrap_or(false)
    }
}

/// One place applications are installed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct Installation {
    /// `user`, `system`, or the id of an extra system installation.
    pub id: String,
    pub path: PathBuf,
    pub system: bool,
}

/// Where Flatpak installs: The user's, the system's, and any extra system
/// installation named in `/etc/flatpak/installations.d`.
pub(crate) fn installations() -> Vec<Installation> {
    let mut out = Vec::new();
    let data = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")));
    if let Some(d) = data {
        out.push(Installation {
            id: "user".to_owned(),
            path: d.join("flatpak"),
            system: false,
        });
    }
    let system = std::env::var_os("FLATPAK_SYSTEM_DIR")
        .map_or_else(|| PathBuf::from("/var/lib/flatpak"), PathBuf::from);
    out.push(Installation {
        id: "system".to_owned(),
        path: system,
        system: true,
    });
    if let Ok(dir) = std::fs::read_dir("/etc/flatpak/installations.d") {
        let mut confs: Vec<PathBuf> = dir
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|x| x == "conf"))
            .collect();
        confs.sort();
        for c in confs {
            let Some(kf) = KeyFile::read(&c) else {
                continue;
            };
            for (group, _) in &kf.groups {
                if let Some(id) = group
                    .strip_prefix("Installation \"")
                    .and_then(|g| g.strip_suffix('"'))
                    && let Some(path) = kf.get(group, "Path")
                {
                    out.push(Installation {
                        id: id.to_owned(),
                        path: PathBuf::from(path),
                        system: true,
                    });
                }
            }
        }
    }
    out
}

/// One layer of an application's grant, where it came from, and what it said.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct Layer {
    pub source: String,
    pub path: PathBuf,
    pub context: Context,
}

/// One installed application with its grant.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct App {
    pub id: String,
    pub installation: String,
    /// The default arch and branch, from the `current` link.
    pub arch: String,
    pub branch: String,
    pub runtime: Option<String>,
    /// In the order they're merged: The runtime, the application, the
    /// system's overrides for all and for it, the user's for all and for it.
    pub layers: Vec<Layer>,
    pub effective: Context,
}

/// The metadata of the deployed runtime `id/arch/branch`, found in any
/// installation, the application's own first.
fn runtime_metadata(runtime: &str, first: &Installation, all: &[Installation]) -> Option<PathBuf> {
    std::iter::once(first)
        .chain(all.iter())
        .map(|i| i.path.join("runtime").join(runtime).join("active/metadata"))
        .find(|p| p.exists())
}

fn layer(source: &str, path: PathBuf) -> Option<Layer> {
    let kf = KeyFile::read(&path)?;
    Some(Layer {
        source: source.to_owned(),
        context: Context::of(&kf),
        path,
    })
}

/// The application `id` as installed in `inst`, with its grant merged.
pub(crate) fn app(inst: &Installation, id: &str, all: &[Installation]) -> Option<App> {
    let base = inst.path.join("app").join(id);
    let current = std::fs::read_link(base.join("current")).ok()?;
    let mut parts = current.iter().map(|p| p.to_string_lossy().into_owned());
    let (arch, branch) = (parts.next()?, parts.next()?);
    let meta = base.join(&arch).join(&branch).join("active/metadata");
    let kf = KeyFile::read(&meta)?;
    let runtime = kf.get("Application", "runtime").map(str::to_owned);
    let mut layers = Vec::new();
    if let Some(r) = &runtime
        && let Some(p) = runtime_metadata(r, inst, all)
        && let Some(l) = layer("runtime", p)
    {
        layers.push(l);
    }
    layers.push(Layer {
        source: "application".to_owned(),
        path: meta,
        context: Context::of(&kf),
    });
    let user = all.iter().find(|i| i.id == "user");
    let mut overrides = Vec::new();
    if inst.system {
        overrides.push((
            "system override for all",
            inst.path.join("overrides/global"),
        ));
        overrides.push(("system override", inst.path.join("overrides").join(id)));
    }
    if let Some(u) = user {
        overrides.push(("user override for all", u.path.join("overrides/global")));
        overrides.push(("user override", u.path.join("overrides").join(id)));
    }
    for (source, path) in overrides {
        if let Some(l) = layer(source, path) {
            layers.push(l);
        }
    }
    let mut effective = Context::default();
    for l in &layers {
        effective.merge(&l.context);
    }
    Some(App {
        id: id.to_owned(),
        installation: inst.id.clone(),
        arch,
        branch,
        runtime,
        layers,
        effective,
    })
}

/// Every application of every installation.
pub(crate) fn apps() -> Vec<App> {
    let all = installations();
    let mut out = Vec::new();
    for inst in &all {
        let Ok(dir) = std::fs::read_dir(inst.path.join("app")) else {
            continue;
        };
        let mut ids: Vec<String> = dir
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        ids.sort();
        for id in ids {
            if let Some(a) = app(inst, &id, &all) {
                out.push(a);
            }
        }
    }
    out
}

/// Which bus.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Bus {
    Session,
    System,
}

/// How an application meets a bus when it runs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Reach {
    /// The real socket, with no filter: Everything the user may do.
    Whole,
    /// Through the proxy, with these options.
    Filtered(Vec<String>),
    /// No bus at all.
    None,
}

/// What Flatpak gives the application on `bus` when it runs it, as
/// `flatpak-run-dbus.c` and `flatpak_context_add_bus_filters` build it: The
/// real socket when the grant names it, otherwise the proxy with `--filter`,
/// on the session bus the application's own names and the portals' rules,
/// and each name with a level above none. The system bus gets a proxy only
/// when its policy names something.
pub(crate) fn reach(app: &App, bus: Bus) -> Reach {
    let (socket, policy) = match bus {
        Bus::Session => ("session-bus", &app.effective.session),
        Bus::System => ("system-bus", &app.effective.system),
    };
    if app.effective.socket(socket) {
        return Reach::Whole;
    }
    if bus == Bus::System && policy.is_empty() {
        return Reach::None;
    }
    let mut args = vec!["--filter".to_owned()];
    if bus == Bus::Session {
        args.push(format!("--own={}.*", app.id));
        args.push(format!("--own=org.mpris.MediaPlayer2.{}.*", app.id));
    }
    for (name, level) in policy {
        if matches!(level.as_str(), "see" | "talk" | "own") {
            args.push(format!("--{level}={name}"));
        }
    }
    if bus == Bus::Session {
        args.push("--call=org.freedesktop.portal.*=*".to_owned());
        args.push("--broadcast=org.freedesktop.portal.*=@/org/freedesktop/portal/*".to_owned());
    }
    Reach::Filtered(args)
}

/// What `flatpak info --show-permissions APPID` says of the buses, when
/// Flatpak is installed, to hold this reading to.
pub(crate) fn flatpak_says(app: &App) -> Option<Result<Context, String>> {
    let mut cmd = std::process::Command::new("flatpak");
    cmd.arg("info").arg("--show-permissions");
    cmd.arg(if app.installation == "user" {
        "--user".to_owned()
    } else if app.installation == "system" {
        "--system".to_owned()
    } else {
        format!("--installation={}", app.installation)
    });
    cmd.arg(format!("{}//{}", app.id, app.branch));
    let out = cmd.output().ok()?;
    if !out.status.success() {
        return Some(Err(String::from_utf8_lossy(&out.stderr).trim().to_owned()));
    }
    Some(Ok(Context::of(&KeyFile::parse(&String::from_utf8_lossy(
        &out.stdout,
    )))))
}

/// The bus parts of two readings, the same or not: The two sockets and both
/// policies.
pub(crate) fn same_on_the_buses(a: &Context, b: &Context) -> bool {
    let sockets = |c: &Context| {
        (
            c.sockets.get("session-bus").copied(),
            c.sockets.get("system-bus").copied(),
        )
    };
    sockets(a) == sockets(b) && a.session == b.session && a.system == b.system
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn write(path: &Path, text: &str) {
        std::fs::create_dir_all(path.parent().expect("a parent")).expect("made");
        std::fs::write(path, text).expect("written");
    }

    #[test]
    fn the_layers_merge_in_flatpaks_order_and_the_proxy_options_follow() {
        let root = std::env::temp_dir().join(format!("lamco-flatpak-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let sys = Installation {
            id: "system".to_owned(),
            path: root.join("system"),
            system: true,
        };
        let user = Installation {
            id: "user".to_owned(),
            path: root.join("user"),
            system: false,
        };
        let app_dir = sys.path.join("app/org.example.Editor");
        write(
            &app_dir.join("x86_64/stable/active/metadata"),
            "[Application]\nname=org.example.Editor\nruntime=org.example.Platform/x86_64/48\n\n[Context]\nsockets=wayland;\n\n\
             [Session Bus Policy]\norg.gtk.vfs.*=talk\norg.freedesktop.FileManager1=talk\norg.freedesktop.secrets=talk\n",
        );
        std::fs::create_dir_all(&app_dir).expect("made");
        std::os::unix::fs::symlink("x86_64/stable", app_dir.join("current")).expect("linked");
        write(
            &sys.path
                .join("runtime/org.example.Platform/x86_64/48/active/metadata"),
            "[Runtime]\nname=org.example.Platform\n\n[Session Bus Policy]\norg.example.FromRuntime=see\n",
        );
        write(
            &sys.path.join("overrides/global"),
            "[System Bus Policy]\norg.freedesktop.UPower=talk\n",
        );
        write(
            &user.path.join("overrides/org.example.Editor"),
            "[Session Bus Policy]\norg.freedesktop.secrets=none\n",
        );
        let all = [user.clone(), sys.clone()];
        let a = app(&sys, "org.example.Editor", &all).expect("read");
        let sources: Vec<&str> = a.layers.iter().map(|l| l.source.as_str()).collect();
        assert_eq!(
            sources,
            [
                "runtime",
                "application",
                "system override for all",
                "user override"
            ]
        );
        assert_eq!(
            a.effective
                .session
                .get("org.freedesktop.secrets")
                .map(String::as_str),
            Some("none"),
            "the user's override wins"
        );
        assert_eq!(
            a.effective
                .session
                .get("org.example.FromRuntime")
                .map(String::as_str),
            Some("see")
        );
        let Reach::Filtered(args) = reach(&a, Bus::Session) else {
            panic!("a proxy")
        };
        assert_eq!(
            args,
            [
                "--filter",
                "--own=org.example.Editor.*",
                "--own=org.mpris.MediaPlayer2.org.example.Editor.*",
                "--see=org.example.FromRuntime",
                "--talk=org.freedesktop.FileManager1",
                "--talk=org.gtk.vfs.*",
                "--call=org.freedesktop.portal.*=*",
                "--broadcast=org.freedesktop.portal.*=@/org/freedesktop/portal/*",
            ]
        );
        assert_eq!(
            reach(&a, Bus::System),
            Reach::Filtered(vec![
                "--filter".to_owned(),
                "--talk=org.freedesktop.UPower".to_owned()
            ])
        );
        write(
            &user.path.join("overrides/global"),
            "[Context]\nsockets=session-bus;\n",
        );
        let a = app(&sys, "org.example.Editor", &all).expect("read");
        assert_eq!(reach(&a, Bus::Session), Reach::Whole);
        let _ = std::fs::remove_dir_all(&root);
    }
}
