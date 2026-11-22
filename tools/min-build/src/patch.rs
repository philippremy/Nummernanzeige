//! Patches for git dependencies, applied to Cargo's own checkout.
//!
//! `patches/<repository>/*.patch` in the project holds unified diffs (as
//! `git diff` or `git format-patch` write them) for the git dependency whose
//! URL ends in `<repository>`, e.g. `patches/gpui-ce/` for
//! `https://github.com/gpui-ce/gpui-ce`. They are applied in file-name order.
//!
//! They are applied in place, to the checkout in `CARGO_HOME` (which belongs
//! to this program alone). Cargo does not check git checkouts for changes, and
//! the dependency keeps its source and version, so `Cargo.lock` and `--locked`
//! are unaffected. A marker file in the checkout records which patch set was
//! applied; when the set changes, the checkout is deleted, Cargo recreates it
//! unmodified, and the new set is applied.

use std::{
    collections::BTreeSet,
    fmt, fs, io,
    path::{Component, Path, PathBuf},
};

use sha2::{Digest, Sha256};

/// Records the SHA-256 of the applied patch set, inside the checkout.
const MARKER: &str = ".nummernanzeige-patches";
/// Cargo writes this into the root of every finished git checkout.
const CHECKOUT_DONE: &str = ".cargo-ok";

/// The patches for one git repository.
pub struct PatchSet {
    /// Last segment of the repository URL, e.g. `gpui-ce`.
    pub repository: String,
    patches: Vec<(String, Vec<FilePatch>)>,
    hash: String,
}

/// Reads all patch sets from `folder` (`patches/` in the project). A missing
/// folder means no patches.
pub fn load(folder: &Path) -> Result<Vec<PatchSet>, PatchError> {
    let mut sets = Vec::new();
    let entries = match fs::read_dir(folder) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(sets),
        Err(error) => return Err(PatchError::io(folder, error)),
    };
    let mut repositories: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.is_dir())
        .collect();
    repositories.sort();

    for folder in repositories {
        let repository = folder
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        let mut files: Vec<PathBuf> = fs::read_dir(&folder)
            .map_err(|error| PatchError::io(&folder, error))?
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .filter(|path| {
                path.extension()
                    .is_some_and(|extension| extension == "patch")
            })
            .collect();
        files.sort();

        let mut hasher = Sha256::new();
        let mut patches = Vec::new();
        for file in files {
            let name = file
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
            let text = fs::read_to_string(&file).map_err(|error| PatchError::io(&file, error))?;
            // Line endings may differ by how Git checked the file out.
            let text = text.replace("\r\n", "\n");
            hasher.update(name.as_bytes());
            hasher.update([0]);
            hasher.update(text.as_bytes());
            hasher.update([0]);
            let parsed = parse(&text).map_err(|reason| PatchError::Parse {
                patch: name.clone(),
                reason,
            })?;
            patches.push((name, parsed));
        }
        if !patches.is_empty() {
            let hash = hasher
                .finalize()
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect();
            sets.push(PatchSet {
                repository,
                patches,
                hash,
            });
        }
    }
    Ok(sets)
}

/// The repository name a Cargo source belongs to, if it is a git source:
/// `git+https://github.com/gpui-ce/gpui-ce?branch=main#cae4b47…` gives
/// `gpui-ce`.
pub fn git_repository(source: &str) -> Option<&str> {
    let url = source.strip_prefix("git+")?;
    let url = url.split(['#', '?']).next()?;
    let name = url.trim_end_matches('/').rsplit('/').next()?;
    Some(name.strip_suffix(".git").unwrap_or(name))
}

/// The root of the Cargo git checkout a package's manifest lies in.
pub fn checkout_root(manifest: &Path) -> Option<PathBuf> {
    manifest
        .ancestors()
        .skip(1)
        .find(|folder| folder.join(CHECKOUT_DONE).is_file())
        .map(Path::to_owned)
}

/// Whether `root` already carries exactly this patch set.
pub fn is_applied(set: &PatchSet, root: &Path) -> bool {
    fs::read_to_string(root.join(MARKER)).is_ok_and(|hash| hash.trim() == set.hash)
}

/// Whether `root` carries some patch set (maybe an older one).
pub fn is_modified(root: &Path) -> bool {
    root.join(MARKER).exists()
}

