//! How the programs take their command lines: The flags every program has,
//! the one action of `dbussee`, `dbustell`, `dbuskeep` and the helper, and the
//! chain of `dbusdo`.
//!
//! Only what is built is offered. In this version that is `help` everywhere,
//! and in `dbusdo` the commands that shape a chain.

use std::fmt::Write;
use std::io::BufRead;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::{Duration, Instant};

use clap::{Args, CommandFactory, FromArgMatches, Parser};

use crate::chain::{self, Step, Verb};
use crate::drive::act::Ctx;
use crate::help;
use crate::help_core::print_help;
use crate::layer::Program;
use crate::transport::bus::Target;

/// The command did its job.
pub(crate) const EXIT_OK: u8 = 0;
/// The command failed.
pub(crate) const EXIT_FAILED: u8 = 1;
/// A usage error, or the time limit ran out.
const EXIT_USAGE: u8 = 2;

/// The flags every program of the toolkit takes, with one meaning in each.
#[derive(Debug, Clone, Args)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each is one independent flag of the command line"
)]
pub(crate) struct Flags {
    /// Write output as JSON. An error is then a JSON object on standard output as well
    #[arg(long, global = true)]
    pub json: bool,
    /// Say more about what is being done, on standard error
    #[arg(long, short, global = true)]
    verbose: bool,
    /// Say nothing but results and errors
    #[arg(long, short, global = true)]
    pub quiet: bool,
    /// Never color the output
    #[arg(long, global = true)]
    no_color: bool,
}

/// The buses `dbusdo` acts on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
enum DoBus {
    Session,
    System,
}

/// `dbusdo`: Flags, then a chain of commands that run in order.
#[derive(Debug, Parser)]
#[command(disable_help_subcommand = true)]
struct Chain {
    #[command(flatten)]
    flags: Flags,
    /// The time limit for the whole run, in seconds. 0 is no limit
    #[arg(long, default_value_t = 30, value_name = "SECONDS")]
    timeout: u64,
    #[arg(
        long,
        value_name = "PATH",
        help = "Write a JUnit report of the chain to this file"
    )]
    junit: Option<PathBuf>,
    /// Write the commands of this run, each with the moment it started, to this file (`.dbusdo`)
    #[arg(long, value_name = "PATH")]
    record: Option<PathBuf>,
    /// Which bus the acts go to
    #[arg(long, value_enum, default_value_t = DoBus::Session, value_name = "BUS")]
    bus: DoBus,
    /// A bus by its address, in place of --bus
    #[arg(long, value_name = "ADDRESS")]
    address: Option<String>,
    /// Write the acts as a capture to this file, each with its stamps at the caller
    #[arg(long, value_name = "PATH")]
    out: Option<PathBuf>,
    /// The chain: Commands and their arguments, run left to right
    #[arg(
        trailing_var_arg = true,
        allow_hyphen_values = true,
        value_name = "COMMAND"
    )]
    commands: Vec<String>,
}

/// The argument parser of `program`, with the registry's table and prose
/// under clap's own help.
pub(crate) fn parser(program: Program) -> clap::Command {
    let command = match program {
        Program::Do => Chain::command(),
        Program::See => crate::see::command(),
        Program::Tell => crate::tell::command(),
        Program::Monitor => crate::dbussee_monitor::command(),
        Program::Keep => crate::dbuskeep::command(),
    };
    command
        .name(program.bin())
        .version(env!("CARGO_PKG_VERSION"))
        .about(help::about(program))
        .override_usage(help::usage(program))
        .after_help(help::after_help(program))
}

/// Says why nothing was done, on standard error and under `--json` as an
/// object on standard output, and gives the usage code.
pub(crate) fn usage_error(flags: &Flags, message: &str) -> ExitCode {
    if flags.json {
        println!(
            "{}",
            serde_json::json!({ "schema_version": "v1", "error": { "kind": "usage", "message": message } })
        );
    }
    eprintln!("{message}");
    ExitCode::from(EXIT_USAGE)
}

