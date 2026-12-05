use super::{
    Result, command, diff, error, parse, read, run, same_canonical, text, validate_branch,
};
use muxy_protocol::{
    GitBaseSwitch, GitBranchChanges, GitChangeStatus, GitChangedFile, GitChangesPreview,
    GitFileVersions, GitFileVersionsRequest, GitPreviewFile, GitPushDestination, GitRawDiff,
    ServerPath,
};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

const FILE_LIMIT: usize = 4096;

pub(super) fn preview(
    repository: &Path,
    line_limit: Option<u32>,
    staged: bool,
) -> Result<GitChangesPreview> {
    let summary = read::summary(repository)?;
    if summary.conflicted > 0 {
        return Err(error("Resolve merge conflicts before committing"));
    }
    let base = match &summary.head {
        Some(head) => head.clone(),
        None => empty_tree(repository)?,
    };
    let (tree, diff, files) = changes(repository, &base, staged, line_limit)?;
    let destination = match &summary.branch {
        Some(branch) => destination(repository, branch)?,
        None => None,
    };
    Ok(GitChangesPreview {
        branch: summary.branch,
        head: summary.head,
        tree,
        diff,
        files,
        destination,
    })
}

pub(super) fn branch_changes(repository: &Path) -> Result<GitBranchChanges> {
    let summary = read::summary(repository)?;
    let target = target_branch(repository)?;
    let (base, tree, files) = match &target {
        Some(reference) => {
            let base = match &summary.head {
                Some(_) => text(&run(repository, &["merge-base", reference, "HEAD"])?)?,
                None => empty_tree(repository)?,
            };
            let tree = snapshot(repository)?;
            let files = changed_files(repository, &base, &tree)?;
            (Some(base), tree, files)
        }
        None => (None, String::new(), Vec::new()),
    };
    Ok(GitBranchChanges {
        worktree: super::server_path(repository)?,
        branch: summary.branch,
        target: target.map(|reference| {
            reference
                .strip_prefix("refs/heads/")
                .or_else(|| reference.strip_prefix("refs/remotes/"))
                .unwrap_or(&reference)
                .to_owned()
        }),
        base,
        tree,
        files,
        worktrees: read::worktrees(repository)?,
    })
}

fn changed_files(repository: &Path, base: &str, tree: &str) -> Result<Vec<GitChangedFile>> {
    let untracked: HashSet<Vec<u8>> = parse::files(&read::status(repository)?)?
        .into_iter()
        .filter(muxy_protocol::GitFile::untracked)
        .map(|file| file.path.0)
        .collect();
    let bytes = run(
        repository,
        &[
            "diff",
            "--raw",
            "--numstat",
            "-z",
            "-M",
            "--no-ext-diff",
            base,
            tree,
            "--",
        ],
    )?;
    let invalid = || error("Invalid Git change summary");
    let mut fields = bytes.split(|byte| *byte == 0);
    let mut files = Vec::new();
    let mut next = fields.next();
    while let Some(raw) = next.filter(|raw| raw.first() == Some(&b':')) {
        let letter = raw
            .rsplit(|byte| *byte == b' ')
            .next()
            .and_then(|code| code.first());
        let mut path = || {
            fields
                .next()
                .map(|path| ServerPath(path.to_vec()))
                .ok_or_else(invalid)
        };
        let (status, old_path, new_path) = match letter {
            Some(b'A') => (GitChangeStatus::Added, None, Some(path()?)),
            Some(b'D') => (GitChangeStatus::Deleted, Some(path()?), None),
            Some(b'R') => (GitChangeStatus::Renamed, Some(path()?), Some(path()?)),
            Some(b'T') => {
                let path = path()?;
                (GitChangeStatus::TypeChanged, Some(path.clone()), Some(path))
            }
            Some(b'M') => {
                let path = path()?;
                (GitChangeStatus::Modified, Some(path.clone()), Some(path))
            }
            _ => return Err(invalid()),
        };
        let status = match &new_path {
            Some(path) if status == GitChangeStatus::Added && untracked.contains(&path.0) => {
                GitChangeStatus::Untracked
            }
            _ => status,
        };
        let image = new_path
            .as_ref()
            .or(old_path.as_ref())
            .is_some_and(is_image);
        files.push(GitChangedFile {
            old_path,
            new_path,
            status,
            binary: false,
            image,
            added: 0,
            removed: 0,
        });
        if files.len() > FILE_LIMIT {
            return Err(error(
                "More than 4096 changed files; narrow changes using Git",
            ));
        }
        next = fields.next();
    }
    for file in &mut files {
        let record = next.ok_or_else(invalid)?;
        let mut counts = record.splitn(3, |byte| *byte == b'\t');
        let (Some(added), Some(removed), Some(path)) =
            (counts.next(), counts.next(), counts.next())
        else {
            return Err(invalid());
        };
        if path.is_empty() {
            fields.next();
            fields.next();
        }
        let count = |value: &[u8]| std::str::from_utf8(value).ok()?.parse().ok();
        file.binary = added == b"-";
        file.added = count(added).unwrap_or(0);
        file.removed = count(removed).unwrap_or(0);
        next = fields.next();
    }
    Ok(files)
}

