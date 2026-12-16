//! `dbustell`: The commands that read a stored capture. No bus is touched.

use std::path::PathBuf;
use std::process::ExitCode;

use clap::{CommandFactory, FromArgMatches, Parser, Subcommand, ValueEnum};

use crate::capture;
use crate::capture::CaptureSink;
use crate::layer::Program;
use crate::lens::health;
use crate::mechanism::messages::Bodies;
use crate::program::{EXIT_FAILED, EXIT_OK, Flags, run_help, usage_error};

/// What `timing` groups by.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
enum ByChoice {
    /// Destination and method together
    Both,
    Method,
    Destination,
}

/// How much of each message body an import keeps.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
enum BodiesChoice {
    Length,
    Hash,
    Decoded,
    Raw,
}

#[derive(Debug, Parser)]
#[command(disable_help_subcommand = true)]
struct Tell {
    #[command(flatten)]
    flags: Flags,
    #[command(subcommand)]
    action: Option<Action>,
}

#[derive(Debug, Subcommand)]
enum Action {
    /// What a capture examined, what it showed, and its findings
    Health {
        /// A capture file, or `-` for standard input
        capture: PathBuf,
        #[arg(
            long,
            value_name = "PATH",
            help = "Also write the findings as a JUnit report to this file"
        )]
        junit: Option<PathBuf>,
    },
    /// The findings of a capture, each with its identifier
    Findings {
        /// A capture file, or `-` for standard input
        capture: PathBuf,
        #[arg(
            long,
            value_name = "PATH",
            help = "Also write the findings as a JUnit report to this file"
        )]
        junit: Option<PathBuf>,
    },
    /// Two captures compared: What differs in what lasts
    Compare {
        /// The earlier capture
        before: PathBuf,
        /// The later capture
        after: PathBuf,
        /// Also compare each method's median time
        #[arg(long)]
        timing: bool,
        #[arg(
            long,
            value_name = "PATH",
            help = "Also write the differences as a JUnit report to this file"
        )]
        junit: Option<PathBuf>,
    },
    /// How long calls took: Each call paired with its answer, as distributions by destination and method
    Timing {
        /// A capture file, or `-` for standard input
        capture: PathBuf,
        /// What to group the figures by
        #[arg(long, value_enum, default_value_t = ByChoice::Both)]
        by: ByChoice,
        /// The most groups to show, the slowest first
        #[arg(long, default_value_t = 20, value_name = "N")]
        top: usize,
        /// The acts dbusdo --out wrote of the same calls: Then each call's three legs
        #[arg(long, value_name = "PATH", conflicts_with_all = ["max_p99", "junit"])]
        caller: Option<PathBuf>,
        /// With --caller and a recording made with --kernel: Split each call at every socket it crossed, the bus's time apart from the service's
        #[arg(long, requires = "caller")]
        split: bool,
        /// Fail when any group's 99th percentile is over this many milliseconds
        #[arg(long, value_name = "MS")]
        max_p99: Option<f64>,
        #[arg(
            long,
            value_name = "PATH",
            requires = "max_p99",
            help = "Also write each group against the limit as a JUnit report to this file"
        )]
        junit: Option<PathBuf>,
    },
    /// A policy and exposure audit of a collection, against a baseline when given one
    Audit {
        /// What dbussee audit collect --out wrote
        collection: PathBuf,
        /// An earlier collection: Then each finding is new, unchanged or absent, and what changed is listed
        #[arg(long, value_name = "PATH")]
        baseline: Option<PathBuf>,
        /// Write the findings as SARIF 2.1.0 to this file
        #[arg(long, value_name = "PATH")]
        sarif: Option<PathBuf>,
    },
    /// May this user send that, or own that, by a collection's policy: The verdict on each implementation and the rule
    Policy {
        /// What dbussee audit collect --out wrote
        collection: PathBuf,
        /// The user who sends or owns
        #[arg(long, value_name = "NAME")]
        user: String,
        /// One of its groups; repeat for more
        #[arg(long = "group", value_name = "NAME")]
        groups: Vec<String>,
        /// A call: DEST INTERFACE|- MEMBER [PATH]
        #[arg(long, num_args = 3..=4, value_names = ["DEST", "INTERFACE", "MEMBER", "PATH"])]
        call: Option<Vec<String>>,
        /// A name to own
        #[arg(long, value_name = "NAME")]
        own: Option<String>,
    },
    /// A sandbox inventory's findings, and with a recording of the same time, what each running application used
    Sandbox {
        /// The inventory dbussee sandbox list --out wrote
        inventory: PathBuf,
        /// A recording of the same time: Then which granted names each running application called
        #[arg(long, value_name = "PATH")]
        traffic: Option<PathBuf>,
    },
    /// What changed between two descriptions of a service's interfaces, and whether it breaks an old client
    Drift {
        /// The old description: An introspection XML file, or what dbussee introspect --out wrote
        old: PathBuf,
        /// The new one, in either form
        new: PathBuf,
        /// The service, in a capture of several
        #[arg(long, value_name = "NAME")]
        service: Option<String>,
        /// Compare the objects too, which two readings of one service on one machine can: Objects such as sessions differ from machine to machine
        #[arg(long)]
        objects: bool,
        /// Also write each change as a `JUnit` report, a breaking one failing
        #[arg(long, value_name = "PATH")]
        junit: Option<PathBuf>,
    },
    /// The calls still waiting for a reply when the capture ended, and who waits on whom
    Pending {
        /// A capture file, or `-` for standard input
        capture: PathBuf,
    },
    /// Each start of a service: When it was asked for, began and took its name, or why it failed
    Activation {
        /// A capture file, or `-` for standard input
        capture: PathBuf,
    },
    /// Who held each name and when, and which changed hands or were lost
    Names {
        /// A capture file, or `-` for standard input
        capture: PathBuf,
    },
    /// Errors by name, sender and the call they answered, the bus's own apart
    Errors {
        /// A capture file, or `-` for standard input
        capture: PathBuf,
    },
    /// Signals by sender and kind: How many, how often, and storms
    Signals {
        /// A capture file, or `-` for standard input
        capture: PathBuf,
        /// The most kinds to show, the busiest first
        #[arg(long, default_value_t = 20, value_name = "N")]
        top: usize,
    },
    /// A capture with its bodies removed and the machine's and users' names replaced
    Scrub {
        /// A capture file, or `-` for standard input
        capture: PathBuf,
        /// Write the scrubbed capture to this file. --json prints it
        #[arg(long, value_name = "PATH")]
        out: Option<PathBuf>,
    },
    /// The scrubbed capture and every report of it, in one directory, for a bug report
    Bundle {
        /// A capture file, or `-` for standard input
        capture: PathBuf,
        /// The directory to write, which must not exist yet
        #[arg(long, value_name = "DIR")]
        out: PathBuf,
    },
    /// Read a pcap or pcapng file of D-Bus messages into a capture
    Import {
        /// The file, as `busctl capture`, `dbus-monitor --pcap` or `dbussee record --pcap` write it
        file: PathBuf,
        /// How much of each body to keep
        #[arg(long, value_enum, default_value_t = BodiesChoice::Length)]
        bodies: BodiesChoice,
        /// Write the capture to this file
        #[arg(long, value_name = "PATH")]
        out: Option<PathBuf>,
    },
    /// Write a capture's messages to a pcapng file, for Wireshark and Bustle
    Export {
        /// A capture file, or `-` for standard input
        capture: PathBuf,
        /// The pcapng file to write
        #[arg(long, value_name = "PATH")]
        out: PathBuf,
    },
    /// Every command in detail, or one command or group in full
    Help {
        /// A command or a group of commands
        topic: Vec<String>,
    },
}