/// Runs a program's `help`. A topic it doesn't know is a usage error.
pub(crate) fn run_help(program: Program, topic: &[String]) -> Result<(), String> {
    print_help(&help::pages(program), topic).map_err(|error| error.to_string())
}

/// What became of one step of a chain.
#[derive(Debug, Clone, serde::Serialize)]
struct StepResult {
    command: String,
    /// The command with its modifiers, as `--record` writes it.
    #[serde(skip)]
    written: String,
    /// When the step started, in seconds from the start of the run.
    at: f64,
    /// `ok`, `failed`, `failed_allowed` (it was marked `soft`) or `timed_out`.
    outcome: &'static str,
    attempts: u32,
    seconds: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    message: Option<String>,
}

/// The time a run may still use. A session's wait for a line isn't counted.
struct Budget {
    limit: Option<Duration>,
    used: Duration,
    /// When the run started, for the moments `--record` writes.
    started: Instant,
}

/// Where a chain comes from, which decides what it may open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Depth {
    /// The command line.
    Top,
    /// A line entered in a session.
    Session,
    /// A line of a script or a recording.
    File,
}

impl Budget {
    fn left(&self) -> Option<Duration> {
        self.limit.map(|limit| limit.saturating_sub(self.used))
    }

    fn spent(&self) -> bool {
        self.left().is_some_and(|left| left.is_zero())
    }
}

/// How a chain ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Ended {
    Done,
    Failed,
    TimedOut,
}

/// Runs one command once. `Err` is its failure, in words.
fn run_verb(
    verb: &Verb,
    flags: &Flags,
    budget: &mut Budget,
    depth: Depth,
    ctx: &mut Ctx,
) -> Result<(), String> {
    match verb {
        Verb::Pause(length) => {
            let wait = budget.left().map_or(*length, |left| left.min(*length));
            std::thread::sleep(wait);
            Ok(())
        }
        Verb::Help(topic) => run_help(Program::Do, topic),
        Verb::Convert(input, output) => chain::convert(input, output),
        Verb::Session if depth != Depth::Top => {
            Err("a session is opened from the command line only".to_owned())
        }
        Verb::Session => {
            session(flags, budget, ctx);
            Ok(())
        }
        Verb::Run(_) | Verb::Play(..) if depth == Depth::File => {
            Err("a script or a recording can't run another".to_owned())
        }
        Verb::Run(path) => run_file(path, None, flags, budget, ctx),
        Verb::Play(path, speed) => run_file(path, Some(*speed), flags, budget, ctx),
        Verb::Call(ask) => crate::drive::act::call(ctx, ask, flags.quiet),
        Verb::Emit(ask) => crate::drive::act::emit(ctx, ask),
        Verb::Set(ask) => crate::drive::act::set(
            ctx,
            &ask.destination,
            &ask.path,
            &ask.interface,
            &ask.property,
            &ask.signature,
            &ask.value,
        ),
        Verb::Own {
            name,
            hold,
            replace,
        } => {
            let hold = budget.left().map_or(*hold, |left| left.min(*hold));
            crate::drive::act::own(ctx, name, hold, *replace)
        }
        Verb::Start(name) => crate::drive::act::start(
            ctx,
            name,
            budget.left().unwrap_or(Duration::from_secs(25)),
            flags.quiet,
        ),
        Verb::Replay(ask) => crate::drive::replay::replay(ctx, ask, flags.quiet),
        Verb::Relay(ask) => crate::drive::relay::relay(ctx, ask, flags.quiet),
        Verb::SandboxProbe(ask) => crate::drive::sandbox::probe(ctx, ask, flags.quiet),
        Verb::PolicyProbe(ask) => crate::drive::policy::probe(ctx, ask, flags.quiet),
        Verb::Load { rate, length, size } => {
            let length = budget.left().map_or(*length, |left| left.min(*length));
            crate::drive::replay::load(ctx, *rate, length, *size, flags.quiet)
        }
    }
}