/// Deletes a checkout, so that Cargo recreates it unmodified. Clears the
/// read-only flag first: Windows refuses to delete read-only files, and Git
/// marks its object files that way.
pub fn remove_checkout(root: &Path) -> Result<(), PatchError> {
    fn make_writable(path: &Path) -> io::Result<()> {
        let metadata = fs::symlink_metadata(path)?;
        if metadata.is_dir() {
            for entry in fs::read_dir(path)? {
                make_writable(&entry?.path())?;
            }
        }
        let mut permissions = metadata.permissions();
        if permissions.readonly() {
            #[allow(clippy::permissions_set_readonly_false)]
            permissions.set_readonly(false);
            fs::set_permissions(path, permissions)?;
        }
        Ok(())
    }
    make_writable(root)
        .and_then(|()| fs::remove_dir_all(root))
        .map_err(|error| PatchError::io(root, error))
}

/// Applies the set to the checkout at `root` and returns the files it changed
/// (relative to `root`). Every patch is checked before anything is written.
pub fn apply(set: &PatchSet, root: &Path) -> Result<BTreeSet<PathBuf>, PatchError> {
    // Contents after each patch, by path; later patches build on earlier ones.
    let mut changed: Vec<(PathBuf, Option<Document>)> = Vec::new();

    for (name, files) in &set.patches {
        for file in files {
            let path = file.path.clone();
            let position = changed.iter().position(|(changed, _)| *changed == path);
            let current = match position {
                Some(index) => changed[index].1.clone(),
                None => read_document(&root.join(&path))
                    .map_err(|error| PatchError::io(&root.join(&path), error))?,
            };
            let result = file.apply(current).map_err(|reason| PatchError::Mismatch {
                patch: name.clone(),
                file: path.clone(),
                reason,
            })?;
            match position {
                Some(index) => changed[index].1 = result,
                None => changed.push((path, result)),
            }
        }
    }

    for (path, document) in &changed {
        let full = root.join(path);
        let written = match document {
            Some(document) => full
                .parent()
                .map_or(Ok(()), fs::create_dir_all)
                .and_then(|()| fs::write(&full, document.render())),
            None => match fs::remove_file(&full) {
                Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
                other => other,
            },
        };
        written.map_err(|error| PatchError::io(&full, error))?;
    }
    fs::write(root.join(MARKER), &set.hash).map_err(|error| PatchError::io(root, error))?;
    Ok(changed.into_iter().map(|(path, _)| path).collect())
}

/// A text file as lines, remembering its line ending and final newline.
#[derive(Clone, Debug, PartialEq)]
struct Document {
    lines: Vec<String>,
    crlf: bool,
    final_newline: bool,
}

impl Document {
    fn render(&self) -> String {
        let ending = if self.crlf { "\r\n" } else { "\n" };
        let mut text = self.lines.join(ending);
        if self.final_newline && !self.lines.is_empty() {
            text.push_str(ending);
        }
        text
    }
}

