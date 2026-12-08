//! Linked git worktrees. Tools such as Herdr keep them outside their repo
//! (`~/.herdr/worktrees/<repo>/<name>`), where the folders above don't say
//! whose repo it is. So the marker walk goes from a worktree's top to its
//! repo, and on up from there (see [`crate::marker::find`]).
//!
//! It reads git's own files rather than running `git`, since
//! `cam which --short` runs at every shell prompt.

use std::fs;
use std::path::{Path, PathBuf};

use crate::platform;

/// The repo that `dir` is a linked worktree of, when `dir` is the top of
/// one: its main checkout, or the repo's own folder when it's bare.
///
/// The top of a linked worktree has a `.git` file, `gitdir: <path>`, naming
/// its folder in the repo's `.git/worktrees`. That folder has a `commondir`
/// file naming the repo's `.git`. A submodule's `.git` file names a folder
/// with no `commondir`, so it isn't one. `None` too when the repo is gone,
/// which leaves git as lost as cam.
pub fn repo(dir: &Path) -> Option<PathBuf> {
    let text = fs::read_to_string(dir.join(".git")).ok()?;
    let git_dir = dir.join(
        text.strip_prefix("gitdir: ")?
            .trim_end_matches(['\n', '\r']),
    );
    let common = fs::read_to_string(git_dir.join("commondir")).ok()?;
    let common =
        platform::canonicalize(&git_dir.join(common.trim_end_matches(['\n', '\r']))).ok()?;
    match common.file_name() {
        Some(name) if name == ".git" => common.parent().map(Path::to_owned),
        _ => Some(common),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::Tree;

    #[test]
    fn a_linked_worktree_leads_to_its_main_checkout() {
        let tree = Tree::new();
        let top = tree.worktree("code/repo", "parked/repo/wt");
        assert_eq!(repo(&top), Some(tree.root.join("code/repo")));
    }

    #[test]
    fn a_relative_gitdir_is_from_the_worktree() {
        // As `worktree.useRelativePaths` writes it, from git 2.48.
        let tree = Tree::new();
        let top = tree.worktree("code/repo", "parked/wt");
        fs::write(
            top.join(".git"),
            "gitdir: ../../code/repo/.git/worktrees/wt\r\n",
        )
        .unwrap();
        assert_eq!(repo(&top), Some(tree.root.join("code/repo")));
    }

    #[test]
    fn a_bare_repo_is_its_own_folder() {
        let tree = Tree::new();
        let admin = tree.dir("project/.bare/worktrees/wt");
        fs::write(admin.join("commondir"), "../..\n").unwrap();
        let top = tree.dir("project/wt");
        fs::write(top.join(".git"), format!("gitdir: {}\n", admin.display())).unwrap();
        assert_eq!(repo(&top), Some(tree.root.join("project/.bare")));
    }

    #[test]
    fn not_a_linked_worktree() {
        let tree = Tree::new();
        // A main checkout: `.git` is a folder.
        tree.dir("main/.git");
        assert_eq!(repo(&tree.root.join("main")), None);
        // A folder outside git.
        assert_eq!(repo(&tree.dir("plain")), None);
        // A submodule: its `.git` file names a folder without `commondir`.
        let modules = tree.dir("super/.git/modules/sub");
        let sub = tree.dir("super/sub");
        fs::write(sub.join(".git"), format!("gitdir: {}\n", modules.display())).unwrap();
        assert_eq!(repo(&sub), None);
        // A `.git` file that isn't git's.
        let odd = tree.dir("odd");
        fs::write(odd.join(".git"), "not a gitdir line\n").unwrap();
        assert_eq!(repo(&odd), None);
    }

    #[test]
    fn a_worktree_whose_repo_is_gone() {
        let tree = Tree::new();
        let top = tree.worktree("code/repo", "parked/wt");
        fs::remove_dir_all(tree.root.join("code")).unwrap();
        assert_eq!(repo(&top), None);
    }
}