/// Runs the chains of a script, or of a recording when `speed` is given: Then
/// each line waits for its own moment, divided by the speed.
fn run_file(
    path: &Path,
    speed: Option<f64>,
    flags: &Flags,
    budget: &mut Budget,
    ctx: &mut Ctx,
) -> Result<(), String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let lines = chain::read_file(&text).map_err(|e| format!("{}: {e}", path.display()))?;
    let began = Instant::now();
    for line in &lines {
        let place = format!("{} line {}", path.display(), line.number);
        if let (Some(speed), Some(at)) = (speed, line.at) {
            let due = crate::span::at_speed(at, speed).ok_or_else(|| {
                format!("{place}: The speed {speed} is outside what a recording plays at")
            })?;
            let wait = due.saturating_sub(began.elapsed());
            std::thread::sleep(budget.left().map_or(wait, |left| left.min(wait)));
        }
        let steps = chain::parse(&line.words).map_err(|e| format!("{place}: {e}"))?;
        match run_steps(&steps, flags, budget, Depth::File, ctx).1 {
            Ended::Done => {}
            Ended::Failed => return Err(format!("{place} failed")),
            Ended::TimedOut => return Err(format!("{place}: The time limit ran out")),
        }
    }
    Ok(())
}

/// Runs the steps in order and reports each. Stops at the first failure that
/// wasn't allowed, and when the time is used up.
fn run_steps(
    steps: &[Step],
    flags: &Flags,
    budget: &mut Budget,
    depth: Depth,
    ctx: &mut Ctx,
) -> (Vec<StepResult>, Ended) {
    let mut results = Vec::new();
    for step in steps {
        if budget.spent() {
            return (results, Ended::TimedOut);
        }
        let started = Instant::now();
        let at = budget.started.elapsed().as_secs_f64();
        let mut waited_on_person = Duration::ZERO;
        let mut attempts = 0;
        let mut failure = None;
        while attempts < step.attempts {
            attempts += 1;
            let before = Instant::now();
            failure = run_verb(&step.verb, flags, budget, depth, ctx).err();
            if step.verb == Verb::Session {
                waited_on_person += before.elapsed();
            }
            if failure.is_none() || budget.spent() {
                break;
            }
            if attempts < step.attempts {
                std::thread::sleep(Duration::from_millis(500));
            }
        }
        let took = started.elapsed().saturating_sub(waited_on_person);
        // What a script or a recording used was counted step by step inside it.
        if !matches!(step.verb, Verb::Run(_) | Verb::Play(..) | Verb::Session) {
            budget.used += took;
        }
        let outcome = match (&failure, step.soft) {
            (None, _) => "ok",
            (Some(_), true) => "failed_allowed",
            (Some(_), false) => "failed",
        };
        if let Some(message) = &failure {
            eprintln!(
                "{}: {message}{}",
                step.text,
                if step.soft { " (allowed to fail)" } else { "" }
            );
        } else if flags.verbose {
            eprintln!("{}: ok in {:.3} s", step.text, took.as_secs_f64());
        }
        results.push(StepResult {
            command: step.text.clone(),
            written: step.written.clone(),
            at,
            outcome,
            attempts,
            seconds: took.as_secs_f64(),
            message: failure,
        });
        if outcome == "failed" {
            return (results, Ended::Failed);
        }
    }
    let ended = if budget.spent() && budget.limit.is_some() {
        Ended::TimedOut
    } else {
        Ended::Done
    };
    (results, if steps.is_empty() { Ended::Done } else { ended })
}

/// Reads chains from standard input until `exit`, `quit` or the end of input.
fn session(flags: &Flags, budget: &mut Budget, ctx: &mut Ctx) {
    let stdin = std::io::stdin();
    loop {
        if !flags.quiet {
            eprint!("dbusdo> ");
        }
        let mut line = String::new();
        if stdin.lock().read_line(&mut line).unwrap_or(0) == 0 {
            break;
        }
        match chain::split_line(&line).and_then(|words| match words.first().map(String::as_str) {
            Some("exit" | "quit") => Ok(None),
            _ => chain::parse(&words).map(Some),
        }) {
            Ok(None) => break,
            Ok(Some(steps)) => {
                let _ = run_steps(&steps, flags, budget, Depth::Session, ctx);
            }
            Err(message) => eprintln!("{message}"),
        }
    }
}

