//! Man pages, written from the help registry and the argument parser.
//!
//! Nothing in a man page is typed twice: The commands come from each
//! program's registry and the flags from its parser, so a page can't say
//! something the built-in help doesn't. The pages under `doc/` are kept
//! current by a test, which rewrites them when
//! `LAMCO_DBUS_TOOLS_UPDATE_SNAPSHOTS` is set and fails when one is stale.

use std::fmt::Write;

use crate::help;
use crate::layer::Program;
use crate::program::parser;

const PROGRAMS: [Program; 5] = [
    Program::See,
    Program::Do,
    Program::Tell,
    Program::Keep,
    Program::Monitor,
];

/// Text as roff takes it: No line may start a request, and a backslash or a
/// hyphen is written so that it prints as itself.
fn roff(text: &str) -> String {
    let escaped = text.replace('\\', "\\e").replace('-', "\\-");
    escaped
        .lines()
        .map(|line| {
            if line.starts_with('.') || line.starts_with('\'') {
                format!("\\&{line}")
            } else {
                line.to_owned()
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn section(out: &mut String, title: &str) {
    let _ = writeln!(out, ".SH {title}");
}

/// The flags of a program, as its parser declares them.
fn options(out: &mut String, program: Program) {
    section(out, "OPTIONS");
    for arg in parser(program).get_arguments() {
        let Some(long) = arg.get_long() else { continue };
        let short = arg
            .get_short()
            .map(|c| format!("\\-{c}, "))
            .unwrap_or_default();
        let value = arg
            .get_value_names()
            .filter(|_| arg.get_action().takes_values())
            .map(|names| {
                format!(
                    " {}",
                    names
                        .iter()
                        .map(ToString::to_string)
                        .collect::<Vec<_>>()
                        .join(" ")
                )
            })
            .unwrap_or_default();
        let _ = writeln!(
            out,
            ".TP\n\\fB{short}\\-\\-{}\\fR{}",
            roff(long),
            roff(&value)
        );
        let _ = writeln!(
            out,
            "{}",
            roff(&arg.get_help().map(ToString::to_string).unwrap_or_default())
        );
    }
    let _ = writeln!(
        out,
        ".TP\n\\fB\\-h, \\-\\-help\\fR\nThe program's terse help."
    );
    let _ = writeln!(
        out,
        ".TP\n\\fB\\-V, \\-\\-version\\fR\nThe program's version."
    );
}

/// The man page of one program, section 1.
pub(crate) fn program_page(program: Program) -> String {
    let bin = program.bin();
    let mut out = format!(
        ".\\\" Generated from the help registry. Do not edit: Change the registry and regenerate.\n\
         .TH {} 1 \"\" \"lamco\\-dbus\\-tools {}\" \"lamco\\-dbus\\-tools\"\n",
        roff(&bin.to_uppercase()),
        env!("CARGO_PKG_VERSION")
    );
    section(&mut out, "NAME");
    let _ = writeln!(out, "{} \\- {}", roff(bin), roff(help::about(program)));
    section(&mut out, "SYNOPSIS");
    let _ = writeln!(out, "{}", roff(help::usage(program)));
    section(&mut out, "DESCRIPTION");
    let _ = writeln!(
        out,
        "{}\n.PP\n{}",
        roff(help::about(program)),
        roff(&help::layers_sentence(program))
    );
    options(&mut out, program);
    section(&mut out, "COMMANDS");
    for doc in help::commands(program) {
        let _ = writeln!(out, ".SS {}", roff(doc.name));
        let _ = writeln!(
            out,
            "{}\n.PP\n\\fB{}\\fR",
            roff(doc.summary),
            roff(doc.syntax)
        );
        for (name, meaning) in doc.args {
            let _ = writeln!(out, ".TP\n\\fI{}\\fR\n{}", roff(name), roff(meaning));
        }
        if !doc.aliases.is_empty() {
            let _ = writeln!(out, ".PP\nAlso: {}.", roff(&doc.aliases.join(", ")));
        }
        let _ = writeln!(out, ".PP\nNeeds: {}", roff(doc.needs));
        if let Some(layer) = doc.layer {
            let _ = writeln!(out, ".PP\nLayer: {}.", roff(layer));
        }
        if let Some(maturity) = doc.maturity {
            let _ = writeln!(out, ".PP\nMaturity: {}.", maturity.label());
        }
        if !doc.notes.is_empty() {
            let _ = writeln!(out, ".PP\n{}", roff(doc.notes));
        }
        let _ = writeln!(out, ".PP\nExamples:\n.nf");
        for example in doc.examples {
            let _ = writeln!(out, "    {}", roff(example));
        }
        let _ = writeln!(out, ".fi");
    }
    section(&mut out, "EXIT STATUS");
    let _ = writeln!(
        out,
        ".TP\n0\nThe command did its job.\n.TP\n1\nThe command failed.\n.TP\n2\nA usage error, or the time limit ran out."
    );
    section(&mut out, "SEE ALSO");
    let others: Vec<String> = PROGRAMS
        .iter()
        .filter(|p| **p != program)
        .map(|p| format!("\\fB{}\\fR(1)", roff(p.bin())))
        .collect();
    let _ = writeln!(
        out,
        "{}, \\fBlamco\\-dbus\\-tools\\fR(7)",
        others.join(", ")
    );
    out
}

/// One program's command reference in Markdown, for `docs/reference/commands/`:
/// The same registry as its man page, so it says nothing the help doesn't.
pub(crate) fn program_markdown(program: Program) -> String {
    let bin = program.bin();
    let mut out = format!(
        "# `{bin}` commands\n\n*Generated from the help registry, as the man page `{bin}(1)` is. Do not edit: Change \
         the registry and regenerate with `LAMCO_DBUS_TOOLS_UPDATE_SNAPSHOTS=1 cargo test`.*\n\n{}\n\n{}\n\n\
         Usage: `{}`\n\nFlags every program takes are in [exit codes and flags](../exit-codes-and-flags.md).\n",
        help::about(program),
        help::layers_sentence(program),
        help::usage(program)
    );
    for doc in help::commands(program) {
        let _ = write!(
            out,
            "\n## `{bin} {}`\n\n{}\n\n```text\n{bin} {}\n```\n",
            doc.name, doc.summary, doc.syntax
        );
        if !doc.args.is_empty() {
            out.push('\n');
            for (name, meaning) in doc.args {
                let _ = writeln!(out, "- `{name}`: {meaning}");
            }
        }
        if !doc.aliases.is_empty() {
            let _ = write!(out, "\nAlso: {}.\n", doc.aliases.join(", "));
        }
        let _ = write!(out, "\nNeeds: {}\n", doc.needs);
        let mut facts = Vec::new();
        if let Some(layer) = doc.layer {
            facts.push(format!("Layer: {layer}."));
        }
        if let Some(maturity) = doc.maturity {
            facts.push(format!("Maturity: {}.", maturity.label()));
        }
        if doc.needs_privilege {
            facts.push("Needs privilege.".to_owned());
        }
        if doc.side_effects {
            facts.push("Changes the bus or the machine.".to_owned());
        }
        if doc.permission_dialog {
            facts.push("May raise a permission dialog.".to_owned());
        }
        if !facts.is_empty() {
            let _ = write!(out, "\n{}\n", facts.join(" "));
        }
        if !doc.notes.is_empty() {
            let _ = write!(out, "\n{}\n", doc.notes);
        }
        if !doc.examples.is_empty() {
            out.push_str("\n```console\n");
            for example in doc.examples {
                let _ = writeln!(out, "$ {example}");
            }
            out.push_str("```\n");
        }
    }
    out
}

/// The overview page, section 7.
pub(crate) fn overview_page() -> String {
    let mut out = format!(
        ".\\\" Generated from the help registry. Do not edit: Change the registry and regenerate.\n\
         .TH LAMCO\\-DBUS\\-TOOLS 7 \"\" \"lamco\\-dbus\\-tools {}\" \"lamco\\-dbus\\-tools\"\n",
        env!("CARGO_PKG_VERSION")
    );
    section(&mut out, "NAME");
    let _ = writeln!(
        out,
        "lamco\\-dbus\\-tools \\- a toolkit that records, measures, diagnoses and audits D\\-Bus"
    );
    section(&mut out, "PROGRAMS");
    for program in PROGRAMS {
        let _ = writeln!(
            out,
            ".TP\n\\fB{}\\fR(1)\n{} {}",
            roff(program.bin()),
            roff(help::about(program)),
            roff(&help::layers_sentence(program))
        );
    }
    section(&mut out, "LAYERS");
    let _ = writeln!(
        out,
        "Every command belongs to one layer, by how much it intrudes on the bus it looks at. A program holds only \
         commands of its layers.\n.PP\nFrom least to most:"
    );
    for layer in crate::layer::Layer::ALL {
        let _ = writeln!(out, ".TP\n{}\n{}", layer as u8, roff(layer.label()));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_man_pages_and_command_references_are_current() {
        let dir = format!("{}/doc", env!("CARGO_MANIFEST_DIR"));
        let mut pages: Vec<(String, String)> = PROGRAMS
            .iter()
            .map(|p| (format!("{dir}/{}.1", p.bin()), program_page(*p)))
            .collect();
        pages.push((format!("{dir}/lamco-dbus-tools.7"), overview_page()));
        let md = format!("{}/docs/reference/commands", env!("CARGO_MANIFEST_DIR"));
        let _ = std::fs::create_dir_all(&md);
        pages.extend(
            PROGRAMS
                .iter()
                .map(|p| (format!("{md}/{}.md", p.bin()), program_markdown(*p))),
        );
        for (path, now) in pages {
            if std::env::var_os("LAMCO_DBUS_TOOLS_UPDATE_SNAPSHOTS").is_some() {
                std::fs::write(&path, &now).expect("writing a man page");
            }
            let stored = std::fs::read_to_string(&path).unwrap_or_default();
            assert!(
                stored == now,
                "{path} is stale: Regenerate with LAMCO_DBUS_TOOLS_UPDATE_SNAPSHOTS=1"
            );
        }
    }

    #[test]
    fn roff_text_cannot_start_a_request_or_lose_a_hyphen() {
        assert_eq!(roff(".TH"), "\\&.TH");
        assert_eq!(roff("--json"), "\\-\\-json");
        assert_eq!(roff("a\\b"), "a\\eb");
    }
}