/// `None` if the file does not exist.
fn read_document(path: &Path) -> io::Result<Option<Document>> {
    match fs::read_to_string(path) {
        Ok(text) => Ok(Some(Document::parse(&text))),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

impl Document {
    fn parse(text: &str) -> Self {
        let crlf = text.contains("\r\n");
        let final_newline = text.ends_with('\n');
        let body = text.strip_suffix('\n').unwrap_or(text);
        let lines = if text.is_empty() {
            Vec::new()
        } else {
            body.split('\n')
                .map(|line| line.strip_suffix('\r').unwrap_or(line).to_owned())
                .collect()
        };
        Document {
            lines,
            crlf,
            final_newline,
        }
    }
}

/// The changes to one file.
#[derive(Debug)]
struct FilePatch {
    /// Relative to the repository root.
    path: PathBuf,
    creates: bool,
    deletes: bool,
    hunks: Vec<Hunk>,
}

#[derive(Debug)]
struct Hunk {
    /// 1-based line the hunk starts at in the original file.
    old_start: usize,
    old: Vec<String>,
    new: Vec<String>,
    /// Whether the new side ends the file without a newline.
    new_without_final_newline: bool,
}

impl FilePatch {
    fn apply(&self, document: Option<Document>) -> Result<Option<Document>, String> {
        let mut document = match (document, self.creates) {
            (None, true) => Document {
                lines: Vec::new(),
                crlf: false,
                final_newline: true,
            },
            (Some(_), true) => return Err("die Datei gibt es schon".into()),
            (None, false) => return Err("die Datei fehlt".into()),
            (Some(document), false) => document,
        };

        // Lines the earlier hunks added or removed.
        let mut shift: isize = 0;
        for hunk in &self.hunks {
            let expected = (hunk.old_start.saturating_sub(1) as isize + shift).max(0) as usize;
            let at = find(&document.lines, &hunk.old, expected)
                .ok_or_else(|| format!("Abschnitt ab Zeile {} passt nicht", hunk.old_start))?;
            document
                .lines
                .splice(at..at + hunk.old.len(), hunk.new.iter().cloned());
            shift += hunk.new.len() as isize - hunk.old.len() as isize;
            if at + hunk.new.len() == document.lines.len() {
                document.final_newline = !hunk.new_without_final_newline;
            }
        }

        if self.deletes {
            if !document.lines.is_empty() {
                return Err("die zu löschende Datei ist nicht leer".into());
            }
            return Ok(None);
        }
        Ok(Some(document))
    }
}

/// Where `needle` occurs in `lines`, searching outward from `expected`.
fn find(lines: &[String], needle: &[String], expected: usize) -> Option<usize> {
    let fits =
        |at: usize| at + needle.len() <= lines.len() && lines[at..at + needle.len()] == *needle;
    let last = lines.len().saturating_sub(needle.len());
    let expected = expected.min(last);
    (0..=last).find_map(|distance| {
        let below = expected.checked_sub(distance).filter(|&at| fits(at));
        below.or_else(|| Some(expected + distance).filter(|&at| at <= last && fits(at)))
    })
}

/// Parses a unified diff. Text outside the file sections (a `format-patch`
/// message, its signature) is skipped.
fn parse(text: &str) -> Result<Vec<FilePatch>, String> {
    let mut files = Vec::new();
    let mut lines = text.lines().peekable();

    while let Some(line) = lines.next() {
        let Some(old_path) = line.strip_prefix("--- ") else {
            continue;
        };
        let Some(new_path) = lines.peek().and_then(|next| next.strip_prefix("+++ ")) else {
            continue;
        };
        lines.next();

        let old_path = diff_path(old_path, "a/");
        let new_path = diff_path(new_path, "b/");
        let (creates, deletes) = (old_path.is_none(), new_path.is_none());
        let path = new_path.or(old_path).ok_or("Abschnitt ohne Dateinamen")?;
        let path = safe_relative(&path).ok_or_else(|| format!("unzulässiger Pfad: {path}"))?;

        let mut hunks = Vec::new();
        while let Some(header) = lines.peek().and_then(|line| line.strip_prefix("@@ ")) {
            let (old_start, old_count, new_count) =
                hunk_header(header).ok_or_else(|| format!("unlesbarer Abschnitt: @@ {header}"))?;
            lines.next();

            let mut hunk = Hunk {
                old_start,
                old: Vec::new(),
                new: Vec::new(),
                new_without_final_newline: false,
            };
            let (mut old_left, mut new_left) = (old_count, new_count);
            // The `\ No newline` marker refers to the line just before it.
            let mut last_side = ' ';
            while old_left > 0 || new_left > 0 || lines.peek().is_some_and(|l| l.starts_with('\\'))
            {
                let Some(line) = lines.next() else {
                    return Err(format!("Abschnitt in {} bricht ab", path.display()));
                };
                let (kind, content) = line.split_at(line.len().min(1));
                let content = content.to_owned();
                match kind {
                    // Some editors strip the single space of empty context lines.
                    " " | "" if old_left > 0 && new_left > 0 => {
                        hunk.old.push(content.clone());
                        hunk.new.push(content);
                        old_left -= 1;
                        new_left -= 1;
                    }
                    "-" if old_left > 0 => {
                        hunk.old.push(content);
                        old_left -= 1;
                    }
                    "+" if new_left > 0 => {
                        hunk.new.push(content);
                        new_left -= 1;
                    }
                    "\\" => {
                        if last_side != '-' {
                            hunk.new_without_final_newline = true;
                        }
                        continue;
                    }
                    _ => return Err(format!("unerwartete Zeile in {}: {line}", path.display())),
                }
                last_side = kind.chars().next().unwrap_or(' ');
            }
            hunks.push(hunk);
        }
        files.push(FilePatch {
            path,
            creates,
            deletes,
            hunks,
        });
    }

    if files.is_empty() {
        return Err("enthält keine Änderungen".into());
    }
    Ok(files)
}

/// `a/crates/x.rs` gives `crates/x.rs`; `/dev/null` gives `None`.
fn diff_path(raw: &str, prefix: &str) -> Option<String> {
    let raw = raw.split('\t').next().unwrap_or(raw).trim_end();
    (raw != "/dev/null").then(|| raw.strip_prefix(prefix).unwrap_or(raw).to_owned())
}

/// Accepts only plain relative paths, so a patch cannot write outside the
/// checkout.
fn safe_relative(path: &str) -> Option<PathBuf> {
    let path = Path::new(path);
    path.components()
        .all(|component| matches!(component, Component::Normal(_)))
        .then(|| path.to_owned())
}

/// `-12,7 +12,9 @@ fn …` gives `(12, 7, 9)`. A missing count means 1.
fn hunk_header(header: &str) -> Option<(usize, usize, usize)> {
    let mut parts = header.split_whitespace();
    let range = |part: Option<&str>, sign: char| -> Option<(usize, usize)> {
        let part = part?.strip_prefix(sign)?;
        let (start, count) = part.split_once(',').unwrap_or((part, "1"));
        Some((start.parse().ok()?, count.parse().ok()?))
    };
    let (old_start, old_count) = range(parts.next(), '-')?;
    let (_, new_count) = range(parts.next(), '+')?;
    Some((old_start, old_count, new_count))
}

#[derive(Debug)]
pub enum PatchError {
    Io {
        path: PathBuf,
        source: io::Error,
    },
    Parse {
        patch: String,
        reason: String,
    },
    Mismatch {
        patch: String,
        file: PathBuf,
        reason: String,
    },
    /// The dependency a patch folder is named after is not in the build.
    UnknownRepository(String),
}

impl PatchError {
    fn io(path: &Path, source: io::Error) -> Self {
        Self::Io {
            path: path.to_owned(),
            source,
        }
    }
}

impl fmt::Display for PatchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io { path, source } => {
                write!(
                    f,
                    "Zugriff auf {} fehlgeschlagen ({source})",
                    path.display()
                )
            }
            Self::Parse { patch, reason } => write!(f, "Patch {patch} ist fehlerhaft: {reason}"),
            Self::Mismatch {
                patch,
                file,
                reason,
            } => write!(
                f,
                "Patch {patch} passt nicht zu {}: {reason}",
                file.display()
            ),
            Self::UnknownRepository(repository) => write!(
                f,
                "Für {repository} gibt es Patches, aber das Projekt verwendet {repository} \
                 nicht (mehr) als Git-Abhängigkeit"
            ),
        }
    }
}