pub(crate) fn command() -> clap::Command {
    Tell::command()
}

/// The commands that read the stage 7 and 8 captures: Sandboxes, audits
/// and policy questions.
fn audits(line: &Tell) -> Option<ExitCode> {
    match &line.action {
        Some(Action::Sandbox { inventory, traffic }) => {
            Some(sandbox(&line.flags, inventory, traffic.as_deref()))
        }
        Some(Action::Audit {
            collection,
            baseline,
            sarif,
        }) => Some(audit(
            &line.flags,
            collection,
            baseline.as_deref(),
            sarif.as_deref(),
        )),
        Some(Action::Policy {
            collection,
            user,
            groups,
            call,
            own,
        }) => Some(policy(
            &line.flags,
            collection,
            user,
            groups,
            call.as_deref(),
            own.as_deref(),
        )),
        _ => None,
    }
}

pub(crate) fn run() -> ExitCode {
    let matches = crate::program::parser(Program::Tell).get_matches();
    let line = match Tell::from_arg_matches(&matches) {
        Ok(line) => line,
        Err(error) => error.exit(),
    };
    if let Some(code) = audits(&line) {
        return code;
    }
    let (path, findings_only, junit) = match &line.action {
        None => {
            return usage_error(
                &line.flags,
                "dbustell was given no command. Run `dbustell help` for the commands of this version.",
            );
        }
        Some(Action::Help { topic }) => {
            return match run_help(Program::Tell, topic) {
                Ok(()) => ExitCode::from(EXIT_OK),
                Err(message) => usage_error(&line.flags, &message),
            };
        }
        Some(Action::Scrub { capture, out }) => return scrub(&line.flags, capture, out.as_ref()),
        Some(Action::Bundle { capture, out }) => return bundle(&line.flags, capture, out),
        Some(Action::Import { file, bodies, out }) => {
            return import(&line.flags, file, *bodies, out.as_ref());
        }
        Some(Action::Export { capture, out }) => return export(&line.flags, capture, out),
        Some(Action::Timing {
            capture,
            caller: Some(acts),
            split,
            ..
        }) => return legs(&line.flags, capture, acts, *split),
        Some(Action::Sandbox { .. } | Action::Audit { .. } | Action::Policy { .. }) => {
            unreachable!("answered by audits() above")
        }
        Some(t @ Action::Timing { caller: None, .. }) => return timing_of(&line.flags, t),
        Some(Action::Pending { capture }) => return pending(&line.flags, capture),
        Some(d @ Action::Drift { .. }) => return drift_of(&line.flags, d),
        Some(Action::Activation { capture }) => return activation(&line.flags, capture),
        Some(Action::Names { capture }) => return lens_report(&line.flags, capture, Report::Names),
        Some(Action::Errors { capture }) => {
            return lens_report(&line.flags, capture, Report::Errors);
        }
        Some(Action::Signals { capture, top }) => {
            return lens_report(&line.flags, capture, Report::Signals(*top));
        }
        Some(Action::Compare {
            before,
            after,
            timing,
            junit,
        }) => {
            return compare(&line.flags, before, after, *timing, junit.as_deref());
        }
        Some(Action::Health { capture, junit }) => (capture, false, junit.as_deref()),
        Some(Action::Findings { capture, junit }) => (capture, true, junit.as_deref()),
    };
    // A document that isn't a capture this build reads is refused whole, as a
    // usage error, and never read in part.
    let capture = match capture::read(path) {
        Ok(capture) => capture,
        Err(fault) => return usage_error(&line.flags, &format!("{fault}")),
    };
    let (facts, summary) = health::of(&capture);
    if let Some(junit) = junit {
        let cases: Vec<crate::junit::Case> = summary
            .findings
            .iter()
            .map(|f| crate::junit::Case {
                name: format!("{} {}", f.id, f.title),
                failure: (f.severity == crate::lens::findings::Severity::Problem)
                    .then(|| f.detail.clone()),
            })
            .collect();
        if let Err(error) = crate::junit::write(junit, "dbustell findings", &cases) {
            eprintln!("writing {}: {error}", junit.display());
            return ExitCode::from(EXIT_FAILED);
        }
    }
    if line.flags.json {
        let document = if findings_only {
            serde_json::json!({ "schema_version": "v1", "findings": summary.findings })
        } else {
            serde_json::json!(summary)
        };
        println!(
            "{}",
            serde_json::to_string_pretty(&document).unwrap_or_default()
        );
    } else if findings_only {
        print!("{}", health::findings_text(&summary.findings));
    } else {
        print!("{}", health::text(&facts, &summary));
    }
    ExitCode::from(EXIT_OK)
}

