//! `JUnit` reports for `dbustell`: One case for each finding or difference,
//! so a CI system shows what a capture says.

use std::fmt::Write;
use std::path::Path;

/// One case: Its name, and why it failed, when it did.
pub(crate) struct Case {
    pub name: String,
    pub failure: Option<String>,
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

pub(crate) fn write(path: &Path, suite: &str, cases: &[Case]) -> std::io::Result<()> {
    let failures = cases.iter().filter(|c| c.failure.is_some()).count();
    let mut xml = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<testsuite name=\"{}\" tests=\"{}\" failures=\"{failures}\">\n",
        escape(suite),
        cases.len()
    );
    for case in cases {
        let name = escape(&case.name);
        match &case.failure {
            None => {
                let _ = writeln!(xml, "  <testcase name=\"{name}\"/>");
            }
            Some(why) => {
                let why = escape(why);
                let _ = writeln!(
                    xml,
                    "  <testcase name=\"{name}\">\n    <failure message=\"{why}\">{why}</failure>\n  </testcase>"
                );
            }
        }
    }
    xml.push_str("</testsuite>\n");
    std::fs::write(path, xml)
}
