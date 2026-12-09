//! `.claude-account` marker files.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::account::Selection;
use crate::error::Error;
use crate::worktree;

pub const FILE_NAME: &str = ".claude-account";

/// The name in a marker's text: the first line that is not empty once `#`
/// comments are stripped, trimmed. Not validated here.
pub fn parse(text: &str) -> Option<&str> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    text.lines()
        .map(|line| line.split_once('#').map_or(line, |(name, _)| name).trim())
        .find(|line| !line.is_empty())
}

/// Reads the marker at `path`. `Ok(None)` means there is no marker there; a
/// marker that exists but can't be read or names nothing is an error, never
/// skipped.
pub fn read(path: &Path) -> Result<Option<String>, Error> {
    let error = |source| Error::Read {
        path: path.to_owned(),
        source,
    };
    // Something else at the path, such as a folder or a pipe, which would
    // keep the read waiting, is an unusable marker.
    match fs::metadata(path) {
        Ok(found) if !found.is_file() => return Err(error(io::Error::other("not a file"))),
        _ => {}
    }
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(source) => return Err(error(source)),
    };
    let text = String::from_utf8(bytes).map_err(|_| Error::NotUtf8 {
        path: path.to_owned(),
    })?;
    match parse(&text) {
        Some(name) => Ok(Some(name.to_owned())),
        None => Err(Error::EmptyMarker {
            path: path.to_owned(),
        }),
    }
}

/// The folders a marker is looked for in, nearest first: `start` and its
/// parents, up to `/`. From the top of a linked git worktree, though, the
/// walk goes on from the worktree's repo rather than from the folder the
/// worktree is kept in, such as `~/.herdr/worktrees/<repo>`. So a worktree
/// gets its repo's account, and a marker in the home folder doesn't come
/// first. It goes to a repo once at most.
struct Walk {
    start: Option<PathBuf>,
    last: Option<PathBuf>,
    /// The repo the walk went on from, once it has.
    repo: Option<PathBuf>,
}

impl Walk {
    fn new(start: &Path) -> Self {
        Self {
            start: Some(start.to_owned()),
            last: None,
            repo: None,
        }
    }
}

impl Iterator for Walk {
    type Item = PathBuf;

    fn next(&mut self) -> Option<PathBuf> {
        let dir = match self.start.take() {
            Some(start) => start,
            // Looked at only once the caller has found no marker in `last`,
            // so `repo` is set only when the walk really went there.
            None => {
                let last = self.last.take()?;
                match self.repo.is_none().then(|| worktree::repo(&last)) {
                    Some(Some(repo)) => {
                        self.repo = Some(repo.clone());
                        repo
                    }
                    _ => last.parent()?.to_owned(),
                }
            }
        };
        self.last = Some(dir.clone());
        Some(dir)
    }
}

/// What [`find`] found.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Lookup {
    /// The nearest marker, with the raw name it contains.
    pub marker: Option<(PathBuf, String)>,
    /// The repo the walk went on from, when it started in a linked git
    /// worktree with no marker of its own.
    pub repo: Option<PathBuf>,
}

/// The nearest marker from `start` up (see [`Walk`]).
pub fn find(start: &Path) -> Result<Lookup, Error> {
    let mut walk = Walk::new(start);
    let mut marker = None;
    for dir in walk.by_ref() {
        let path = dir.join(FILE_NAME);
        if let Some(name) = read(&path)? {
            marker = Some((path, name));
            break;
        }
    }
    Ok(Lookup {
        marker,
        repo: walk.repo,
    })
}

/// The path of the nearest marker from `start` up (see [`Walk`]), without
/// reading it.
pub fn nearest(start: &Path) -> Option<PathBuf> {
    Walk::new(start)
        .map(|dir| dir.join(FILE_NAME))
        .find(|path| path.exists())
}