fn is_image(path: &ServerPath) -> bool {
    let name = path
        .0
        .rsplit(|byte| *byte == b'/')
        .next()
        .unwrap_or_default();
    let extension = name
        .rsplit(|byte| *byte == b'.')
        .next()
        .filter(|extension| extension.len() < name.len())
        .map(<[u8]>::to_ascii_lowercase);
    matches!(
        extension.as_deref(),
        Some(b"png" | b"jpg" | b"jpeg" | b"gif" | b"webp" | b"bmp" | b"ico" | b"tif" | b"tiff")
    )
}

pub(super) const VERSION_LIMIT: u64 = 4 * 1024 * 1024;

pub(super) fn file_versions(
    repository: &Path,
    request: &GitFileVersionsRequest,
) -> Result<GitFileVersions> {
    let object = |revision: &str, path: &ServerPath| -> Result<(String, Option<Vec<u8>>, u64)> {
        if !revision.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err(error("Invalid revision"));
        }
        let mut spec = std::ffi::OsString::from(format!("{revision}:"));
        spec.push(super::path(path)?);
        let size = text(&run(
            repository,
            &[std::ffi::OsStr::new("cat-file"), "-s".as_ref(), &spec],
        )?)?
        .parse::<u64>()
        .map_err(error)?;
        if size > VERSION_LIMIT {
            if is_image(path) {
                return Ok((String::new(), None, size));
            }
            return Err(error(
                "The file is larger than 4 MiB, too large to compare here",
            ));
        }
        let bytes = run(
            repository,
            &[std::ffi::OsStr::new("cat-file"), "blob".as_ref(), &spec],
        )?;
        let binary = is_image(path) || bytes.iter().take(8000).any(|byte| *byte == 0);
        let text = String::from_utf8_lossy(&bytes).into_owned();
        Ok((text, binary.then_some(bytes), size))
    };
    let mut versions = GitFileVersions::default();
    if let (Some(base), Some(path)) = (&request.base, &request.old_path) {
        let (text, bytes, size) = object(base, path)?;
        versions.old = Some(text);
        versions.old_bytes = bytes;
        versions.old_size = Some(size);
    }
    if let Some(path) = &request.new_path {
        let (text, bytes, size) = object(&request.tree, path)?;
        versions.new = Some(text);
        versions.new_bytes = bytes;
        versions.new_size = Some(size);
    }
    Ok(versions)
}

fn target_branch(repository: &Path) -> Result<Option<String>> {
    let default = run(
        repository,
        &[
            "symbolic-ref",
            "--quiet",
            "--short",
            "refs/remotes/origin/HEAD",
        ],
    )
    .ok()
    .and_then(|bytes| text(&bytes).ok())
    .and_then(|name| name.strip_prefix("origin/").map(str::to_owned));
    let candidates: Vec<String> = std::iter::once("develop".to_owned())
        .chain(default)
        .chain(["main".to_owned(), "master".to_owned()])
        .flat_map(|name| {
            [
                format!("refs/heads/{name}"),
                format!("refs/remotes/origin/{name}"),
            ]
        })
        .collect();
    let mut args = vec!["for-each-ref", "--format=%(refname)"];
    args.extend(candidates.iter().map(String::as_str));
    let found = run(repository, &args)?;
    let found: HashSet<&[u8]> = found.split(|byte| *byte == b'\n').collect();
    Ok(candidates
        .into_iter()
        .find(|candidate| found.contains(candidate.as_bytes())))
}

fn empty_tree(repository: &Path) -> Result<String> {
    text(&run(
        repository,
        &["hash-object", "-t", "tree", "/dev/null"],
    )?)
}

fn changes(
    repository: &Path,
    base: &str,
    staged: bool,
    line_limit: Option<u32>,
) -> Result<(String, GitRawDiff, Vec<GitPreviewFile>)> {
    let untracked: HashSet<Vec<u8>> = parse::files(&read::status(repository)?)?
        .into_iter()
        .filter(muxy_protocol::GitFile::untracked)
        .map(|file| file.path.0)
        .collect();
    let tree = if staged {
        staged_snapshot(repository)?
    } else {
        snapshot(repository)?
    };
    let (bytes, truncated) = command::diff(
        repository,
        &[
            "diff",
            "--no-color",
            "--no-ext-diff",
            "--no-textconv",
            "--no-renames",
            "--src-prefix=a/",
            "--dst-prefix=b/",
            base,
            &tree,
            "--",
        ],
        false,
    )?;
    let files = numstat(repository, base, &tree, &untracked)?;
    Ok((tree, diff::bounded(&bytes, truncated, line_limit), files))
}

