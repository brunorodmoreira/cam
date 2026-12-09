//! Linked git worktrees. Tools such as Herdr keep them outside their repo
//! (`~/.herdr/worktrees/<repo>/<name>`), where the folders above don't say
//! whose repo it is. So the marker walk goes from a worktree's top to its
//! repo, and on up from there (see [`crate::marker::find`]).
//!
//! It reads git's own files rather than running `git`, since
//! `cam which --short` runs at every shell prompt.

use std::fs;
use std::path::{Component, Path, PathBuf, Prefix};

use crate::platform;

/// The repo that `dir` is a linked worktree of, when `dir` is the top of
/// one: the folder that holds the repo's `.git`, or the repo itself when
/// it's bare.
///
/// The top of a linked worktree has a `.git` file, `gitdir: <path>`, naming
/// its folder in the repo's `.git/worktrees`. That folder has a `commondir`
/// file naming the repo's `.git`. A submodule's `.git` file names a folder
/// with no `commondir`, so it isn't one. `None` too when the repo is gone,
/// which leaves git as lost as cam, and when the repo's `.git` is kept apart
/// from its checkout (`git init --separate-git-dir`, or a submodule's
/// `.git/modules/<name>`), since nothing there says where the checkout is.
/// The walk then goes on through the worktree's own parents.
pub fn repo(dir: &Path) -> Option<PathBuf> {
    let text = read_file(&dir.join(".git"))?;
    let git_dir = dir.join(
        text.strip_prefix("gitdir: ")?
            .trim_end_matches(['\n', '\r']),
    );
    let common = read_file(&local(git_dir.join("commondir"))?)?;
    let common = git_dir.join(common.trim_end_matches(['\n', '\r']));
    let common = platform::canonicalize(&local(common)?).ok()?;
    if read_file(&common.join("config")).is_some_and(|config| is_bare(&config)) {
        return Some(common);
    }
    match common.file_name() {
        Some(name) if name == ".git" => common.parent().map(Path::to_owned),
        _ => None,
    }
}

/// `path`, named by a `.git` file or a `commondir`, when it's on this
/// machine. On Windows, `\\server\share\…` is a network share, and opening
/// anything there connects to it, which can hand it the user's Windows
/// login: a `.git` file in a downloaded folder could name one. So a
/// worktree kept on a share walks its own parents. A Unix path has no
/// prefix, so it's always local.
fn local(path: PathBuf) -> Option<PathBuf> {
    let local = match path.components().next() {
        Some(Component::Prefix(prefix)) => {
            matches!(prefix.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_))
        }
        _ => true,
    };
    local.then_some(path)
}

/// The text of `path` when it's a file, and not, say, a pipe, which would
/// keep the read waiting.
fn read_file(path: &Path) -> Option<String> {
    if !fs::metadata(path).ok()?.is_file() {
        return None;
    }
    fs::read_to_string(path).ok()
}