fn import(
    flags: &Flags,
    file: &std::path::Path,
    bodies: BodiesChoice,
    out: Option<&PathBuf>,
) -> ExitCode {
    let bodies = match bodies {
        BodiesChoice::Length => Bodies::Length,
        BodiesChoice::Hash => Bodies::Hash,
        BodiesChoice::Decoded => Bodies::Decoded,
        BodiesChoice::Raw => Bodies::Raw,
    };
    // A file that isn't a D-Bus capture is refused whole, as a usage error.
    let capture = match crate::interchange::import(file, bodies) {
        Ok(capture) => capture,
        Err(why) => return usage_error(flags, &why),
    };
    let sink = CaptureSink {
        json: flags.json,
        out: out.cloned(),
        shareable: false,
    };
    match sink.emit(&capture) {
        Ok(printed) => {
            if !printed && !flags.quiet {
                let detail = capture
                    .dissector("bus-messages")
                    .and_then(|d| d.detail.clone())
                    .unwrap_or_default();
                println!("{detail}");
                if out.is_none() {
                    println!(
                        "Nothing was written: Give `--out <file>` or `--json` to keep the capture."
                    );
                }
            }
            ExitCode::from(EXIT_OK)
        }
        Err(error) => {
            eprintln!("{error:#}");
            ExitCode::from(EXIT_FAILED)
        }
    }
}

fn export(flags: &Flags, path: &std::path::Path, out: &std::path::Path) -> ExitCode {
    let capture = match capture::read(path) {
        Ok(capture) => capture,
        Err(fault) => return usage_error(flags, &format!("{fault}")),
    };
    let done = match crate::interchange::export(&capture, out) {
        Ok(done) => done,
        Err(why) => {
            eprintln!("{why}");
            return ExitCode::from(EXIT_FAILED);
        }
    };
    let mut lines = vec![format!(
        "{} messages written to {}.",
        done.written,
        out.display()
    )];
    if done.no_body > 0 {
        lines.push(format!(
            "{} left out: Their bodies weren't kept as bytes. Record with `--bodies raw` to export every message.",
            done.no_body
        ));
    }
    if done.no_header > 0 {
        lines.push(format!(
            "{} left out: Their records don't hold a whole header.",
            done.no_header
        ));
    }
    if done.fields_left_out > 0 {
        lines.push(format!(
            "{} header fields of a type this build doesn't know were left out.",
            done.fields_left_out
        ));
    }
    if done.had_file_beside {
        lines.push(
            "The recording also wrote a pcapng file beside it, with the bytes exactly as the bus sent them.".to_owned(),
        );
    }
    lines.push(format!("Stamps: {}", done.stamps));
    if flags.json {
        let document = serde_json::json!({
            "schema_version": "v1",
            "written": done.written,
            "left_out_no_body": done.no_body,
            "left_out_no_header": done.no_header,
            "fields_left_out": done.fields_left_out,
            "file_beside": done.had_file_beside,
            "stamps": done.stamps,
        });
        println!("{document}");
    } else if !flags.quiet {
        println!("{}", lines.join("\n"));
    }
    // Writing nothing of a capture that holds messages isn't an export.
    let held = capture
        .records
        .iter()
        .any(|r| r.mechanism_id == "bus-messages");
    ExitCode::from(if done.written > 0 || !held {
        EXIT_OK
    } else {
        EXIT_FAILED
    })
}

/// Reads a capture, or says why it can't as a usage error.
fn read_or_refuse(flags: &Flags, path: &std::path::Path) -> Result<capture::Capture, ExitCode> {
    capture::read(path).map_err(|fault| usage_error(flags, &format!("{fault}")))
}

/// `dbustell timing` without `--caller`.
fn timing_of(flags: &Flags, action: &Action) -> ExitCode {
    let Action::Timing {
        capture,
        by,
        top,
        max_p99,
        junit,
        ..
    } = action
    else {
        unreachable!("only a timing action is given here")
    };
    let limit = Limit {
        max_p99_ms: *max_p99,
        junit: junit.as_deref(),
    };
    timing(flags, capture, *by, *top, &limit)
}

