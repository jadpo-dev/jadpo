//! Seeded random edits of a whole project, for the tests that keep one
//! database across them and compare each check with a fresh one
//! (docs/compiler-runtime.md §2.4): lines moved, names changed across
//! files, files added, moved and deleted, syntax broken and repaired. The
//! same seed gives the same edits on every platform, so a failure repeats.
//! Shared by `jadpo-codegen` and `jadpo-lsp` through `#[path]`, beside
//! `mutate.rs`.

#![allow(dead_code)]

use std::collections::BTreeMap;
use std::path::Path;

use super::mutate::{Rng, mutate};

/// One edit: what it was, and each file it changed with its text now, or
/// `None` for one that is gone.
#[derive(Debug, Clone)]
pub struct Edit {
    pub what: String,
    pub changes: BTreeMap<String, Option<String>>,
}

/// A project being edited.
pub struct Edits {
    original: BTreeMap<String, String>,
    now: BTreeMap<String, String>,
    /// As it was before the last edit.
    before: BTreeMap<String, String>,
    rng: Rng,
}

/// Every source file and record under `root`, by path from it, but what a
/// build writes.
pub fn files(root: &Path) -> BTreeMap<String, String> {
    fn walk(root: &Path, dir: &Path, out: &mut BTreeMap<String, String>) {
        let entries = std::fs::read_dir(dir).expect("a folder");
        for entry in entries.map(|entry| entry.expect("an entry").path()) {
            let name = entry.file_name().unwrap_or_default().to_string_lossy();
            if entry.is_dir() {
                let skipped = [
                    "build",
                    "node_modules",
                    "typescript",
                    "web",
                    ".git",
                    ".jadpo",
                ];
                if !skipped.contains(&name.as_ref()) {
                    walk(root, &entry, out);
                }
            } else if let Ok(text) = std::fs::read_to_string(&entry) {
                let path = entry.strip_prefix(root).expect("under the root");
                let parts: Vec<_> = path.iter().map(|part| part.to_string_lossy()).collect();
                out.insert(parts.join("/"), text);
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(root, root, &mut out);
    out
}

impl Edits {
    pub fn new(files: BTreeMap<String, String>, seed: u64) -> Edits {
        Edits {
            original: files.clone(),
            before: files.clone(),
            now: files,
            rng: Rng(seed),
        }
    }

    /// The project's files after every edit so far.
    pub fn now(&self) -> &BTreeMap<String, String> {
        &self.now
    }

    /// Makes the next edit.
    pub fn next(&mut self) -> Edit {
        loop {
            self.before = self.now.clone();
            let what = self.edit();
            let mut changes: BTreeMap<String, Option<String>> = BTreeMap::new();
            for path in self.before.keys().chain(self.now.keys()) {
                if self.before.get(path) != self.now.get(path) {
                    changes.insert(path.clone(), self.now.get(path).cloned());
                }
            }
            if !changes.is_empty() {
                return Edit { what, changes };
            }
        }
    }

    /// Takes back the edit just made, for a test that can't make it.
    pub fn undo(&mut self, edit: &Edit) {
        for path in edit.changes.keys() {
            match self.before.get(path) {
                Some(text) => self.now.insert(path.clone(), text.clone()),
                None => self.now.remove(path),
            };
        }
    }

    fn pick(&mut self, among: impl Fn(&str) -> bool) -> String {
        let paths: Vec<&String> = self.now.keys().filter(|path| among(path)).collect();
        match paths.len() {
            0 => self.now.keys().next().expect("a file").clone(),
            count => paths[self.rng.below(count)].clone(),
        }
    }

    fn source(&mut self) -> String {
        self.pick(|path| path.ends_with(".jadpo"))
    }

    fn edit(&mut self) -> String {
        match self.rng.below(20) {
            0 | 1 => self.above(),
            2 | 3 => self.blank_line(),
            4 | 5 => self.move_block(),
            6 | 7 => self.rename_everywhere(),
            8 => self.rename_in_one_file(),
            9 | 10 => self.add_copy(),
            11 => self.move_file(),
            12 => {
                let path = self.source();
                self.now.remove(&path);
                format!("delete {path}")
            }
            13 | 14 => {
                let path = self.source();
                let text = mutate(&self.now[&path], &mut self.rng);
                self.now.insert(path.clone(), text);
                format!("break {path}")
            }
            15 => self.record(),
            16 | 17 => self.restore_one(),
            _ => {
                self.now = self.original.clone();
                "restore every file".to_string()
            }
        }
    }

    /// A line above everything in a file, which moves all of it.
    fn above(&mut self) -> String {
        let path = self.source();
        let line = ["\n", "// A note.\n", "// é\n\n"][self.rng.below(3)];
        let text = format!("{line}{}", self.now[&path]);
        self.now.insert(path.clone(), text);
        format!("{line:?} above {path}")
    }

    fn blank_line(&mut self) -> String {
        let path = self.source();
        let mut lines: Vec<&str> = self.now[&path].split('\n').collect();
        let at = self.rng.below(lines.len());
        lines.insert(at, "");
        let text = lines.join("\n");
        self.now.insert(path.clone(), text);
        format!("a blank line at {path}:{}", at + 1)
    }

    /// Two of a file's blank-line-separated blocks change places, or one
    /// moves to the end of another file.
    fn move_block(&mut self) -> String {
        let path = self.source();
        let mut blocks: Vec<String> = (self.now[&path].trim_end().split("\n\n"))
            .map(str::to_string)
            .collect();
        let a = self.rng.below(blocks.len());
        if self.rng.below(3) == 0 {
            let block = blocks.remove(a);
            self.now.insert(path.clone(), blocks.join("\n\n") + "\n");
            let to = self.source();
            let text = format!("{}\n\n{block}\n", self.now[&to].trim_end());
            self.now.insert(to.clone(), text);
            return format!("block {a} of {path} moved to {to}");
        }
        let b = self.rng.below(blocks.len());
        blocks.swap(a, b);
        self.now.insert(path.clone(), blocks.join("\n\n") + "\n");
        format!("blocks {a} and {b} of {path} swapped")
    }

    /// A word of a file that is long enough to be a name of its own.
    fn word(&mut self, path: &str) -> Option<String> {
        let words: Vec<&str> = self.now[path]
            .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
            .filter(|word| word.len() > 5 && word.starts_with(|c: char| c.is_ascii_alphabetic()))
            .collect();
        let count = words.len();
        (count > 0).then(|| words[self.rng.below(count)].to_string())
    }

    fn rename_everywhere(&mut self) -> String {
        let path = self.source();
        let Some(word) = self.word(&path) else {
            return String::new();
        };
        let to = format!("{word}s");
        for (path, text) in &mut self.now {
            if path.ends_with(".jadpo") {
                *text = replace_word(text, &word, &to);
            }
        }
        format!("`{word}` renamed `{to}` everywhere")
    }

    fn rename_in_one_file(&mut self) -> String {
        let path = self.source();
        let Some(word) = self.word(&path) else {
            return String::new();
        };
        let text = replace_word(&self.now[&path], &word, &format!("{word}s"));
        self.now.insert(path.clone(), text);
        format!("`{word}` renamed in {path} alone")
    }

    /// A copy of a file beside it, its declaration named after the file, or
    /// now and then as the first is, which declares one name twice.
    fn add_copy(&mut self) -> String {
        let path = self.source();
        let stem = path.strip_suffix(".jadpo").expect("a source file");
        let (_, name) = stem.rsplit_once('/').unwrap_or(("", stem));
        let copy = format!("{stem}_again.jadpo");
        let mut text = self.now[&path].clone();
        if self.rng.below(4) != 0 {
            let upper = |name: &str| -> String {
                name.split('_')
                    .map(|word| match word.split_at_checked(1) {
                        Some((first, rest)) => first.to_uppercase() + rest,
                        None => String::new(),
                    })
                    .collect()
            };
            let again = format!("{name}_again");
            text = replace_word(&text, name, &again);
            text = replace_word(&text, &upper(name), &upper(&again));
        }
        self.now.insert(copy.clone(), text);
        format!("add {copy}")
    }

    /// A file moves to the folder another is in.
    fn move_file(&mut self) -> String {
        let (path, beside) = (self.source(), self.source());
        let name = path.rsplit('/').next().expect("a name");
        let to = match beside.rsplit_once('/') {
            Some((folder, _)) => format!("{folder}/{name}"),
            None => name.to_string(),
        };
        let text = self.now.remove(&path).expect("the file");
        self.now.insert(to.clone(), text);
        format!("{path} moved to {to}")
    }

    /// A record loses a line, or goes.
    fn record(&mut self) -> String {
        let is_record = |path: &str| path.ends_with(".jadpo_record") || path == "jadpo.lock";
        let path = self.pick(is_record);
        if !is_record(&path) {
            return String::new();
        }
        if self.rng.below(3) == 0 {
            self.now.remove(&path);
            return format!("delete {path}");
        }
        let mut lines: Vec<&str> = self.now[&path].split('\n').collect();
        let at = self.rng.below(lines.len());
        lines.remove(at);
        let text = lines.join("\n");
        self.now.insert(path.clone(), text);
        format!("line {} of {path} removed", at + 1)
    }

    /// One file that differs from how it began goes back to that.
    fn restore_one(&mut self) -> String {
        let changed: Vec<String> = self
            .original
            .keys()
            .chain(self.now.keys())
            .filter(|path| self.original.get(*path) != self.now.get(*path))
            .cloned()
            .collect();
        if changed.is_empty() {
            return String::new();
        }
        let path = changed[self.rng.below(changed.len())].clone();
        match self.original.get(&path) {
            Some(text) => self.now.insert(path.clone(), text.clone()),
            None => self.now.remove(&path),
        };
        format!("restore {path}")
    }
}

/// `text` with each whole word `from` written `to`.
fn replace_word(text: &str, from: &str, to: &str) -> String {
    let part = |c: char| c.is_ascii_alphanumeric() || c == '_';
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find(from) {
        let after = &rest[at + from.len()..];
        let whole = !rest[..at].ends_with(part)
            && !(at == 0 && out.ends_with(part))
            && !after.starts_with(part);
        out.push_str(&rest[..at]);
        out.push_str(if whole { to } else { from });
        rest = after;
    }
    out.push_str(rest);
    out
}