/// Whether a repo's `config` makes it bare: `bare` in its `[core]`
/// section, which `git init` and `git clone` always write. The last one
/// counts, as in git. A key with no `=` is true.
fn is_bare(config: &str) -> bool {
    let mut core = false;
    let mut bare = false;
    for line in config.lines() {
        let line = line.split(['#', ';']).next().unwrap_or_default().trim();
        if let Some(section) = line.strip_prefix('[') {
            let name = section.split(']').next().unwrap_or_default();
            core = name.trim().eq_ignore_ascii_case("core");
        } else if core {
            let (key, value) = line.split_once('=').unwrap_or((line, "true"));
            if key.trim().eq_ignore_ascii_case("bare") {
                // git drops the quotes around a value, or a part of one.
                let value = value.replace('"', "").trim().to_ascii_lowercase();
                bare = matches!(value.as_str(), "true" | "yes" | "on" | "1");
            }
        }
    }
    bare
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
        for repo_dir in ["project/.bare", "other/.git"] {
            let admin = tree.dir(&format!("{repo_dir}/worktrees/wt"));
            fs::write(admin.join("commondir"), "../..\n").unwrap();
            let config = "[core]\n\trepositoryformatversion = 0\n\tbare = true\n";
            fs::write(tree.root.join(repo_dir).join("config"), config).unwrap();
            let top = tree.dir(&format!("{repo_dir}-wt"));
            fs::write(top.join(".git"), format!("gitdir: {}\n", admin.display())).unwrap();
            assert_eq!(repo(&top), Some(tree.root.join(repo_dir)), "{repo_dir}");
        }
    }

    #[test]
    fn a_repo_whose_git_dir_is_kept_apart_leads_nowhere() {
        // `git init --separate-git-dir storage/gitdata`, and a submodule's
        // `.git/modules/<name>`: not bare, and not where the checkout is.
        let tree = Tree::new();
        for repo_dir in ["storage/gitdata", "super/.git/modules/sub"] {
            let admin = tree.dir(&format!("{repo_dir}/worktrees/wt"));
            fs::write(admin.join("commondir"), "../..\n").unwrap();
            let config = "[core]\n\tbare = false\n";
            fs::write(tree.root.join(repo_dir).join("config"), config).unwrap();
            let top = tree.dir(&format!("parked/{}", repo_dir.replace('/', "-")));
            fs::write(top.join(".git"), format!("gitdir: {}\n", admin.display())).unwrap();
            assert_eq!(repo(&top), None, "{repo_dir}");
        }
    }

    #[test]
    fn bare_is_read_from_the_core_section() {
        assert!(is_bare("[core]\n\tbare = true\n"));
        assert!(is_bare("[CORE]\nBare=Yes\n"));
        assert!(is_bare("[core] ; git's own\n  bare = on # set by init\n"));
        assert!(is_bare("[core]\n\tbare\n"));
        assert!(is_bare("[core]\n\tbare = \"true\"\n"));
        assert!(is_bare("[core]\n\tbare = \"tr\"ue\n"));
        assert!(is_bare("[core]\nbare = false\n[core]\nbare = true\n"));
        assert!(!is_bare("[core]\n\tbare = false\n"));
        assert!(!is_bare("[core]\nbare = true\nbare = false\n"));
        assert!(!is_bare(
            "[core]\n\tfilemode = true\n[other]\n\tbare = true\n"
        ));
        assert!(!is_bare("[core]\n# bare = true\n"));
        assert!(!is_bare(""));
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
    fn a_quoted_bare_counts() {
        let tree = Tree::new();
        let admin = tree.dir("project/.bare/worktrees/wt");
        fs::write(admin.join("commondir"), "../..\n").unwrap();
        let config = "[core]\n\tbare = \"true\"\n";
        fs::write(tree.root.join("project/.bare/config"), config).unwrap();
        let top = tree.dir("project/wt");
        fs::write(top.join(".git"), format!("gitdir: {}\n", admin.display())).unwrap();
        assert_eq!(repo(&top), Some(tree.root.join("project/.bare")));
    }

    #[cfg(windows)]
    #[test]
    fn a_network_share_is_never_opened() {
        let tree = Tree::new();
        for gitdir in [
            r"\\cam.invalid\share\repo\.git\worktrees\wt",
            "//cam.invalid/share/repo/.git/worktrees/wt",
            r"\\?\UNC\cam.invalid\share\repo\.git\worktrees\wt",
        ] {
            let top = tree.dir("parked/wt");
            fs::write(top.join(".git"), format!("gitdir: {gitdir}\n")).unwrap();
            assert_eq!(repo(&top), None, "{gitdir}");
        }
        // A `commondir` that names one, from a folder on this machine.
        let top = tree.worktree("code/repo", "parked/other");
        let admin = tree.root.join("code/repo/.git/worktrees/other");
        fs::write(admin.join("commondir"), r"\\cam.invalid\share\repo\.git").unwrap();
        assert_eq!(repo(&top), None);
    }

    #[test]
    fn a_local_path_is_kept() {
        let tree = Tree::new();
        assert_eq!(local(tree.root.clone()), Some(tree.root.clone()));
        let relative = PathBuf::from("relative/path");
        assert_eq!(local(relative.clone()), Some(relative));
    }

    #[cfg(unix)]
    #[test]
    fn a_pipe_is_not_read() {
        let tree = Tree::new();
        let dir = tree.dir("piped");
        let fifo = std::ffi::CString::new(dir.join(".git").to_str().unwrap()).unwrap();
        // SAFETY: a valid, NUL-terminated path.
        assert_eq!(unsafe { libc::mkfifo(fifo.as_ptr(), 0o600) }, 0);
        assert_eq!(repo(&dir), None);
    }

    #[test]
    fn a_worktree_whose_repo_is_gone() {
        let tree = Tree::new();
        let top = tree.worktree("code/repo", "parked/wt");
        fs::remove_dir_all(tree.root.join("code")).unwrap();
        assert_eq!(repo(&top), None);
    }
}