/// A limit on the 99th percentile, and where to report each group against it.
struct Limit<'a> {
    max_p99_ms: Option<f64>,
    junit: Option<&'a std::path::Path>,
}

/// Each group checked against the limit: Its name, its 99th percentile, how
/// many calls were answered, and whether it's over.
fn against_limit(
    rows: &[crate::lens::calls::Row],
    limit_ns: u64,
) -> Vec<(String, u64, usize, bool)> {
    rows.iter()
        .filter_map(|r| {
            let d = r.distribution.as_ref()?;
            let name = [r.destination.as_deref(), r.method.as_deref()]
                .into_iter()
                .flatten()
                .collect::<Vec<_>>()
                .join(" ");
            Some((name, d.p99_ns, r.replies + r.errors, d.p99_ns > limit_ns))
        })
        .collect()
}

fn timing(
    flags: &Flags,
    path: &std::path::Path,
    by: ByChoice,
    top: usize,
    limit: &Limit<'_>,
) -> ExitCode {
    use crate::lens::calls::{self, By};
    let capture = match read_or_refuse(flags, path) {
        Ok(c) => c,
        Err(code) => return code,
    };
    let traffic = crate::lens::traffic::read(&capture);
    let found = calls::of(&traffic);
    let by = match by {
        ByChoice::Both => By::Both,
        ByChoice::Method => By::Method,
        ByChoice::Destination => By::Destination,
    };
    let rows = calls::rows(&found, by);
    let limit_ns = match limit.max_p99_ms {
        None => None,
        Some(ms) if ms.is_finite() && ms > 0.0 =>
        {
            #[expect(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "a positive, finite number of milliseconds, well inside u64 as nanoseconds"
            )]
            Some((ms * 1_000_000.0).round() as u64)
        }
        Some(ms) => {
            return usage_error(
                flags,
                &format!("`--max-p99 {ms}`: The limit is a number of milliseconds, more than 0"),
            );
        }
    };
    let checked = limit_ns.map(|l| against_limit(&rows, l));
    if let (Some(path), Some(checked)) = (limit.junit, &checked) {
        let cases: Vec<crate::junit::Case> = checked
            .iter()
            .map(|(name, p99, n, over)| crate::junit::Case {
                name: name.clone(),
                failure: over.then(|| {
                    format!(
                        "99th percentile {} over the limit of {} ({n} answered calls)",
                        calls::span(*p99),
                        calls::span(limit_ns.unwrap_or(0))
                    )
                }),
            })
            .collect();
        if let Err(error) = crate::junit::write(path, "dbustell timing", &cases) {
            eprintln!("writing {}: {error}", path.display());
            return ExitCode::from(EXIT_FAILED);
        }
    }
    let over: Vec<&(String, u64, usize, bool)> = checked
        .iter()
        .flatten()
        .filter(|(_, _, _, over)| *over)
        .collect();
    if flags.json {
        let document = serde_json::json!({
            "schema_version": "v1",
            "calls": found.pairs.len(),
            "no_reply_asked": found.no_reply_asked,
            "answers_without_call": found.answers_without_call,
            "posed_as_answers": found.posed.len(),
            "floor_ns": found.floor_ns,
            "clock": traffic.clock.basis(),
            "spans": calls::spans(&traffic),
            "relayed": traffic.relayed,
            "all": calls::overall(&found),
            "groups": rows,
            "max_p99_ns": limit_ns,
            "over_the_limit": over.iter().map(|(name, p99, n, _)| serde_json::json!({ "group": name, "p99_ns": p99, "answered": n })).collect::<Vec<_>>(),
        });
        println!(
            "{}",
            serde_json::to_string_pretty(&document).unwrap_or_default()
        );
    } else if !flags.quiet {
        print!("{}", calls::text(&found, &traffic, by, top));
        if let (Some(l), Some(checked)) = (limit_ns, &checked) {
            println!("{}", limit_text(checked, &over, l));
        }
    }
    if over.is_empty() {
        ExitCode::from(EXIT_OK)
    } else {
        ExitCode::from(EXIT_FAILED)
    }
}

/// What the limit found, as text.
fn limit_text(
    checked: &[(String, u64, usize, bool)],
    over: &[&(String, u64, usize, bool)],
    limit_ns: u64,
) -> String {
    use crate::lens::calls::span;
    let groups = |n: usize| {
        if n == 1 {
            "1 group".to_owned()
        } else {
            format!("{n} groups")
        }
    };
    if over.is_empty() {
        return format!(
            "\n{} with answered calls, each within the limit of {} at the 99th percentile.",
            groups(checked.len()),
            span(limit_ns)
        );
    }
    let mut out = format!(
        "\nOver the limit of {} at the 99th percentile, {} of {}:",
        span(limit_ns),
        over.len(),
        groups(checked.len())
    );
    for (name, p99, n, _) in over {
        let _ = std::fmt::Write::write_fmt(
            &mut out,
            format_args!("\n  {name}: {} ({n} answered calls)", span(*p99)),
        );
    }
    out
}

/// `dbustell drift`.
fn drift_of(flags: &Flags, action: &Action) -> ExitCode {
    let Action::Drift {
        old,
        new,
        service,
        objects,
        junit,
    } = action
    else {
        unreachable!("only a drift action is given here")
    };
    drift(
        flags,
        (old, new),
        service.as_deref(),
        *objects,
        junit.as_deref(),
    )
}