pub(super) fn commit_all(
    repository: &Path,
    message: &str,
    expected_head: Option<&str>,
    expected_tree: &str,
) -> Result<String> {
    ensure_committable(repository, expected_head)?;
    if snapshot(repository)? != expected_tree {
        return Err(error(
            "Files changed after the draft was made; review the changes again",
        ));
    }
    let staging = TemporaryIndex::copy(repository)?;
    run(repository, &["add", "-A"])?;
    if let Err(cause) = commit_index(repository, message, expected_tree) {
        return Err(match staging.restore(repository) {
            Ok(()) => cause,
            Err(_) => error(format!("{}. All changes were left staged", cause.message())),
        });
    }
    text(&run(repository, &["rev-parse", "HEAD"])?)
}

pub(super) fn commit_staged(
    repository: &Path,
    message: &str,
    expected_head: Option<&str>,
    expected_tree: &str,
) -> Result<String> {
    ensure_committable(repository, expected_head)?;
    if staged_snapshot(repository)? != expected_tree {
        return Err(error(
            "Staged changes changed after the draft was made; review the changes again",
        ));
    }
    commit_index(repository, message, expected_tree)?;
    text(&run(repository, &["rev-parse", "HEAD"])?)
}

fn ensure_committable(repository: &Path, expected_head: Option<&str>) -> Result<()> {
    let summary = read::summary(repository)?;
    if summary.branch.is_none() {
        return Err(error("Switch to a branch before committing"));
    }
    if summary.head.as_deref() != expected_head {
        return Err(error(
            "The branch moved after the draft was made; review the changes again",
        ));
    }
    if summary.conflicted > 0 {
        return Err(error("Resolve merge conflicts before committing"));
    }
    Ok(())
}

fn commit_index(repository: &Path, message: &str, expected_tree: &str) -> Result<()> {
    if text(&run(repository, &["write-tree"])?)? != expected_tree {
        return Err(error(
            "Files changed while committing; review the changes again",
        ));
    }
    run(repository, &["commit", "-m", message.trim()]).map(|_| ())
}

pub(super) fn destination(repository: &Path, branch: &str) -> Result<Option<GitPushDestination>> {
    let upstream = upstream(repository, branch);
    if is_pull_request_checkout(repository, branch) {
        return Ok(upstream);
    }
    if let Some(upstream) = upstream.filter(|upstream| upstream.branch == branch) {
        return Ok(Some(upstream));
    }
    if config(repository, "remote.origin.url").is_none() {
        return Ok(None);
    }
    validate_branch(repository, branch)?;
    Ok(Some(GitPushDestination {
        remote: "origin".into(),
        branch: branch.to_owned(),
    }))
}

pub(super) fn publish(
    repository: &Path,
    branch: &str,
    expected: &GitPushDestination,
) -> Result<()> {
    if read::summary(repository)?.branch.as_deref() != Some(branch) {
        return Err(error(
            "The current branch changed; review the changes again",
        ));
    }
    let destination =
        destination(repository, branch)?.ok_or_else(|| error("No remote to push to"))?;
    if destination != *expected {
        return Err(error(format!(
            "The push destination changed to {}/{}; review the changes again",
            destination.remote, destination.branch
        )));
    }
    validate_branch(repository, &destination.branch)?;
    let refspec = format!("HEAD:refs/heads/{}", destination.branch);
    let mut args = vec!["push"];
    if upstream(repository, branch).as_ref() != Some(&destination) {
        args.push("--set-upstream");
    }
    args.extend(["--", &destination.remote, &refspec]);
    command::network(repository, &args).map(|_| ())
}

pub(super) fn switch_to_base(repository: &Path, base: &str) -> Result<GitBaseSwitch> {
    validate_branch(repository, base)?;
    if read::summary(repository)?.branch.as_deref() != Some(base) {
        let here = muxy_core::files::canonicalize(repository).map_err(error)?;
        let elsewhere = read::worktrees(repository)?.into_iter().find(|worktree| {
            worktree.branch.as_deref() == Some(base)
                && super::path(&worktree.directory)
                    .and_then(|directory| muxy_core::files::canonicalize(&directory).map_err(error))
                    .is_ok()
                && !same_canonical(&worktree.directory, &here)
        });
        if let Some(worktree) = elsewhere {
            return Ok(GitBaseSwitch::CheckedOutElsewhere(worktree.directory));
        }
        run(repository, &["switch", "--", base])
            .map_err(|cause| error(format!("Couldn't switch to {base}: {}", cause.message())))?;
    }
    command::network(repository, &["pull", "--ff-only"]).map_err(|cause| {
        error(format!(
            "Switched to {base}, but couldn't fast-forward it: {}",
            cause.message()
        ))
    })?;
    Ok(GitBaseSwitch::Updated)
}

