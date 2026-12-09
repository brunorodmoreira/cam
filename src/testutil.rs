//! Temp directory trees for unit tests.

use std::fs;
use std::path::PathBuf;

use tempfile::TempDir;

use crate::marker::FILE_NAME;

pub struct Tree {
    _tmp: TempDir,
    /// Canonical root, so paths compare equal to what the code builds.
    pub root: PathBuf,
}

impl Tree {
    pub fn new() -> Self {
        let tmp = tempfile::tempdir().unwrap();
        // As cam spells paths: without Windows' `\\?\` prefix.
        let root = crate::platform::canonicalize(tmp.path()).unwrap();
        Self { _tmp: tmp, root }
    }

    /// Creates `root/rel` (and parents) and returns it.
    pub fn dir(&self, rel: &str) -> PathBuf {
        let path = self.root.join(rel);
        fs::create_dir_all(&path).unwrap();
        path
    }

    /// Writes `root/rel/.claude-account` with `content` and returns its path.
    pub fn marker(&self, rel: &str, content: &str) -> PathBuf {
        let path = self.dir(rel).join(FILE_NAME);
        fs::write(&path, content).unwrap();
        path
    }

    /// Lays out `root/at` as a linked git worktree of a repo at `root/repo`,
    /// as `git worktree add` does, and returns `root/at`.
    pub fn worktree(&self, repo: &str, at: &str) -> PathBuf {
        let name = at.rsplit('/').next().unwrap();
        let admin = self.dir(&format!("{repo}/.git/worktrees/{name}"));
        fs::write(admin.join("commondir"), "../..\n").unwrap();
        let top = self.dir(at);
        fs::write(top.join(".git"), format!("gitdir: {}\n", admin.display())).unwrap();
        top
    }

    /// Writes the config file and returns its path.
    pub fn config(&self, toml: &str) -> PathBuf {
        let path = self.root.join("config.toml");
        fs::write(&path, toml).unwrap();
        path
    }
}