/// One side of a comparison: An introspection XML file, or a capture of
/// `dbussee introspect`. Whether it's a live tree, whose objects compare.
fn description(
    path: &std::path::Path,
    service: Option<&str>,
) -> Result<(Vec<crate::interface::Node>, bool), String> {
    let text =
        std::fs::read_to_string(path).map_err(|e| format!("reading {}: {e}", path.display()))?;
    if text.trim_start().starts_with('<') {
        return crate::interface::parse(&text, "/")
            .map(|p| (p.nodes, false))
            .map_err(|e| format!("{}: {e}", path.display()));
    }
    let capture = capture::read(path).map_err(|f| format!("{f}"))?;
    let nodes = crate::mechanism::interfaces::nodes_of(&capture.records, service);
    if nodes.is_empty() {
        return Err(format!(
            "{} holds no interfaces{}: It's an introspection XML file or what dbussee introspect --out writes",
            path.display(),
            service.map(|s| format!(" of {s}")).unwrap_or_default()
        ));
    }
    Ok((nodes, true))
}

fn drift(
    flags: &Flags,
    (old, new): (&std::path::Path, &std::path::Path),
    service: Option<&str>,
    objects: bool,
    junit: Option<&std::path::Path>,
) -> ExitCode {
    use crate::interface::drift::{Class, compare};
    let ((a, a_live), (b, b_live)) = match (description(old, service), description(new, service)) {
        (Ok(a), Ok(b)) => (a, b),
        (Err(e), _) | (_, Err(e)) => return usage_error(flags, &e),
    };
    if objects && !(a_live && b_live) {
        return usage_error(
            flags,
            "`--objects` compares two live trees: Both sides what dbussee introspect --out wrote",
        );
    }
    let changes = compare(&a, &b, objects);
    let breaking = changes
        .iter()
        .filter(|c| c.class == Class::Breaking)
        .count();
    let title = |id: &str| {
        crate::lens::findings::CATALOG
            .iter()
            .find(|(k, _, _)| *k == id)
            .map_or("", |(_, _, t)| *t)
    };
    let place = |c: &crate::interface::drift::Change| {
        let mut s = c.path.clone().map(|p| format!("{p} ")).unwrap_or_default();
        s.push_str(&c.interface);
        if let Some(m) = &c.member {
            s.push(' ');
            s.push_str(m);
        }
        s
    };
    if let Some(path) = junit {
        let cases: Vec<crate::junit::Case> = if changes.is_empty() {
            vec![crate::junit::Case {
                name: "no changes".to_owned(),
                failure: None,
            }]
        } else {
            changes
                .iter()
                .map(|c| crate::junit::Case {
                    name: format!("{} {}", c.id, place(c)),
                    failure: (c.class == Class::Breaking).then(|| c.detail.clone()),
                })
                .collect()
        };
        if let Err(error) = crate::junit::write(path, "dbustell drift", &cases) {
            eprintln!("writing {}: {error}", path.display());
            return ExitCode::from(EXIT_FAILED);
        }
    }
    if flags.json {
        let rows: Vec<serde_json::Value> = changes
            .iter()
            .map(|c| serde_json::json!({ "id": c.id, "title": title(c.id), "class": c.class, "path": c.path, "interface": c.interface, "member": c.member, "detail": c.detail }))
            .collect();
        let document = serde_json::json!({ "schema_version": "v1", "breaking": breaking, "objects_compared": objects, "changes": rows });
        println!(
            "{}",
            serde_json::to_string_pretty(&document).unwrap_or_default()
        );
    } else if !flags.quiet {
        for class in [Class::Breaking, Class::NewClients, Class::Info] {
            let these: Vec<_> = changes.iter().filter(|c| c.class == class).collect();
            if these.is_empty() {
                continue;
            }
            println!(
                "{}, {}:",
                crate::listen::sentence_case(class.label()),
                these.len()
            );
            for c in these {
                println!("  {} {}: {}", c.id, place(c), c.detail);
            }
        }
        println!(
            "{} changes, {breaking} breaking. {}",
            changes.len(),
            if objects {
                "Objects were compared too."
            } else {
                "Interfaces were compared by name; --objects compares the objects of two live trees too."
            }
        );
    }
    ExitCode::from(if breaking == 0 { EXIT_OK } else { EXIT_FAILED })
}

fn pending(flags: &Flags, path: &std::path::Path) -> ExitCode {
    use crate::lens::pending::{self, LIMITS};
    let capture = match read_or_refuse(flags, path) {
        Ok(c) => c,
        Err(code) => return code,
    };
    let found = pending::of(&capture);
    if flags.json {
        let calls: Vec<serde_json::Value> = found
            .calls
            .iter()
            .map(|c| {
                serde_json::json!({
                    "caller": c.caller, "destination": c.destination, "callee": c.callee,
                    "interface": c.interface, "member": c.member, "path": c.path,
                    "serial": c.serial, "waited_ns": c.waited_ns, "record": c.record,
                })
            })
            .collect();
        let document = serde_json::json!({
            "schema_version": "v1", "messages": found.messages, "pending": calls,
            "chains": found.chains, "cycles": found.cycles, "limits": LIMITS,
        });
        println!(
            "{}",
            serde_json::to_string_pretty(&document).unwrap_or_default()
        );
    } else if !flags.quiet {
        print!(
            "{}",
            pending::text(&found, &crate::lens::bus::read(&capture), None)
        );
    }
    ExitCode::from(EXIT_OK)
}

