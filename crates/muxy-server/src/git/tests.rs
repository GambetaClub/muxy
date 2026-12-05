#![allow(
    clippy::unwrap_used,
    clippy::panic,
    reason = "Test fixtures and assertions fail immediately"
)]

use super::*;
use crate::connection::Connection;
use muxy_protocol::{Message, OperationId, ProjectDescriptor, ProjectIntent, ProjectMutation};
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;
use std::sync::mpsc;
use std::time::{Duration, Instant};

pub(super) struct Repository {
    pub(super) path: PathBuf,
    registry: Registry,
    project: ProjectId,
}

impl Repository {
    pub(super) fn new() -> Self {
        let path = std::env::temp_dir().join(format!("muxy-git-{}", OperationId::new()));
        std::fs::create_dir(&path).unwrap();
        let path = muxy_core::files::canonicalize(&path).unwrap();
        std::fs::write(path.join(".gitignore"), "target/\n").unwrap();
        for args in [
            &["init", "--quiet", "--initial-branch=main"][..],
            &[
                "-c",
                "user.name=Muxy",
                "-c",
                "user.email=muxy@example.com",
                "-c",
                "commit.gpgsign=false",
                "commit",
                "--quiet",
                "--allow-empty",
                "-m",
                "Start",
            ],
            &["remote", "add", "origin", "/nonexistent/muxy/origin.git"],
        ] {
            run(&path, args).unwrap();
        }
        let (send, _) = mpsc::channel();
        let registry = Registry::new(crate::ServerSettings::default(), send);
        let project = ProjectId::new();
        registry
            .mutate_project(&ProjectIntent {
                operation: OperationId::new(),
                mutation: ProjectMutation::Create(ProjectDescriptor {
                    id: project,
                    home: false,
                    directory: server_path(&path).unwrap(),
                    name: "Test".into(),
                    icon: None,
                    logo: None,
                    color: "#ffffff".into(),
                    kind: None,
                    parent_id: None,
                    group: None,
                }),
            })
            .unwrap();
        Self {
            path,
            registry,
            project,
        }
    }
}