/// Writes a marker naming `selection` into `dir`, replacing any existing one.
pub fn write(dir: &Path, selection: &Selection) -> io::Result<PathBuf> {
    let path = dir.join(FILE_NAME);
    fs::write(&path, format!("{selection}\n"))?;
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::Tree;

    #[test]
    fn parse_plain_name() {
        assert_eq!(parse("work"), Some("work"));
        assert_eq!(parse("work\n"), Some("work"));
        assert_eq!(parse("work\r\n"), Some("work"));
        assert_eq!(parse("  work \t\n"), Some("work"));
    }

    #[test]
    fn parse_skips_blank_lines_and_comments() {
        assert_eq!(
            parse("\n\n# which account\n  # indented\n\nwork\n"),
            Some("work")
        );
    }

    #[test]
    fn parse_strips_inline_comment() {
        assert_eq!(parse("work # the day job"), Some("work"));
        assert_eq!(parse("work#tight"), Some("work"));
    }

    #[test]
    fn parse_takes_first_name_only() {
        assert_eq!(parse("work\npersonal\n"), Some("work"));
    }

    #[test]
    fn parse_strips_bom() {
        assert_eq!(parse("\u{feff}work\n"), Some("work"));
    }

    #[test]
    fn parse_keeps_invalid_text_for_the_caller_to_reject() {
        assert_eq!(parse("Work Account\n"), Some("Work Account"));
    }

    #[test]
    fn parse_empty() {
        assert_eq!(parse(""), None);
        assert_eq!(parse("\n  \n"), None);
        assert_eq!(parse("# only a comment\n#another\n"), None);
    }

    #[test]
    fn find_in_start_dir() {
        let tree = Tree::new();
        let marker = tree.marker("work", "work\n");
        assert_eq!(
            find(&tree.dir("work")).unwrap().marker,
            Some((marker, "work".into()))
        );
    }

    #[test]
    fn find_walks_up() {
        let tree = Tree::new();
        let marker = tree.marker("work", "work\n");
        assert_eq!(
            find(&tree.dir("work/a/b/c")).unwrap().marker,
            Some((marker, "work".into()))
        );
    }

    #[test]
    fn find_returns_nearest() {
        let tree = Tree::new();
        tree.marker("", "personal\n");
        let inner = tree.marker("work", "work\n");
        assert_eq!(
            find(&tree.dir("work/repo")).unwrap().marker,
            Some((inner, "work".into()))
        );
    }

    #[test]
    fn find_nothing() {
        let tree = Tree::new();
        assert_eq!(find(&tree.dir("a/b")).unwrap(), Lookup::default());
    }

    #[test]
    fn a_worktree_goes_by_its_repo_not_the_folder_it_is_kept_in() {
        let tree = Tree::new();
        tree.marker("", "personal\n");
        tree.marker("parked", "oss\n");
        let work = tree.marker("work", "work\n");
        let top = tree.worktree("work/repo", "parked/repo/wt");
        assert_eq!(
            find(&top.join("src")).unwrap(),
            Lookup {
                marker: Some((work, "work".into())),
                repo: Some(tree.root.join("work/repo")),
            }
        );
        assert_eq!(
            nearest(&top.join("src")),
            Some(tree.root.join("work").join(FILE_NAME))
        );
    }

    #[test]
    fn a_marker_in_the_worktree_comes_first() {
        let tree = Tree::new();
        tree.marker("work", "work\n");
        let top = tree.worktree("work/repo", "parked/wt");
        let own = tree.marker("parked/wt", "personal\n");
        assert_eq!(
            find(&tree.dir("parked/wt/src")).unwrap(),
            Lookup {
                marker: Some((own, "personal".into())),
                repo: None,
            }
        );
        assert_eq!(nearest(&top), Some(top.join(FILE_NAME)));
    }

    #[test]
    fn a_worktree_with_no_marker_anywhere_says_where_it_looked() {
        let tree = Tree::new();
        let top = tree.worktree("code/repo", "parked/wt");
        assert_eq!(
            find(&top).unwrap(),
            Lookup {
                marker: None,
                repo: Some(tree.root.join("code/repo")),
            }
        );
        assert_eq!(nearest(&top), None);
    }

    #[test]
    fn a_worktree_inside_its_repo_finds_the_same_marker() {
        // Claude Code's `.claude/worktrees/<name>`.
        let tree = Tree::new();
        let work = tree.marker("work", "work\n");
        let top = tree.worktree("work/repo", "work/repo/.claude/worktrees/wt");
        assert_eq!(find(&top).unwrap().marker, Some((work, "work".into())));
    }

    #[test]
    fn a_worktree_of_a_repo_with_its_git_dir_elsewhere_walks_its_own_parents() {
        // `git init --separate-git-dir`: the repo's `.git` doesn't say where
        // the checkout is, so the worktree's parents are all there is.
        let tree = Tree::new();
        let work = tree.marker("work", "work\n");
        let admin = tree.dir("storage/gitdata/worktrees/wt");
        fs::write(admin.join("commondir"), "../..\n").unwrap();
        let top = tree.dir("work/repo/.claude/worktrees/wt");
        fs::write(top.join(".git"), format!("gitdir: {}\n", admin.display())).unwrap();
        assert_eq!(
            find(&top).unwrap(),
            Lookup {
                marker: Some((work, "work".into())),
                repo: None,
            }
        );
    }

    #[test]
    fn a_worktree_of_a_bare_repo_finds_the_repos_marker() {
        // Kept apart from the repo, so only knowing it's bare, even with
        // `bare = "true"` quoted, leads to the marker.
        let tree = Tree::new();
        let project = tree.marker("project", "work\n");
        let admin = tree.dir("project/.bare/worktrees/wt");
        fs::write(admin.join("commondir"), "../..\n").unwrap();
        let config = "[core]\n\tbare = \"true\"\n";
        fs::write(tree.root.join("project/.bare/config"), config).unwrap();
        let top = tree.dir("parked/wt");
        fs::write(top.join(".git"), format!("gitdir: {}\n", admin.display())).unwrap();
        assert_eq!(
            find(&top).unwrap(),
            Lookup {
                marker: Some((project, "work".into())),
                repo: Some(tree.root.join("project/.bare")),
            }
        );
    }

    #[test]
    fn the_walk_goes_to_a_repo_once() {
        // `second`'s main checkout is inside a linked worktree of `first`.
        // Going on to `first` as well could loop: two worktrees can each
        // hold the other's repo.
        let tree = Tree::new();
        tree.marker("", "work\n");
        let oss = tree.marker("parked", "oss\n");
        tree.worktree("first", "parked/wt");
        let top = tree.worktree("parked/wt/second", "elsewhere/wt2");
        assert_eq!(
            find(&top).unwrap(),
            Lookup {
                marker: Some((oss, "oss".into())),
                repo: Some(tree.root.join("parked/wt/second")),
            }
        );
    }

    #[test]
    fn read_rejects_empty_marker() {
        let tree = Tree::new();
        let marker = tree.marker("x", "# nothing here\n\n");
        assert!(matches!(read(&marker), Err(Error::EmptyMarker { path }) if path == marker));
    }

    #[test]
    fn read_rejects_non_utf8() {
        let tree = Tree::new();
        let path = tree.dir("x").join(FILE_NAME);
        fs::write(&path, [0xff, 0xfe, b'w']).unwrap();
        assert!(matches!(read(&path), Err(Error::NotUtf8 { .. })));
    }

    #[test]
    fn read_rejects_unreadable_marker() {
        let tree = Tree::new();
        let path = tree.dir("x").join(FILE_NAME);
        fs::create_dir(&path).unwrap();
        assert!(matches!(read(&path), Err(Error::Read { .. })));
    }

    #[cfg(unix)]
    #[test]
    fn read_rejects_a_pipe_without_waiting() {
        let tree = Tree::new();
        let path = tree.dir("x").join(FILE_NAME);
        let fifo = std::ffi::CString::new(path.to_str().unwrap()).unwrap();
        // SAFETY: a valid, NUL-terminated path.
        assert_eq!(unsafe { libc::mkfifo(fifo.as_ptr(), 0o600) }, 0);
        assert!(matches!(read(&path), Err(Error::Read { .. })));
    }

    #[test]
    fn nearest_finds_marker_path() {
        let tree = Tree::new();
        let marker = tree.marker("work", "work\n");
        assert_eq!(nearest(&tree.dir("work/a")), Some(marker));
        assert_eq!(nearest(&tree.dir("other")), None);
    }

    #[test]
    fn write_then_read_round_trips() {
        let tree = Tree::new();
        let dir = tree.dir("x");
        let path = write(&dir, &Selection::Account("work".into())).unwrap();
        assert_eq!(path, dir.join(FILE_NAME));
        assert_eq!(fs::read_to_string(&path).unwrap(), "work\n");
        write(&dir, &Selection::System).unwrap();
        assert_eq!(read(&path).unwrap(), Some("system".into()));
    }
}