/// The readings that come straight from a capture's traffic.
#[derive(Clone, Copy)]
enum Report {
    Names,
    Errors,
    Signals(usize),
}

fn lens_report(flags: &Flags, path: &std::path::Path, report: Report) -> ExitCode {
    use crate::lens::{calls, errors, ownership, signals, traffic};
    let capture = match read_or_refuse(flags, path) {
        Ok(c) => c,
        Err(code) => return code,
    };
    let t = traffic::read(&capture);
    let (json, text) = match report {
        Report::Names => {
            let o = ownership::of(&t);
            (
                serde_json::json!({ "schema_version": "v1", "ownership": o }),
                ownership::text(&o),
            )
        }
        Report::Errors => {
            let c = calls::of(&t);
            let mut rows = errors::of(&t, &c);
            errors::join_logs(&mut rows, &capture, &c);
            (
                serde_json::json!({ "schema_version": "v1", "errors": rows }),
                errors::text(&rows, &t),
            )
        }
        Report::Signals(top) => {
            let rows = signals::of(&t);
            (
                serde_json::json!({ "schema_version": "v1", "seconds": t.seconds(), "storm_per_second": signals::STORM_PER_SECOND, "signals": rows }),
                signals::text(&rows, &t, top),
            )
        }
    };
    if flags.json {
        println!(
            "{}",
            serde_json::to_string_pretty(&json).unwrap_or_default()
        );
    } else if !flags.quiet {
        print!("{text}");
    }
    ExitCode::from(EXIT_OK)
}

fn compare(
    flags: &Flags,
    before: &std::path::Path,
    after: &std::path::Path,
    timing: bool,
    junit: Option<&std::path::Path>,
) -> ExitCode {
    use crate::lens::compare;
    let (a, b) = match (read_or_refuse(flags, before), read_or_refuse(flags, after)) {
        (Ok(a), Ok(b)) => (a, b),
        (Err(code), _) | (_, Err(code)) => return code,
    };
    let c = compare::of(&a, &b, timing);
    if let Some(junit) = junit {
        let cases: Vec<crate::junit::Case> = if c.differences.is_empty() {
            vec![crate::junit::Case {
                name: "no differences".to_owned(),
                failure: None,
            }]
        } else {
            c.differences
                .iter()
                .map(|d| crate::junit::Case {
                    name: format!("{} {}", d.kind, d.subject),
                    failure: Some(format!(
                        "{} -> {}",
                        d.before.as_deref().unwrap_or("none"),
                        d.after.as_deref().unwrap_or("none")
                    )),
                })
                .collect()
        };
        if let Err(error) = crate::junit::write(junit, "dbustell compare", &cases) {
            eprintln!("writing {}: {error}", junit.display());
            return ExitCode::from(EXIT_FAILED);
        }
    }
    if flags.json {
        let document = serde_json::json!({ "schema_version": "v1", "comparison": c });
        println!(
            "{}",
            serde_json::to_string_pretty(&document).unwrap_or_default()
        );
    } else if !flags.quiet {
        print!("{}", compare::text(&c, timing));
    }
    ExitCode::from(EXIT_OK)
}

fn scrub(flags: &Flags, path: &std::path::Path, out: Option<&PathBuf>) -> ExitCode {
    let mut capture = match read_or_refuse(flags, path) {
        Ok(c) => c,
        Err(code) => return code,
    };
    let done = crate::scrub::scrub(&mut capture);
    // A scrubbed copy is made to be attached to a report, so it keeps the
    // ordinary mode where a recording of a bus is created readable by its
    // owner only.
    let sink = CaptureSink {
        json: flags.json,
        out: out.cloned(),
        shareable: true,
    };
    match sink.emit(&capture) {
        Ok(printed) => {
            if !printed && !flags.quiet {
                println!("{}", scrub_summary(&done));
                if out.is_none() {
                    println!(
                        "Nothing was written: Give `--out <file>` or `--json` to keep the capture."
                    );
                }
            }
            ExitCode::from(EXIT_OK)
        }
        Err(error) => {
            eprintln!("{error:#}");
            ExitCode::from(EXIT_FAILED)
        }
    }
}

fn scrub_summary(done: &crate::scrub::Scrubbed) -> String {
    format!(
        "Scrubbed: {} bodies and {} byte strings removed; the host name {}; {} user names and {} email addresses \
         replaced in {} strings; the machine's and boot's ids hashed.",
        done.bodies_removed,
        done.bytes_removed,
        if done.host_name {
            "removed"
        } else {
            "wasn't named"
        },
        done.user_names,
        done.emails,
        done.strings_changed
    )
}

/// The reports a bundle holds, each written from the scrubbed capture.
fn bundle_files(capture: &capture::Capture) -> Vec<(&'static str, String)> {
    use crate::lens::{calls, errors, ownership, pending, signals, traffic};
    let (facts, summary) = health::of(capture);
    let t = traffic::read(capture);
    let c = calls::of(&t);
    let mut files = vec![
        ("health.txt", health::text(&facts, &summary)),
        (
            "findings.json",
            serde_json::to_string_pretty(&summary).unwrap_or_default(),
        ),
    ];
    if !t.msgs.is_empty() {
        files.push(("timing.txt", calls::text(&c, &t, calls::By::Both, 50)));
        files.push((
            "pending.txt",
            pending::text(&pending::of_traffic(&t), &facts, None),
        ));
        files.push(("names.txt", ownership::text(&ownership::of(&t))));
        let mut rows = errors::of(&t, &c);
        errors::join_logs(&mut rows, capture, &c);
        files.push(("errors.txt", errors::text(&rows, &t)));
        files.push(("signals.txt", signals::text(&signals::of(&t), &t, 50)));
    }
    files
}