impl std::error::Error for PatchError {}

#[cfg(test)]
mod tests {
    use super::*;

    fn document(text: &str) -> Option<Document> {
        Some(Document::parse(text))
    }

    const PATCH: &str = "From abc Mon Sep 17 00:00:00 2001\n\
        Subject: [PATCH] Example\n\
        \n\
        --- a/x.rs\n\
        +++ b/x.rs\n\
        @@ -2,3 +2,4 @@ fn main() {\n \
        two\n\
        -three\n\
        +THREE\n\
        +three and a half\n \
        four\n\
        diff --git a/new.rs b/new.rs\n\
        new file mode 100644\n\
        --- /dev/null\n\
        +++ b/new.rs\n\
        @@ -0,0 +1,2 @@\n\
        +a\n\
        +b\n\
        -- \n\
        2.50.0\n";

    #[test]
    fn applies_changes_and_new_files() {
        let files = parse(PATCH).unwrap();
        assert_eq!(files.len(), 2);

        let changed = files[0]
            .apply(document("one\ntwo\nthree\nfour\nfive\n"))
            .unwrap()
            .unwrap();
        assert_eq!(
            changed.render(),
            "one\ntwo\nTHREE\nthree and a half\nfour\nfive\n"
        );

        let created = files[1].apply(None).unwrap().unwrap();
        assert_eq!(created.render(), "a\nb\n");
    }

    #[test]
    fn keeps_crlf_and_tolerates_moved_lines() {
        let files = parse(PATCH).unwrap();
        let changed = files[0]
            .apply(document("zero\r\none\r\ntwo\r\nthree\r\nfour\r\n"))
            .unwrap()
            .unwrap();
        assert_eq!(
            changed.render(),
            "zero\r\none\r\ntwo\r\nTHREE\r\nthree and a half\r\nfour\r\n"
        );
    }

    #[test]
    fn rejects_mismatches_and_escaping_paths() {
        let files = parse(PATCH).unwrap();
        assert!(files[0].apply(document("one\ntwo\n3\nfour\n")).is_err());
        assert!(files[1].apply(document("exists\n")).is_err());
        assert!(parse("--- a/../x\n+++ b/../x\n@@ -1 +1 @@\n-a\n+b\n").is_err());
    }

    #[test]
    fn repository_names() {
        assert_eq!(
            git_repository("git+https://github.com/gpui-ce/gpui-ce?branch=main#cae4b47"),
            Some("gpui-ce")
        );
        assert_eq!(
            git_repository("git+https://github.com/a/b.git#0123"),
            Some("b")
        );
        assert_eq!(
            git_repository("registry+https://github.com/rust-lang/crates.io-index"),
            None
        );
    }
}
