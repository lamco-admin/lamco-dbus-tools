//! What the repository says of itself matches the tree: The version, what
//! `dbussee` does, and which release of the owning toolkit the reference
//! captures come from. A file that isn't in a published package is skipped
//! where it's absent.

use std::path::Path;

fn read(path: &str) -> Option<String> {
    std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join(path)).ok()
}

#[test]
fn the_documents_name_the_version_of_the_tree() {
    let version = env!("CARGO_PKG_VERSION");
    let readme = read("README.md").expect("README.md is in the package");
    assert!(
        readme.contains(&format!("This is version {version},")),
        "README.md says another version than {version}"
    );
    if let Some(docs) = read("docs/README.md") {
        assert!(
            docs.contains(&format!("lamco-dbus-tools {version} ")),
            "docs/README.md says another version than {version}"
        );
    }
    // The fuzz crate has a lock file of its own, which a version move leaves
    // behind unless the fuzz crate is built, and then `--locked` fails.
    if let Some(lock) = read("fuzz/Cargo.lock") {
        let wanted = format!("name = \"lamco-dbus-tools\"\nversion = \"{version}\"");
        assert!(
            lock.contains(&wanted),
            "fuzz/Cargo.lock holds another version than {version}; build the fuzz crate to refresh it"
        );
    }
}

#[test]
fn the_readme_doesn_t_say_dbussee_calls_only_the_bus() {
    let readme = read("README.md").expect("README.md is in the package");
    let row = readme
        .lines()
        .find(|l| l.starts_with("| `dbussee` |"))
        .expect("the row of dbussee");
    assert!(
        !row.contains("calls only the bus itself"),
        "dbussee also reads files and runs programs: {row}"
    );
    assert!(
        row.contains("`--version`") && row.contains("systemctl"),
        "{row}"
    );
}

#[test]
fn continuous_integration_reads_the_release_the_format_is_mirrored_from() {
    let Some(workflow) = read(".github/workflows/ci.yml") else {
        return;
    };
    let mirrored = read("docs/reference/mirrored-sources.md").expect("the mirror table");
    let tag = mirrored
        .split("release tag `")
        .nth(1)
        .and_then(|rest| rest.split('`').next())
        .expect("a release tag in the table");
    assert!(
        !workflow.contains(&format!("ref: {tag}")) && !workflow.contains("ref: v0."),
        "the workflow names a tag of its own, which falls behind the table"
    );
    assert!(workflow.contains("steps.mirrored.outputs.tag"));
    // The row of what has been run names the same release.
    let readme = read("README.md").expect("README.md");
    let wanted = format!(
        "reference captures of lamco-dsi-tools {}",
        tag.trim_start_matches('v')
    );
    assert!(
        readme.contains(&wanted),
        "README.md's run of the reference captures isn't of {tag}"
    );
}

#[test]
fn continuous_integration_runs_the_checks_contributing_lists() {
    let Some(workflow) = read(".github/workflows/ci.yml") else {
        return;
    };
    for step in [
        "scripts/mirror-capture-format --check",
        "scripts/doc-coverage --check",
        "scripts/doc-commands",
        "LAMCO_DBUS_TOOLS_TEST_KEEP=1",
        "fuzz/fuzz_targets/*.rs",
        "cargo +nightly fuzz run",
        "-max_total_time=",
        "check --locked",
        "cargo deny --locked check licenses bans sources",
    ] {
        assert!(workflow.contains(step), "ci.yml doesn't run `{step}`");
    }
    // The minimum Rust is read from the manifest, not written a second time.
    assert!(workflow.contains("grep -m1 '^rust-version' Cargo.toml"));
}

#[test]
fn every_fuzz_source_is_a_declared_target_so_the_loop_over_them_runs() {
    let Some(manifest) = read("fuzz/Cargo.toml") else {
        return;
    };
    let declared: std::collections::BTreeSet<String> = manifest
        .lines()
        .filter_map(|l| l.strip_prefix("path = \"fuzz_targets/"))
        .filter_map(|l| l.strip_suffix(".rs\""))
        .map(str::to_owned)
        .collect();
    let on_disk: std::collections::BTreeSet<String> =
        std::fs::read_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("fuzz/fuzz_targets"))
            .expect("the fuzz targets")
            .filter_map(Result::ok)
            .filter_map(|e| {
                e.path()
                    .file_stem()
                    .map(|s| s.to_string_lossy().into_owned())
            })
            .collect();
    assert!(!declared.is_empty());
    assert_eq!(declared, on_disk);
}

#[test]
fn there_is_a_dependency_policy_and_no_unmaintained_time_crate() {
    let policy = read("deny.toml");
    // deny.toml isn't in a published package, so a package skips this.
    if let Some(policy) = policy {
        for section in ["[advisories]", "[licenses]", "[bans]", "[sources]"] {
            assert!(policy.contains(section), "deny.toml has no {section}");
        }
        assert!(
            !policy.contains("RUSTSEC-"),
            "an ignored advisory needs its reason written beside it; check this one has one"
        );
    }
    // RUSTSEC-2026-0543: chrono is unmaintained. It was used for two things,
    // writing the time and reading it back, which `wall_time` does.
    let manifest = read("Cargo.toml").expect("Cargo.toml");
    assert!(!manifest.contains("chrono"), "chrono is a dependency again");
    let lock = read("Cargo.lock").expect("Cargo.lock");
    assert!(
        !lock.contains("name = \"chrono\""),
        "chrono is in the lock file"
    );
}
