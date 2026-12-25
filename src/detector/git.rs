use std::path::Path;

/// Resolves a human-friendly project name from a working directory.
///
/// Walks ancestors looking for a `.git` directory or file (to support git worktrees).
/// Falls back to the directory's own basename when outside a git repository.
pub fn resolve_project_name(cwd: &Path) -> Option<String> {
    if cwd.as_os_str().is_empty() {
        return None;
    }

    for ancestor in cwd.ancestors() {
        if ancestor.join(".git").exists() {
            if let Some(name) = ancestor.file_name().and_then(|n| n.to_str()) {
                let trimmed = name.trim();
                if !trimmed.is_empty() {
                    return Some(trimmed.to_string());
                }
            }
        }
    }

    cwd.file_name()
        .and_then(|n| n.to_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_git_repo_root_from_nested_dir() {
        let dir = tempfile::tempdir().unwrap();
        let repo_root = dir.path().join("my-awesome-repo");
        let nested = repo_root.join("src").join("nested");
        std::fs::create_dir_all(repo_root.join(".git")).unwrap();
        std::fs::create_dir_all(&nested).unwrap();

        assert_eq!(
            resolve_project_name(&nested).as_deref(),
            Some("my-awesome-repo")
        );
    }

    #[test]
    fn resolves_git_worktree_with_dot_git_file() {
        let dir = tempfile::tempdir().unwrap();
        let wt_root = dir.path().join("feature-worktree");
        let sub = wt_root.join("crates").join("core");
        std::fs::create_dir_all(&sub).unwrap();
        std::fs::write(
            wt_root.join(".git"),
            "gitdir: /tmp/main/.git/worktrees/wt\n",
        )
        .unwrap();

        assert_eq!(
            resolve_project_name(&sub).as_deref(),
            Some("feature-worktree")
        );
    }

    #[test]
    fn falls_back_to_cwd_basename_without_git() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("plain-folder");
        std::fs::create_dir_all(&folder).unwrap();

        assert_eq!(
            resolve_project_name(&folder).as_deref(),
            Some("plain-folder")
        );
    }
}