fn xml_escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// Writes the chain's results as a `JUnit` report: One case for each step run.
fn write_junit(path: &Path, results: &[StepResult]) -> std::io::Result<()> {
    let failures = results
        .iter()
        .filter(|r| r.outcome == "failed" || r.outcome == "timed_out")
        .count();
    let skipped = results
        .iter()
        .filter(|r| r.outcome == "failed_allowed")
        .count();
    let total: f64 = results.iter().map(|r| r.seconds).sum();
    let mut xml = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<testsuite name=\"dbusdo\" tests=\"{}\" failures=\"{failures}\" \
         skipped=\"{skipped}\" time=\"{total:.3}\">\n",
        results.len()
    );
    for result in results {
        let name = xml_escape(&result.command);
        let message = xml_escape(result.message.as_deref().unwrap_or(result.outcome));
        let open = format!("  <testcase name=\"{name}\" time=\"{:.3}\"", result.seconds);
        match result.outcome {
            "ok" => {
                let _ = writeln!(xml, "{open}/>");
            }
            "failed_allowed" => {
                let _ = writeln!(
                    xml,
                    "{open}>\n    <skipped message=\"allowed to fail: {message}\"/>\n  </testcase>"
                );
            }
            _ => {
                let _ = writeln!(
                    xml,
                    "{open}>
    <failure message=\"{message}\"/>
  </testcase>"
                );
            }
        }
    }
    xml.push_str("</testsuite>\n");
    std::fs::write(path, xml)
}

/// The acts of the run as a capture: Each with its stamps at the caller.
/// The relay's own outcome, when the chain ran one.
fn relayed(ctx: &Ctx) -> Option<crate::capture::DissectorOutcome> {
    let n = ctx
        .records
        .iter()
        .filter(|r| r.mechanism_id == crate::drive::relay::DESCRIPTOR.id)
        .count();
    (n > 0).then(|| {
        crate::drive::relay::DESCRIPTOR.outcome(
            crate::capture::OutcomeStatus::Ran,
            n,
            Some(format!(
                "{n} records read back from one program's own socket: Its authentication lines and its messages, each \
                 stamped when the relay read it and when it had passed it on. The relay act says what the bus saw \
                 instead of the program."
            )),
            ctx.started.clone(),
        )
    })
}

fn write_acts(path: &Path, ctx: &Ctx) -> anyhow::Result<()> {
    use crate::capture::{CAPTURE_SCHEMA_VERSION, Capture, OutcomeStatus};
    let capture = Capture {
        schema_version: CAPTURE_SCHEMA_VERSION.to_owned(),
        tool: "dbusdo".to_owned(),
        tool_version: env!("CARGO_PKG_VERSION").to_owned(),
        timestamp: Some(crate::wall_time::now_rfc3339()),
        host: std::fs::read_to_string("/proc/sys/kernel/hostname").ok().map(|h| h.trim().to_owned()),
        clock: crate::timing::ClockIdentity::read(),
        window: crate::timing::MeasuredDuration::between(ctx.started.clone(), crate::timing::Stamp::instrument_now("ended")),
        instrument: Some(crate::capture::InstrumentCost { process_cpu_ns: crate::timing::process_cpu_ns(), pixel_reading: None }),
        environment: None,
        dissectors: std::iter::once(crate::drive::act::DESCRIPTOR.outcome(
            OutcomeStatus::Ran,
            ctx.records.len(),
            Some(format!(
                "{} acts on {}, from {}. Each figure at the caller runs from just before the act was sent to just after \
                 its answer was read.",
                ctx.records.len(),
                ctx.target.label(),
                ctx.unique_name().unwrap_or_else(|| "no connection".to_owned())
            )),
            ctx.started.clone(),
        ))
        .chain(relayed(ctx))
        .collect(),
        records: ctx.records.clone(),
        stream: None,
    };
    let file = crate::capture::create_private(path)?;
    let mut w = std::io::BufWriter::new(file);
    serde_json::to_writer_pretty(&mut w, &capture)?;
    std::io::Write::write_all(&mut w, b"\n")?;
    Ok(())
}