pub(super) fn is_pull_request_checkout(repository: &Path, branch: &str) -> bool {
    config(repository, &format!("branch.{branch}.muxy-pr-number")).is_some()
}

fn upstream(repository: &Path, branch: &str) -> Option<GitPushDestination> {
    let remote = config(repository, &format!("branch.{branch}.remote")).filter(|r| r != ".")?;
    let merge = config(repository, &format!("branch.{branch}.merge"))?;
    Some(GitPushDestination {
        remote,
        branch: merge.strip_prefix("refs/heads/")?.to_owned(),
    })
}

fn config(repository: &Path, key: &str) -> Option<String> {
    run(repository, &["config", "--get", key])
        .ok()
        .and_then(|bytes| text(&bytes).ok())
        .filter(|value| !value.is_empty())
}

fn snapshot(repository: &Path) -> Result<String> {
    let index = TemporaryIndex::copy(repository)?;
    command::run_with_index(repository, &index.path, &["add", "-A"])?;
    text(&command::run_with_index(
        repository,
        &index.path,
        &["write-tree"],
    )?)
}

fn staged_snapshot(repository: &Path) -> Result<String> {
    let index = TemporaryIndex::copy(repository)?;
    text(&command::run_with_index(
        repository,
        &index.path,
        &["write-tree"],
    )?)
}

fn numstat(
    repository: &Path,
    base: &str,
    tree: &str,
    untracked: &HashSet<Vec<u8>>,
) -> Result<Vec<GitPreviewFile>> {
    let bytes = run(
        repository,
        &["diff", "--numstat", "-z", "--no-renames", base, tree, "--"],
    )?;
    let count = |value: &[u8]| std::str::from_utf8(value).ok()?.parse().ok();
    let mut files = Vec::new();
    for record in bytes.split(|byte| *byte == 0).filter(|r| !r.is_empty()) {
        let mut fields = record.splitn(3, |byte| *byte == b'\t');
        let (Some(added), Some(removed), Some(path)) =
            (fields.next(), fields.next(), fields.next())
        else {
            return Err(error("Invalid Git change summary"));
        };
        files.push(GitPreviewFile {
            path: ServerPath(path.to_vec()),
            added: count(added),
            removed: count(removed),
            untracked: untracked.contains(path),
        });
        if files.len() > FILE_LIMIT {
            return Err(error(
                "More than 4096 changed files; narrow changes using Git",
            ));
        }
    }
    Ok(files)
}

struct TemporaryIndex {
    path: PathBuf,
}

impl TemporaryIndex {
    fn copy(repository: &Path) -> Result<Self> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let index = git_path(repository, "index")?;
        let path = git_path(
            repository,
            &format!(
                "muxy-preview-{}-{}.index",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ),
        )?;
        let temporary = Self { path };
        if index.exists() {
            std::fs::copy(&index, &temporary.path).map_err(error)?;
        }
        Ok(temporary)
    }

    fn restore(&self, repository: &Path) -> Result<()> {
        let index = git_path(repository, "index")?;
        let lock = lock_path(&index);
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&lock)
            .map_err(error)?;
        let restored = if self.path.exists() {
            std::fs::File::open(&self.path)
                .and_then(|mut copy| std::io::copy(&mut copy, &mut file))
                .and_then(|_| std::fs::rename(&lock, &index))
        } else {
            std::fs::remove_file(&index).and_then(|()| std::fs::remove_file(&lock))
        };
        if restored.is_err() {
            let _ = std::fs::remove_file(&lock);
        }
        restored.map_err(error)
    }
}

impl Drop for TemporaryIndex {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
        let _ = std::fs::remove_file(lock_path(&self.path));
    }
}

fn lock_path(path: &Path) -> PathBuf {
    let mut lock = path.as_os_str().to_owned();
    lock.push(".lock");
    PathBuf::from(lock)
}

fn git_path(repository: &Path, name: &str) -> Result<PathBuf> {
    let path = super::git_path(&run(repository, &["rev-parse", "--git-path", name])?)?;
    Ok(if path.is_absolute() {
        path
    } else {
        repository.join(path)
    })
}