impl Drop for Repository {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

#[test]
fn repository_locks_are_shared_by_key_until_the_last_caller_leaves() {
    let git = Git::default();
    let barrier = std::sync::Barrier::new(4);
    let locks = std::thread::scope(|scope| {
        let callers: Vec<_> = (0..4)
            .map(|_| {
                scope.spawn(|| {
                    barrier.wait();
                    git.locks.get(PathBuf::from("repository"))
                })
            })
            .collect();
        callers
            .into_iter()
            .map(|caller| caller.join().unwrap())
            .collect::<Vec<_>>()
    });
    let other = git.locks.get(PathBuf::from("other"));
    let writer = locks[0].write().unwrap();
    for lock in &locks {
        assert!(lock.try_read().is_err());
        assert!(lock.try_write().is_err());
    }
    assert!(other.try_write().is_ok());
    drop(writer);
    let reader = locks[0].read().unwrap();
    assert!(locks[1].try_read().is_ok());
    assert!(locks[1].try_write().is_err());
    drop(reader);
    let released = Arc::downgrade(&locks[0]);
    drop(locks);
    assert!(released.upgrade().is_none());
    assert!(
        git.locks
            .get(PathBuf::from("repository"))
            .try_write()
            .is_ok()
    );
}

#[test]
fn every_subscriber_shares_one_watch_until_the_last_leaves() {
    let repository = Repository::new();
    let registry = &repository.registry;
    let connections = [
        Arc::new(Connection::new(Arc::default())),
        Arc::new(Connection::new(Arc::default())),
    ];
    let mut subscriptions: Vec<_> = connections
        .iter()
        .map(|connection| {
            registry
                .watch_git(repository.project, connection)
                .unwrap()
                .unwrap()
        })
        .collect();
    assert_eq!(registry.git.watches.watching(), 1);

    std::fs::write(repository.path.join("notes.txt"), "changed").unwrap();
    let deadline = Instant::now() + Duration::from_secs(20);
    let mut notified = [false; 2];
    while notified.contains(&false) && Instant::now() < deadline {
        for (connection, notified) in connections.iter().zip(&mut notified) {
            *notified |= connection
                .take_control()
                .iter()
                .any(|message| matches!(message, Message::GitChanged { .. }));
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(notified, [true; 2]);

    subscriptions.pop();
    assert_eq!(registry.git.watches.watching(), 1);
    subscriptions.clear();
    assert_eq!(registry.git.watches.watching(), 0);
}

#[cfg(unix)]
#[test]
fn a_failed_remote_lookup_waits_before_asking_again() {
    let mut repository = Repository::new();
    let calls = repository.path.join("gh-calls");
    let cli = repository.path.join("gh");
    std::fs::write(
        &cli,
        format!("#!/bin/sh\necho \"$@\" >> '{}'\nexit 1\n", calls.display()),
    )
    .unwrap();
    std::fs::set_permissions(&cli, std::fs::Permissions::from_mode(0o755)).unwrap();
    repository.registry.git.github = github::Github::with_cli(cli);
    let status = |fresh| {
        let GitReply::Status(status) = repository
            .registry
            .git(&GitRequest {
                project: repository.project,
                action: GitAction::Status {
                    local: false,
                    fresh,
                },
            })
            .unwrap()
        else {
            panic!("expected a status");
        };
        assert!(status.pull_request.is_none());
        assert!(status.default_branch.is_none());
    };
    let asked = || {
        std::fs::read_to_string(&calls)
            .unwrap_or_default()
            .lines()
            .count()
    };

    status(false);
    let first = asked();
    assert!(first > 0);
    status(false);
    assert_eq!(asked(), first);
    status(true);
    assert!(asked() > first);
}

#[cfg(unix)]
#[test]
fn output_past_the_limit_fails_unless_it_may_be_cut_short() {
    let flood = || {
        let mut command = std::process::Command::new("/bin/sh");
        command.args(["-c", "head -c 5000000 /dev/zero"]);
        command
    };
    let failed = command::capture(flood()).unwrap_err();
    assert_eq!(failed.message(), "Git output exceeds the limit");
    let (kept, truncated) =
        command::capture_with(flood(), Duration::from_secs(20), Some(10), false).unwrap();
    assert_eq!((kept, truncated), (vec![0; 10], true));
}

#[cfg(unix)]
#[test]
fn a_failing_hook_reports_the_hook_not_git() {
    let repository = Repository::new();
    let project = ProjectDescriptor {
        id: ProjectId::new(),
        home: false,
        directory: server_path(&repository.path).unwrap(),
        name: "Test".into(),
        icon: None,
        logo: None,
        color: "#ffffff".into(),
        kind: None,
        parent_id: None,
        group: None,
    };
    let failure = |command: &str| {
        let hook = muxy_protocol::WorktreeHook {
            command: command.into(),
            name: Some("Setup".into()),
            project: true,
        };
        hooks::run(&repository.path, &project, "main", &[hook])
            .unwrap_err()
            .message()
            .to_owned()
    };
    assert_eq!(
        failure("echo broken >&2; exit 3"),
        "Worktree hook failed (Setup): broken"
    );
    assert_eq!(
        failure("exit 3"),
        "Worktree hook failed (Setup): it exited with code 3"
    );
    assert_eq!(
        failure("head -c 5000000 /dev/zero"),
        "Worktree hook failed (Setup): its output exceeds 4 MiB"
    );
}

fn commit(directory: &Path, file: &str, text: &str) {
    std::fs::write(directory.join(file), text).unwrap();
    run(directory, &["add", "--", file]).unwrap();
    run(
        directory,
        &[
            "-c",
            "user.name=Muxy",
            "-c",
            "user.email=muxy@example.com",
            "-c",
            "commit.gpgsign=false",
            "commit",
            "--quiet",
            "-m",
            file,
        ],
    )
    .unwrap();
}

fn git(repository: &Repository, action: GitAction) -> GitReply {
    repository
        .registry
        .git(&GitRequest {
            project: repository.project,
            action,
        })
        .unwrap()
}

fn branch_changes(repository: &Repository, directory: &Path) -> muxy_protocol::GitBranchChanges {
    let GitReply::BranchChanges(Some(changes)) = git(
        repository,
        GitAction::BranchChanges {
            directory: Some(server_path(directory).unwrap()),
        },
    ) else {
        panic!("expected branch changes");
    };
    *changes
}

fn versions(
    repository: &Repository,
    changes: &muxy_protocol::GitBranchChanges,
    file: &muxy_protocol::GitChangedFile,
) -> (Option<String>, Option<String>) {
    let versions = all_versions(repository, changes, file);
    (versions.old, versions.new)
}

fn all_versions(
    repository: &Repository,
    changes: &muxy_protocol::GitBranchChanges,
    file: &muxy_protocol::GitChangedFile,
) -> muxy_protocol::GitFileVersions {
    let GitReply::FileVersions(versions) = git(
        repository,
        GitAction::FileVersions(muxy_protocol::GitFileVersionsRequest {
            directory: changes.worktree.clone(),
            base: changes.base.clone(),
            tree: changes.tree.clone(),
            old_path: file.old_path.clone(),
            new_path: file.new_path.clone(),
        }),
    ) else {
        panic!("expected file versions");
    };
    *versions
}

fn shown_path(file: &muxy_protocol::GitChangedFile) -> &[u8] {
    &file.new_path.as_ref().or(file.old_path.as_ref()).unwrap().0
}

#[test]
fn branch_changes_of_a_worktree_compare_its_uncommitted_work_with_develop_from_the_merge_base() {
    let repository = Repository::new();
    let worktree = repository.path.with_extension("feature");
    run(&repository.path, &["switch", "--quiet", "-c", "develop"]).unwrap();
    commit(&repository.path, "base.txt", "base\n");
    run(
        &repository.path,
        &[
            "worktree",
            "add",
            "--quiet",
            "-b",
            "feature",
            worktree.to_str().unwrap(),
            "develop",
        ],
    )
    .unwrap();
    commit(
        &repository.path,
        "later.txt",
        "on develop after branching\n",
    );
    commit(&worktree, "committed.txt", "committed\n");
    std::fs::create_dir(worktree.join("src")).unwrap();
    std::fs::write(worktree.join("src/notes.txt"), "agent line\n").unwrap();

    let changes = branch_changes(&repository, &worktree.join("src"));
    let notes = versions(&repository, &changes, &changes.files[1]);
    let _ = std::fs::remove_dir_all(&worktree);

    assert_eq!(changes.target.as_deref(), Some("develop"));
    assert_eq!(changes.branch.as_deref(), Some("feature"));
    assert_eq!(changes.worktree, server_path(&worktree).unwrap());
    assert_eq!(
        changes.files.iter().map(shown_path).collect::<Vec<_>>(),
        [&b"committed.txt"[..], &b"src/notes.txt"[..]]
    );
    assert_eq!(notes, (None, Some("agent line\n".into())));
    assert_eq!(changes.worktrees.len(), 2);
}

#[test]
fn branch_changes_without_develop_compare_with_the_default_branch() {
    let repository = Repository::new();
    commit(&repository.path, ".gitignore", "target/\n");
    commit(&repository.path, "base.txt", "base\n");
    run(&repository.path, &["switch", "--quiet", "-c", "feature"]).unwrap();
    std::fs::write(repository.path.join("base.txt"), "changed\n").unwrap();

    let changes = branch_changes(&repository, &repository.path);

    assert_eq!(changes.target.as_deref(), Some("main"));
    assert_eq!(
        versions(&repository, &changes, &changes.files[0]),
        (Some("base\n".into()), Some("changed\n".into()))
    );
}

#[cfg(unix)]
#[test]
fn branch_changes_describe_each_kind_of_change() {
    use muxy_protocol::GitChangeStatus::{
        Added, Deleted, Modified, Renamed, TypeChanged, Untracked,
    };
    let repository = Repository::new();
    let words = "alpha\nbeta\ngamma\ndelta\nepsilon\nzeta\n";
    commit(&repository.path, ".gitignore", "target/\n");
    commit(&repository.path, "edited.txt", "one\ntwo\n");
    commit(&repository.path, "gone.txt", "bye\n");
    commit(&repository.path, "before.txt", words);
    commit(&repository.path, "data.bin", "\0\x01\x02");
    commit(&repository.path, "logo.png", "\0png");
    commit(&repository.path, "link", "target\n");
    run(&repository.path, &["switch", "--quiet", "-c", "feature"]).unwrap();
    std::fs::write(repository.path.join("edited.txt"), "one\nTWO\nthree\n").unwrap();
    run(&repository.path, &["rm", "--quiet", "gone.txt"]).unwrap();
    run(&repository.path, &["mv", "before.txt", "after.txt"]).unwrap();
    std::fs::write(repository.path.join("after.txt"), format!("{words}eta\n")).unwrap();
    std::fs::write(repository.path.join("data.bin"), "\0\x03").unwrap();
    std::fs::write(repository.path.join("logo.png"), "\0png2").unwrap();
    std::fs::remove_file(repository.path.join("link")).unwrap();
    std::os::unix::fs::symlink("target", repository.path.join("link")).unwrap();
    commit(&repository.path, "new.txt", "fresh\n");
    std::fs::write(repository.path.join("loose.txt"), "untracked\n").unwrap();

    let changes = branch_changes(&repository, &repository.path);

    let summary: Vec<_> = changes
        .files
        .iter()
        .map(|file| {
            (
                file.old_path.as_ref().map(|path| path.0.as_slice()),
                file.new_path.as_ref().map(|path| path.0.as_slice()),
                file.status,
                file.binary,
                file.image,
                file.added,
                file.removed,
            )
        })
        .collect();
    let path = |text: &'static str| Some(text.as_bytes());
    assert_eq!(
        summary,
        [
            (
                path("before.txt"),
                path("after.txt"),
                Renamed,
                false,
                false,
                1,
                0
            ),
            (
                path("data.bin"),
                path("data.bin"),
                Modified,
                true,
                false,
                0,
                0
            ),
            (
                path("edited.txt"),
                path("edited.txt"),
                Modified,
                false,
                false,
                2,
                1
            ),
            (path("gone.txt"), None, Deleted, false, false, 0, 1),
            (path("link"), path("link"), TypeChanged, false, false, 1, 1),
            (
                path("logo.png"),
                path("logo.png"),
                Modified,
                true,
                true,
                0,
                0
            ),
            (None, path("loose.txt"), Untracked, false, false, 1, 0),
            (None, path("new.txt"), Added, false, false, 1, 0),
        ]
    );
    assert_eq!(
        versions(&repository, &changes, &changes.files[0]),
        (Some(words.into()), Some(format!("{words}eta\n")))
    );
}

#[test]
fn file_versions_send_the_bytes_and_sizes_of_binary_files_only() {
    let repository = Repository::new();
    run(&repository.path, &["switch", "--quiet", "-c", "develop"]).unwrap();
    commit(&repository.path, "data.bin", "\0\x01\x02");
    commit(&repository.path, "notes.txt", "one\n");
    run(&repository.path, &["switch", "--quiet", "-c", "feature"]).unwrap();
    std::fs::write(repository.path.join("data.bin"), "\0\x03").unwrap();
    std::fs::write(repository.path.join("notes.txt"), "one\ntwo\n").unwrap();

    let changes = branch_changes(&repository, &repository.path);
    let binary = all_versions(&repository, &changes, &changes.files[1]);
    let text = all_versions(&repository, &changes, &changes.files[2]);

    assert_eq!(binary.old_bytes.as_deref(), Some(&b"\0\x01\x02"[..]));
    assert_eq!(binary.new_bytes.as_deref(), Some(&b"\0\x03"[..]));
    assert_eq!((binary.old_size, binary.new_size), (Some(3), Some(2)));
    assert_eq!((text.old_bytes, text.new_bytes), (None, None));
    assert_eq!(text.new.as_deref(), Some("one\ntwo\n"));
}
