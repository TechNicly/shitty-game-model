//! lockcheck: protects reviewed code from unreviewed changes.
//!
//! LOCK.toml lists protected paths (files or folders) and a blake3 hash per file.
//! `cargo run -p lockcheck` exits with 1 if any protected file changed, appeared or vanished.
//! `cargo run -p lockcheck -- --update` rewrites the hashes after a human review.
//!
//! This is a tripwire for AI edits, not security: the real gate is human review.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

const LOCK_FILE: &str = "LOCK.toml";
const HEADER: &str = "# Protected paths. AI changes to these are blocked by the pre-commit hook.\n\
# Add a path after it passes its review gate, then lock it as a human commit:\n\
#   $env:GM_HUMAN_COMMIT=1; cargo run -p lockcheck -- --update; git commit -am \"lock\"; Remove-Item Env:GM_HUMAN_COMMIT\n\n";

#[derive(Debug, Default, Serialize, Deserialize, PartialEq)]
struct LockFile {
    #[serde(default)]
    protected: Vec<String>,
    #[serde(default)]
    hashes: BTreeMap<String, String>,
}

fn repo_root() -> PathBuf {
    let mut dir = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    loop {
        if dir.join(LOCK_FILE).exists() {
            return dir;
        }
        if !dir.pop() {
            return std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
        }
    }
}

fn hash_protected(root: &Path, protected: &[String]) -> std::io::Result<BTreeMap<String, String>> {
    let mut out = BTreeMap::new();
    for entry in protected {
        let path = root.join(entry);
        for f in walkdir::WalkDir::new(&path).sort_by_file_name() {
            let f = f.map_err(std::io::Error::other)?;
            if !f.file_type().is_file() || f.path().components().any(|c| c.as_os_str() == "target")
            {
                continue;
            }
            let rel = f
                .path()
                .strip_prefix(root)
                .unwrap_or(f.path())
                .to_string_lossy()
                .replace('\\', "/");
            // Normalise line endings so checkouts on different systems hash the same.
            let bytes = std::fs::read(f.path())?;
            let text_normalised: Vec<u8> = bytes.iter().copied().filter(|&b| b != b'\r').collect();
            out.insert(rel, blake3::hash(&text_normalised).to_hex().to_string());
        }
    }
    Ok(out)
}

fn diff(expected: &BTreeMap<String, String>, actual: &BTreeMap<String, String>) -> Vec<String> {
    let mut problems = Vec::new();
    for (path, hash) in expected {
        match actual.get(path) {
            None => problems.push(format!("deleted:  {path}")),
            Some(h) if h != hash => problems.push(format!("changed:  {path}")),
            _ => {}
        }
    }
    for path in actual.keys() {
        if !expected.contains_key(path) {
            problems.push(format!("added:    {path}"));
        }
    }
    problems
}

fn main() -> ExitCode {
    let update = std::env::args().any(|a| a == "--update");
    let root = repo_root();
    let lock_path = root.join(LOCK_FILE);
    let text = std::fs::read_to_string(&lock_path).unwrap_or_default();
    let mut lock: LockFile = match toml::from_str(&text) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("lockcheck: can't read {LOCK_FILE}: {e}");
            return ExitCode::from(2);
        }
    };
    let actual = match hash_protected(&root, &lock.protected) {
        Ok(a) => a,
        Err(e) => {
            eprintln!("lockcheck: can't read protected files: {e}");
            return ExitCode::from(2);
        }
    };
    if update {
        lock.hashes = actual;
        let body = toml::to_string(&lock).unwrap_or_default();
        if let Err(e) = std::fs::write(&lock_path, format!("{HEADER}{body}")) {
            eprintln!("lockcheck: can't write {LOCK_FILE}: {e}");
            return ExitCode::from(2);
        }
        println!("lockcheck: locked {} file(s)", lock.hashes.len());
        return ExitCode::SUCCESS;
    }
    let problems = diff(&lock.hashes, &actual);
    if problems.is_empty() {
        println!("lockcheck: {} protected file(s) unchanged", actual.len());
        ExitCode::SUCCESS
    } else {
        eprintln!("lockcheck: protected files changed without review:");
        for p in problems {
            eprintln!("  {p}");
        }
        ExitCode::from(1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn map(items: &[(&str, &str)]) -> BTreeMap<String, String> {
        items
            .iter()
            .map(|(a, b)| (a.to_string(), b.to_string()))
            .collect()
    }

    #[test]
    fn detects_changes_additions_and_deletions() {
        let expected = map(&[("a", "1"), ("b", "2"), ("c", "3")]);
        let actual = map(&[("a", "1"), ("b", "X"), ("d", "4")]);
        let p = diff(&expected, &actual);
        assert!(p.iter().any(|s| s.contains("changed:  b")));
        assert!(p.iter().any(|s| s.contains("deleted:  c")));
        assert!(p.iter().any(|s| s.contains("added:    d")));
        assert_eq!(p.len(), 3);
    }

    #[test]
    fn unchanged_is_clean() {
        let m = map(&[("a", "1")]);
        assert!(diff(&m, &m).is_empty());
    }

    #[test]
    fn lock_file_round_trips() {
        let lock = LockFile {
            protected: vec!["crates/gm_laws".into()],
            hashes: map(&[("crates/gm_laws/src/lib.rs", "abc")]),
        };
        let text = format!("{HEADER}{}", toml::to_string(&lock).unwrap());
        let back: LockFile = toml::from_str(&text).unwrap();
        assert_eq!(back, lock);
    }
}