fn write_bundle(
    out: &std::path::Path,
    files: &[(&str, String)],
    capture: &capture::Capture,
) -> std::io::Result<()> {
    std::fs::create_dir_all(out)?;
    for (name, body) in files {
        std::fs::write(out.join(name), body)?;
    }
    let file = std::fs::File::create(out.join("capture.json"))?;
    let mut w = std::io::BufWriter::new(file);
    serde_json::to_writer_pretty(&mut w, capture).map_err(std::io::Error::other)?;
    std::io::Write::write_all(&mut w, b"\n")
}

fn bundle(flags: &Flags, path: &std::path::Path, out: &std::path::Path) -> ExitCode {
    if out.exists() {
        return usage_error(
            flags,
            &format!(
                "{} already exists: A bundle is written to a new directory.",
                out.display()
            ),
        );
    }
    let mut capture = match read_or_refuse(flags, path) {
        Ok(c) => c,
        Err(code) => return code,
    };
    let done = crate::scrub::scrub(&mut capture);
    let mut files = bundle_files(&capture);
    let names: Vec<&str> = files.iter().map(|(n, _)| *n).collect();
    let readme = format!(
        "A bundle of one D-Bus capture, for someone else to read.\n\n\
         capture.json is the capture, scrubbed. {} The other files are the reports dbustell gives of it: {}. \
         Each was written from the scrubbed capture, so none holds what was scrubbed.\n\n\
         What scrubbing can't find: A person's name written anywhere but a home directory's path, such as in a \
         well-known name or an object path. Read the files before sending them.\n\n\
         Written by dbustell {}. Read capture.json with dbustell, or with dsitell of lamco-dsi-tools.\n",
        scrub_summary(&done),
        names.join(", "),
        env!("CARGO_PKG_VERSION")
    );
    files.push(("README.txt", readme));
    if let Err(error) = write_bundle(out, &files, &capture) {
        eprintln!("writing the bundle {}: {error}", out.display());
        return ExitCode::from(EXIT_FAILED);
    }
    if flags.json {
        let document = serde_json::json!({ "schema_version": "v1", "bundle": out.display().to_string(), "scrubbed": done });
        println!("{document}");
    } else if !flags.quiet {
        let shown: Vec<&str> = files.iter().map(|(n, _)| *n).collect();
        println!(
            "Bundle written to {}: capture.json, {}.",
            out.display(),
            shown.join(", ")
        );
        println!("{}", scrub_summary(&done));
    }
    ExitCode::from(EXIT_OK)
}

fn activation(flags: &Flags, path: &std::path::Path) -> ExitCode {
    use crate::lens::activation;
    let capture = match read_or_refuse(flags, path) {
        Ok(c) => c,
        Err(code) => return code,
    };
    let found = activation::of(&capture);
    if flags.json {
        let rows: Vec<serde_json::Value> = found
            .each
            .iter()
            .map(|a| {
                serde_json::json!({
                    "name": a.name, "outcome": a.outcome(), "how": a.how, "requested_by": a.requested_by,
                    "request_record": a.request_record,
                    "to_started_ns": a.to_started_ns(), "started_line": a.started.as_ref().map(|s| s.2.clone()),
                    "to_acquired_ns": a.to_acquired_ns(),
                    "failed": a.failed.as_ref().map(|(_, why, who)| serde_json::json!({ "why": why, "logged_by": who })),
                    "error": a.error, "service_said": a.service_said,
                })
            })
            .collect();
        let document = serde_json::json!({
            "schema_version": "v1", "uncertainty_ns": found.uncertainty_ns,
            "with_journal": found.with_journal, "activations": rows,
        });
        println!(
            "{}",
            serde_json::to_string_pretty(&document).unwrap_or_default()
        );
    } else if !flags.quiet {
        print!("{}", activation::text(&found));
    }
    ExitCode::from(EXIT_OK)
}

fn sandbox(
    flags: &Flags,
    inventory: &std::path::Path,
    traffic: Option<&std::path::Path>,
) -> ExitCode {
    use crate::lens::sandbox;
    let inv = match read_or_refuse(flags, inventory) {
        Ok(c) => c,
        Err(code) => return code,
    };
    let rec = match traffic.map(|t| read_or_refuse(flags, t)) {
        Some(Ok(c)) => Some(c),
        Some(Err(code)) => return code,
        None => None,
    };
    let found = sandbox::of(&inv, rec.as_ref());
    if flags.json {
        println!(
            "{}",
            serde_json::to_string_pretty(
                &serde_json::json!({ "schema_version": "v1", "sandbox": found })
            )
            .unwrap_or_default()
        );
    } else if !flags.quiet {
        print!("{}", sandbox::text(&found));
    }
    ExitCode::from(EXIT_OK)
}

