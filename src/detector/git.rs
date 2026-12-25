use std::path::Path;

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct GitInfo {
    pub project: Option<String>,
    pub branch: Option<String>,
}

/// Resolves a human-friendly project name and active Git branch from a working directory
/// by reading `.git/HEAD` directly (no subprocesses spawned).
///
/// Walks ancestors looking for a `.git` directory or file (to support git worktrees).
/// Falls back to the directory's own basename when outside a git repository.
pub fn resolve_git_info(cwd: &Path) -> GitInfo {
    if cwd.as_os_str().is_empty() {
        return GitInfo::default();
    }

    for ancestor in cwd.ancestors() {
        let dot_git = ancestor.join(".git");
        if dot_git.exists() {
            let project = ancestor
                .file_name()
                .and_then(|n| n.to_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(ToString::to_string);
            let branch = read_git_branch(ancestor, &dot_git);
            return GitInfo { project, branch };
        }
    }

    let project = cwd
        .file_name()
        .and_then(|n| n.to_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string);

    GitInfo {
        project,
        branch: None,
    }
}

fn read_git_branch(repo_root: &Path, dot_git: &Path) -> Option<String> {
    let head_path = if dot_git.is_dir() {
        dot_git.join("HEAD")
    } else {
        let raw = std::fs::read_to_string(dot_git).ok()?;
        let gitdir = raw.trim().strip_prefix("gitdir:")?.trim();
        if gitdir.is_empty() {
            return None;
        }
        let gitdir_path = Path::new(gitdir);
        if gitdir_path.is_absolute() {
            gitdir_path.join("HEAD")
        } else {
            repo_root.join(gitdir_path).join("HEAD")
        }
    };

    let head = std::fs::read_to_string(head_path).ok()?;
    parse_head_branch(&head)
}

fn parse_head_branch(head: &str) -> Option<String> {
    let trimmed = head.trim();
    let branch = trimmed.strip_prefix("ref: refs/heads/")?.trim();
    if branch.is_empty() {
        None
    } else {
        Some(branch.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_git_repo_root_and_branch_from_nested_dir() {
        let dir = tempfile::tempdir().unwrap();
        let repo_root = dir.path().join("my-awesome-repo");
        let nested = repo_root.join("src").join("nested");
        std::fs::create_dir_all(repo_root.join(".git")).unwrap();
        std::fs::write(
            repo_root.join(".git").join("HEAD"),
            "ref: refs/heads/main\n",
        )
        .unwrap();
        std::fs::create_dir_all(&nested).unwrap();

        assert_eq!(
            resolve_git_info(&nested),
            GitInfo {
                project: Some("my-awesome-repo".into()),
                branch: Some("main".into()),
            }
        );
    }

    #[test]
    fn resolves_git_worktree_with_dot_git_file_and_relative_gitdir() {
        let dir = tempfile::tempdir().unwrap();
        let wt_root = dir.path().join("feature-worktree");
        let gitdir = wt_root
            .join("..")
            .join("main-repo")
            .join(".git")
            .join("worktrees")
            .join("wt");
        let sub = wt_root.join("crates").join("core");
        std::fs::create_dir_all(&gitdir).unwrap();
        std::fs::write(gitdir.join("HEAD"), "ref: refs/heads/feat/branch-display\n").unwrap();
        std::fs::create_dir_all(&sub).unwrap();
        std::fs::write(
            wt_root.join(".git"),
            "gitdir: ../main-repo/.git/worktrees/wt\n",
        )
        .unwrap();

        assert_eq!(
            resolve_git_info(&sub),
            GitInfo {
                project: Some("feature-worktree".into()),
                branch: Some("feat/branch-display".into()),
            }
        );
    }

    #[test]
    fn returns_none_branch_for_detached_head() {
        let dir = tempfile::tempdir().unwrap();
        let repo_root = dir.path().join("detached-repo");
        std::fs::create_dir_all(repo_root.join(".git")).unwrap();
        std::fs::write(
            repo_root.join(".git").join("HEAD"),
            "0123456789abcdef0123456789abcdef01234567\n",
        )
        .unwrap();

        assert_eq!(
            resolve_git_info(&repo_root),
            GitInfo {
                project: Some("detached-repo".into()),
                branch: None,
            }
        );
    }

    #[test]
    fn falls_back_to_cwd_basename_without_git() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("plain-folder");
        std::fs::create_dir_all(&folder).unwrap();

        assert_eq!(
            resolve_git_info(&folder),
            GitInfo {
                project: Some("plain-folder".into()),
                branch: None,
            }
        );
    }
}
