//! Tells whoever loads the library what is wrong with it.

use std::ffi::OsStr;
use std::fmt::Display;
use std::fs::File;
use std::io::{self, Write};
use std::os::unix::ffi::OsStrExt;
use std::path::PathBuf;

/// Collects problems in the file that the client data names, or else on the program's stderr.
#[derive(Debug)]
pub(crate) struct Report {
    file: Option<PathBuf>,
}

impl Report {
    pub(crate) fn new(client_data: &[u8]) -> Self {
        let file = OsStr::from_bytes(client_data);
        Self {
            file: (!file.is_empty()).then(|| file.into()),
        }
    }

    pub(crate) fn add(&self, problem: &dyn Display) {
        if self.write(problem).is_err() {
            // Nobody may read it any more, and `eprintln!` would panic then.
            let _ = writeln!(io::stderr(), "clrhook: {problem}");
        }
    }

    fn write(&self, problem: &dyn Display) -> io::Result<()> {
        let file = self.file.as_ref().ok_or(io::ErrorKind::NotFound)?;
        // The file has to exist already, so a wrong name creates nothing.
        writeln!(File::options().append(true).open(file)?, "{problem}")
    }
}

#[cfg(test)]
mod tests {
    use std::env;
    use std::process::Command;

    use super::*;

    /// Tells the test that it runs in a process of its own.
    const ALONE: &str = "CLRHOOK_TEST_ALONE";

    #[test]
    #[cfg_attr(miri, ignore = "Miri can't start processes")]
    fn goes_on_when_nobody_reads_the_problems() {
        if env::var_os(ALONE).is_some() {
            Report::new(&[]).add(&"a problem");
            return;
        }
        let (reader, writer) = io::pipe().unwrap();
        drop(reader);
        let output = Command::new(env::current_exe().unwrap())
            .args(["goes_on_when_nobody_reads_the_problems", "--nocapture"])
            .env(ALONE, "1")
            .stderr(writer)
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&output.stdout);
        assert!(output.status.success(), "{text}");
        assert!(text.contains("1 passed"), "{text}");
    }
}