fn legs(flags: &Flags, path: &std::path::Path, acts: &std::path::Path, split: bool) -> ExitCode {
    use crate::lens::{kernel_legs, legs};
    let (rec, acted) = match (read_or_refuse(flags, path), read_or_refuse(flags, acts)) {
        (Ok(a), Ok(b)) => (a, b),
        (Err(code), _) | (_, Err(code)) => return code,
    };
    if split && !kernel_legs::has_kernel(&rec) {
        eprintln!(
            "{}: --split needs the kernel's stamps, and this recording hasn't them. Record with --kernel, with \
             dbuskeep kernel running.",
            path.display()
        );
        return ExitCode::from(EXIT_FAILED);
    }
    let found = legs::of(&rec, &acted);
    let splits = split.then(|| kernel_legs::of(&rec, &acted));
    if flags.json {
        let mut doc = serde_json::json!({ "schema_version": "v1", "legs": found });
        if let Some(s) = &splits {
            doc["split"] = serde_json::to_value(s).unwrap_or_default();
        }
        println!("{}", serde_json::to_string_pretty(&doc).unwrap_or_default());
    } else if !flags.quiet {
        print!("{}", legs::text(&found));
        if let Some(s) = &splits {
            print!("{}", kernel_legs::text(s));
        }
    }
    ExitCode::from(if found.refused.is_some() {
        EXIT_FAILED
    } else {
        EXIT_OK
    })
}

fn collection_of(
    flags: &Flags,
    path: &std::path::Path,
) -> Result<crate::audit::collect::Collection, ExitCode> {
    let c = read_or_refuse(flags, path)?;
    crate::audit::of(&c).ok_or_else(|| {
        eprintln!(
            "{}: Not a collection: dbussee audit collect --out writes one.",
            path.display()
        );
        ExitCode::from(EXIT_FAILED)
    })
}

fn audit(
    flags: &Flags,
    path: &std::path::Path,
    baseline: Option<&std::path::Path>,
    sarif: Option<&std::path::Path>,
) -> ExitCode {
    use crate::lens::audit;
    let c = match collection_of(flags, path) {
        Ok(c) => c,
        Err(code) => return code,
    };
    let (rows, found) = audit::findings(&c);
    let (with, changes): (
        Vec<(audit::Found, Option<audit::State>)>,
        Vec<audit::Change>,
    ) = match baseline {
        Some(b) => {
            let old = match collection_of(flags, b) {
                Ok(o) => o,
                Err(code) => return code,
            };
            let (_, before) = audit::findings(&old);
            (
                audit::against(&before, &found)
                    .into_iter()
                    .map(|(f, s)| (f, Some(s)))
                    .collect(),
                audit::changes(&old, &c),
            )
        }
        None => (found.into_iter().map(|f| (f, None)).collect(), Vec::new()),
    };
    if let Some(p) = sarif
        && let Err(e) = std::fs::write(
            p,
            serde_json::to_string_pretty(&audit::sarif(&with)).unwrap_or_default(),
        )
    {
        eprintln!("{}: {e}", p.display());
        return ExitCode::from(EXIT_FAILED);
    }
    if flags.json {
        let doc = serde_json::json!({
            "schema_version": "v1",
            "table": rows,
            "findings": with.iter().map(|(f, s)| serde_json::json!({ "finding": f, "baseline_state": s })).collect::<Vec<_>>(),
            "changes": changes,
        });
        println!("{}", serde_json::to_string_pretty(&doc).unwrap_or_default());
    } else if !flags.quiet {
        print!("{}", audit::text(&c, &rows, &with, &changes));
    }
    ExitCode::from(EXIT_OK)
}

fn policy(
    flags: &Flags,
    path: &std::path::Path,
    user: &str,
    groups: &[String],
    call: Option<&[String]>,
    own: Option<&str>,
) -> ExitCode {
    use crate::policy::eval::{self, Message, Peer, Type};
    let c = match collection_of(flags, path) {
        Ok(c) => c,
        Err(code) => return code,
    };
    let who = Peer {
        user: user.to_owned(),
        groups: groups.to_vec(),
        at_console: None,
        names: Vec::new(),
    };
    let mut out = Vec::new();
    for p in &c.policies {
        let v = match (call, own) {
            (Some(w), _) => {
                let m = Message {
                    kind: Type::MethodCall,
                    destination: Some(w[0].clone()),
                    interface: (w[1] != "-").then(|| w[1].clone()),
                    member: Some(w[2].clone()),
                    path: Some(w.get(3).cloned().unwrap_or_else(|| "/".to_owned())),
                    fds: 0,
                };
                eval::may_send(p, &who, &m, Some(std::slice::from_ref(&w[0])))
            }
            (None, Some(n)) => eval::may_own(p, &who, n),
            (None, None) => {
                return usage_error(
                    flags,
                    "policy: Give --call DEST INTERFACE MEMBER, or --own NAME.",
                );
            }
        };
        out.push((p.implementation, v));
    }
    if flags.json {
        let doc: Vec<serde_json::Value> = out
            .iter()
            .map(|(i, v)| serde_json::json!({ "implementation": i, "verdict": v }))
            .collect();
        println!("{}", serde_json::to_string_pretty(&doc).unwrap_or_default());
    } else if !flags.quiet {
        for (i, v) in &out {
            println!(
                "{}: {}, by {}",
                i.label(),
                v.word(),
                v.by.as_ref().map_or(
                    "no rule that matches: The default deny".to_owned(),
                    |r| format!("{} {}", r.place(), r.text)
                )
            );
            for n in &v.not_evaluated {
                println!("  not evaluated: {n}");
            }
        }
    }
    ExitCode::from(EXIT_OK)
}