/// The entry point of `dbusdo`.
pub(crate) fn run_chain() -> ExitCode {
    let matches = parser(Program::Do).get_matches();
    let line = match Chain::from_arg_matches(&matches) {
        Ok(line) => line,
        Err(error) => error.exit(),
    };
    let steps = match chain::parse(&line.commands) {
        Ok(steps) if steps.is_empty() => {
            return usage_error(
                &line.flags,
                "dbusdo was given no command. Run `dbusdo help` for the commands of this version.",
            );
        }
        Ok(steps) => steps,
        Err(message) => return usage_error(&line.flags, &message),
    };
    let mut budget = Budget {
        limit: (line.timeout > 0).then(|| Duration::from_secs(line.timeout)),
        used: Duration::ZERO,
        started: Instant::now(),
    };
    let target = match (&line.address, line.bus) {
        (Some(a), _) => Target::Address(a.clone()),
        (None, DoBus::Session) => Target::Session,
        (None, DoBus::System) => Target::System,
    };
    let mut ctx = Ctx::new(target);
    let (mut results, ended) = run_steps(&steps, &line.flags, &mut budget, Depth::Top, &mut ctx);
    if let Some(path) = &line.out
        && let Err(error) = write_acts(path, &ctx)
    {
        eprintln!("writing {}: {error}", path.display());
        return ExitCode::from(EXIT_FAILED);
    }
    if ended == Ended::TimedOut {
        let message = format!("the time limit of {} s ran out", line.timeout);
        eprintln!("{message}");
        if let Some(next) = steps.get(results.len()) {
            results.push(StepResult {
                command: next.text.clone(),
                written: next.written.clone(),
                at: budget.started.elapsed().as_secs_f64(),
                outcome: "timed_out",
                attempts: 0,
                seconds: 0.0,
                message: Some(message),
            });
        }
    }
    if let Some(path) = &line.record {
        let ran: Vec<(f64, &str)> = results
            .iter()
            .filter(|r| r.attempts > 0)
            .map(|r| (r.at, r.written.as_str()))
            .collect();
        if let Err(error) = std::fs::write(path, chain::recording(&ran)) {
            eprintln!("writing {}: {error}", path.display());
            return ExitCode::from(EXIT_FAILED);
        }
    }
    if let Some(path) = &line.junit
        && let Err(error) = write_junit(path, &results)
    {
        eprintln!("writing {}: {error}", path.display());
        return ExitCode::from(EXIT_FAILED);
    }
    let outcome = match ended {
        Ended::Done => "ok",
        Ended::Failed => "failed",
        Ended::TimedOut => "timed_out",
    };
    if line.flags.json {
        println!(
            "{}",
            serde_json::json!({ "schema_version": "v1", "outcome": outcome, "steps": results })
        );
    }
    ExitCode::from(match ended {
        Ended::Done => EXIT_OK,
        Ended::Failed => EXIT_FAILED,
        Ended::TimedOut => EXIT_USAGE,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::help_core::{all_command_names, parser_command_names};

    #[test]
    fn every_action_the_parser_takes_has_an_entry_and_every_entry_is_taken() {
        for program in [Program::See, Program::Tell, Program::Keep, Program::Monitor] {
            let parsed = parser_command_names(&parser(program));
            let documented: Vec<String> = all_command_names(help::commands(program))
                .iter()
                .map(|n| (*n).to_owned())
                .collect();
            assert_eq!(parsed, documented, "{}", program.bin());
        }
    }

    /// Each command the parser takes, with the long flags it takes itself.
    fn parser_flags(cmd: &clap::Command, prefix: &str, out: &mut Vec<(String, Vec<String>)>) {
        for sub in cmd.get_subcommands() {
            let path = if prefix.is_empty() {
                sub.get_name().to_owned()
            } else {
                format!("{prefix} {}", sub.get_name())
            };
            if sub.get_subcommands().next().is_none() {
                let flags = sub
                    .get_arguments()
                    .filter(|a| !a.is_global_set() && !a.is_hide_set())
                    .filter_map(|a| a.get_long().map(|l| format!("--{l}")))
                    .collect();
                out.push((path, flags));
            } else {
                parser_flags(sub, &path, out);
            }
        }
    }

    #[test]
    fn every_flag_the_parser_takes_is_in_its_entry_and_every_flag_there_is_taken() {
        for program in [Program::See, Program::Tell, Program::Keep, Program::Monitor] {
            let top = parser(program);
            let global: Vec<String> = top
                .get_arguments()
                .filter_map(|a| a.get_long().map(|l| format!("--{l}")))
                .collect();
            let mut commands = Vec::new();
            parser_flags(&top, "", &mut commands);
            let mut wrong = Vec::new();
            for (name, flags) in commands {
                let Some(entry) = help::commands(program)
                    .iter()
                    .find(|c| c.name == name || c.aliases.contains(&name.as_str()))
                else {
                    continue;
                };
                let documented: Vec<&str> = entry
                    .syntax
                    .split(|c: char| !(c.is_ascii_alphanumeric() || c == '-'))
                    .filter(|w| w.starts_with("--") && w.len() > 2)
                    .collect();
                for flag in &flags {
                    if !documented.contains(&flag.as_str()) {
                        wrong.push(format!(
                            "{} {name} takes {flag}, which its entry's syntax doesn't name",
                            program.bin()
                        ));
                    }
                }
                for flag in documented {
                    if !(flags.iter().any(|f| f == flag) || global.iter().any(|g| g == flag)) {
                        wrong.push(format!(
                            "{} {name}: Its entry names {flag}, which the parser doesn't take",
                            program.bin()
                        ));
                    }
                }
            }
            assert!(wrong.is_empty(), "{}", wrong.join("\n"));
        }
    }

    #[test]
    fn every_word_the_chain_knows_has_an_entry_and_every_entry_is_known() {
        let documented = all_command_names(help::commands(Program::Do));
        for name in &documented {
            assert!(
                chain::knows(name),
                "`{name}` is documented and the chain doesn't know it"
            );
        }
        let known = chain::MODIFIERS.iter().copied().chain(
            chain::VERBS
                .iter()
                .flat_map(|(name, aliases)| std::iter::once(*name).chain(aliases.iter().copied())),
        );
        for name in known {
            assert!(
                documented.contains(&name),
                "the chain knows `{name}` and no entry documents it"
            );
        }
    }

    #[test]
    fn the_parsers_are_well_formed() {
        for program in [
            Program::See,
            Program::Do,
            Program::Tell,
            Program::Keep,
            Program::Monitor,
        ] {
            parser(program).debug_assert();
        }
    }

    #[test]
    fn a_failure_ends_the_chain_unless_it_was_allowed() {
        let flags = Flags {
            json: false,
            verbose: false,
            quiet: true,
            no_color: false,
        };
        let words = |line: &str| {
            line.split_whitespace()
                .map(str::to_owned)
                .collect::<Vec<_>>()
        };
        let mut budget = Budget {
            limit: None,
            used: Duration::ZERO,
            started: Instant::now(),
        };

        let steps = chain::parse(&words("pause 0 help no-such-command")).unwrap();
        let (results, ended) = run_steps(
            &steps,
            &flags,
            &mut budget,
            Depth::Top,
            &mut Ctx::new(Target::Session),
        );
        assert_eq!(ended, Ended::Failed);
        assert_eq!(
            results.iter().map(|r| r.outcome).collect::<Vec<_>>(),
            ["ok", "failed"]
        );

        let steps = chain::parse(&words("soft help no-such-command")).unwrap();
        let (results, ended) = run_steps(
            &steps,
            &flags,
            &mut budget,
            Depth::Top,
            &mut Ctx::new(Target::Session),
        );
        assert_eq!(ended, Ended::Done);
        assert_eq!(results[0].outcome, "failed_allowed");
    }

    #[test]
    fn the_time_limit_ends_a_chain_between_its_steps() {
        let flags = Flags {
            json: false,
            verbose: false,
            quiet: true,
            no_color: false,
        };
        let words: Vec<String> = "pause 5 pause 5"
            .split_whitespace()
            .map(str::to_owned)
            .collect();
        let steps = chain::parse(&words).unwrap();
        let mut budget = Budget {
            limit: Some(Duration::from_millis(50)),
            used: Duration::ZERO,
            started: Instant::now(),
        };
        let started = Instant::now();
        let (results, ended) = run_steps(
            &steps,
            &flags,
            &mut budget,
            Depth::Top,
            &mut Ctx::new(Target::Session),
        );
        assert_eq!(ended, Ended::TimedOut);
        assert_eq!(results.len(), 1);
        assert!(
            started.elapsed() < Duration::from_secs(2),
            "the pause was cut at the limit"
        );
    }

    #[test]
    fn a_recorded_run_plays_back_and_runs_as_a_script() {
        let flags = Flags {
            json: false,
            verbose: false,
            quiet: true,
            no_color: false,
        };
        let dir = std::env::temp_dir().join(format!("dbusdo-record-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (rec, script) = (dir.join("run.dbusdo"), dir.join("run.dbusdo-script"));
        std::fs::write(
            &rec,
            chain::recording(&[(0.0, "pause 0.01"), (0.2, "soft pause 0.01")]),
        )
        .unwrap();

        let mut budget = Budget {
            limit: None,
            used: Duration::ZERO,
            started: Instant::now(),
        };
        let began = Instant::now();
        let play = chain::parse(&[
            String::from("play"),
            rec.display().to_string(),
            String::from("4"),
        ])
        .unwrap();
        assert_eq!(
            run_steps(
                &play,
                &flags,
                &mut budget,
                Depth::Top,
                &mut Ctx::new(Target::Session)
            )
            .1,
            Ended::Done
        );
        let took = began.elapsed();
        assert!(
            took >= Duration::from_millis(50) && took < Duration::from_millis(190),
            "at four times the speed: {took:?}"
        );

        chain::convert(&rec, &script).unwrap();
        let run = chain::parse(&[String::from("run"), script.display().to_string()]).unwrap();
        assert_eq!(
            run_steps(
                &run,
                &flags,
                &mut budget,
                Depth::Top,
                &mut Ctx::new(Target::Session)
            )
            .1,
            Ended::Done
        );

        std::fs::write(&script, format!("run {}\n", script.display())).unwrap();
        let (results, ended) = run_steps(
            &run,
            &flags,
            &mut budget,
            Depth::Top,
            &mut Ctx::new(Target::Session),
        );
        assert_eq!(ended, Ended::Failed, "a script can't run another");
        assert!(
            results[0]
                .message
                .as_deref()
                .unwrap_or_default()
                .contains("line 1 failed")
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_junit_report_has_a_case_for_each_step() {
        let results = [
            StepResult {
                command: "pause 1".into(),
                written: "pause 1".into(),
                at: 0.0,
                outcome: "ok",
                attempts: 1,
                seconds: 1.0,
                message: None,
            },
            StepResult {
                command: "help <x>".into(),
                written: "help <x>".into(),
                at: 1.0,
                outcome: "failed",
                attempts: 1,
                seconds: 0.0,
                message: Some("no help for '<x>'".into()),
            },
        ];
        let path = std::env::temp_dir().join(format!("dbusdo-junit-{}.xml", std::process::id()));
        write_junit(&path, &results).unwrap();
        let xml = std::fs::read_to_string(&path).unwrap();
        let _ = std::fs::remove_file(&path);
        assert!(xml.contains("tests=\"2\" failures=\"1\" skipped=\"0\""));
        assert!(xml.contains("name=\"help &lt;x&gt;\""));
    }
}
