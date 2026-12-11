//! Allow use of unwrap in tests
#![cfg(test)]

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

#[cfg(unix)]
use std::{os::unix::fs::PermissionsExt, sync::OnceLock};

/// Unix builds route Git's SSH transport through a stub so package tests never
/// touch a real remote. Other platforms have no such hook, so they invoke the
/// binary unconfigured.
#[cfg(unix)]
fn graphcal_bin() -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_graphcal"));
    command.env("GIT_SSH", test_ssh_command());
    command
}

#[cfg(not(unix))]
fn graphcal_bin() -> Command {
    Command::new(env!("CARGO_BIN_EXE_graphcal"))
}

#[cfg(unix)]
fn test_ssh_command() -> &'static Path {
    static COMMAND: OnceLock<PathBuf> = OnceLock::new();
    COMMAND
        .get_or_init(|| {
            let directory = tempfile::tempdir().unwrap().keep();
            let command = directory.join("ssh");
            std::fs::write(
                &command,
                "#!/bin/sh\n\
                 previous=\n\
                 repository=\n\
                 for argument in \"$@\"; do\n\
                   if [ \"$previous\" = git-upload-pack ]; then\n\
                     repository=$argument\n\
                     break\n\
                   fi\n\
                   previous=$argument\n\
                 done\n\
                 repository=${repository#\\'}\n\
                 repository=${repository%\\'}\n\
                 exec git upload-pack \"$repository\"\n",
            )
            .unwrap();
            std::fs::set_permissions(&command, std::fs::Permissions::from_mode(0o700)).unwrap();
            command
        })
        .as_path()
}

#[cfg(unix)]
fn test_remote_git_url(repository: &Path) -> String {
    format!(
        "ssh://git@graphcal-test.invalid{}",
        repository.to_str().unwrap()
    )
}

#[cfg(not(unix))]
fn test_remote_git_url(_repository: &Path) -> String {
    "https://graphcal-test.invalid/repository.git".to_string()
}

#[test]
fn index_key_and_argmax_documentation_examples_compile() {
    let repository = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");

    for locale in ["en", "ja"] {
        for page in ["indexes", "built-ins"] {
            let path = repository.join(format!("docs/{locale}/language/{page}.md"));
            let markdown = std::fs::read_to_string(&path).unwrap();
            // These pages also contain fragments that need surrounding context.
            // Select the complete Maneuver/key example, retaining its actual source.
            let examples: Vec<_> = markdown
                .split("```")
                .skip(1)
                .step_by(2)
                .filter(|block| {
                    block.contains("index Maneuver =")
                        && block.contains("node critical: Key<Maneuver>")
                })
                .collect();
            assert_eq!(examples.len(), 1, "{}", path.display());
            let (_, source) = examples[0].split_once('\n').unwrap();
            let directory = tempfile::tempdir().unwrap();
            let file = directory.path().join("example.gcl");
            std::fs::write(&file, source).unwrap();
            let output = graphcal_bin().arg("check").arg(&file).output().unwrap();
            assert!(
                output.status.success(),
                "{} example failed:\n{}\n{}",
                path.display(),
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr),
            );
        }
    }
}

#[test]
fn version_prints_package_version_and_commit_when_available() {
    let output = graphcal_bin()
        .arg("--version")
        .output()
        .expect("failed to run graphcal");
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    let stdout = String::from_utf8(output.stdout).unwrap();
    let version = env!("CARGO_PKG_VERSION");
    let git_hash = option_env!("GIT_HASH").unwrap_or("");
    let expected = if git_hash.is_empty() {
        format!("graphcal {version}\n")
    } else {
        format!("graphcal {version} (commit: {git_hash})\n")
    };
    assert_eq!(stdout, expected);
}

#[test]
fn eval_help_exposes_explicit_parameter_sources_only() {
    let output = graphcal_bin()
        .args(["eval", "--help"])
        .output()
        .expect("failed to run graphcal");
    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout).unwrap();

    for option in [
        "--param <NAME=VALUE>",
        "--params-json <JSON>",
        "--params-json-file <FILE>",
        "--params-json-max-bytes <BYTES>",
    ] {
        assert!(stdout.contains(option), "missing {option}: {stdout}");
    }
    assert!(!stdout.contains("--set"), "legacy option leaked: {stdout}");
    assert!(
        !stdout.contains("--input"),
        "legacy option leaked: {stdout}"
    );
}

fn fixtures_root() -> PathBuf {
    let mut p = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    p.pop();
    p.pop();
    p.push("tests");
    p.push("fixtures");
    p
}

/// Absolute path to a fixture, as a string so it can sit alongside `&str`
/// literals in `Command::args` arrays.
///
/// Built from [`fixtures_root`] rather than by trimming `CARGO_MANIFEST_DIR`
/// textually: the separator inside such a literal is platform-specific, so a
/// hardcoded `crates/graphcal-cli` silently fails to match on Windows and
/// leaves the crate directory on the front of every fixture path.
fn fixture(name: &str) -> String {
    fixtures_root()
        .join(name)
        .into_os_string()
        .into_string()
        .expect("fixture path is valid UTF-8")
}

fn write_temp_file(root: &Path, rel: &str, source: &str) -> PathBuf {
    let path = root.join(rel);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, source).unwrap();
    path
}

fn assert_diagnostic_failure(output: &std::process::Output, expected: &[&str]) {
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(
        output.status.code(),
        Some(1),
        "expected diagnostic exit code 1; stderr:\n{stderr}"
    );
    for needle in expected {
        assert!(
            stderr.contains(needle),
            "missing diagnostic text `{needle}`; stderr:\n{stderr}"
        );
    }
}

#[expect(
    clippy::option_if_let_else,
    reason = "the explicit error branch documents that a fixture repository with an unborn HEAD has no parent commit"
)]
fn commit_git_repo(root: &Path, message: &str) -> String {
    let repo = gix::open(root).unwrap();
    let tree_id = write_tree_object(&repo, root);
    let parents = match repo.head_id() {
        Ok(id) => vec![id.detach()],
        Err(_) => Vec::new(),
    };
    let signature =
        gix::actor::SignatureRef::from_bytes(b"Graphcal Test <graphcal@example.invalid> 0 +0000")
            .unwrap();
    repo.commit_as(signature, signature, "HEAD", message, tree_id, parents)
        .unwrap()
        .detach()
        .to_hex()
        .to_string()
}

fn write_tree_object(repo: &gix::Repository, root: &Path) -> gix::hash::ObjectId {
    let mut entries = Vec::new();
    for entry in std::fs::read_dir(root).unwrap() {
        let entry = entry.unwrap();
        let path = entry.path();
        let filename = entry.file_name();
        if filename == ".git" {
            continue;
        }
        let file_type = entry.file_type().unwrap();
        let (mode, oid) = if file_type.is_dir() {
            (
                gix::objs::tree::EntryKind::Tree.into(),
                write_tree_object(repo, &path),
            )
        } else if file_type.is_file() {
            (
                gix::objs::tree::EntryKind::Blob.into(),
                repo.write_blob(std::fs::read(path).unwrap())
                    .unwrap()
                    .detach(),
            )
        } else {
            panic!("unsupported test fixture entry `{}`", path.display());
        };
        entries.push(gix::objs::tree::Entry {
            mode,
            filename: filename.to_string_lossy().into_owned().into(),
            oid,
        });
    }
    entries.sort();
    repo.write_object(gix::objs::Tree { entries })
        .unwrap()
        .detach()
}

fn init_git_package(
    root: &Path,
    package: &str,
    manifest_tail: &str,
    module_source: &str,
) -> String {
    std::fs::create_dir_all(root.join(format!("src/{package}"))).unwrap();
    std::fs::write(
        root.join("graphcal.toml"),
        format!("[package]\nname = \"{package}\"\n{manifest_tail}"),
    )
    .unwrap();
    std::fs::write(root.join(format!("src/{package}/lib.gcl")), module_source).unwrap();
    gix::init(root).unwrap();
    commit_git_repo(root, "initial")
}

fn create_git_package(root: &Path, package: &str, module_source: &str) -> String {
    init_git_package(root, package, "", module_source)
}

#[cfg(unix)]
fn update_git_package_module(
    root: &Path,
    package: &str,
    module_source: &str,
    message: &str,
) -> String {
    std::fs::write(root.join(format!("src/{package}/lib.gcl")), module_source).unwrap();
    commit_git_repo(root, message)
}

fn write_package_project(root: &Path, manifest_dependencies: &str, main_source: &str) -> PathBuf {
    std::fs::create_dir_all(root.join("src/mission")).unwrap();
    let main = root.join("src/mission/main.gcl");
    std::fs::write(&main, main_source).unwrap();
    std::fs::write(
        root.join("graphcal.toml"),
        format!(
            "[package]\n\
             name = \"mission\"\n\
             source_dir = \"src\"\n\
             {manifest_dependencies}"
        ),
    )
    .unwrap();
    main
}

#[cfg(unix)]
fn find_cached_file(root: &Path, suffix: &Path) -> Option<PathBuf> {
    for entry in std::fs::read_dir(root).ok()? {
        let entry = entry.ok()?;
        let path = entry.path();
        if path.ends_with(suffix) {
            return Some(path);
        }
        if path.is_dir()
            && let Some(found) = find_cached_file(&path, suffix)
        {
            return Some(found);
        }
    }
    None
}

#[cfg(unix)]
#[test]
#[expect(
    clippy::too_many_lines,
    reason = "end-to-end CLI scenario keeps setup, command, and assertions together"
)]
fn deps_lock_writes_deterministic_git_lockfile() {
    let dir = tempfile::tempdir().unwrap();
    let dep_repo = dir.path().join("units-repo");
    let dep_rev = create_git_package(
        &dep_repo,
        "units",
        "pub const node one: Dimensionless = 1.0;\n",
    );
    let project = dir.path().join("mission");
    std::fs::create_dir_all(project.join("src/mission")).unwrap();
    let main = project.join("src/mission/main.gcl");
    std::fs::write(
        &main,
        "import units_v1.lib::{ one };\n\
         node two: Dimensionless = @one + 1.0;\n",
    )
    .unwrap();
    std::fs::write(
        project.join("graphcal.toml"),
        format!(
            "[package]\n\
             name = \"mission\"\n\
             source_dir = \"src\"\n\n\
             [dependencies]\n\
             units_v1 = {{ package = \"units\", git = \"{}\", rev = \"{dep_rev}\" }}\n",
            test_remote_git_url(&dep_repo)
        ),
    )
    .unwrap();
    let cache = dir.path().join("cache");

    let output = graphcal_bin()
        .args(["deps", "lock", "--root", project.to_str().unwrap()])
        .env("GRAPHCAL_CACHE_DIR", &cache)
        .output()
        .expect("failed to run graphcal");
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(stdout.contains("wrote"), "stdout: {stdout}");

    let lock = std::fs::read_to_string(project.join("graphcal.lock")).unwrap();
    assert!(lock.contains("lock_version = 2"), "lock:\n{lock}");
    assert!(lock.contains("root = \"pkg-mission\""), "lock:\n{lock}");
    assert!(
        lock.contains("units_v1 = \"pkg-units-"),
        "dependency edge missing:\n{lock}"
    );
    assert!(!lock.contains("requested_rev"), "lock:\n{lock}");
    assert!(
        lock.contains(&format!("commit = \"{dep_rev}\"")),
        "commit missing:\n{lock}"
    );
    assert!(lock.contains("tree_hashes = { algorithm = \"graphcal-source-tree-v1\", sha256 = \""));
    assert!(
        !lock.contains(cache.to_str().unwrap()),
        "lock must not serialize cache paths:\n{lock}"
    );

    let check = graphcal_bin()
        .args([
            "check",
            main.to_str().unwrap(),
            "--root",
            project.to_str().unwrap(),
        ])
        .env("GRAPHCAL_CACHE_DIR", &cache)
        .output()
        .expect("failed to run graphcal");
    assert!(
        check.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&check.stderr)
    );

    let eval = graphcal_bin()
        .args([
            "eval",
            main.to_str().unwrap(),
            "--root",
            project.to_str().unwrap(),
        ])
        .env("GRAPHCAL_CACHE_DIR", &cache)
        .output()
        .expect("failed to run graphcal");
    assert!(
        eval.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&eval.stderr)
    );
    let stdout = String::from_utf8(eval.stdout).unwrap();
    assert!(stdout.contains("two = 2"), "stdout: {stdout}");

    let parsed_lock = graphcal_package::parse_lockfile_str(&lock).unwrap();
    let cache_root = graphcal_project::package_cache::PackageCacheRoot::from_path(&cache).unwrap();
    let (source, digest) = parsed_lock
        .packages
        .iter()
        .find_map(|package| match &package.source {
            graphcal_package::PackageSource::Git {
                source,
                tree_hashes,
            } => Some((source.clone(), tree_hashes.sha256)),
            graphcal_package::PackageSource::Root => None,
        })
        .unwrap();
    let checkout = gix::open(cache_root.git_checkout(&source, &digest)).unwrap();
    let remote = checkout.find_remote("origin").unwrap();
    assert_eq!(remote.fetch_tags(), gix::remote::fetch::Tags::None);

    let offline_repo = dep_repo.with_extension("offline");
    std::fs::rename(&dep_repo, &offline_repo).unwrap();
    let second = graphcal_bin()
        .args(["deps", "lock", "--root", project.to_str().unwrap()])
        .env("GRAPHCAL_CACHE_DIR", &cache)
        .output()
        .expect("failed to run graphcal");
    assert!(
        second.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&second.stderr)
    );
    let stdout = String::from_utf8(second.stdout).unwrap();
    assert!(stdout.contains("up to date"), "stdout: {stdout}");
}

#[cfg(unix)]
#[test]
fn deps_lock_fetches_only_the_pinned_commit() {
    let dir = tempfile::tempdir().unwrap();
    let dep_repo = dir.path().join("units-repo");
    let first_rev = create_git_package(
        &dep_repo,
        "units",
        "pub const node one: Dimensionless = 1.0;\n",
    );
    let pinned_rev = update_git_package_module(
        &dep_repo,
        "units",
        "pub const node one: Dimensionless = 1.0;\npub const node two: Dimensionless = 2.0;\n",
        "second",
    );
    let project = dir.path().join("mission");
    write_package_project(
        &project,
        &format!(
            "\n[dependencies]\n\
             units = {{ git = \"{}\", rev = \"{pinned_rev}\" }}\n",
            test_remote_git_url(&dep_repo)
        ),
        "import units.lib::{ two };\nnode three: Dimensionless = @two + 1.0;\n",
    );
    let cache = dir.path().join("cache");

    let output = run_deps_lock(&project, &cache);
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    let lock = std::fs::read_to_string(project.join("graphcal.lock")).unwrap();
    let parsed_lock = graphcal_package::parse_lockfile_str(&lock).unwrap();
    let cache_root = graphcal_project::package_cache::PackageCacheRoot::from_path(&cache).unwrap();
    let (source, digest) = parsed_lock
        .packages
        .iter()
        .find_map(|package| match &package.source {
            graphcal_package::PackageSource::Git {
                source,
                tree_hashes,
            } => Some((source.clone(), tree_hashes.sha256)),
            graphcal_package::PackageSource::Root => None,
        })
        .unwrap();
    let checkout = gix::open(cache_root.git_checkout(&source, &digest)).unwrap();
    assert!(checkout.is_shallow().unwrap());
    let pinned = gix::hash::ObjectId::from_hex(pinned_rev.as_bytes()).unwrap();
    let parent = gix::hash::ObjectId::from_hex(first_rev.as_bytes()).unwrap();
    assert!(checkout.find_commit(pinned).is_ok());
    assert!(
        checkout.try_find_object(parent).unwrap().is_none(),
        "the parent commit must not be fetched"
    );
}

#[cfg(unix)]
fn run_deps_lock(project: &Path, cache: &Path) -> std::process::Output {
    graphcal_bin()
        .args(["deps", "lock", "--root"])
        .arg(project)
        .env("GRAPHCAL_CACHE_DIR", cache)
        .output()
        .expect("failed to run graphcal")
}

#[cfg(unix)]
fn locked_units_project(dir: &Path) -> (PathBuf, PathBuf) {
    let dep_repo = dir.join("units-repo");
    let dep_rev = create_git_package(
        &dep_repo,
        "units",
        "pub const node one: Dimensionless = 1.0;\n",
    );
    let project = dir.join("mission");
    write_package_project(
        &project,
        &format!(
            "\n[dependencies]\nunits = {{ git = \"{}\", rev = \"{dep_rev}\" }}\n",
            test_remote_git_url(&dep_repo)
        ),
        "import units.lib::{ one };\nnode two: Dimensionless = @one + 1.0;\n",
    );
    let cache = dir.join("cache");
    let output = run_deps_lock(&project, &cache);
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    (project, cache)
}

/// CLI-3: a lock written by another Graphcal version still pins its sources,
/// so an upgrade followed by `deps lock` cannot silently accept new contents.
#[cfg(unix)]
#[test]
fn deps_lock_enforces_pins_from_a_lock_written_by_another_graphcal() {
    let dir = tempfile::tempdir().unwrap();
    let (project, cache) = locked_units_project(dir.path());
    let lock_path = project.join("graphcal.lock");
    let lock = std::fs::read_to_string(&lock_path).unwrap();
    let parsed = graphcal_package::parse_lockfile_str(&lock).unwrap();
    let digest = parsed
        .packages
        .iter()
        .find_map(|package| match &package.source {
            graphcal_package::PackageSource::Git { tree_hashes, .. } => {
                Some(tree_hashes.sha256.to_string())
            }
            graphcal_package::PackageSource::Root => None,
        })
        .unwrap();
    let pinned = "0".repeat(64);
    let tampered = lock
        .replace(&digest, &pinned)
        .replace(
            &format!("graphcal_version = \"{}\"", env!("CARGO_PKG_VERSION")),
            "graphcal_version = \"0.0.1-alpha.1\"",
        )
        .replace(
            &format!("stdlib_version = \"{}\"", graphcal_package::STDLIB_VERSION),
            "stdlib_version = \"0.0.1-alpha.1\"",
        );
    assert_ne!(tampered, lock);
    std::fs::write(&lock_path, &tampered).unwrap();

    let output = run_deps_lock(&project, &cache);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success(), "stderr: {stderr}");
    assert!(
        stderr.contains(&format!("existing graphcal.lock pins `{pinned}`")),
        "stderr: {stderr}"
    );
    assert!(stderr.contains(&format!("`{digest}`")), "stderr: {stderr}");
    assert_eq!(std::fs::read_to_string(&lock_path).unwrap(), tampered);
}

/// CLI-3: an unreadable previous lock is an error, not an absence of pins.
#[cfg(unix)]
#[test]
fn deps_lock_rejects_a_corrupt_previous_lock_instead_of_dropping_its_pins() {
    let dir = tempfile::tempdir().unwrap();
    let (project, cache) = locked_units_project(dir.path());
    let lock_path = project.join("graphcal.lock");
    for corrupt in [
        "this is not a lockfile".to_string(),
        std::fs::read_to_string(&lock_path)
            .unwrap()
            .replace("lock_version = 2", "lock_version = 99"),
    ] {
        std::fs::write(&lock_path, &corrupt).unwrap();
        let output = run_deps_lock(&project, &cache);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(!output.status.success(), "stderr: {stderr}");
        assert!(
            stderr.contains("graphcal.lock` is invalid, so its source-tree pins cannot be checked"),
            "stderr: {stderr}"
        );
        assert_eq!(std::fs::read_to_string(&lock_path).unwrap(), corrupt);
    }
}

/// CLI-6: a commit whose paths differ only in case cannot be checked out
/// faithfully on case-insensitive filesystems, so `deps lock` rejects it on
/// every host instead of locking whichever spelling survived. The colliding
/// tree is built directly from objects, so the test also runs on macOS.
#[cfg(unix)]
#[test]
fn deps_lock_rejects_commits_with_case_fold_colliding_paths() {
    let dir = tempfile::tempdir().unwrap();
    let dep_repo = dir.path().join("units-repo");
    create_git_package(
        &dep_repo,
        "units",
        "pub const node one: Dimensionless = 1.0;\n",
    );
    let repo = gix::open(&dep_repo).unwrap();
    let base_tree = write_tree_object(&repo, &dep_repo);
    let mut tree: gix::objs::Tree = repo.find_tree(base_tree).unwrap().decode().unwrap().into();
    tree.entries.push(gix::objs::tree::Entry {
        mode: gix::objs::tree::EntryKind::Blob.into(),
        filename: "GRAPHCAL.toml".into(),
        oid: repo
            .write_blob(b"[package]\nname = \"shadow\"\n")
            .unwrap()
            .detach(),
    });
    tree.entries.sort();
    let tree_id = repo.write_object(tree).unwrap().detach();
    let parent = repo.head_id().unwrap().detach();
    let signature =
        gix::actor::SignatureRef::from_bytes(b"Graphcal Test <graphcal@example.invalid> 0 +0000")
            .unwrap();
    let rev = repo
        .commit_as(
            signature,
            signature,
            "HEAD",
            "case collision",
            tree_id,
            [parent],
        )
        .unwrap()
        .detach()
        .to_hex()
        .to_string();
    let project = dir.path().join("mission");
    write_package_project(
        &project,
        &format!(
            "\n[dependencies]\nunits = {{ git = \"{}\", rev = \"{rev}\" }}\n",
            test_remote_git_url(&dep_repo)
        ),
        "import units.lib::{ one };\nnode two: Dimensionless = @one;\n",
    );

    let output = run_deps_lock(&project, &dir.path().join("cache"));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success(), "stderr: {stderr}");
    assert!(
        stderr.contains("differ only in letter case")
            && stderr.contains("`GRAPHCAL.toml` and `graphcal.toml`"),
        "stderr: {stderr}"
    );
    assert!(!project.join("graphcal.lock").exists());
}

/// A minimal LSP client driving `graphcal lsp` over stdio.
#[cfg(unix)]
struct LspSession {
    child: std::process::Child,
    stdin: std::process::ChildStdin,
    messages: std::sync::mpsc::Receiver<serde_json::Value>,
}

#[cfg(unix)]
impl LspSession {
    /// Start `graphcal lsp` with `env` and complete the initialize handshake.
    fn start(env: &[(&str, &Path)]) -> Self {
        use std::io::{BufRead as _, Read as _};

        let mut command = graphcal_bin();
        command
            .arg("lsp")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        for (key, value) in env {
            command.env(key, value);
        }
        let mut child = command.spawn().expect("failed to start graphcal lsp");
        let stdin = child.stdin.take().unwrap();
        let mut stdout = std::io::BufReader::new(child.stdout.take().unwrap());
        let (sender, messages) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            loop {
                let mut length = None;
                loop {
                    let mut line = String::new();
                    if stdout.read_line(&mut line).unwrap_or(0) == 0 {
                        return;
                    }
                    let line = line.trim_end();
                    if line.is_empty() {
                        break;
                    }
                    if let Some(value) = line.strip_prefix("Content-Length: ") {
                        length = Some(value.parse::<usize>().unwrap());
                    }
                }
                let mut body = vec![0; length.expect("Content-Length header")];
                if stdout.read_exact(&mut body).is_err()
                    || sender.send(serde_json::from_slice(&body).unwrap()).is_err()
                {
                    return;
                }
            }
        });
        let mut session = Self {
            child,
            stdin,
            messages,
        };
        session.send(&serde_json::json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "initialize",
            "params": { "processId": null, "capabilities": {}, "workspaceFolders": null },
        }));
        session.next_message(|message| message["id"] == 1);
        session.notify("initialized", &serde_json::json!({}));
        session
    }

    fn send(&mut self, message: &serde_json::Value) {
        let body = message.to_string();
        write!(self.stdin, "Content-Length: {}\r\n\r\n{body}", body.len()).unwrap();
        self.stdin.flush().unwrap();
    }

    fn notify(&mut self, method: &str, params: &serde_json::Value) {
        self.send(&serde_json::json!({ "jsonrpc": "2.0", "method": method, "params": params }));
    }

    fn open(&mut self, path: &Path) {
        let uri = file_uri(path);
        let text = std::fs::read_to_string(path).unwrap();
        self.notify(
            "textDocument/didOpen",
            &serde_json::json!({
                "textDocument": { "uri": uri, "languageId": "graphcal", "version": 1, "text": text },
            }),
        );
    }

    /// The next message `matches` accepts, skipping the others.
    fn next_message(&self, matches: impl Fn(&serde_json::Value) -> bool) -> serde_json::Value {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
        loop {
            let remaining = deadline.saturating_duration_since(std::time::Instant::now());
            let message = self
                .messages
                .recv_timeout(remaining)
                .expect("timed out waiting for a language-server message");
            if matches(&message) {
                return message;
            }
        }
    }

    /// The URIs and codes of every diagnostic list published until one
    /// non-empty list arrives.
    fn diagnostics_until_an_error(&self) -> Vec<(String, Vec<String>)> {
        let mut published = Vec::new();
        loop {
            let message =
                self.next_message(|message| message["method"] == "textDocument/publishDiagnostics");
            let params = &message["params"];
            let codes = params["diagnostics"]
                .as_array()
                .unwrap()
                .iter()
                .map(|diagnostic| {
                    diagnostic["code"]
                        .as_str()
                        .expect("diagnostic code")
                        .to_owned()
                })
                .collect::<Vec<_>>();
            let done = !codes.is_empty();
            published.push((params["uri"].as_str().unwrap().to_owned(), codes));
            if done {
                return published;
            }
        }
    }
}

#[cfg(unix)]
impl Drop for LspSession {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// The `file:` URI of an absolute path, as an editor spells it.
#[cfg(unix)]
fn file_uri(path: &Path) -> String {
    format!("file://{}", path.display())
}

/// In package mode (a manifest with `[dependencies]`) a source is displayed
/// as `<package instance>:<path>`. The language server must publish compile
/// errors under the URI of the file the editor opened, and an error in a
/// dependency whose package name has an `_` (no valid URL scheme) under that
/// dependency's file, never in the root buffer.
#[cfg(unix)]
#[test]
fn lsp_publishes_package_mode_compile_errors_to_their_own_documents() {
    let dir = tempfile::tempdir().unwrap();
    let dep_repo = dir.path().join("unit-lib-repo");
    std::fs::create_dir_all(dep_repo.join("src/unit_lib")).unwrap();
    std::fs::write(
        dep_repo.join("src/unit_lib/broken.gcl"),
        "pub const node length: Length = 1.0 kg;\n",
    )
    .unwrap();
    let dep_rev = create_git_package(
        &dep_repo,
        "unit_lib",
        "pub const node one: Dimensionless = 1.0;\n",
    );
    let project = dir.path().join("mission");
    let bad = write_package_project(
        &project,
        &format!(
            "\n[dependencies]\n\
             units = {{ package = \"unit_lib\", git = \"{}\", rev = \"{dep_rev}\" }}\n",
            test_remote_git_url(&dep_repo)
        ),
        "import units.lib::{ one };\nnode two: Length = @one + 1.0;\n",
    );
    let uses_broken = project.join("src/mission/uses_broken.gcl");
    std::fs::write(
        &uses_broken,
        "import units.broken::{ length };\nnode copy: Length = @length;\n",
    )
    .unwrap();
    let cache = dir.path().join("cache");
    let lock = graphcal_bin()
        .args(["deps", "lock", "--root", project.to_str().unwrap()])
        .env("GRAPHCAL_CACHE_DIR", &cache)
        .output()
        .unwrap();
    assert!(
        lock.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&lock.stderr)
    );

    let mut session = LspSession::start(&[("GRAPHCAL_CACHE_DIR", &cache)]);
    session.open(&bad);
    let published = session.diagnostics_until_an_error();
    assert_eq!(
        published.last().unwrap(),
        &(file_uri(&bad), vec!["graphcal::D002".to_owned()]),
        "{published:?}"
    );

    session.open(&uses_broken);
    let published = session.diagnostics_until_an_error();
    let (uri, codes) = published.last().unwrap();
    assert_eq!(codes, &["graphcal::D002"], "{published:?}");
    assert!(
        uri.starts_with("file:///") && uri.ends_with("/src/unit_lib/broken.gcl"),
        "{published:?}"
    );
    assert!(
        published
            .iter()
            .all(|(uri, codes)| uri != &file_uri(&uses_broken) || codes.is_empty()),
        "{published:?}"
    );

    // Opened through a symlink alias, the cached dependency receives its
    // importer's diagnostics under the exact URI the editor opened.
    let dependency_suffix = Path::new("src/unit_lib/broken.gcl");
    let cached = find_cached_file(&cache, dependency_suffix).expect("cached dependency file");
    let cached_package = cached.ancestors().nth(3).unwrap();
    let alias_root = dir.path().join("dependency-alias");
    std::os::unix::fs::symlink(cached_package, &alias_root).unwrap();
    let alias = alias_root.join(dependency_suffix);
    let mut session = LspSession::start(&[("GRAPHCAL_CACHE_DIR", &cache)]);
    session.open(&alias);
    session.diagnostics_until_an_error();
    session.open(&uses_broken);
    let published = session.diagnostics_until_an_error();
    assert_eq!(
        published.last().unwrap(),
        &(file_uri(&alias), vec!["graphcal::D002".to_owned()]),
        "{published:?}"
    );
    assert!(
        published
            .iter()
            .all(|(uri, codes)| uri != &file_uri(&uses_broken) || codes.is_empty()),
        "{published:?}"
    );
}

#[cfg(unix)]
#[test]
fn concurrent_lock_commands_publish_one_shared_source_safely() {
    let dir = tempfile::tempdir().unwrap();
    let dep_repo = dir.path().join("units-repo");
    let dep_rev = create_git_package(
        &dep_repo,
        "units",
        "pub const node one: Dimensionless = 1.0;\n",
    );
    let dependency = format!(
        "\n[dependencies]\n\
         units = {{ git = \"{}\", rev = \"{dep_rev}\" }}\n",
        test_remote_git_url(&dep_repo)
    );
    let project_a = dir.path().join("mission-a");
    let project_b = dir.path().join("mission-b");
    let main_a = write_package_project(
        &project_a,
        &dependency,
        "import units.lib::{ one };\nnode a: Dimensionless = @one;\n",
    );
    let main_b = write_package_project(
        &project_b,
        &dependency,
        "import units.lib::{ one };\nnode b: Dimensionless = @one;\n",
    );
    let cache = dir.path().join("cache");

    let mut command_a = graphcal_bin();
    command_a
        .args(["deps", "lock", "--root", project_a.to_str().unwrap()])
        .env("GRAPHCAL_CACHE_DIR", &cache)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut command_b = graphcal_bin();
    command_b
        .args(["deps", "lock", "--root", project_b.to_str().unwrap()])
        .env("GRAPHCAL_CACHE_DIR", &cache)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let child_a = command_a
        .spawn()
        .expect("failed to start first lock command");
    let child_b = command_b
        .spawn()
        .expect("failed to start second lock command");
    let status_a = child_a.wait_with_output().unwrap();
    let status_b = child_b.wait_with_output().unwrap();
    assert!(
        status_a.status.success(),
        "first stderr: {}",
        String::from_utf8_lossy(&status_a.stderr)
    );
    assert!(
        status_b.status.success(),
        "second stderr: {}",
        String::from_utf8_lossy(&status_b.stderr)
    );

    for (project, main) in [(&project_a, &main_a), (&project_b, &main_b)] {
        let check = graphcal_bin()
            .args([
                "check",
                main.to_str().unwrap(),
                "--root",
                project.to_str().unwrap(),
            ])
            .env("GRAPHCAL_CACHE_DIR", &cache)
            .output()
            .expect("failed to run graphcal check");
        assert!(
            check.status.success(),
            "stderr: {}",
            String::from_utf8_lossy(&check.stderr)
        );
    }
}

#[test]
fn deps_lock_rejects_floating_git_refs() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("mission");
    std::fs::create_dir_all(project.join("src/mission")).unwrap();
    std::fs::write(
        project.join("src/mission/main.gcl"),
        "param dry: kg = 1.0;\n",
    )
    .unwrap();
    std::fs::write(
        project.join("graphcal.toml"),
        "[package]\n\
         name = \"mission\"\n\n\
         [dependencies]\n\
         units = { git = \"https://github.com/acme/units.git\", branch = \"main\" }\n",
    )
    .unwrap();

    let output = graphcal_bin()
        .args(["deps", "lock", "--root", project.to_str().unwrap()])
        .env("GRAPHCAL_CACHE_DIR", dir.path().join("cache"))
        .output()
        .expect("failed to run graphcal");
    assert!(!output.status.success(), "floating refs must fail");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("unsupported dependency field `branch`"),
        "stderr: {stderr}"
    );
    assert!(
        !project.join("graphcal.lock").exists(),
        "failed lock command must not write graphcal.lock"
    );
}

#[cfg(unix)]
#[test]
fn deps_lock_rejects_transitive_local_git_before_materialization() {
    let dir = tempfile::tempdir().unwrap();
    let secret_repo = dir.path().join("secret-repo");
    let secret_rev = create_git_package(
        &secret_repo,
        "secret",
        "pub const node exposed_if_read: Dimensionless = 1.0;\n",
    );
    let parent_repo = dir.path().join("parent-repo");
    let parent_rev = init_git_package(
        &parent_repo,
        "parent",
        &format!(
            "\n[dependencies]\n\
             secret = {{ git = \"file://{}\", rev = \"{secret_rev}\" }}\n",
            secret_repo.display()
        ),
        "pub const node one: Dimensionless = 1.0;\n",
    );
    let project = dir.path().join("mission");
    write_package_project(
        &project,
        &format!(
            "\n[dependencies]\n\
             parent = {{ git = \"{}\", rev = \"{parent_rev}\" }}\n",
            test_remote_git_url(&parent_repo)
        ),
        "import parent.lib::{ one };\nnode two: Dimensionless = @one + 1.0;\n",
    );
    let cache = dir.path().join("cache");

    let output = graphcal_bin()
        .args(["deps", "lock", "--root", project.to_str().unwrap()])
        .env("GRAPHCAL_CACHE_DIR", &cache)
        .output()
        .expect("failed to run graphcal");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(2), "stderr: {stderr}");
    assert!(
        stderr.contains("invalid Git URL") && stderr.contains("unsupported scheme `file`"),
        "stderr: {stderr}"
    );
    assert!(!project.join("graphcal.lock").exists());
    assert!(
        find_cached_file(&cache, Path::new("src/secret/lib.gcl")).is_none(),
        "the rejected local repository must not be materialized"
    );
}

#[test]
fn package_consumers_fail_without_lockfile() {
    let dir = tempfile::tempdir().unwrap();
    let dep_repo = dir.path().join("units-repo");
    let dep_rev = create_git_package(
        &dep_repo,
        "units",
        "pub const node one: Dimensionless = 1.0;\n",
    );
    let project = dir.path().join("mission");
    let main = write_package_project(
        &project,
        &format!(
            "\n[dependencies]\n\
             units = {{ git = \"{}\", rev = \"{dep_rev}\" }}\n",
            test_remote_git_url(&dep_repo)
        ),
        "import units.lib::{ one };\n\
         node two: Dimensionless = @one + 1.0;\n",
    );
    let cache = dir.path().join("cache");

    let output = graphcal_bin()
        .args([
            "check",
            main.to_str().unwrap(),
            "--root",
            project.to_str().unwrap(),
        ])
        .env("GRAPHCAL_CACHE_DIR", &cache)
        .output()
        .expect("failed to run graphcal");
    assert!(!output.status.success(), "missing lockfile must fail");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("graphcal deps lock"), "stderr: {stderr}");
    assert!(!project.join("graphcal.lock").exists());
    assert!(!cache.exists(), "consumer command must not create cache");
}

#[cfg(unix)]
#[test]
fn package_consumers_reject_cached_source_hash_mismatch() {
    let dir = tempfile::tempdir().unwrap();
    let dep_repo = dir.path().join("units-repo");
    let dep_rev = create_git_package(
        &dep_repo,
        "units",
        "pub const node one: Dimensionless = 1.0;\n",
    );
    let project = dir.path().join("mission");
    let main = write_package_project(
        &project,
        &format!(
            "\n[dependencies]\n\
             units = {{ git = \"{}\", rev = \"{dep_rev}\" }}\n",
            test_remote_git_url(&dep_repo)
        ),
        "import units.lib::{ one };\n\
         node two: Dimensionless = @one + 1.0;\n",
    );
    let cache = dir.path().join("cache");
    let lock = graphcal_bin()
        .args(["deps", "lock", "--root", project.to_str().unwrap()])
        .env("GRAPHCAL_CACHE_DIR", &cache)
        .output()
        .expect("failed to run graphcal");
    assert!(
        lock.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&lock.stderr)
    );

    let cached_lib = find_cached_file(&cache, Path::new("src/units/lib.gcl")).unwrap();
    std::fs::write(cached_lib, "pub const node one: Dimensionless = 99.0;\n").unwrap();

    let output = graphcal_bin()
        .args([
            "check",
            main.to_str().unwrap(),
            "--root",
            project.to_str().unwrap(),
        ])
        .env("GRAPHCAL_CACHE_DIR", &cache)
        .output()
        .expect("failed to run graphcal");
    assert!(!output.status.success(), "hash mismatch must fail");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("hash mismatch"), "stderr: {stderr}");
    assert!(stderr.contains("graphcal deps lock"), "stderr: {stderr}");

    let repair = graphcal_bin()
        .args(["deps", "lock", "--root", project.to_str().unwrap()])
        .env("GRAPHCAL_CACHE_DIR", &cache)
        .output()
        .expect("failed to run graphcal");
    assert!(
        repair.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&repair.stderr)
    );
    let repaired = graphcal_bin()
        .args([
            "check",
            main.to_str().unwrap(),
            "--root",
            project.to_str().unwrap(),
        ])
        .env("GRAPHCAL_CACHE_DIR", &cache)
        .output()
        .expect("failed to run graphcal");
    assert!(
        repaired.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&repaired.stderr)
    );
}

#[cfg(unix)]
#[test]
#[expect(
    clippy::too_many_lines,
    reason = "contextual dependency graph scenario is clearer as one integration test"
)]
fn deps_lock_supports_contextual_transitive_resolution() {
    let dir = tempfile::tempdir().unwrap();
    let units_repo = dir.path().join("units-repo");
    let units_rev1 = create_git_package(
        &units_repo,
        "units",
        "pub const node one: Dimensionless = 1.0;\n",
    );
    let units_rev2 = update_git_package_module(
        &units_repo,
        "units",
        "pub const node one: Dimensionless = 2.0;\n",
        "second",
    );
    let orbital_repo = dir.path().join("orbital-repo");
    let orbital_rev = init_git_package(
        &orbital_repo,
        "orbital",
        &format!(
            "\n[dependencies]\n\
             units = {{ git = \"{}\", rev = \"{units_rev1}\" }}\n",
            test_remote_git_url(&units_repo)
        ),
        "import units.lib::{ one as units_one };\n\
         pub const node one: Dimensionless = @units_one;\n",
    );
    let thermal_repo = dir.path().join("thermal-repo");
    let thermal_rev = init_git_package(
        &thermal_repo,
        "thermal",
        &format!(
            "\n[dependencies]\n\
             units = {{ git = \"{}\", rev = \"{units_rev2}\" }}\n",
            test_remote_git_url(&units_repo)
        ),
        "import units.lib::{ one as units_one };\n\
         pub const node one: Dimensionless = @units_one;\n",
    );
    let project = dir.path().join("mission");
    let main = write_package_project(
        &project,
        &format!(
            "\n[dependencies]\n\
             orbital = {{ git = \"{}\", rev = \"{orbital_rev}\" }}\n\
             thermal = {{ git = \"{}\", rev = \"{thermal_rev}\" }}\n",
            test_remote_git_url(&orbital_repo),
            test_remote_git_url(&thermal_repo)
        ),
        "import orbital.lib::{ one as orbital_one };\n\
         import thermal.lib::{ one as thermal_one };\n\
         node combined: Dimensionless = @orbital_one + @thermal_one;\n",
    );
    let cache = dir.path().join("cache");

    let lock = graphcal_bin()
        .args(["deps", "lock", "--root", project.to_str().unwrap()])
        .env("GRAPHCAL_CACHE_DIR", &cache)
        .output()
        .expect("failed to run graphcal");
    assert!(
        lock.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&lock.stderr)
    );
    let lock_text = std::fs::read_to_string(project.join("graphcal.lock")).unwrap();
    assert!(
        lock_text.contains("units = \"pkg-units-"),
        "transitive units edge missing:\n{lock_text}"
    );

    let eval = graphcal_bin()
        .args([
            "eval",
            main.to_str().unwrap(),
            "--root",
            project.to_str().unwrap(),
        ])
        .env("GRAPHCAL_CACHE_DIR", &cache)
        .output()
        .expect("failed to run graphcal");
    assert!(
        eval.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&eval.stderr)
    );
    let stdout = String::from_utf8(eval.stdout).unwrap();
    assert!(
        stdout
            .lines()
            .any(|line| line.starts_with("combined") && line.contains("= 3")),
        "stdout: {stdout}"
    );

    let bad_main = project.join("src/mission/bad.gcl");
    std::fs::write(
        &bad_main,
        "import units.lib::{ one };\n\
         node x: Dimensionless = @one;\n",
    )
    .unwrap();
    let bad = graphcal_bin()
        .args([
            "check",
            bad_main.to_str().unwrap(),
            "--root",
            project.to_str().unwrap(),
        ])
        .env("GRAPHCAL_CACHE_DIR", &cache)
        .output()
        .expect("failed to run graphcal");
    assert!(
        !bad.status.success(),
        "implicit transitive import must fail"
    );
    let stderr = String::from_utf8_lossy(&bad.stderr);
    assert!(
        stderr.contains("unknown dependency `units`"),
        "stderr: {stderr}"
    );
}

#[cfg(unix)]
#[test]
fn package_instance_identities_distinguish_aliases_and_revisions() {
    let dir = tempfile::tempdir().unwrap();
    let units_repo = dir.path().join("units-repo");
    let units_rev1 = create_git_package(
        &units_repo,
        "units",
        "pub base dim Money;\n\
         pub base unit USD: Money;\n\
         pub const node price: Money = 1.0 USD;\n",
    );
    let units_rev2 = update_git_package_module(
        &units_repo,
        "units",
        "pub base dim Money;\n\
         pub base unit USD: Money;\n\
         pub const node price: Money = 1.0 USD;\n\
         // same API, different locked package instance\n",
        "second",
    );
    let project = dir.path().join("mission");
    let main = write_package_project(
        &project,
        &format!(
            "\n[dependencies]\n\
             units_a = {{ package = \"units\", git = \"{}\", rev = \"{units_rev1}\" }}\n\
             units_b = {{ package = \"units\", git = \"{}\", rev = \"{units_rev1}\" }}\n\
             units_v2 = {{ package = \"units\", git = \"{}\", rev = \"{units_rev2}\" }}\n",
            test_remote_git_url(&units_repo),
            test_remote_git_url(&units_repo),
            test_remote_git_url(&units_repo)
        ),
        "import units_a.lib::{ dim Money as MoneyA, price as price_a };\n\
         import units_b.lib::{ price as price_b };\n\
         import units_v2.lib::{ dim Money as MoneyV2, price as price_v2 };\n\
         node shared_sum: MoneyA = @price_a + @price_b;\n\
         node keep_v2: MoneyV2 = @price_v2;\n",
    );
    let cache = dir.path().join("cache");
    let lock = graphcal_bin()
        .args(["deps", "lock", "--root", project.to_str().unwrap()])
        .env("GRAPHCAL_CACHE_DIR", &cache)
        .output()
        .expect("failed to run graphcal");
    assert!(
        lock.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&lock.stderr)
    );
    let check = graphcal_bin()
        .args([
            "check",
            main.to_str().unwrap(),
            "--root",
            project.to_str().unwrap(),
        ])
        .env("GRAPHCAL_CACHE_DIR", &cache)
        .output()
        .expect("failed to run graphcal");
    assert!(
        check.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&check.stderr)
    );

    let bad_main = project.join("src/mission/bad_money.gcl");
    std::fs::write(
        &bad_main,
        "import units_a.lib::{ dim Money as MoneyA, price as price_a };\n\
         import units_v2.lib::{ price as price_v2 };\n\
         node bad_sum: MoneyA = @price_a + @price_v2;\n",
    )
    .unwrap();
    let bad = graphcal_bin()
        .args([
            "check",
            bad_main.to_str().unwrap(),
            "--root",
            project.to_str().unwrap(),
        ])
        .env("GRAPHCAL_CACHE_DIR", &cache)
        .output()
        .expect("failed to run graphcal");
    assert!(
        !bad.status.success(),
        "different package instances must keep package-defined dimensions distinct"
    );
    let stderr = String::from_utf8_lossy(&bad.stderr);
    assert!(
        stderr.contains("dimension") || stderr.contains("Dimension"),
        "stderr: {stderr}"
    );
}

#[test]
fn eval_rocket_text_output() {
    let output = graphcal_bin()
        .args(["eval", &fixture("valid/rocket.gcl")])
        .output()
        .expect("failed to run graphcal");

    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout).unwrap();
    let lines: Vec<&str> = stdout.lines().collect();

    // Source order: dry_mass, fuel_mass, isp, g0, v_exhaust, mass_ratio, delta_v
    assert_eq!(lines.len(), 7);
    assert!(lines[0].contains("dry_mass"));
    assert!(lines[1].contains("fuel_mass"));
    assert!(lines[2].contains("isp"));
    assert!(lines[3].contains("g0"));
    assert!(lines[4].contains("v_exhaust"));
    assert!(lines[5].contains("mass_ratio"));
    assert!(lines[6].contains("delta_v"));

    // Check values
    assert!(lines[0].contains("1200"));
    assert!(lines[3].contains("9.80665"));
    assert!(lines[4].contains("3138.128"));
    assert!(lines[6].contains("3778.221"));
}

#[test]
fn eval_rocket_json_output() {
    let output = graphcal_bin()
        .args(["eval", &fixture("valid/rocket.gcl"), "--format", "json"])
        .output()
        .expect("failed to run graphcal");

    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout).unwrap();
    let json: serde_json::Value = serde_json::from_str(&stdout).expect("invalid JSON");

    assert!(json["const"]["g0"]["si_value"].as_f64().is_some());
    assert!(
        (json["param"]["dry_mass"]["si_value"].as_f64().unwrap() - 1200.0).abs() < f64::EPSILON
    );
    assert!(json["node"]["v_exhaust"]["si_value"].as_f64().is_some());
}

#[test]
fn eval_text_uses_significant_digits_while_json_preserves_numeric_values() {
    let dir = tempfile::tempdir().unwrap();
    let model = write_temp_file(
        dir.path(),
        "number-formatting.gcl",
        r"
node a: Dimensionless = 1.23456789e-5;
node b: Dimensionless = 9.87654321e-6;
node c: Dimensionless = 0.000123456789;
node d: Dimensionless = 6.02214076e23;
node e: Dimensionless = 1.602176634e-19;
",
    );

    let text = graphcal_bin()
        .args(["eval", model.to_str().unwrap()])
        .output()
        .expect("failed to run graphcal");
    assert!(
        text.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&text.stderr)
    );
    let stdout = String::from_utf8(text.stdout).unwrap();
    for (name, expected) in [
        ("a", "1.234568e-5"),
        ("b", "9.876543e-6"),
        ("c", "0.0001234568"),
        ("d", "6.022141e23"),
        ("e", "1.602177e-19"),
    ] {
        let prefix = format!("{name} ");
        let line = stdout
            .lines()
            .find(|line| line.trim_start().starts_with(&prefix))
            .unwrap_or_else(|| panic!("missing `{name}` in:\n{stdout}"));
        assert!(line.ends_with(expected), "unexpected `{name}` line: {line}");
    }

    let json = graphcal_bin()
        .args(["eval", model.to_str().unwrap(), "--format", "json"])
        .output()
        .expect("failed to run graphcal");
    assert!(
        json.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&json.stderr)
    );
    let output: serde_json::Value = serde_json::from_slice(&json.stdout).expect("invalid JSON");
    for (name, source_spelling) in [
        ("a", "1.23456789e-5"),
        ("b", "9.87654321e-6"),
        ("c", "0.000123456789"),
        ("d", "6.02214076e23"),
        ("e", "1.602176634e-19"),
    ] {
        let actual = output["node"][name]["si_value"]
            .as_f64()
            .unwrap_or_else(|| panic!("missing numeric JSON value for `{name}`"));
        let expected = source_spelling.parse::<f64>().unwrap();
        let relative_error = ((actual - expected) / expected).abs();
        assert!(
            relative_error <= f64::EPSILON,
            "JSON node `{name}` changed by relative error {relative_error}"
        );
    }
}

#[test]
fn eval_complex_text_and_json_output() {
    let path = fixture("valid/complex.gcl");
    let text = graphcal_bin()
        .args(["eval", &path])
        .output()
        .expect("failed to run graphcal");
    assert!(
        text.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&text.stderr)
    );
    let stdout = String::from_utf8(text.stdout).unwrap();
    assert!(
        stdout
            .lines()
            .any(|line| line.trim_start().starts_with("a ") && line.contains("3 + 4i [m]"))
    );
    assert!(stdout.contains("display_cm") && stdout.contains("300 + 400i [cm]"));

    let json_output = graphcal_bin()
        .args(["eval", &path, "--format", "json"])
        .output()
        .expect("failed to run graphcal");
    assert!(json_output.status.success());
    let json: serde_json::Value = serde_json::from_slice(&json_output.stdout).unwrap();
    assert_eq!(json["node"]["a"]["si_value"]["re"], 3.0);
    assert_eq!(json["node"]["a"]["si_value"]["im"], 4.0);
    assert_eq!(json["node"]["display_cm"]["display_value"]["re"], 300.0);
    assert_eq!(json["node"]["display_cm"]["display_value"]["im"], 400.0);
    assert_eq!(json["node"]["display_cm"]["unit"], "cm");
}

#[test]
fn eval_reordered_dynamic_dag_presentations_in_text_and_json() {
    let dir = tempfile::tempdir().unwrap();
    let source_path = write_temp_file(
        dir.path(),
        "presentation-invocations.gcl",
        r"
index Rate = { Two, Three };
index Order = { First, Second };
dag units {
    param rate: Dimensionless;
    unit DynamicM: Length = (@rate) m;
    pub node distance: Length = 1.0 DynamicM;
}
node rates: Dimensionless[Rate] = {
    Rate#Two: 2.0,
    Rate#Three: 3.0,
};
node values: Length[Rate] = for rate: Rate {
    @units(rate: @rates[rate])::distance
};
node reversed: Length[Order] = {
    Order#First: @values[Rate#Three],
    Order#Second: @values[Rate#Two],
};
",
    );

    let text_output = graphcal_bin()
        .args(["eval", source_path.to_str().unwrap()])
        .output()
        .expect("failed to run graphcal");
    assert!(
        text_output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&text_output.stderr)
    );
    let text = String::from_utf8(text_output.stdout).unwrap();
    let reversed = text
        .lines()
        .filter(|line| line.starts_with("reversed["))
        .collect::<Vec<_>>();
    assert_eq!(
        reversed,
        [
            "reversed[First]  = 1 DynamicM",
            "reversed[Second] = 1 DynamicM"
        ],
        "text output:\n{text}"
    );

    let json_output = graphcal_bin()
        .args(["eval", source_path.to_str().unwrap(), "--format", "json"])
        .output()
        .expect("failed to run graphcal");
    assert!(
        json_output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&json_output.stderr)
    );
    let json: serde_json::Value = serde_json::from_slice(&json_output.stdout).unwrap();
    let first = &json["node"]["reversed"]["entries"]["First"];
    let second = &json["node"]["reversed"]["entries"]["Second"];
    assert_eq!(first["si_value"], 3.0);
    assert_eq!(first["display_value"], 1.0);
    assert_eq!(first["unit"], "DynamicM");
    assert_eq!(second["si_value"], 2.0);
    assert_eq!(second["display_value"], 1.0);
    assert_eq!(second["unit"], "DynamicM");
}

#[test]
fn eval_coordinate_keys_use_axis_display_metadata_in_text_and_json() {
    let dir = tempfile::tempdir().unwrap();
    let source_path = dir.path().join("coordinate-key-display.gcl");
    std::fs::write(
        &source_path,
        "index TimeStep = range(1.0 h, 3.0 h, step: 1.0 h);\n\
         node samples: Time[TimeStep] = for t: TimeStep { coord(t) };\n\
         node peak: Key<TimeStep> = argmax(@samples);\n\
         node copies: Key<TimeStep>[Fin(2)] = for i: Fin(2) { @peak };\n",
    )
    .unwrap();

    let text_output = graphcal_bin()
        .args(["eval", source_path.to_str().unwrap()])
        .output()
        .expect("failed to run graphcal");
    assert!(
        text_output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&text_output.stderr)
    );
    let text = String::from_utf8(text_output.stdout).unwrap();
    let peak_line = text
        .lines()
        .find(|line| line.starts_with("peak "))
        .expect("missing peak output");
    assert!(peak_line.ends_with("= 3 h"), "peak output: {peak_line}");
    let copy_lines = text
        .lines()
        .filter(|line| line.starts_with("copies["))
        .collect::<Vec<_>>();
    assert_eq!(copy_lines.len(), 2, "indexed key output: {text}");
    assert!(
        copy_lines.iter().all(|line| line.ends_with("= 3 h")),
        "indexed key output: {text}"
    );

    let json_output = graphcal_bin()
        .args(["eval", source_path.to_str().unwrap(), "--format", "json"])
        .output()
        .expect("failed to run graphcal");
    assert!(
        json_output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&json_output.stderr)
    );
    let json: serde_json::Value = serde_json::from_slice(&json_output.stdout).unwrap();
    let peak = &json["node"]["peak"];
    assert_eq!(peak["si_value"], 10_800.0);
    assert_eq!(peak["display_value"], 3.0);
    assert_eq!(peak["unit"], "h");
    let first_copy = &json["node"]["copies"]["entries"]["#0"];
    assert_eq!(first_copy["si_value"], 10_800.0);
    assert_eq!(first_copy["display_value"], 3.0);
    assert_eq!(first_copy["unit"], "h");
}

#[test]
fn eval_nonexistent_file_fails() {
    let output = graphcal_bin()
        .args(["eval", "nonexistent.gcl"])
        .output()
        .expect("failed to run graphcal");

    assert!(!output.status.success());
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(
        stderr.contains("file not found"),
        "expected 'file not found' in stderr: {stderr}"
    );
}
#[test]
fn eval_indexed_text_output() {
    let output = graphcal_bin()
        .args(["eval", &fixture("valid/indexed.gcl")])
        .output()
        .expect("failed to run graphcal");

    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8(output.stdout).unwrap();
    let lines: Vec<&str> = stdout.lines().collect();

    // Indexed values flatten: delta_v[Departure], delta_v[Correction], delta_v[Insertion], etc.
    // Check key lines exist
    assert!(
        lines.iter().any(|l| l.contains("delta_v[Departure]")),
        "missing delta_v[Departure]: {lines:?}"
    );
    assert!(
        lines.iter().any(|l| l.contains("total_dv")),
        "missing total_dv: {lines:?}"
    );
    assert!(
        lines.iter().any(|l| l.contains("cumulative_dv[Insertion]")),
        "missing cumulative_dv[Insertion]: {lines:?}"
    );
}

#[test]
fn eval_heterogeneous_table_units_are_never_misrepresented_by_one_caption() {
    let dir = tempfile::tempdir().unwrap();
    let source = write_temp_file(
        dir.path(),
        "heterogeneous-table-units.gcl",
        "index R = { A, B };\n\
         index C = { X };\n\
         node grid: Length[R, C] = {\n\
             (R#A, C#X): 1000.0 m -> km,\n\
             (R#B, C#X): 2000.0 m -> m,\n\
         };\n",
    );

    let output = graphcal_bin()
        .args(["eval", source.to_str().unwrap()])
        .output()
        .expect("failed to run graphcal");

    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(stdout.trim_start().starts_with("grid:\n"), "{stdout}");
    assert!(!stdout.contains("grid (km):"), "{stdout}");
    assert!(stdout.contains("1 [km]"), "{stdout}");
    assert!(stdout.contains("2000 [m]"), "{stdout}");
}

#[test]
fn eval_lists_every_field_of_multi_axis_struct_values() {
    let dir = tempfile::tempdir().unwrap();
    let source = write_temp_file(
        dir.path(),
        "grid-struct.gcl",
        "pub type Pt { Pt(x: Length, y: Length) }\n\
         node grid: Pt[Fin(2), Fin(2)] = for i: Fin(2) { for j: Fin(2) { Pt(x: 3.0 m, y: 4.0 m) } };\n",
    );

    let output = graphcal_bin()
        .args(["eval", source.to_str().unwrap()])
        .output()
        .expect("failed to run graphcal");

    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(stdout.contains("grid[#1][#0].x = 3 m"), "{stdout}");
    assert!(stdout.contains("grid[#1][#0].y = 4 m"), "{stdout}");
    assert!(
        !stdout.contains("Pt"),
        "a cell must not stand for a whole struct: {stdout}"
    );
}

#[test]
fn eval_indexed_json_output() {
    let output = graphcal_bin()
        .args(["eval", &fixture("valid/indexed.gcl"), "--format", "json"])
        .output()
        .expect("failed to run graphcal");

    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8(output.stdout).unwrap();
    let json: serde_json::Value = serde_json::from_str(&stdout).expect("invalid JSON");

    // delta_v is an indexed param
    let dv = &json["param"]["delta_v"];
    assert_eq!(dv["index"].as_str(), Some("Maneuver"));
    assert!(dv["entries"]["Departure"]["si_value"].as_f64().is_some());

    // total_dv is a quantity node
    assert!(json["node"]["total_dv"]["si_value"].as_f64().is_some());

    // count preserves discrete cardinality as an integer, not a quantity object
    assert_eq!(json["node"]["n_maneuvers"].as_i64(), Some(3));
}

#[test]
fn eval_same_leaf_imported_indexes_keep_names_and_display_metadata() {
    let dir = tempfile::tempdir().unwrap();
    let root_dir = dir.path().join("src/collide");
    std::fs::create_dir_all(&root_dir).unwrap();
    std::fs::write(
        dir.path().join("graphcal.toml"),
        "[package]\nname = \"collide\"\n",
    )
    .unwrap();
    std::fs::write(
        root_dir.join("a.gcl"),
        "pub index Phase = { Burn, Coast };\n\
         pub index TimeStep = range(1.0 h, 3.0 h, step: 1.0 h);\n",
    )
    .unwrap();
    std::fs::write(
        root_dir.join("b.gcl"),
        "pub index Phase = { Burn, Coast };\n\
         pub index TimeStep = range(10.0 min, 30.0 min, step: 10.0 min);\n",
    )
    .unwrap();
    let root = root_dir.join("main.gcl");
    std::fs::write(
        &root,
        "import collide.a as a;\n\
         import collide.b as b;\n\
         node series_a: Dimensionless[a::Phase] = for p: a::Phase { 1.0 };\n\
         node series_b: Dimensionless[b::Phase] = for p: b::Phase { 2.0 };\n\
         node samples_a: Time[a::TimeStep] = for t: a::TimeStep { coord(t) };\n\
         node samples_b: Time[b::TimeStep] = for t: b::TimeStep { coord(t) };\n\
         node peak_a: Key<a::TimeStep> = argmax(@samples_a);\n\
         node peak_b: Key<b::TimeStep> = argmax(@samples_b);\n",
    )
    .unwrap();

    let output = graphcal_bin()
        .args(["eval", root.to_str().unwrap()])
        .output()
        .expect("failed to run graphcal");
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(stdout.contains("series_a[Burn]"), "stdout: {stdout}");
    assert!(stdout.contains("series_b[Coast]"), "stdout: {stdout}");
    assert!(stdout.contains("samples_a[1 h]"), "stdout: {stdout}");
    assert!(stdout.contains("samples_b[10 min]"), "stdout: {stdout}");
    assert!(
        stdout
            .lines()
            .any(|line| line.starts_with("peak_a ") && line.ends_with("= 3 h")),
        "stdout: {stdout}"
    );
    assert!(
        stdout
            .lines()
            .any(|line| line.starts_with("peak_b ") && line.ends_with("= 30 min")),
        "stdout: {stdout}"
    );

    let output = graphcal_bin()
        .args(["eval", root.to_str().unwrap(), "--format", "json"])
        .output()
        .expect("failed to run graphcal");
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8(output.stdout).unwrap();
    let json: serde_json::Value = serde_json::from_str(&stdout).expect("invalid JSON");
    assert_eq!(json["node"]["series_a"]["index"].as_str(), Some("Phase"));
    assert_eq!(json["node"]["series_b"]["index"].as_str(), Some("Phase"));
    assert!(json["node"]["samples_a"]["entries"].get("1 h").is_some());
    assert!(json["node"]["samples_b"]["entries"].get("10 min").is_some());
    assert_eq!(json["node"]["peak_a"]["display_value"], 3.0);
    assert_eq!(json["node"]["peak_a"]["unit"], "h");
    assert_eq!(json["node"]["peak_b"]["display_value"], 30.0);
    assert_eq!(json["node"]["peak_b"]["unit"], "min");
}

#[test]
fn same_leaf_imported_dimensions_resolve_qualified_in_declarations() {
    // Dimension references in `dim` definitions, `unit` dimensions, and
    // required coordinate indexes resolve exactly like node annotations:
    // qualifier-aware, alias-aware, and limited to source-visible names.
    let dir = tempfile::tempdir().unwrap();
    let root_dir = dir.path().join("src/collide");
    std::fs::create_dir_all(&root_dir).unwrap();
    std::fs::write(
        dir.path().join("graphcal.toml"),
        "[package]\nname = \"collide\"\n",
    )
    .unwrap();
    std::fs::write(root_dir.join("a.gcl"), "pub dim Rate = Length / Time;\n").unwrap();
    std::fs::write(root_dir.join("b.gcl"), "pub dim Rate = Mass / Time;\n").unwrap();
    std::fs::write(
        root_dir.join("lib.gcl"),
        "import collide.a as a;\n\
         import collide.b as b;\n\
         pub(bind) index Step: a::Rate;\n\
         pub node ones: Dimensionless[Step] = for s: Step { 1.0 };\n",
    )
    .unwrap();

    let run = |name: &str, source: &str| {
        let path = root_dir.join(format!("{name}.gcl"));
        std::fs::write(&path, source).unwrap();
        let output = graphcal_bin()
            .args(["eval", path.to_str().unwrap()])
            .output()
            .expect("failed to run graphcal");
        (
            output.status.success(),
            String::from_utf8_lossy(&output.stdout).into_owned(),
            String::from_utf8_lossy(&output.stderr).into_owned(),
        )
    };
    let modules = "import collide.a as a;\nimport collide.b as b;\n";

    // `a::Rate` is Length / Time; `b::Rate` is Mass / Time. A local `Rate`
    // must not hijack either qualified reference.
    let (ok, stdout, stderr) = run(
        "qualified_ok",
        &format!(
            "{modules}dim Rate = Energy;\n\
             dim Da = a::Rate * Time;\n\
             dim Db = b::Rate * Time;\n\
             unit spd: a::Rate = 1.0 m/s;\n\
             node xa: Da = 2.0 m;\n\
             node xb: Db = 3.0 kg;\n\
             node v: a::Rate = 4.0 spd;\n\
             node e: Rate = 5.0 J;\n"
        ),
    );
    assert!(ok, "stderr: {stderr}");
    let has_line = |stdout: &str, name: &str, value: &str| {
        stdout.lines().any(|line| {
            line.split_once('=')
                .is_some_and(|(lhs, rhs)| lhs.trim() == name && rhs.trim() == value)
        })
    };
    assert!(has_line(&stdout, "xa", "2 m"), "stdout: {stdout}");
    assert!(has_line(&stdout, "xb", "3 kg"), "stdout: {stdout}");
    assert!(has_line(&stdout, "v", "4 spd"), "stdout: {stdout}");

    let (ok, _, stderr) = run(
        "qualified_mismatch",
        &format!("{modules}dim D = a::Rate * Time;\nnode x: D = 2.0 kg;\n"),
    );
    assert!(!ok && stderr.contains("D002"), "stderr: {stderr}");

    let (ok, _, stderr) = run(
        "unbound_qualifier",
        &format!("{modules}dim D = zzz::Length * Time;\n"),
    );
    // The qualifier names no module alias: the resolver's error, as in a
    // node annotation, not an unknown dimension (RES-14).
    assert!(
        !ok && stderr.contains("graphcal::M006") && stderr.contains("unknown module `zzz`"),
        "stderr: {stderr}"
    );

    // Module imports make only `a::Rate` visible, never the bare leaf.
    for (name, source) in [
        ("bare_dim", format!("{modules}dim D = Rate * Time;\n")),
        ("bare_unit", format!("{modules}unit spd: Rate = 1.0 m/s;\n")),
    ] {
        let (ok, _, stderr) = run(name, &source);
        assert!(!ok && stderr.contains("D004"), "{name} stderr: {stderr}");
    }

    // A selective `as` import binds only its local name.
    let (ok, stdout, stderr) = run(
        "selective_alias",
        "import collide.a::{dim Rate as R};\n\
         dim D = R * Time;\n\
         unit spd: R = 1.0 m/s;\n\
         node x: D = 2.0 m;\n\
         node v: R = 3.0 spd;\n",
    );
    assert!(ok, "stderr: {stderr}");
    assert!(has_line(&stdout, "x", "2 m"), "stdout: {stdout}");
    let (ok, _, stderr) = run(
        "selective_alias_leak",
        "import collide.a::{dim Rate as R};\ndim D = Rate * Time;\n",
    );
    assert!(!ok && stderr.contains("D004"), "stderr: {stderr}");

    // The library's `pub(bind)` index dimension is `a::Rate`, so a velocity
    // coordinate index satisfies it.
    let (ok, stdout, stderr) = run(
        "bound_index",
        "index Speeds = range(1.0 m/s, 2.0 m/s, step: 1.0 m/s);\n\
         include collide.lib(index Step: Speeds)::{ ones };\n",
    );
    assert!(ok, "stderr: {stderr}");
    assert!(has_line(&stdout, "ones[2 m/s]", "1"), "stdout: {stdout}");
}

#[test]
fn renamed_selective_imports_bind_only_the_local_name_in_declarations() {
    // `unit spd as s` and `dim IRate as R` (also from an inline DAG) bind only
    // the importer-local name, in `dim` / `unit` declarations as well as in
    // node annotations.
    let dir = tempfile::tempdir().unwrap();
    let root_dir = dir.path().join("src/rename");
    std::fs::create_dir_all(&root_dir).unwrap();
    std::fs::write(
        dir.path().join("graphcal.toml"),
        "[package]\nname = \"rename\"\n",
    )
    .unwrap();
    std::fs::write(
        root_dir.join("a.gcl"),
        "pub const unit spd: Length / Time = 2.0 m/s;\n\
         pub dag inner {\n\
             pub dim IRate = Mass / Time;\n\
             pub const unit ispd: Length / Time = 3.0 m/s;\n\
             pub node one: Dimensionless = 1.0;\n\
         }\n",
    )
    .unwrap();

    let run = |name: &str, source: &str| {
        let path = root_dir.join(format!("{name}.gcl"));
        std::fs::write(&path, source).unwrap();
        let output = graphcal_bin()
            .args(["eval", path.to_str().unwrap()])
            .output()
            .expect("failed to run graphcal");
        (
            output.status.success(),
            String::from_utf8_lossy(&output.stdout).into_owned(),
            String::from_utf8_lossy(&output.stderr).into_owned(),
        )
    };
    let has_line = |stdout: &str, name: &str, value: &str| {
        stdout.lines().any(|line| {
            line.split_once('=')
                .is_some_and(|(lhs, rhs)| lhs.trim() == name && rhs.trim() == value)
        })
    };

    for (name, source) in [
        (
            "unit_local",
            "import rename.a::{unit spd as sp};\n\
             const unit dbl: Length / Time = 2.0 sp;\n\
             node v: Length / Time = 1.0 dbl;\n",
        ),
        (
            "inline_unit_local",
            "import rename.a.inner::{unit ispd as q};\n\
             const unit dbl: Length / Time = 2.0 q;\n\
             node v: Length / Time = 1.0 dbl;\n",
        ),
    ] {
        let (ok, stdout, stderr) = run(name, source);
        assert!(ok, "{name} stderr: {stderr}");
        assert!(has_line(&stdout, "v", "1 dbl"), "{name} stdout: {stdout}");
    }

    let (ok, stdout, stderr) = run(
        "inline_dim_local",
        "import rename.a.inner::{dim IRate as R};\n\
         dim D = R * Time;\n\
         node x: D = 2.0 kg;\n",
    );
    assert!(ok, "stderr: {stderr}");
    assert!(has_line(&stdout, "x", "2 kg"), "stdout: {stdout}");

    for (name, source, code) in [
        (
            "unit_source_leak",
            "import rename.a::{unit spd as sp};\n\
             const unit dbl: Length / Time = 2.0 spd;\n",
            "D003",
        ),
        (
            "inline_unit_source_leak",
            "import rename.a.inner::{unit ispd as q};\n\
             const unit dbl: Length / Time = 2.0 ispd;\n",
            "D003",
        ),
        (
            "inline_dim_source_leak",
            "import rename.a.inner::{dim IRate as R};\n\
             dim D = IRate * Time;\n",
            "D004",
        ),
        (
            "inline_dim_source_leak_in_unit",
            "import rename.a.inner::{dim IRate as R};\n\
             unit u: IRate = 2.0 kg/s;\n",
            "D004",
        ),
    ] {
        let (ok, _, stderr) = run(name, source);
        assert!(!ok && stderr.contains(code), "{name} stderr: {stderr}");
    }
}

#[test]
fn renamed_include_projections_bind_only_the_local_name_in_declarations() {
    // `include ...()::{dim X as Y}` / `{unit X as Y}` (from a file module or
    // a same-file DAG) bind only `Y`; `X` stays unknown to the importer's
    // `dim` / `unit` declarations, like any undeclared name.
    let dir = tempfile::tempdir().unwrap();
    let root_dir = dir.path().join("src/proj");
    std::fs::create_dir_all(&root_dir).unwrap();
    std::fs::write(
        dir.path().join("graphcal.toml"),
        "[package]\nname = \"proj\"\n",
    )
    .unwrap();
    let declarations = "pub dim IRate = Mass / Time;\n\
                        pub const unit ispd: Length / Time = 3.0 m/s;\n\
                        pub node one: Dimensionless = 1.0;\n";
    std::fs::write(root_dir.join("lib.gcl"), declarations).unwrap();
    let inline_lib = format!("dag lib {{\n{declarations}}}\n");

    let run = |name: &str, source: &str| {
        let path = root_dir.join(format!("{name}.gcl"));
        std::fs::write(&path, source).unwrap();
        let output = graphcal_bin()
            .args(["eval", path.to_str().unwrap()])
            .output()
            .expect("failed to run graphcal");
        (
            output.status.success(),
            String::from_utf8_lossy(&output.stdout).into_owned(),
            String::from_utf8_lossy(&output.stderr).into_owned(),
        )
    };
    let has_line = |stdout: &str, name: &str, value: &str| {
        stdout.lines().any(|line| {
            line.split_once('=')
                .is_some_and(|(lhs, rhs)| lhs.trim() == name && rhs.trim() == value)
        })
    };

    for (target, prelude) in [("proj.lib", ""), ("lib", inline_lib.as_str())] {
        let program = |body: &str| format!("{prelude}{}", body.replace("TARGET", target));
        let tag = if prelude.is_empty() { "file" } else { "inline" };

        let (ok, stdout, stderr) = run(
            &format!("{tag}_dim_local"),
            &program(
                "include TARGET()::{dim IRate as R};\n\
                 dim D = R * Time;\n\
                 node x: D = 2.0 kg;\n",
            ),
        );
        assert!(ok, "{tag} stderr: {stderr}");
        assert!(has_line(&stdout, "x", "2 kg"), "{tag} stdout: {stdout}");

        let (ok, stdout, stderr) = run(
            &format!("{tag}_unit_local"),
            &program(
                "include TARGET()::{unit ispd as q};\n\
                 const unit dbl: Length / Time = 2.0 q;\n\
                 node v: Length / Time = 1.0 dbl;\n",
            ),
        );
        assert!(ok, "{tag} stderr: {stderr}");
        assert!(has_line(&stdout, "v", "1 dbl"), "{tag} stdout: {stdout}");

        for (name, body, code) in [
            (
                "dim_source_leak",
                "include TARGET()::{dim IRate as R};\n\
                 dim D = IRate * Time;\n",
                "D004",
            ),
            (
                "dim_source_leak_in_unit",
                "include TARGET()::{dim IRate as R};\n\
                 unit u: IRate = 2.0 kg/s;\n",
                "D004",
            ),
            (
                "dim_source_leak_in_const_unit",
                "include TARGET()::{dim IRate as R};\n\
                 const unit u: IRate = 2.0 kg/s;\n",
                "D004",
            ),
            (
                "unit_source_leak",
                "include TARGET()::{unit ispd as q};\n\
                 const unit dbl: Length / Time = 2.0 ispd;\n",
                "D003",
            ),
            (
                "unit_source_leak_in_runtime_unit",
                "include TARGET()::{unit ispd as q};\n\
                 unit dbl: Length / Time = 2.0 ispd;\n",
                "D003",
            ),
        ] {
            let (ok, _, stderr) = run(&format!("{tag}_{name}"), &program(body));
            assert!(
                !ok && stderr.contains(code),
                "{tag}_{name} stderr: {stderr}"
            );
        }
    }
}

#[test]
fn eval_output_view_selects_surface_or_all_include_values() {
    // #394/#480/#909: normal output follows the consumer surface while the
    // explicit debug view retains private instance state.
    let dir = tempfile::tempdir().unwrap();
    let root = write_temp_file(
        dir.path(),
        "main.gcl",
        r"
dag calc {
    param x: Dimensionless;
    node internal: Dimensionless = @x + 1.0;
    pub node out: Dimensionless = @internal * 2.0;
}

param x: Dimensionless = 1.0;
include calc(x: @x)::{ out };
",
    );

    let surface = graphcal_bin()
        .args(["eval", root.to_str().unwrap()])
        .output()
        .expect("failed to run graphcal");
    assert!(
        surface.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&surface.stderr)
    );
    let surface_stdout = String::from_utf8(surface.stdout).unwrap();
    assert!(surface_stdout.contains("x   = 1"), "{surface_stdout}");
    assert!(surface_stdout.contains("out = 4"), "{surface_stdout}");
    assert!(!surface_stdout.contains("calc::"), "{surface_stdout}");

    let all = graphcal_bin()
        .args(["eval", root.to_str().unwrap(), "--output-view", "all"])
        .output()
        .expect("failed to run graphcal");
    assert!(
        all.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&all.stderr)
    );
    let all_stdout = String::from_utf8(all.stdout).unwrap();
    for expected in ["calc::x", "calc::internal", "calc::out", "out"] {
        assert!(
            all_stdout.contains(expected),
            "missing `{expected}`:\n{all_stdout}"
        );
    }
}

#[test]
fn eval_json_only_classifies_entry_inputs_as_params() {
    let dir = tempfile::tempdir().unwrap();
    for (include, name, scale) in [
        ("include double(x: @len * 3.0) as d;", "d::x", Some(3.0)),
        ("include double() as d;", "d::x", None),
        ("include double()::{ x, y };", "x", None),
    ] {
        let root = write_temp_file(
            dir.path(),
            "main.gcl",
            &format!(
                "dag double {{\n\
                 param x: Length = 2.0 m;\n\
                 pub node y: Length = @x * 2.0;\n\
                 }}\n\
                 param len: Length = 1.0 m;\n{include}\n"
            ),
        );
        for view in ["surface", "all"] {
            for binding in [None, Some("len=5.0 m")] {
                let mut command = graphcal_bin();
                command
                    .arg("eval")
                    .arg(&root)
                    .args(["--format", "json", "--output-view", view]);
                if let Some(binding) = binding {
                    command.args(["--param", binding]);
                }
                let output = command.output().unwrap();
                assert!(
                    output.status.success(),
                    "stderr: {}",
                    String::from_utf8_lossy(&output.stderr)
                );
                let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
                let len = if binding.is_some() { 5.0 } else { 1.0 };
                assert_eq!(json["param"].as_object().unwrap().len(), 1, "{json}");
                assert_eq!(json["param"]["len"]["si_value"], len);
                let x = scale.map_or(2.0, |scale| len * scale);
                assert_eq!(json["node"][name]["si_value"], x, "{json}");
                assert_eq!(json["node"][name]["unit"], "m");
                if view == "all" && name == "x" {
                    assert_eq!(json["node"]["double::x"]["si_value"], x, "{json}");
                }
            }
        }
    }
}

#[test]
fn eval_output_view_is_consistent_for_empty_file_include_and_json() {
    let dir = tempfile::tempdir().unwrap();
    let package = dir.path().join("src/pkg");
    std::fs::create_dir_all(&package).unwrap();
    std::fs::write(
        dir.path().join("graphcal.toml"),
        "[package]\nname = \"pkg\"\n",
    )
    .unwrap();
    std::fs::write(
        package.join("lib.gcl"),
        "node internal: Dimensionless = 2.0;\n\
         pub node out: Dimensionless = @internal * 2.0;\n",
    )
    .unwrap();
    let root = write_temp_file(
        dir.path(),
        "src/pkg/main.gcl",
        "include pkg.lib()::{ out };\n",
    );

    let run_json = |extra: &[&str]| {
        let mut command = graphcal_bin();
        command.args(["eval", root.to_str().unwrap(), "--format", "json"]);
        command.args(extra);
        let output = command.output().expect("failed to run graphcal");
        assert!(
            output.status.success(),
            "stderr: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        serde_json::from_slice::<serde_json::Value>(&output.stdout).expect("invalid JSON")
    };

    let surface = run_json(&[]);
    assert_eq!(surface["node"]["out"]["si_value"].as_f64(), Some(4.0));
    assert!(surface["node"].get("lib::internal").is_none());
    assert!(surface["param"].get("out").is_none());

    let all = run_json(&["--output-view", "all"]);
    assert_eq!(all["node"]["lib::internal"]["si_value"].as_f64(), Some(2.0));
    assert_eq!(all["node"]["lib::out"]["si_value"].as_f64(), Some(4.0));
    assert_eq!(all["node"]["out"]["si_value"].as_f64(), Some(4.0));
}

#[test]
fn eval_non_selective_include_preserves_one_authored_presentation() {
    let dir = tempfile::tempdir().unwrap();
    let package = dir.path().join("src/presentation");
    std::fs::create_dir_all(&package).unwrap();
    std::fs::write(
        dir.path().join("graphcal.toml"),
        "[package]\nname = \"presentation\"\n",
    )
    .unwrap();
    std::fs::write(
        package.join("library.gcl"),
        "pub node displayed_mass: Mass = 1000.0 g;\n",
    )
    .unwrap();
    let root = write_temp_file(
        dir.path(),
        "src/presentation/main.gcl",
        "include presentation.library();\n",
    );

    for extra in [None, Some("all")] {
        let mut command = graphcal_bin();
        command.args(["eval", root.to_str().unwrap()]);
        if let Some(view) = extra {
            command.args(["--output-view", view]);
        }
        let output = command.output().expect("failed to run graphcal");
        assert!(
            output.status.success(),
            "stderr: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        let stdout = String::from_utf8(output.stdout).unwrap();
        let outputs = stdout
            .lines()
            .filter(|line| line.starts_with("library::displayed_mass "))
            .collect::<Vec<_>>();
        assert_eq!(outputs.len(), 1, "stdout:\n{stdout}");
        assert!(outputs[0].ends_with("= 1000 g"), "stdout:\n{stdout}");
    }
}

#[test]
fn eval_surface_still_reports_hidden_internal_failures() {
    let dir = tempfile::tempdir().unwrap();
    let root = write_temp_file(
        dir.path(),
        "main.gcl",
        r"
dag calc {
    param x: Dimensionless;
    node broken: Dimensionless = 1.0 / 0.0;
    pub node out: Dimensionless = @x;
}

param x: Dimensionless = 1.0;
include calc(x: @x)::{ out };
",
    );

    let output = graphcal_bin()
        .args(["eval", root.to_str().unwrap()])
        .output()
        .expect("failed to run graphcal");
    assert!(!output.status.success());
    let stdout = String::from_utf8(output.stdout).unwrap();
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(
        stdout
            .lines()
            .any(|line| line.starts_with("x ") && line.ends_with("= 1")),
        "stdout: {stdout}"
    );
    assert!(
        stdout
            .lines()
            .any(|line| line.starts_with("out ") && line.ends_with("= 1")),
        "stdout: {stdout}"
    );
    assert!(stderr.contains("calc::broken"), "stderr: {stderr}");
    assert!(stderr.contains("division by zero"), "stderr: {stderr}");
}

#[test]
fn eval_multiple_includes_qualified_output() {
    // #813: multiple instantiations of the same dag must stay distinct in
    // both text and JSON output, keyed by their include alias path.
    let dir = tempfile::tempdir().unwrap();
    let root = write_temp_file(
        dir.path(),
        "main.gcl",
        r"
dag checked {
    param v: Dimensionless;
    node internal: Dimensionless = @v;
    pub node out: Dimensionless = @internal * 2.0;
    assert v_positive = @v > 0.0;
}

include checked(v: 1.0) as good;
include checked(v: -1.0) as bad;
node sum2: Dimensionless = @good::out + @bad::out;
",
    );

    let output = graphcal_bin()
        .args(["eval", root.to_str().unwrap()])
        .output()
        .expect("failed to run graphcal");
    assert_eq!(
        output.status.code(),
        Some(1),
        "one failed assertion must produce exit code 1"
    );
    let stdout = String::from_utf8(output.stdout).unwrap();
    let stderr = String::from_utf8(output.stderr).unwrap();
    for needle in ["good::v ", "good::out", "bad::v ", "bad::out"] {
        assert!(
            stdout.contains(needle),
            "missing value `{needle}` from stdout:\n{stdout}"
        );
    }
    assert!(
        stdout.contains("good::v_positive  PASS"),
        "good instance should pass on stdout:\n{stdout}"
    );
    assert!(
        stderr.contains("bad::v_positive   FAIL"),
        "bad instance should fail on stderr:\n{stderr}"
    );
    for hidden in ["good::internal", "bad::internal"] {
        assert!(!stdout.contains(hidden), "stdout:\n{stdout}");
        assert!(!stderr.contains(hidden), "stderr:\n{stderr}");
    }

    let output = graphcal_bin()
        .args(["eval", root.to_str().unwrap(), "--format", "json"])
        .output()
        .expect("failed to run graphcal");
    assert_eq!(
        output.status.code(),
        Some(1),
        "JSON output must preserve the failed-assertion exit code"
    );
    let stdout = String::from_utf8(output.stdout).unwrap();
    let json: serde_json::Value = serde_json::from_str(&stdout).expect("invalid JSON");

    // JSON keeps one entry per instance — nothing is silently dropped.
    assert_eq!(json["param"], serde_json::json!({}));
    assert_eq!(json["node"]["good::v"]["si_value"].as_f64(), Some(1.0));
    assert_eq!(json["node"]["bad::v"]["si_value"].as_f64(), Some(-1.0));
    assert_eq!(json["node"]["good::out"]["si_value"].as_f64(), Some(2.0));
    assert_eq!(json["node"]["bad::out"]["si_value"].as_f64(), Some(-2.0));
    assert_eq!(json["node"]["sum2"]["si_value"].as_f64(), Some(0.0));
    assert_eq!(
        json["assert"]["good::v_positive"]["status"].as_str(),
        Some("pass")
    );
    assert_eq!(
        json["assert"]["bad::v_positive"]["status"].as_str(),
        Some("fail")
    );
}

#[test]
fn eval_multiple_includes_expected_fail_attribution() {
    // #813: with #[expected_fail] on the dag's assert, the per-instance
    // results stay attributable — one PASS (failure occurred as expected)
    // and one "unexpected pass" FAIL.
    let dir = tempfile::tempdir().unwrap();
    let root = write_temp_file(
        dir.path(),
        "main.gcl",
        r"
dag checked {
    param v: Dimensionless;
    pub node out: Dimensionless = @v * 2.0;
    #[expected_fail]
    assert is_neg = @v < 0.0;
}

include checked(v: 1.0) as pos;
include checked(v: -1.0) as neg;
node use_both: Dimensionless = @pos::out + @neg::out;
",
    );

    let output = graphcal_bin()
        .args(["eval", root.to_str().unwrap()])
        .output()
        .expect("failed to run graphcal");
    assert_eq!(
        output.status.code(),
        Some(1),
        "an unexpected pass must produce exit code 1"
    );
    let stdout = String::from_utf8(output.stdout).unwrap();
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(
        stdout.contains("pos::is_neg  PASS"),
        "pos instance fails as expected on stdout → PASS:\n{stdout}"
    );
    assert!(
        stderr.contains("neg::is_neg  FAIL  (assertion passed but was marked #[expected_fail])"),
        "neg instance passes unexpectedly on stderr → FAIL:\n{stderr}"
    );
}

#[test]
fn check_rejects_duplicate_expected_fail_variant() {
    // Duplicate expected_fail keys are ambiguous and must be rejected at check time.
    let dir = tempfile::tempdir().unwrap();
    let root = write_temp_file(
        dir.path(),
        "main.gcl",
        r"
pub index Mode = { A, B };
param lhs: Dimensionless[Mode] = { Mode#A: 1.0, Mode#B: 1.0 };
param rhs: Dimensionless[Mode] = { Mode#A: 2.0, Mode#B: 0.0 };
#[expected_fail(Mode#A, Mode#A)]
assert order = for m: Mode { @lhs[m] > @rhs[m] };
",
    );

    let output = graphcal_bin()
        .args(["check", root.to_str().unwrap()])
        .output()
        .expect("failed to run graphcal");
    assert_diagnostic_failure(
        &output,
        &["graphcal::A012", "duplicate key in `#[expected_fail(...)]`"],
    );
}

#[test]
fn check_rejects_foreign_expected_fail_variant() {
    // Expected-fail keys must use the assertion's semantic index, not a foreign
    // index with the same variant leaves.
    let dir = tempfile::tempdir().unwrap();
    let root = write_temp_file(
        dir.path(),
        "main.gcl",
        r"
pub index Mode = { A, B };
pub index Other = { A, B };
param lhs: Dimensionless[Mode] = { Mode#A: 1.0, Mode#B: 1.0 };
param rhs: Dimensionless[Mode] = { Mode#A: 2.0, Mode#B: 0.0 };
#[expected_fail(Other#A)]
assert order = for m: Mode { @lhs[m] > @rhs[m] };
",
    );

    let output = graphcal_bin()
        .args(["check", root.to_str().unwrap()])
        .output()
        .expect("failed to run graphcal");
    assert_diagnostic_failure(
        &output,
        &[
            "graphcal::A014",
            "key does not belong to the assertion index",
        ],
    );
}

#[test]
fn check_rejects_duplicate_expected_fail_tuple() {
    // Duplicate multi-index expected_fail tuple keys must be rejected at check time.
    let dir = tempfile::tempdir().unwrap();
    let root = write_temp_file(
        dir.path(),
        "main.gcl",
        r"
pub index Mode = { A, B };
pub index Phase = { Hot, Cold };
param lhs: Dimensionless[Mode, Phase] = for m: Mode, p: Phase { 1.0 };
param rhs: Dimensionless[Mode, Phase] = for m: Mode, p: Phase {
    match p {
        Phase#Hot => 2.0,
        Phase#Cold => 0.0,
    }
};
#[expected_fail((Mode#A, Phase#Hot), (Mode#A, Phase#Hot))]
assert order = for m: Mode, p: Phase { @lhs[m, p] > @rhs[m, p] };
",
    );

    let output = graphcal_bin()
        .args(["check", root.to_str().unwrap()])
        .output()
        .expect("failed to run graphcal");
    assert_diagnostic_failure(
        &output,
        &["graphcal::A012", "duplicate key in `#[expected_fail(...)]`"],
    );
}

#[test]
fn check_rejects_partial_expected_fail_tuple() {
    // Multi-index assertions require full tuple keys.
    let dir = tempfile::tempdir().unwrap();
    let root = write_temp_file(
        dir.path(),
        "main.gcl",
        r"
pub index Mode = { A, B };
pub index Phase = { Hot, Cold };
param lhs: Dimensionless[Mode, Phase] = for m: Mode, p: Phase { 1.0 };
param rhs: Dimensionless[Mode, Phase] = for m: Mode, p: Phase { 2.0 };
#[expected_fail(Mode#A)]
assert order = for m: Mode, p: Phase { @lhs[m, p] > @rhs[m, p] };
",
    );

    let output = graphcal_bin()
        .args(["check", root.to_str().unwrap()])
        .output()
        .expect("failed to run graphcal");
    assert_diagnostic_failure(
        &output,
        &[
            "graphcal::A013",
            "key has the wrong index shape",
            "expected 2 index axis/axes, found 1",
        ],
    );
}

#[test]
fn check_rejects_wrong_axis_expected_fail_tuple() {
    // Multi-index tuple keys must match the assertion's axis order exactly.
    let dir = tempfile::tempdir().unwrap();
    let root = write_temp_file(
        dir.path(),
        "main.gcl",
        r"
pub index Mode = { A, B };
pub index Phase = { Hot, Cold };
param lhs: Dimensionless[Mode, Phase] = for m: Mode, p: Phase { 1.0 };
param rhs: Dimensionless[Mode, Phase] = for m: Mode, p: Phase { 2.0 };
#[expected_fail((Phase#Hot, Mode#A))]
assert order = for m: Mode, p: Phase { @lhs[m, p] > @rhs[m, p] };
",
    );

    let output = graphcal_bin()
        .args(["check", root.to_str().unwrap()])
        .output()
        .expect("failed to run graphcal");
    assert_diagnostic_failure(
        &output,
        &[
            "graphcal::A014",
            "key does not belong to the assertion index",
        ],
    );
}

#[test]
fn check_rejects_variant_arg_on_unindexed_expected_fail() {
    // Unindexed assertions cannot accept per-variant expected_fail metadata.
    let dir = tempfile::tempdir().unwrap();
    let root = write_temp_file(
        dir.path(),
        "main.gcl",
        r"
pub index Mode = { A, B };
param lhs: Dimensionless = 1.0;
param rhs: Dimensionless = 2.0;
#[expected_fail(Mode#A)]
assert order = @lhs > @rhs;
",
    );

    let output = graphcal_bin()
        .args(["check", root.to_str().unwrap()])
        .output()
        .expect("failed to run graphcal");
    assert_diagnostic_failure(
        &output,
        &[
            "graphcal::A010",
            "`#[expected_fail(...)]` on non-indexed assertion",
        ],
    );
}

#[test]
fn check_rejects_foreign_expected_fail_when_all_pass() {
    // Foreign expected_fail keys are invalid even if the assertion currently passes.
    let dir = tempfile::tempdir().unwrap();
    let root = write_temp_file(
        dir.path(),
        "main.gcl",
        r"
pub index Mode = { A, B };
pub index Other = { A, B };
param lhs: Dimensionless[Mode] = { Mode#A: 3.0, Mode#B: 3.0 };
param rhs: Dimensionless[Mode] = { Mode#A: 2.0, Mode#B: 2.0 };
#[expected_fail(Other#A)]
assert order = for m: Mode { @lhs[m] > @rhs[m] };
",
    );

    let output = graphcal_bin()
        .args(["check", root.to_str().unwrap()])
        .output()
        .expect("failed to run graphcal");
    assert_diagnostic_failure(
        &output,
        &[
            "graphcal::A014",
            "key does not belong to the assertion index",
        ],
    );
}

#[test]
fn check_reports_private_import_at_the_import_item_of_a_non_root_file() {
    // The importing file is not the checked root, and the label must point at
    // its import item rather than the root file or a whole file.
    let dir = tempfile::tempdir().unwrap();
    let pkg = dir.path().join("src/pkg");
    std::fs::create_dir_all(&pkg).unwrap();
    std::fs::write(
        dir.path().join("graphcal.toml"),
        "[package]\nname = \"pkg\"\n",
    )
    .unwrap();
    std::fs::write(pkg.join("lib.gcl"), "const node g0: Dimensionless = 1.0;\n").unwrap();
    std::fs::write(
        pkg.join("mid.gcl"),
        "import pkg.lib::{ g0 };\npub node x: Dimensionless = 1.0;\n",
    )
    .unwrap();
    let root = write_temp_file(
        dir.path(),
        "src/pkg/main.gcl",
        "include pkg.mid()::{ x };\nnode y: Dimensionless = @x;\n",
    );

    let output = graphcal_bin()
        .args([
            "check",
            "--root",
            dir.path().to_str().unwrap(),
            root.to_str().unwrap(),
        ])
        .output()
        .expect("failed to run graphcal");
    assert_diagnostic_failure(
        &output,
        &[
            "graphcal::V001",
            "cannot import private item `g0`",
            "mid.gcl:1:19]",
        ],
    );
}

#[test]
fn check_rejects_private_include_output() {
    // Include brace selection must not expose a private node from a public DAG
    // in another module.
    let dir = tempfile::tempdir().unwrap();
    let pkg = dir.path().join("src/pkg");
    std::fs::create_dir_all(&pkg).unwrap();
    std::fs::write(
        dir.path().join("graphcal.toml"),
        "[package]\nname = \"pkg\"\n",
    )
    .unwrap();
    std::fs::write(
        pkg.join("lib.gcl"),
        "pub dag helper {\n  param x: Dimensionless;\n  node hidden: Dimensionless = @x + 1.0;\n}\n",
    )
    .unwrap();
    let root = write_temp_file(
        dir.path(),
        "src/pkg/main.gcl",
        "include pkg.lib.helper(x: 1.0)::{ hidden };\nnode y: Dimensionless = @hidden;\n",
    );

    let output = graphcal_bin()
        .args([
            "check",
            "--root",
            dir.path().to_str().unwrap(),
            root.to_str().unwrap(),
        ])
        .output()
        .expect("failed to run graphcal");
    assert_diagnostic_failure(
        &output,
        &["graphcal::V001", "cannot import private item `hidden`"],
    );
}

#[test]
fn check_rejects_private_include_output_renamed() {
    // Include brace renaming must not expose a private node from a public DAG
    // in another module.
    let dir = tempfile::tempdir().unwrap();
    let pkg = dir.path().join("src/pkg");
    std::fs::create_dir_all(&pkg).unwrap();
    std::fs::write(
        dir.path().join("graphcal.toml"),
        "[package]\nname = \"pkg\"\n",
    )
    .unwrap();
    std::fs::write(
        pkg.join("lib.gcl"),
        "pub dag helper {\n  param x: Dimensionless;\n  node hidden: Dimensionless = @x + 1.0;\n}\n",
    )
    .unwrap();
    let root = write_temp_file(
        dir.path(),
        "src/pkg/main.gcl",
        "include pkg.lib.helper(x: 1.0)::{ hidden as leaked };\nnode y: Dimensionless = @leaked;\n",
    );

    let output = graphcal_bin()
        .args([
            "check",
            "--root",
            dir.path().to_str().unwrap(),
            root.to_str().unwrap(),
        ])
        .output()
        .expect("failed to run graphcal");
    assert_diagnostic_failure(
        &output,
        &["graphcal::V001", "cannot import private item `hidden`"],
    );
}

#[test]
fn check_rejects_private_include_output_via_alias() {
    // Include module aliases must not expose a private node from a public DAG
    // in another module.
    let dir = tempfile::tempdir().unwrap();
    let pkg = dir.path().join("src/pkg");
    std::fs::create_dir_all(&pkg).unwrap();
    std::fs::write(
        dir.path().join("graphcal.toml"),
        "[package]\nname = \"pkg\"\n",
    )
    .unwrap();
    std::fs::write(
        pkg.join("lib.gcl"),
        "pub dag helper {\n  param x: Dimensionless;\n  node hidden: Dimensionless = @x + 1.0;\n}\n",
    )
    .unwrap();
    let root = write_temp_file(
        dir.path(),
        "src/pkg/main.gcl",
        "include pkg.lib.helper(x: 1.0) as h;\nnode y: Dimensionless = @h::hidden;\n",
    );

    let output = graphcal_bin()
        .args([
            "check",
            "--root",
            dir.path().to_str().unwrap(),
            root.to_str().unwrap(),
        ])
        .output()
        .expect("failed to run graphcal");
    assert_diagnostic_failure(
        &output,
        &["graphcal::V001", "cannot import private item `hidden`"],
    );
}

#[test]
fn check_rejects_private_dag_include() {
    // A private DAG must not be instantiated from another module by full path.
    let dir = tempfile::tempdir().unwrap();
    let pkg = dir.path().join("src/pkg");
    std::fs::create_dir_all(&pkg).unwrap();
    std::fs::write(
        dir.path().join("graphcal.toml"),
        "[package]\nname = \"pkg\"\n",
    )
    .unwrap();
    std::fs::write(
        pkg.join("lib.gcl"),
        "dag helper {\n  param x: Dimensionless;\n  pub node shown: Dimensionless = @x + 1.0;\n}\n",
    )
    .unwrap();
    let root = write_temp_file(
        dir.path(),
        "src/pkg/main.gcl",
        "include pkg.lib.helper(x: 1.0)::{ shown };\nnode y: Dimensionless = @shown;\n",
    );

    let output = graphcal_bin()
        .args([
            "check",
            "--root",
            dir.path().to_str().unwrap(),
            root.to_str().unwrap(),
        ])
        .output()
        .expect("failed to run graphcal");
    assert_diagnostic_failure(
        &output,
        &["graphcal::V001", "cannot import private item `helper`"],
    );
}

#[test]
fn eval_invalid_syntax_fails() {
    // Create a temp file with invalid syntax
    let dir = std::env::temp_dir().join("graphcal_test");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("bad.gcl");
    std::fs::write(&path, "this is not valid graphcal").unwrap();

    let output = graphcal_bin()
        .args(["eval", path.to_str().unwrap()])
        .output()
        .expect("failed to run graphcal");

    assert!(!output.status.success());
    std::fs::remove_dir_all(&dir).ok();
}

// --- --param flag tests ---

/// A `--param` value's diagnostics are drawn against the value's own text,
/// labelled with the parameter, not against the entry file.
#[test]
fn param_value_diagnostics_point_into_the_param_value() {
    let dir = tempfile::tempdir().unwrap();
    let main = write_temp_file(
        dir.path(),
        "main.gcl",
        "param x: Length = 1.0 m;\nparam n: Dimensionless = 1.0;\n",
    );
    for (value, code, label) in [
        ("x=@n", "graphcal::O006", "not a closed value"),
        ("x={I#a: 1.0 m}", "graphcal::O007", "expects `Length`"),
    ] {
        let output = graphcal_bin()
            .args(["eval", main.to_str().unwrap(), "--param", value])
            .output()
            .expect("failed to run graphcal");
        assert!(!output.status.success());
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(stderr.contains(code), "{value}: {stderr}");
        assert!(stderr.contains("<--param x>"), "{value}: {stderr}");
        assert!(stderr.contains(label), "{value}: {stderr}");
        assert!(!stderr.contains("main.gcl"), "{value}: {stderr}");
    }
}

#[test]
fn eval_with_param_flag() {
    let output = graphcal_bin()
        .args([
            "eval",
            &fixture("valid/rocket.gcl"),
            "--param",
            "isp=450.0 s",
        ])
        .output()
        .expect("failed to run graphcal");

    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8(output.stdout).unwrap();
    // isp should show 450, not the default 320
    assert!(
        stdout
            .lines()
            .any(|l| l.contains("isp") && l.contains("450")),
        "expected isp=450 in output: {stdout}"
    );
    // delta_v should be higher than default (3778)
    let dv_line = stdout.lines().find(|l| l.contains("delta_v")).unwrap();
    assert!(
        dv_line.contains("5313"),
        "expected delta_v ~5313 with isp=450: {dv_line}"
    );
}

#[test]
fn eval_with_multiple_params() {
    let output = graphcal_bin()
        .args([
            "eval",
            &fixture("valid/rocket.gcl"),
            "--param",
            "isp=450.0 s",
            "--param",
            "dry_mass=1500.0 kg",
        ])
        .output()
        .expect("failed to run graphcal");

    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(
        stdout
            .lines()
            .any(|l| l.contains("isp") && l.contains("450")),
        "expected isp=450: {stdout}"
    );
    assert!(
        stdout
            .lines()
            .any(|l| l.contains("dry_mass") && l.contains("1500")),
        "expected dry_mass=1500: {stdout}"
    );
}

#[test]
fn eval_param_rejects_unknown_param() {
    let output = graphcal_bin()
        .args([
            "eval",
            &fixture("valid/rocket.gcl"),
            "--param",
            "nonexistent=100",
        ])
        .output()
        .expect("failed to run graphcal");

    assert!(!output.status.success());
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(
        stderr.contains("nonexistent"),
        "expected error mentioning 'nonexistent': {stderr}"
    );
}

#[test]
fn eval_user_defined_dimensions() {
    let output = graphcal_bin()
        .args(["eval", &fixture("valid/user_dimensions.gcl")])
        .output()
        .expect("failed to run graphcal");

    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8(output.stdout).unwrap();
    let lines: Vec<&str> = stdout.lines().collect();

    assert_eq!(lines.len(), 3);
    assert!(lines[0].contains("storage"));
    assert!(lines[0].contains("kB"));
    assert!(lines[1].contains("rate"));
    assert!(lines[1].contains("bit/s"));
    assert!(lines[2].contains("transfer_time"));
    assert!(lines[2].contains("40000"));
    assert!(lines[2].contains(" s"));
}

#[test]
fn eval_param_rejects_node() {
    let output = graphcal_bin()
        .args([
            "eval",
            &fixture("valid/rocket.gcl"),
            "--param",
            "delta_v=100.0 m/s",
        ])
        .output()
        .expect("failed to run graphcal");

    assert!(!output.status.success());
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(
        stderr.contains("node"),
        "expected error mentioning 'node': {stderr}"
    );
}

#[test]
fn eval_param_rejects_bad_value() {
    let output = graphcal_bin()
        .args(["eval", &fixture("valid/rocket.gcl"), "--param", "isp=???"])
        .output()
        .expect("failed to run graphcal");

    assert!(!output.status.success());
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.contains("error"), "expected parse error: {stderr}");
}

// --- Multi-file import tests ---

#[test]
fn eval_missing_import_error() {
    let output = graphcal_bin()
        .args([
            "eval",
            &fixture("invalid/multi/missing_module/src/missing_module/main.gcl"),
        ])
        .output()
        .expect("failed to run graphcal");

    assert!(!output.status.success());
}

// --- Tagged union tests ---

#[test]
fn eval_tagged_union_text_output() {
    let output = graphcal_bin()
        .args(["eval", &fixture("valid/tagged_union.gcl")])
        .output()
        .expect("failed to run graphcal");

    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8(output.stdout).unwrap();
    let lines: Vec<&str> = stdout.lines().collect();

    // Union type value shows fields directly: maneuver.thrust, maneuver.duration
    assert!(
        lines.iter().any(|l| l.contains("maneuver.thrust")),
        "expected maneuver.thrust in output: {stdout}"
    );
    assert!(
        lines.iter().any(|l| l.contains("maneuver.duration")),
        "expected maneuver.duration in output: {stdout}"
    );

    // Single-variant (struct sugar) shows flat fields: transfer.dv1
    assert!(
        lines.iter().any(|l| l.contains("transfer.dv1")),
        "expected transfer.dv1 in output: {stdout}"
    );
    assert!(
        lines.iter().any(|l| l.contains("transfer.dv2")),
        "expected transfer.dv2 in output: {stdout}"
    );

    // Bare variant displays as label
    assert!(
        lines
            .iter()
            .any(|l| l.contains("current_status") && l.contains("Nominal")),
        "expected current_status = Nominal in output: {stdout}"
    );
}

#[test]
fn eval_tagged_union_json_output() {
    let output = graphcal_bin()
        .args([
            "eval",
            &fixture("valid/tagged_union.gcl"),
            "--format",
            "json",
        ])
        .output()
        .expect("failed to run graphcal");

    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8(output.stdout).unwrap();
    let json: serde_json::Value = serde_json::from_str(&stdout).expect("invalid JSON");

    // Union type value shows concrete type name
    let maneuver = &json["node"]["maneuver"];
    assert_eq!(maneuver["type"].as_str(), Some("LowThrust"));
    assert!(maneuver["fields"]["thrust"]["si_value"].as_f64().is_some());

    // Record type (struct sugar)
    let transfer = &json["node"]["transfer"];
    assert_eq!(transfer["type"].as_str(), Some("TransferResult"));

    // Unit type value shows concrete type name
    let status = &json["node"]["current_status"];
    assert_eq!(status["type"].as_str(), Some("Nominal"));
}

#[test]
fn eval_import_name_not_found() {
    let output = graphcal_bin()
        .args([
            "eval",
            &fixture("invalid/multi/bad_name_import/src/bad_name_import/main.gcl"),
        ])
        .output()
        .expect("failed to run graphcal");

    assert!(!output.status.success());
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(
        stderr.contains("nonexistent"),
        "expected error mentioning 'nonexistent': {stderr}"
    );
}

#[test]
fn check_rejects_type_only_import_for_constructor() {
    let output = graphcal_bin()
        .args([
            "check",
            &fixture("invalid/inline_dag_type_import_without_constructor.gcl"),
        ])
        .output()
        .expect("failed to run graphcal");

    assert!(
        !output.status.success(),
        "type-only import must not bring the constructor into scope"
    );
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(
        stderr.contains("TransferResult"),
        "expected error mentioning TransferResult: {stderr}"
    );
}

/// Output of a child process run under [`output_with_watchdog`].
struct WatchedOutput {
    status: std::process::ExitStatus,
    stdout: String,
    stderr: String,
}

/// Run `command` with stdout/stderr captured to files and kill it if it is
/// still running after `limit`.
///
/// The limit is a generous liveness bound for slow CI machines, not a
/// performance assertion: it only has to separate "finishes" from "hangs or
/// does super-linear work".
fn output_with_watchdog(command: &mut Command, limit: std::time::Duration) -> WatchedOutput {
    let directory = tempfile::tempdir().unwrap();
    let stdout_path = directory.path().join("stdout");
    let stderr_path = directory.path().join("stderr");
    let mut child = command
        .stdin(Stdio::null())
        .stdout(std::fs::File::create(&stdout_path).unwrap())
        .stderr(std::fs::File::create(&stderr_path).unwrap())
        .spawn()
        .expect("failed to run graphcal");
    let deadline = std::time::Instant::now() + limit;
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break status;
        }
        if std::time::Instant::now() >= deadline {
            child.kill().unwrap();
            child.wait().unwrap();
            panic!(
                "graphcal exceeded the {limit:?} watchdog; stderr: {}",
                std::fs::read_to_string(&stderr_path)
                    .unwrap_or_else(|error| format!("<unreadable: {error}>"))
            );
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    };
    WatchedOutput {
        status,
        stdout: std::fs::read_to_string(&stdout_path).unwrap(),
        stderr: std::fs::read_to_string(&stderr_path).unwrap(),
    }
}

/// A reader that closes stdout early (`graphcal eval … | head -1`) ends the
/// command quietly with the conventional `SIGPIPE` status instead of a panic.
#[cfg(unix)]
#[test]
fn closed_stdout_pipe_exits_quietly() {
    let rocket = fixture("valid/rocket.gcl");
    for arguments in [
        vec!["eval", rocket.as_str()],
        vec!["check", rocket.as_str()],
        vec!["graph", rocket.as_str()],
        vec!["dump", "source", rocket.as_str()],
        vec!["model", "describe", rocket.as_str()],
        // clap writes these itself, before any command runs.
        vec!["--help"],
        vec!["--version"],
        vec!["eval", "--help"],
    ] {
        // The child's stdout is a pipe whose only read end is closed before
        // the child starts, so its first write fails deterministically.
        let (reader, writer) = std::io::pipe().unwrap();
        drop(reader);
        let mut command = graphcal_bin();
        command
            .args(&arguments)
            .stdin(Stdio::null())
            .stdout(writer)
            .stderr(Stdio::piped());
        let child = command.spawn().expect("failed to run graphcal");
        // Drop the parent's copy of the write end with the command.
        drop(command);
        let output = child.wait_with_output().unwrap();
        let stderr = String::from_utf8(output.stderr).unwrap();

        assert_eq!(
            output.status.code(),
            Some(141),
            "{arguments:?}\nstderr: {stderr}"
        );
        assert!(
            !stderr.contains("panicked") && !stderr.contains("Broken pipe"),
            "{arguments:?}\nstderr: {stderr}"
        );
    }
}

// --- JSON parameter source tests ---

#[test]
fn deeply_nested_params_json_is_rejected_in_linear_time() {
    // A just-under-1 MiB array nest used to cost quadratic time and memory
    // (13 GB at 64 KiB); it must now be rejected after one linear scan.
    let directory = tempfile::tempdir().unwrap();
    let model = directory.path().join("m.gcl");
    std::fs::write(
        &model,
        "param x: Dimensionless = 1.0;\nnode y: Dimensionless = @x;\n",
    )
    .unwrap();
    let depth = 500_000;
    let params = directory.path().join("deep.json");
    std::fs::write(
        &params,
        format!("{{\"x\": {}{}}}", "[".repeat(depth), "]".repeat(depth)),
    )
    .unwrap();

    let output = output_with_watchdog(
        graphcal_bin()
            .arg("eval")
            .arg(&model)
            .arg("--params-json-file")
            .arg(&params),
        std::time::Duration::from_secs(60),
    );

    assert_eq!(output.status.code(), Some(2), "stderr: {}", output.stderr);
    assert!(output.stdout.is_empty(), "stdout: {}", output.stdout);
    assert!(
        output
            .stderr
            .contains("unsupported JSON type `array` for `x`"),
        "stderr: {}",
        output.stderr
    );
}

#[test]
fn deeply_nested_params_json_objects_are_rejected_in_bounded_time() {
    // Nested objects used to be re-parsed once per level as well; the
    // 64-level object guard must reject them after bounded work, both just
    // past the limit and at a depth that was quadratic before.
    let directory = tempfile::tempdir().unwrap();
    let model = directory.path().join("m.gcl");
    std::fs::write(
        &model,
        "param x: Dimensionless = 1.0;\nnode y: Dimensionless = @x;\n",
    )
    .unwrap();
    for depth in [65, 100_000] {
        let params = directory.path().join(format!("deep-{depth}.json"));
        std::fs::write(
            &params,
            format!(
                "{{\"x\": {}1{}}}",
                "{\"a\": ".repeat(depth),
                "}".repeat(depth)
            ),
        )
        .unwrap();

        let output = output_with_watchdog(
            graphcal_bin()
                .arg("eval")
                .arg(&model)
                .arg("--params-json-file")
                .arg(&params),
            std::time::Duration::from_secs(60),
        );

        assert_eq!(
            output.status.code(),
            Some(2),
            "depth {depth}\nstderr: {}",
            output.stderr
        );
        assert!(output.stdout.is_empty(), "stdout: {}", output.stdout);
        assert!(
            output
                .stderr
                .contains("is nested deeper than the limit of 64 levels"),
            "depth {depth}\nstderr: {}",
            output.stderr
        );
    }
}

/// `check`, `format --check` and `--params-json-file` reject FIFOs instead
/// of blocking on them.
#[cfg(unix)]
#[test]
fn special_file_inputs_are_rejected_without_blocking() {
    use std::ffi::OsStr;

    let directory = tempfile::tempdir().unwrap();
    let model = directory.path().join("m.gcl");
    std::fs::write(&model, "param x: Dimensionless = 1.0;\n").unwrap();
    let fifo_source = directory.path().join("f.gcl");
    let fifo_params = directory.path().join("p.json");
    for fifo in [&fifo_source, &fifo_params] {
        assert!(Command::new("mkfifo").arg(fifo).status().unwrap().success());
    }

    let limit = std::time::Duration::from_secs(60);
    for (arguments, expected_code) in [
        (vec![OsStr::new("check"), fifo_source.as_os_str()], 1),
        (
            vec![
                OsStr::new("format"),
                OsStr::new("--check"),
                fifo_source.as_os_str(),
            ],
            1,
        ),
        (
            vec![
                OsStr::new("eval"),
                model.as_os_str(),
                OsStr::new("--params-json-file"),
                fifo_params.as_os_str(),
            ],
            2,
        ),
    ] {
        let mut command = graphcal_bin();
        command.args(&arguments);
        let output = output_with_watchdog(&mut command, limit);
        assert_eq!(
            output.status.code(),
            Some(expected_code),
            "{command:?}\nstdout: {}\nstderr: {}",
            output.stdout,
            output.stderr
        );
        // miette wraps long messages behind a `│` gutter, possibly right
        // after a hyphen, so compare without whitespace.
        let flat = output
            .stderr
            .split_whitespace()
            .filter(|word| *word != "│")
            .collect::<String>();
        assert!(
            flat.contains("cannotreadnon-regularfile"),
            "{command:?}\nstderr: {}",
            output.stderr
        );
    }
}

#[test]
fn eval_with_params_json_file() {
    let output = graphcal_bin()
        .args([
            "eval",
            &fixture("valid/rocket.gcl"),
            "--params-json-file",
            &fixture("valid/input_rocket.json"),
        ])
        .output()
        .expect("failed to run graphcal");

    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(
        stdout
            .lines()
            .any(|line| line.contains("dry_mass") && line.contains("1500")),
        "expected dry_mass=1500 in output: {stdout}"
    );
    assert!(
        stdout
            .lines()
            .any(|line| line.contains("isp") && line.contains("450")),
        "expected isp=450 in output: {stdout}"
    );
}

#[test]
fn eval_with_inline_params_json() {
    let output = graphcal_bin()
        .args([
            "eval",
            &fixture("valid/rocket.gcl"),
            "--params-json",
            r#"{"dry_mass":"1500.0 kg","isp":"450.0 s"}"#,
        ])
        .output()
        .expect("failed to run graphcal");

    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(
        stdout
            .lines()
            .any(|line| line.contains("dry_mass") && line.contains("1500")),
        "expected dry_mass=1500 in output: {stdout}"
    );
    assert!(
        stdout
            .lines()
            .any(|line| line.contains("isp") && line.contains("450")),
        "expected isp=450 in output: {stdout}"
    );
}

#[test]
fn eval_reads_params_json_file_from_stdin() {
    let mut child = graphcal_bin()
        .args([
            "eval",
            &fixture("valid/rocket.gcl"),
            "--params-json-file",
            "-",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("failed to run graphcal");
    child
        .stdin
        .take()
        .unwrap()
        .write_all(br#"{"isp":"450.0 s"}"#)
        .unwrap();
    let output = child.wait_with_output().unwrap();

    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(
        stdout
            .lines()
            .any(|line| line.contains("isp") && line.contains("450")),
        "expected isp=450 in output: {stdout}"
    );
}

#[test]
fn eval_stdin_params_json_semantic_error_points_to_stdin() {
    let mut child = graphcal_bin()
        .args([
            "eval",
            &fixture("valid/rocket.gcl"),
            "--params-json-file",
            "-",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("failed to run graphcal");
    child
        .stdin
        .take()
        .unwrap()
        .write_all(b"{\n  \"isp\": \"450.0 kg\"\n}")
        .unwrap();
    let output = child.wait_with_output().unwrap();

    assert_eq!(output.status.code(), Some(2));
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.contains("<stdin>:2:3"), "stderr: {stderr}");
    assert!(
        stderr.contains("invalid binding for `isp`"),
        "stderr: {stderr}"
    );
}

#[test]
fn eval_param_and_json_reject_duplicate_binding() {
    let output = graphcal_bin()
        .args([
            "eval",
            &fixture("valid/rocket.gcl"),
            "--params-json",
            r#"{"isp":"450.0 s"}"#,
            "--param",
            "isp=500.0 s",
        ])
        .output()
        .expect("failed to run graphcal");

    assert_eq!(output.status.code(), Some(2));
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(
        stderr.contains("duplicate parameter binding for `isp`"),
        "stderr: {stderr}"
    );
}

#[test]
fn eval_param_can_supplement_json_with_a_disjoint_binding() {
    let output = graphcal_bin()
        .args([
            "eval",
            &fixture("valid/rocket.gcl"),
            "--params-json",
            r#"{"dry_mass":"1500.0 kg"}"#,
            "--param",
            "isp=500.0 s",
        ])
        .output()
        .expect("failed to run graphcal");

    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(
        stdout
            .lines()
            .any(|line| line.contains("isp") && line.contains("500"))
    );
    assert!(
        stdout
            .lines()
            .any(|line| line.contains("dry_mass") && line.contains("1500"))
    );
}

#[test]
fn eval_params_json_file_indexed() {
    let output = graphcal_bin()
        .args([
            "eval",
            &fixture("valid/indexed.gcl"),
            "--params-json-file",
            &fixture("valid/input_indexed.json"),
        ])
        .output()
        .expect("failed to run graphcal");

    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8(output.stdout).unwrap();
    // delta_v[Departure] should show 3000 (3.0 km/s in SI)
    assert!(
        stdout
            .lines()
            .any(|l| l.contains("Departure") && l.contains('3')),
        "expected Departure delta_v ~3 km/s in output: {stdout}"
    );
}

#[test]
fn eval_params_json_file_tagged_union() {
    let output = graphcal_bin()
        .args([
            "eval",
            &fixture("valid/tagged_union_param.gcl"),
            "--params-json-file",
            &fixture("valid/input_tagged_union.json"),
        ])
        .output()
        .expect("failed to run graphcal");

    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8(output.stdout).unwrap();
    // maneuver should now be Impulsive (from JSON), not LowThrust (default)
    assert!(
        stdout.lines().any(|l| l.contains("maneuver.delta_v")),
        "expected maneuver.delta_v in output: {stdout}"
    );
    // fuel_proxy should be 0 N (Impulsive branch returns 0)
    assert!(
        stdout
            .lines()
            .any(|l| l.contains("fuel_proxy") && l.contains('0')),
        "expected fuel_proxy=0 in output: {stdout}"
    );
}

#[test]
fn eval_params_json_file_multiple_structured_bindings() {
    // Regression for #764: several indexed/tagged-union overrides in one JSON
    // file. Span-keyed TIR semantic metadata gave every synthetic override the
    // same (or per-entry colliding) spans, so one override's map keys and
    // constructor callees could resolve against another override's metadata.
    let output = graphcal_bin()
        .args([
            "eval",
            &fixture("valid/multi_override_params.gcl"),
            "--params-json-file",
            &fixture("valid/input_multi_override.json"),
        ])
        .output()
        .expect("failed to run graphcal");

    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8(output.stdout).unwrap();
    // total_dv = (3.0 + 2.0) km/s from delta_v + (0.5 + 0.25) km/s from boost
    assert!(
        stdout
            .lines()
            .any(|l| l.contains("total_dv") && l.contains("5750")),
        "expected total_dv=5750 m/s in output: {stdout}"
    );
    // maneuver overridden to Impulsive -> fuel_proxy takes the 0 N branch
    assert!(
        stdout
            .lines()
            .any(|l| l.contains("fuel_proxy") && l.contains('0')),
        "expected fuel_proxy=0 in output: {stdout}"
    );
    // guidance overridden to Closed(gain: 2.0)
    assert!(
        stdout
            .lines()
            .any(|l| l.contains("gain_proxy") && l.contains('2')),
        "expected gain_proxy=2 in output: {stdout}"
    );
}

#[test]
fn eval_params_json_imported_record_uses_definition_site_constructor_and_unit() {
    let output = graphcal_bin()
        .args([
            "eval",
            &fixture("regressions/prepared_json_type_import/src/demo/main.gcl"),
            "--params-json-file",
            &fixture("regressions/prepared_json_type_import/input.json"),
        ])
        .output()
        .expect("failed to run graphcal");

    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(
        stdout
            .lines()
            .any(|line| line.contains("accepted") && line.contains("true")),
        "expected successful prepared evaluation: {stdout}"
    );
}

#[test]
fn eval_params_json_nested_imported_record_uses_transitive_definition_site_schema() {
    let output = graphcal_bin()
        .args([
            "eval",
            &fixture("regressions/prepared_json_type_import/src/demo/nested.gcl"),
            "--params-json-file",
            &fixture("regressions/prepared_json_type_import/input_nested.json"),
        ])
        .output()
        .expect("failed to run graphcal");

    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(
        stdout
            .lines()
            .any(|line| line.contains("accepted") && line.contains("true")),
        "expected successful nested prepared evaluation: {stdout}"
    );
}

#[test]
fn eval_params_json_imported_record_keeps_definition_site_field_constraint() {
    let output = graphcal_bin()
        .args([
            "eval",
            &fixture("regressions/prepared_json_type_import/src/demo/main.gcl"),
            "--params-json-file",
            &fixture("regressions/prepared_json_type_import/input_invalid.json"),
        ])
        .output()
        .expect("failed to run graphcal");

    assert!(!output.status.success());
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(
        stderr.contains("Request.amount") && stderr.contains("below minimum"),
        "expected the defining-module field constraint to reject the value: {stderr}"
    );
}

#[test]
fn eval_params_json_semantic_error_points_to_parameter_file() {
    let dir = tempfile::tempdir().unwrap();
    let model_path = dir.path().join("model.gcl");
    let input_path = dir.path().join("input.json");
    std::fs::write(
        &model_path,
        "pub index Row = { A, B };\n\
         pub index Column = { X, Y };\n\
         param matrix: Int[Row, Column];\n\
         node first: Int = @matrix[Row#A, Column#X];\n",
    )
    .unwrap();
    std::fs::write(
        &input_path,
        r#"{
  "matrix": {
    "index": "Row",
    "entries": {
      "A": { "index": "Column", "entries": { "X": 1, "Y": 2 } },
      "B": { "index": "Column", "entries": { "X": 3, "Y": 4 } }
    }
  }
}"#,
    )
    .unwrap();

    let output = graphcal_bin()
        .args([
            "eval",
            model_path.to_str().unwrap(),
            "--params-json-file",
            input_path.to_str().unwrap(),
        ])
        .output()
        .expect("failed to run graphcal");

    assert!(!output.status.success());
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(
        stderr.contains(&format!("{}:2:3", input_path.display())),
        "expected diagnostic to point to the parameter key in input.json: {stderr}"
    );
    assert!(
        stderr.contains("invalid binding for `matrix`")
            && stderr.contains("value for parameter `matrix`"),
        "expected diagnostic to identify the affected parameter: {stderr}"
    );
}

#[test]
fn eval_inline_params_json_semantic_error_points_to_virtual_source() {
    let output = graphcal_bin()
        .args([
            "eval",
            &fixture("valid/rocket.gcl"),
            "--params-json",
            "{\n  \"isp\": \"450.0 kg\"\n}",
        ])
        .output()
        .expect("failed to run graphcal");

    assert_eq!(output.status.code(), Some(2));
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(
        stderr.contains("<--params-json>:2:3"),
        "expected diagnostic to point to the inline parameter key: {stderr}"
    );
    assert!(
        stderr.contains("invalid binding for `isp`"),
        "stderr: {stderr}"
    );
}

#[test]
fn eval_rejects_multiple_bulk_json_sources() {
    let output = graphcal_bin()
        .args([
            "eval",
            &fixture("valid/rocket.gcl"),
            "--params-json",
            "{}",
            "--params-json-file",
            &fixture("valid/input_rocket.json"),
        ])
        .output()
        .expect("failed to run graphcal");

    assert_eq!(output.status.code(), Some(2));
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.contains("cannot be used with"), "stderr: {stderr}");
}

#[test]
fn eval_params_json_rejects_unknown_param() {
    let dir = std::env::temp_dir().join("graphcal_test_input");
    std::fs::create_dir_all(&dir).unwrap();
    let json_path = dir.join("bad_param.json");
    std::fs::write(&json_path, r#"{"nonexistent": "100.0 kg"}"#).unwrap();

    let output = graphcal_bin()
        .args([
            "eval",
            &fixture("valid/rocket.gcl"),
            "--params-json-file",
            json_path.to_str().unwrap(),
        ])
        .output()
        .expect("failed to run graphcal");

    // Should fail because "nonexistent" is not a param in rocket.gcl
    assert!(!output.status.success());
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(
        stderr.contains("nonexistent"),
        "expected error mentioning 'nonexistent': {stderr}"
    );
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn eval_params_json_file_rejects_invalid_json() {
    let dir = std::env::temp_dir().join("graphcal_test_input_bad");
    std::fs::create_dir_all(&dir).unwrap();
    let json_path = dir.join("bad.json");
    std::fs::write(&json_path, "not valid json {{{").unwrap();

    let output = graphcal_bin()
        .args([
            "eval",
            &fixture("valid/rocket.gcl"),
            "--params-json-file",
            json_path.to_str().unwrap(),
        ])
        .output()
        .expect("failed to run graphcal");

    assert!(!output.status.success());
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(
        stderr.contains("error"),
        "expected JSON parse error: {stderr}"
    );
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn eval_params_json_rejects_duplicate_keys_and_out_of_range_integer_tokens() {
    let dir = tempfile::tempdir().unwrap();
    let model = write_temp_file(dir.path(), "model.gcl", "param x: Dimensionless = 0.0;\n");
    let input = dir.path().join("input.json");

    for (json, expected) in [
        (r#"{"x": 1, "x": 2}"#, "duplicate JSON key \"x\""),
        (
            r#"{"x": -18446744073709551617}"#,
            "integer is outside the signed 64-bit range",
        ),
    ] {
        std::fs::write(&input, json).unwrap();
        let output = graphcal_bin()
            .args([
                "eval",
                model.to_str().unwrap(),
                "--params-json-file",
                input.to_str().unwrap(),
            ])
            .output()
            .expect("failed to run graphcal");

        assert_eq!(output.status.code(), Some(2));
        let stderr = String::from_utf8(output.stderr).unwrap();
        assert!(stderr.contains(expected), "stderr: {stderr}");
    }
}

// --- Assertion tests ---

#[test]
fn eval_assertions_pass() {
    let output = graphcal_bin()
        .args(["eval", &fixture("valid/assertions.gcl")])
        .output()
        .expect("failed to run graphcal");

    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(
        stdout.contains("Assertions:"),
        "expected Assertions section: {stdout}"
    );
    assert!(
        stdout.contains("velocity_in_range") && stdout.contains("PASS"),
        "expected velocity_in_range PASS: {stdout}"
    );
    assert!(
        stdout.contains("mass_approx") && stdout.contains("PASS"),
        "expected mass_approx PASS: {stdout}"
    );
    assert!(
        stdout.contains("velocity_approx") && stdout.contains("PASS"),
        "expected velocity_approx PASS: {stdout}"
    );
}

#[test]
fn eval_assertions_pass_json() {
    let output = graphcal_bin()
        .args(["eval", &fixture("valid/assertions.gcl"), "--format", "json"])
        .output()
        .expect("failed to run graphcal");

    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8(output.stdout).unwrap();
    let json: serde_json::Value = serde_json::from_str(&stdout).expect("invalid JSON");
    assert_eq!(
        json["assert"]["velocity_in_range"]["status"].as_str(),
        Some("pass")
    );
    assert_eq!(
        json["assert"]["mass_approx"]["status"].as_str(),
        Some("pass")
    );
    assert_eq!(
        json["assert"]["velocity_approx"]["status"].as_str(),
        Some("pass")
    );
}

#[test]
fn eval_assertions_fail_exit_code() {
    let output = graphcal_bin()
        .args(["eval", &fixture("runtime_error/assertions_fail.gcl")])
        .output()
        .expect("failed to run graphcal");

    assert_eq!(
        output.status.code(),
        Some(1),
        "expected exit code 1 for assertion failure"
    );
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(
        stderr.contains("x_greater") && stderr.contains("FAIL"),
        "expected x_greater FAIL in stderr: {stderr}"
    );
}

#[test]
fn eval_assertions_tolerance_fail() {
    let output = graphcal_bin()
        .args([
            "eval",
            &fixture("runtime_error/assertions_tolerance_fail.gcl"),
        ])
        .output()
        .expect("failed to run graphcal");

    assert_eq!(
        output.status.code(),
        Some(1),
        "expected exit code 1 for tolerance failure"
    );
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(
        stderr.contains("tight_check") && stderr.contains("FAIL"),
        "expected tight_check FAIL: {stderr}"
    );
    assert!(
        stderr.contains("off by"),
        "expected tolerance detail in message: {stderr}"
    );
}

#[test]
fn eval_assertions_assumes_affected_nodes() {
    let output = graphcal_bin()
        .args(["eval", &fixture("runtime_error/assertions_assumes.gcl")])
        .output()
        .expect("failed to run graphcal");

    assert_eq!(
        output.status.code(),
        Some(1),
        "expected exit code 1 for assumed assertion failure"
    );
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(
        stderr.contains("pressure_safe") && stderr.contains("FAIL"),
        "expected pressure_safe FAIL: {stderr}"
    );
    assert!(
        stderr.contains("affected") && stderr.contains("margin"),
        "expected affected: margin in output: {stderr}"
    );
}

#[test]
fn eval_assertions_indexed_fail() {
    let output = graphcal_bin()
        .args(["eval", &fixture("runtime_error/assertions_indexed.gcl")])
        .output()
        .expect("failed to run graphcal");

    assert_eq!(
        output.status.code(),
        Some(1),
        "expected exit code 1 for indexed assertion failure"
    );
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(
        stderr.contains("power_ok") && stderr.contains("FAIL"),
        "expected power_ok FAIL: {stderr}"
    );
    assert!(
        stderr.contains("Boost"),
        "expected Boost variant in failure message: {stderr}"
    );
    // Multi-index assertion: within_limits should fail with parenthesized paths
    assert!(
        stderr.contains("within_limits") && stderr.contains("FAIL"),
        "expected within_limits FAIL: {stderr}"
    );
    assert!(
        stderr.contains("(Mode#Normal, Phase#Cruise)"),
        "expected parenthesized multi-index path in failure message: {stderr}"
    );
}
#[test]
fn eval_assertions_compile_error_exit_code() {
    let output = graphcal_bin()
        .args(["eval", &fixture("invalid/assert_not_bool.gcl")])
        .output()
        .expect("failed to run graphcal");

    assert_eq!(
        output.status.code(),
        Some(2),
        "expected exit code 2 for compile error"
    );
}
#[test]
fn eval_explicit_index_import() {
    // Bug 3: `import lib.lib::{ index Color };` imports the Color index explicitly.
    let output = graphcal_bin()
        .args([
            "eval",
            &fixture("valid/multi/explicit_index/src/lib/main.gcl"),
        ])
        .output()
        .expect("failed to run graphcal");

    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(
        stdout
            .lines()
            .any(|l| l.contains("favorite") && l.contains("Red") && l.contains('1')),
        "expected favorite[Red] = 1 in output: {stdout}"
    );
}

// --- Variant comparison tests ---

#[test]
fn eval_variant_comparison() {
    let output = graphcal_bin()
        .args(["eval", &fixture("valid/variant_comparison.gcl")])
        .output()
        .expect("failed to run graphcal");

    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8(output.stdout).unwrap();

    // selective[Departure] = 2*2460 = 4920 m/s (doubled)
    assert!(
        stdout
            .lines()
            .any(|l| l.contains("selective[Departure]") && l.contains("4920")),
        "expected selective[Departure] = 4920 in output: {stdout}"
    );
    // selective[Correction] = 120 m/s (unchanged)
    assert!(
        stdout
            .lines()
            .any(|l| l.contains("selective[Correction]") && l.contains("120")),
        "expected selective[Correction] = 120 in output: {stdout}"
    );

    // selective2[Insertion] = 3*1830 = 5490 m/s (tripled, variant on LHS)
    assert!(
        stdout
            .lines()
            .any(|l| l.contains("selective2[Insertion]") && l.contains("5490")),
        "expected selective2[Insertion] = 5490 in output: {stdout}"
    );

    // not_correction[Correction] = 0 m/s (zeroed via !=)
    assert!(
        stdout
            .lines()
            .any(|l| l.contains("not_correction[Correction]") && l.contains("0 m/s")),
        "expected not_correction[Correction] = 0 in output: {stdout}"
    );
}

// --- Variant match tests ---

#[test]
fn eval_variant_match() {
    let output = graphcal_bin()
        .args(["eval", &fixture("valid/variant_match.gcl")])
        .output()
        .expect("failed to run graphcal");

    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8(output.stdout).unwrap();

    // scale_factor[Departure] = 2
    assert!(
        stdout
            .lines()
            .any(|l| l.contains("scale_factor[Departure]") && l.contains('2')),
        "expected scale_factor[Departure] = 2 in output: {stdout}"
    );
    // scaled_dv[Departure] = 2460 * 2 = 4920
    assert!(
        stdout
            .lines()
            .any(|l| l.contains("scaled_dv[Departure]") && l.contains("4920")),
        "expected scaled_dv[Departure] = 4920 in output: {stdout}"
    );
    // scaled_dv[Correction] = 120 * 0.5 = 60
    assert!(
        stdout
            .lines()
            .any(|l| l.contains("scaled_dv[Correction]") && l.contains("60")),
        "expected scaled_dv[Correction] = 60 in output: {stdout}"
    );

    // Multi-binding match: adjusted_cost is a 2D table.
    // Check the table header and key values.
    assert!(
        stdout.contains("adjusted_cost"),
        "expected adjusted_cost table in output: {stdout}"
    );
    // Departure row, Burn column = 2706
    assert!(
        stdout.contains("2706"),
        "expected 2706 (adjusted_cost[Departure][Burn]) in output: {stdout}"
    );
    // Departure row, Coast column = 0
    assert!(
        stdout
            .lines()
            .any(|l| l.contains("Departure") && l.contains('0') && l.contains("2706")),
        "expected Departure row with 0 and 2706 in output: {stdout}"
    );
}

// --- Large / realistic fixture tests ---

#[test]
fn eval_power_budget() {
    let output = graphcal_bin()
        .args(["eval", &fixture("valid/power_budget.gcl")])
        .output()
        .expect("failed to run graphcal");

    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8(output.stdout).unwrap();

    // Check key computed nodes exist
    assert!(
        stdout.lines().any(|l| l.contains("peak_power")),
        "expected peak_power in output: {stdout}"
    );
    assert!(
        stdout.lines().any(|l| l.contains("battery_dod")),
        "expected battery_dod in output: {stdout}"
    );
    assert!(
        stdout.lines().any(|l| l.contains("sa_margin")),
        "expected sa_margin in output: {stdout}"
    );

    // Check assertions
    assert!(
        stdout.contains("sa_positive_margin") && stdout.contains("PASS"),
        "expected sa_positive_margin PASS: {stdout}"
    );
    assert!(
        stdout.contains("battery_dod_safe") && stdout.contains("PASS"),
        "expected battery_dod_safe PASS: {stdout}"
    );
}

#[test]
fn eval_multi_decl_sliced() {
    // Multi-decl v3: multi-axis shared prefix with slice sections.
    let output = graphcal_bin()
        .args(["eval", &fixture("valid/multi_decl_sliced.gcl")])
        .output()
        .expect("failed to run graphcal");

    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8(output.stdout).unwrap();

    for phase in ["Launch", "Cruise", "Arrival"] {
        assert!(
            stdout.contains(phase),
            "expected {phase} in output: {stdout}",
        );
    }
    assert!(
        stdout.contains("total_active_power") && stdout.contains("peak_active_power"),
        "expected derived nodes in output: {stdout}",
    );
}

#[test]
fn eval_multi_decl_2d() {
    // Multi-decl v2: mixed 1-D and 2-D slots sharing one row axis.
    let output = graphcal_bin()
        .args(["eval", &fixture("valid/multi_decl_2d.gcl")])
        .output()
        .expect("failed to run graphcal");

    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8(output.stdout).unwrap();

    // The 2-D slot should render as a 2-D table with Safe / Nominal columns.
    assert!(
        stdout.contains("power_mode_active")
            && stdout.contains("Safe")
            && stdout.contains("Nominal"),
        "expected 2-D power_mode_active in output: {stdout}",
    );
    // Derived node that reads from both 1-D and 2-D slots.
    assert!(
        stdout.contains("total_safe_power"),
        "expected total_safe_power in output: {stdout}",
    );
}

#[test]
fn eval_multi_decl_1d() {
    // Multi-decl (issue #481) v1: homogeneous 1-D slots across
    // param/const-node kinds must evaluate end-to-end.
    let output = graphcal_bin()
        .args(["eval", &fixture("valid/multi_decl_1d.gcl")])
        .output()
        .expect("failed to run graphcal");

    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8(output.stdout).unwrap();

    // Every slot in the multi-decl should appear as its own declaration.
    for name in ["power_consumption", "duty_cycle", "mass_per_unit"] {
        assert!(
            stdout.contains(name),
            "expected `{name}` in eval output: {stdout}",
        );
    }
    // Derived node reading cross-slot values.
    assert!(
        stdout.contains("peak_power"),
        "expected peak_power in output: {stdout}"
    );
}

#[test]
fn eval_power_budget_json() {
    let output = graphcal_bin()
        .args([
            "eval",
            &fixture("valid/power_budget.gcl"),
            "--format",
            "json",
        ])
        .output()
        .expect("failed to run graphcal");

    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8(output.stdout).unwrap();
    let json: serde_json::Value = serde_json::from_str(&stdout).expect("invalid JSON");

    // power_draw is a 2D indexed param
    let pd = &json["param"]["power_draw"];
    assert!(
        pd["entries"].is_object(),
        "expected power_draw entries: {pd}"
    );

    // peak_power is a quantity node
    assert!(
        json["node"]["peak_power"]["si_value"].as_f64().is_some(),
        "expected peak_power quantity value"
    );

    // assertions
    assert_eq!(
        json["assert"]["sa_positive_margin"]["status"].as_str(),
        Some("pass")
    );
    assert_eq!(
        json["assert"]["battery_dod_safe"]["status"].as_str(),
        Some("pass")
    );
}

#[test]
fn eval_thermal_analysis() {
    let output = graphcal_bin()
        .args(["eval", &fixture("valid/thermal_analysis.gcl")])
        .output()
        .expect("failed to run graphcal");

    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8(output.stdout).unwrap();

    // Check key outputs
    assert!(
        stdout.lines().any(|l| l.contains("total_heater_power")),
        "expected total_heater_power in output: {stdout}"
    );
    assert!(
        stdout
            .lines()
            .any(|l| l.contains("total_radiative_capacity")),
        "expected total_radiative_capacity in output: {stdout}"
    );

    // Check assertions
    assert!(
        stdout.contains("heater_budget_reasonable") && stdout.contains("PASS"),
        "expected heater_budget_reasonable PASS: {stdout}"
    );
    assert!(
        stdout.contains("has_radiative_capacity") && stdout.contains("PASS"),
        "expected has_radiative_capacity PASS: {stdout}"
    );
}

#[test]
fn eval_parenthesized_exprs() {
    let output = graphcal_bin()
        .args(["eval", &fixture("valid/parenthesized_exprs.gcl")])
        .output()
        .expect("failed to run graphcal");

    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8(output.stdout).unwrap();

    // Check key outputs
    assert!(
        stdout
            .lines()
            .any(|l| l.contains("absorbed_power") && !l.contains("PASS")),
        "expected absorbed_power in output: {stdout}"
    );
    assert!(
        stdout
            .lines()
            .any(|l| l.contains("voltage") && l.contains("50")),
        "expected voltage = 50 in output: {stdout}"
    );

    // All assertions should pass
    assert!(
        stdout.contains("absorbed_power_positive") && stdout.contains("PASS"),
        "expected absorbed_power_positive PASS: {stdout}"
    );
    assert!(
        stdout.contains("voltage_correct") && stdout.contains("PASS"),
        "expected voltage_correct PASS: {stdout}"
    );
    assert!(
        stdout.contains("charge_time_positive") && stdout.contains("PASS"),
        "expected charge_time_positive PASS: {stdout}"
    );
} // --- Expected-fail tests ---

#[test]
fn eval_expected_fail_pass() {
    // A failing assertion marked #[expected_fail] should invert to pass
    let output = graphcal_bin()
        .args(["eval", &fixture("valid/expected_fail_pass.gcl")])
        .output()
        .expect("failed to run graphcal");

    assert!(
        output.status.success(),
        "expected success for expected_fail on failing assertion, stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(
        stdout.contains("x_greater") && stdout.contains("PASS"),
        "expected x_greater PASS (inverted): {stdout}"
    );
}

#[test]
fn eval_expected_fail_unexpected_pass() {
    // A passing assertion marked #[expected_fail] should invert to fail
    let output = graphcal_bin()
        .args([
            "eval",
            &fixture("runtime_error/expected_fail_unexpected_pass.gcl"),
        ])
        .output()
        .expect("failed to run graphcal");

    assert_eq!(
        output.status.code(),
        Some(1),
        "expected exit code 1 for unexpected pass"
    );
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(
        stderr.contains("x_less") && stderr.contains("FAIL"),
        "expected x_less FAIL (unexpected pass): {stderr}"
    );
    assert!(
        stderr.contains("expected_fail"),
        "expected mention of expected_fail in message: {stderr}"
    );
}

#[test]
fn eval_expected_fail_on_node_error() {
    // #[expected_fail] on a node should produce a compile error
    let output = graphcal_bin()
        .args(["eval", &fixture("invalid/expected_fail_on_node.gcl")])
        .output()
        .expect("failed to run graphcal");

    assert_eq!(
        output.status.code(),
        Some(2),
        "expected exit code 2 for compile error"
    );
}

#[test]
fn eval_expected_fail_all_on_indexed_error() {
    // #[expected_fail] without arguments on an indexed assertion should produce a compile error
    let output = graphcal_bin()
        .args(["eval", &fixture("invalid/expected_fail_all_on_indexed.gcl")])
        .output()
        .expect("failed to run graphcal");

    assert_eq!(
        output.status.code(),
        Some(2),
        "expected exit code 2 for compile error"
    );
}

#[test]
fn eval_expected_fail_indexed_partial() {
    // Per-variant expected_fail should only suppress the specified variant;
    // other failing variants should still be reported.
    let output = graphcal_bin()
        .args([
            "eval",
            &fixture("runtime_error/expected_fail_indexed_partial.gcl"),
        ])
        .output()
        .expect("failed to run graphcal");

    assert_eq!(
        output.status.code(),
        Some(1),
        "expected exit code 1: Eco fails but is not expected_fail"
    );
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(
        stderr.contains("power_ok") && stderr.contains("FAIL") && stderr.contains("Mode#Eco"),
        "expected power_ok FAIL with Mode#Eco: {stderr}"
    );
}

#[test]
fn eval_expected_fail_indexed_unexpected_pass() {
    // Per-variant expected_fail where the expected-fail variant actually passes
    // should report "unexpected pass".
    let output = graphcal_bin()
        .args([
            "eval",
            &fixture("runtime_error/expected_fail_indexed_unexpected_pass.gcl"),
        ])
        .output()
        .expect("failed to run graphcal");

    assert_eq!(
        output.status.code(),
        Some(1),
        "expected exit code 1: Boost passes but is marked expected_fail"
    );
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(
        stderr.contains("power_ok")
            && stderr.contains("FAIL")
            && stderr.contains("unexpected pass"),
        "expected power_ok FAIL with unexpected pass: {stderr}"
    );
}

#[test]
fn eval_expected_fail_multi_indexed_partial() {
    // Per-tuple-key expected_fail should only suppress specified tuple keys;
    // other failing keys should still be reported.
    let output = graphcal_bin()
        .args([
            "eval",
            &fixture("runtime_error/expected_fail_multi_indexed_partial.gcl"),
        ])
        .output()
        .expect("failed to run graphcal");

    assert_eq!(
        output.status.code(),
        Some(1),
        "expected exit code 1: (Eco, Cruise) fails but is not expected_fail"
    );
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(
        stderr.contains("within_limits") && stderr.contains("FAIL") && stderr.contains("Eco"),
        "expected within_limits FAIL with Eco: {stderr}"
    );
}

// --- Format command tests ---

#[test]
fn format_check_unformatted_exits_nonzero() {
    // Create a temp file with valid but unformatted graphcal
    let dir = std::env::temp_dir().join("graphcal_fmt_test");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("unformatted.gcl");
    // Extra spaces and missing trailing newline
    std::fs::write(&path, "param   x  :  Dimensionless  =   1.0  ;").unwrap();

    let output = graphcal_bin()
        .args(["format", "--check", path.to_str().unwrap()])
        .output()
        .expect("failed to run graphcal");

    assert_eq!(
        output.status.code(),
        Some(1),
        "expected exit code 1 for unformatted file"
    );
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(
        stderr.contains("would be reformatted"),
        "expected 'would be reformatted' message: {stderr}"
    );

    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn format_check_detects_unformatted_documented_multi_decl() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("documented.gcl");
    let source = "\
/// Mass of each part.
node mass: Mass[Part],
/// Length of each part.
node length: Length[Part]
  = table[Part, (_, _)] {
      : _, _;
      A: 1.0 kg, 2.0 m;
      Bravo: 30.0 kg, 4.0 m;
  };
";
    std::fs::write(&path, source).unwrap();
    let check = || {
        graphcal_bin()
            .args(["format", "--check"])
            .arg(&path)
            .output()
            .unwrap()
    };
    let output = check();
    assert_eq!(output.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&output.stderr).contains("would be reformatted"));
    assert_eq!(std::fs::read_to_string(&path).unwrap(), source);

    let output = graphcal_bin().arg("format").arg(&path).output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        graphcal_fmt::format_source(source).unwrap()
    );
    assert!(check().status.success());
}

#[test]
fn format_check_parse_error_fails() {
    // Files with parse errors are failures: CI must not pass on broken files.
    let dir = std::env::temp_dir().join("graphcal_fmt_test_err");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("bad.gcl");
    std::fs::write(&path, "this is }{ not valid").unwrap();

    let output = graphcal_bin()
        .args(["format", "--check", path.to_str().unwrap()])
        .output()
        .expect("failed to run graphcal");

    assert!(
        !output.status.success(),
        "expected failure on parse errors, stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stderr = String::from_utf8(output.stderr).unwrap();
    // The formatter surfaces the specific parse-error message from the
    // underlying `FormatError::Parse` variant.
    assert!(
        stderr.contains("unexpected token") || stderr.contains("stray character"),
        "expected parse-error detail: {stderr}"
    );

    std::fs::remove_dir_all(&dir).ok();
}

fn run_format_stdin(args: &[&str], input: &str) -> std::process::Output {
    let mut child = graphcal_bin()
        .arg("format")
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("failed to run graphcal");
    child
        .stdin
        .take()
        .unwrap()
        .write_all(input.as_bytes())
        .unwrap();
    child.wait_with_output().unwrap()
}

const UNFORMATTED_STDIN_SOURCE: &str = "param   x  :  Dimensionless  =   1.0  ;";

#[test]
fn format_stdin_writes_formatted_text_to_stdout() {
    let output = run_format_stdin(&["-"], UNFORMATTED_STDIN_SOURCE);
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let formatted = graphcal_fmt::format_source(UNFORMATTED_STDIN_SOURCE).unwrap();
    assert_eq!(String::from_utf8(output.stdout).unwrap(), formatted);

    // Already formatted input passes through unchanged.
    let output = run_format_stdin(&["-"], &formatted);
    assert!(output.status.success());
    assert_eq!(String::from_utf8(output.stdout).unwrap(), formatted);
}

#[test]
fn format_check_stdin_reports_through_exit_status_only() {
    let output = run_format_stdin(&["--check", "-"], UNFORMATTED_STDIN_SOURCE);
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(output.stdout, b"");
    assert!(String::from_utf8_lossy(&output.stderr).contains("would be reformatted"));

    let formatted = graphcal_fmt::format_source(UNFORMATTED_STDIN_SOURCE).unwrap();
    let output = run_format_stdin(&["--check", "-"], &formatted);
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(output.stdout, b"");
}

#[test]
fn format_stdin_parse_error_fails_without_output() {
    for args in [&["-"][..], &["--check", "-"]] {
        let output = run_format_stdin(args, "this is }{ not valid");
        assert_eq!(output.status.code(), Some(1));
        assert_eq!(output.stdout, b"");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(stderr.contains("<stdin>"), "stderr: {stderr}");
    }
}

#[test]
fn format_stdin_cannot_be_combined_with_paths() {
    let output = graphcal_bin()
        .args(["format", "-", &fixture("valid/rocket.gcl")])
        .stdin(Stdio::null())
        .output()
        .expect("failed to run graphcal");
    assert_eq!(output.status.code(), Some(2));
    assert_eq!(output.stdout, b"");
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("cannot be combined with other paths")
    );
}

#[test]
fn format_in_place_then_check() {
    // Format a file in-place, then verify --check passes (idempotency via CLI)
    let dir = std::env::temp_dir().join("graphcal_fmt_test_inplace");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("fixme.gcl");
    std::fs::write(
        &path,
        "param   x:Dimensionless=1.0;\nparam y  : Dimensionless = 2.0 ;  \n",
    )
    .unwrap();

    // Format in-place
    let output = graphcal_bin()
        .args(["format", path.to_str().unwrap()])
        .output()
        .expect("failed to run graphcal");
    assert!(
        output.status.success(),
        "format in-place failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    // Now --check should pass
    let output = graphcal_bin()
        .args(["format", "--check", path.to_str().unwrap()])
        .output()
        .expect("failed to run graphcal");
    assert!(
        output.status.success(),
        "expected --check to pass after formatting, stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn format_in_place_then_check_with_verbatim_fallback_inside_a_dag() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("repro.gcl");
    let source = "pub dag d {\n    pub type Limit {\n        /// A value.\n        Value(x: Dimensionless),\n        Tbd,\n    }\n}\n";
    std::fs::write(&path, source).unwrap();

    let output = graphcal_bin().arg("format").arg(&path).output().unwrap();
    assert!(output.status.success(), "{output:?}");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), source);

    let output = graphcal_bin()
        .args(["format", "--check"])
        .arg(&path)
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
}

#[cfg(unix)]
#[test]
fn format_replacement_failure_preserves_source_and_continues_the_batch() {
    use std::os::unix::fs::symlink;

    let directory = tempfile::tempdir().unwrap();
    let original = "param   x  :  Dimensionless  =   1.0  ;";
    let target = directory.path().join("symlink-target.gcl");
    let symlink_path = directory.path().join("first.gcl");
    let writable = directory.path().join("second.gcl");
    std::fs::write(&target, original).unwrap();
    symlink(&target, &symlink_path).unwrap();
    std::fs::write(&writable, original).unwrap();

    let output = graphcal_bin()
        .args([
            "format",
            symlink_path.to_str().unwrap(),
            writable.to_str().unwrap(),
        ])
        .output()
        .expect("failed to run graphcal");
    let stdout = String::from_utf8(output.stdout).unwrap();
    let stderr = String::from_utf8(output.stderr).unwrap();

    assert_eq!(output.status.code(), Some(1), "stderr: {stderr}");
    assert!(
        stderr.contains("cannot atomically replace")
            && stderr.contains("is not a regular file")
            && stderr.contains("1 file(s) could not be read, formatted, or replaced"),
        "stderr: {stderr}"
    );
    assert!(
        stdout.contains(&format!("Formatted: {}", writable.display())),
        "stdout: {stdout}"
    );
    assert_eq!(std::fs::read_to_string(&target).unwrap(), original);
    assert_ne!(std::fs::read_to_string(&writable).unwrap(), original);
}

#[test]
fn recursive_parser_nesting_returns_p015_without_aborting() {
    // Keep these regressions in subprocesses: an omitted parser guard can
    // overflow the process stack before an in-process assertion can run.
    const DEPTH: usize = 100_000;

    let cases = [
        (
            "dimension-groups",
            format!(
                "dim Deep = {}Length{};\n",
                "(\n".repeat(DEPTH),
                ")\n".repeat(DEPTH)
            ),
        ),
        (
            "unit-groups",
            format!(
                "unit deep: Length = 1 {}m{};\n",
                "(\n".repeat(DEPTH),
                ")\n".repeat(DEPTH)
            ),
        ),
        (
            "dag-declarations",
            format!("{}{}", "dag nested {\n".repeat(DEPTH), "}\n".repeat(DEPTH)),
        ),
        (
            "expressions",
            format!(
                "node value: Dimensionless = {}1.0{};\n",
                "(\n".repeat(DEPTH),
                ")\n".repeat(DEPTH)
            ),
        ),
        (
            "type-applications",
            format!(
                "param value: {}Dimensionless{};\n",
                "Wrapper<\n".repeat(DEPTH),
                ">\n".repeat(DEPTH)
            ),
        ),
        (
            "attribute-groups",
            format!(
                "#[expected_fail({}Mode#Boost{})]\nassert value = true;\n",
                "(\n".repeat(DEPTH),
                ")\n".repeat(DEPTH)
            ),
        ),
    ];

    let dir = tempfile::tempdir().unwrap();
    for (case, source) in cases {
        let path = write_temp_file(dir.path(), &format!("{case}.gcl"), &source);
        let output = graphcal_bin()
            .args(["check", path.to_str().unwrap()])
            .output()
            .unwrap_or_else(|error| panic!("failed to run graphcal check for {case}: {error}"));
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(!output.status.success(), "{case} unexpectedly passed");
        assert!(
            output.status.code().is_some(),
            "{case} terminated by a signal instead of returning P015: {stderr}"
        );
        assert!(
            stderr.contains("graphcal::P015"),
            "{case} did not return P015: {stderr}"
        );
        assert!(
            !stderr.to_ascii_lowercase().contains("stack overflow"),
            "{case} overflowed the stack: {stderr}"
        );
    }
}

#[test]
fn long_nat_chains_survive_formatting_lowering_and_drop() {
    // Run this regression through subprocesses: before Nat operator chains were
    // stored flat, dropping the parsed AST could abort the whole test process.
    const TERM_COUNT: usize = 100_000;

    let dir = tempfile::tempdir().unwrap();
    let additive_expr = vec!["N"; TERM_COUNT].join(" + ");
    let multiplicative_expr = vec!["N"; TERM_COUNT].join(" * ");
    let additive = write_temp_file(
        dir.path(),
        "additive.gcl",
        &format!(
            "pub type Additive<N: Nat> {{ Additive(values: Dimensionless[Fin({additive_expr})]) }}\n"
        ),
    );
    let multiplicative = write_temp_file(
        dir.path(),
        "multiplicative.gcl",
        &format!(
            "pub type Multiplicative<N: Nat> {{ Multiplicative(values: Dimensionless[Fin({multiplicative_expr})]) }}\n"
        ),
    );
    let ambiguous = write_temp_file(
        dir.path(),
        "ambiguous.gcl",
        &format!(
            "pub type Vector<N: Nat> {{ Vector(values: Dimensionless[Fin(N)]) }}\n\
             pub type Product<N: Nat> {{ Product(value: Vector<{multiplicative_expr}>) }}\n"
        ),
    );
    let paths = [&additive, &multiplicative, &ambiguous];

    let mut format = graphcal_bin();
    format.arg("format").args(paths);
    let output = format.output().expect("failed to run graphcal format");
    assert!(
        output.status.success(),
        "long Nat chains must format and pass format-equivalence without aborting: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    let mut check = graphcal_bin();
    check.arg("check").args(paths);
    let output = check.output().expect("failed to run graphcal check");
    assert!(
        output.status.success(),
        "long Nat chains must survive semantic lowering and drop without aborting: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn long_constant_chains_survive_lowering_evaluation_and_drop() {
    // Unit scales and coordinate bounds are lowered and evaluated by the
    // constant sublanguage; a long left-nested chain used to overflow the
    // stack there (and in the derived drop glue). Run it in a subprocess so
    // a regression aborts only the child.
    const TERM_COUNT: usize = 30_000;

    let dir = tempfile::tempdir().unwrap();
    let int_sum = vec!["1"; TERM_COUNT].join(" + ");
    let real_sum = vec!["1.0"; TERM_COUNT].join(" + ");
    let unit_scale = write_temp_file(
        dir.path(),
        "unit_scale.gcl",
        &format!("unit u: Length = ({int_sum}) m;\nnode x: Length = 1.0 u;\n"),
    );
    let real_scale = write_temp_file(
        dir.path(),
        "real_scale.gcl",
        &format!("unit u: Length = ({real_sum}) m;\nnode x: Length = 1.0 u;\n"),
    );
    let coordinate = write_temp_file(
        dir.path(),
        "coordinate.gcl",
        &format!(
            "index T = linspace(0.0 s, ({real_sum}) * 1.0 s, points: 3);\nnode x: Dimensionless = 1.0;\n"
        ),
    );

    for path in [&unit_scale, &real_scale, &coordinate] {
        let output = graphcal_bin()
            .args(["check", path.to_str().unwrap()])
            .output()
            .expect("failed to run graphcal check");
        assert!(
            output.status.success(),
            "{} must check without aborting: {}",
            path.display(),
            String::from_utf8_lossy(&output.stderr)
        );
    }
}

#[test]
fn format_check_recursive_directory() {
    // --check on a directory should recursively find .gcl files
    let output = graphcal_bin()
        .args(["format", "--check", &fixture("valid/multi/rocket_split")])
        .output()
        .expect("failed to run graphcal");

    assert!(
        output.status.success(),
        "expected all multi/rocket_split files to be formatted, stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn check_deduplicates_overlapping_file_and_directory_targets() {
    let dir = tempfile::tempdir().unwrap();
    let tree = dir.path().join("tree");
    let file = write_temp_file(&tree, "model.gcl", "param value: Dimensionless = 1.0;\n");

    let output = graphcal_bin()
        .args(["check", file.to_str().unwrap(), tree.to_str().unwrap()])
        .output()
        .expect("failed to run graphcal");

    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert_eq!(stdout.matches("ok:").count(), 1, "{stdout}");
}

#[cfg(unix)]
#[test]
fn certification_commands_fail_when_directory_discovery_is_incomplete() {
    use std::os::unix::fs::PermissionsExt as _;

    struct RestorePermissions(PathBuf);

    impl Drop for RestorePermissions {
        fn drop(&mut self) {
            let _ = std::fs::set_permissions(&self.0, std::fs::Permissions::from_mode(0o700));
        }
    }

    let dir = tempfile::tempdir().unwrap();
    let tree = dir.path().join("tree");
    let hidden = tree.join("hidden");
    std::fs::create_dir_all(&hidden).unwrap();
    std::fs::write(tree.join("ok.gcl"), "param x: Dimensionless = 1.0;\n").unwrap();
    std::fs::write(hidden.join("bad.gcl"), "not valid Graphcal").unwrap();
    std::fs::set_permissions(&hidden, std::fs::Permissions::from_mode(0o000)).unwrap();
    let _restore = RestorePermissions(hidden.clone());

    // A privileged test runner may still traverse mode-000 directories. The
    // behavior under review is not reproducible in that environment.
    if std::fs::read_dir(&hidden).is_ok() {
        return;
    }

    for arguments in [
        vec!["check", tree.to_str().unwrap()],
        vec!["format", tree.to_str().unwrap()],
        vec!["format", "--check", tree.to_str().unwrap()],
    ] {
        let output = graphcal_bin()
            .args(arguments)
            .output()
            .expect("failed to run graphcal");
        assert_eq!(
            output.status.code(),
            Some(2),
            "stdout: {}\nstderr: {}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        let stderr = String::from_utf8(output.stderr).unwrap();
        assert!(stderr.contains("could not traverse"), "{stderr}");
        assert!(
            stderr.contains("source discovery was incomplete"),
            "{stderr}"
        );
    }
}

/// CLI-4: a directory named on the command line is walked even when its name
/// is one that discovery skips below the walk root (`target`, `.git`, ...).
#[test]
fn check_and_format_walk_an_explicitly_named_skip_dir() {
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("target");
    let src = dir.path().join("src");
    std::fs::create_dir_all(&target).unwrap();
    std::fs::create_dir_all(&src).unwrap();
    std::fs::write(target.join("a.gcl"), "param x: Dimensionless = 1.0 m;\n").unwrap();
    std::fs::write(src.join("b.gcl"), "param y: Dimensionless = 1.0;\n").unwrap();
    std::fs::write(target.join("c.gcl"), "param   z:Dimensionless=1.0;\n").unwrap();

    for arguments in [
        vec!["check", target.to_str().unwrap(), src.to_str().unwrap()],
        vec![
            "format",
            "--check",
            target.to_str().unwrap(),
            src.to_str().unwrap(),
        ],
    ] {
        let output = graphcal_bin()
            .args(&arguments)
            .output()
            .expect("failed to run graphcal");
        assert_ne!(
            output.status.code(),
            Some(0),
            "{arguments:?} must examine `target`\nstdout: {}\nstderr: {}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }
}

#[cfg(unix)]
#[test]
fn format_directory_skips_symlinked_gcl_files() {
    let dir = tempfile::tempdir().unwrap();
    let outside = dir.path().join("outside.gcl");
    let tree = dir.path().join("tree");
    std::fs::create_dir_all(&tree).unwrap();

    let original = "param   x:Dimensionless=1.0;";
    std::fs::write(&outside, original).unwrap();
    std::fs::write(tree.join("inside.gcl"), "param x: Dimensionless = 1.0;\n").unwrap();
    std::os::unix::fs::symlink(&outside, tree.join("link.gcl")).unwrap();

    let output = graphcal_bin()
        .args(["format", tree.to_str().unwrap()])
        .output()
        .expect("failed to run graphcal");
    assert!(
        output.status.success(),
        "BUG: directory formatter must skip symlinked .gcl files: format failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    let after = std::fs::read_to_string(&outside).unwrap();
    assert_eq!(
        after, original,
        "BUG: directory formatter must skip symlinked .gcl files: symlink target outside the formatted tree was modified",
    );
}

#[test]
fn eval_datetime_basic() {
    let output = graphcal_bin()
        .args(["eval", &fixture("valid/datetime_basic.gcl")])
        .output()
        .expect("failed to run graphcal");

    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8(output.stdout).unwrap();

    assert!(stdout.contains("launch"), "should contain launch");
    assert!(
        stdout.contains("2024-11-05T12:00:00 UTC"),
        "launch should be 2024-11-05T12:00:00 UTC"
    );
    assert!(
        stdout.contains("2024-11-05T13:00:00 UTC"),
        "one_hour_later should be 2024-11-05T13:00:00 UTC"
    );
    assert!(stdout.contains("3600"), "duration should be 3600 s");
    assert!(
        stdout.contains("2024-11-05T11:00:00 UTC"),
        "one_hour_before should be 2024-11-05T11:00:00 UTC"
    );
    assert!(stdout.contains("PASS"), "assertions should pass");
}

#[test]
fn eval_datetime_epoch() {
    let output = graphcal_bin()
        .args(["eval", &fixture("valid/datetime_epoch.gcl")])
        .output()
        .expect("failed to run graphcal");

    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8(output.stdout).unwrap();

    assert!(
        stdout.contains("2024-11-05T12:00:00 TT"),
        "t_tt should be in TT scale"
    );
    assert!(
        stdout.contains("2024-11-05T12:00:00 TAI"),
        "t_tai should be in TAI scale"
    );
    assert!(
        stdout.contains("2024-11-05T12:00:00 GPST"),
        "t_gpst should be in GPST scale"
    );
    assert!(
        stdout.contains("2024-11-05T13:00:00 TT"),
        "t_tt_later should be one hour later in TT"
    );
    assert!(stdout.contains("3600"), "tt_dur should be 3600 s");
    assert!(stdout.contains("PASS"), "assertions should pass");
}

#[test]
fn eval_datetime_domain_constraints() {
    let output = graphcal_bin()
        .args(["eval", &fixture("valid/datetime_domain.gcl")])
        .output()
        .expect("failed to run graphcal");
    let stdout = String::from_utf8(output.stdout).unwrap();
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(
        output.status.success(),
        "datetime domains should evaluate.\nstdout: {stdout}\nstderr: {stderr}"
    );
    assert!(stdout.contains("civil_event"), "stdout: {stdout}");
    assert!(stdout.contains("scientific_events"), "stdout: {stdout}");
    assert!(stdout.contains("observation"), "stdout: {stdout}");
}

#[test]
fn check_datetime_domain_scale_mismatch() {
    let output = graphcal_bin()
        .args([
            "check",
            &fixture("invalid/datetime_domain_scale_mismatch.gcl"),
        ])
        .output()
        .expect("failed to run graphcal");
    assert!(!output.status.success());
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.contains("graphcal::C007"), "stderr: {stderr}");
    assert!(
        stderr.contains("target is Datetime<TT>"),
        "stderr: {stderr}"
    );
}

#[test]
fn eval_datetime_scale_mismatch_error() {
    let output = graphcal_bin()
        .args(["eval", &fixture("invalid/datetime_scale_mismatch.gcl")])
        .output()
        .expect("failed to run graphcal");

    assert!(
        !output.status.success(),
        "cross-scale operation should fail"
    );
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(
        stderr.contains("dimension mismatch") || stderr.contains("time scale"),
        "error should mention dimension mismatch or time scale"
    );
}

#[test]
fn eval_datetime_conversion() {
    let output = graphcal_bin()
        .args(["eval", &fixture("valid/datetime_conversion.gcl")])
        .output()
        .expect("failed to run graphcal");

    let stdout = String::from_utf8(output.stdout).unwrap();
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(
        output.status.success(),
        "datetime conversion should succeed.\nstdout: {stdout}\nstderr: {stderr}"
    );
    assert!(stdout.contains("t_utc"), "should output t_utc");
    assert!(stdout.contains("t_tai"), "should output t_tai");
    assert!(stdout.contains("t_tt_back"), "should output t_tt_back");
    assert!(stdout.contains("t_gpst"), "should output t_gpst");
    assert!(
        stdout.contains("roundtrip     PASS"),
        "roundtrip assert should pass"
    );
    assert!(
        stdout.contains("same_instant  PASS"),
        "same_instant assert should pass"
    );
}

#[test]
fn eval_datetime_conversion_non_datetime_error() {
    let output = graphcal_bin()
        .args([
            "eval",
            &fixture("invalid/datetime_conversion_non_datetime.gcl"),
        ])
        .output()
        .expect("failed to run graphcal");

    assert!(
        !output.status.success(),
        "to_utc on non-Datetime should fail"
    );
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(
        stderr.contains("dimension mismatch") || stderr.contains("requires a Datetime"),
        "error should mention dimension mismatch or Datetime requirement"
    );
}

#[test]
fn eval_datetime_timezone() {
    let output = graphcal_bin()
        .args(["eval", &fixture("valid/datetime_timezone.gcl")])
        .output()
        .expect("failed to run graphcal");

    let stdout = String::from_utf8(output.stdout).unwrap();
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(
        output.status.success(),
        "datetime timezone should succeed.\nstdout: {stdout}\nstderr: {stderr}"
    );

    // Timezone display produces IANA-zoned output
    assert!(
        stdout.contains("Asia/Tokyo"),
        "launch_tokyo should display in Asia/Tokyo timezone"
    );
    assert!(
        stdout.contains("America/New_York"),
        "launch_ny should display in America/New_York timezone"
    );

    // Two-arg constructor resolves to UTC
    assert!(
        stdout.contains("meeting_tokyo"),
        "should output meeting_tokyo"
    );

    // All assertions pass
    assert!(
        stdout.contains("same_instant               PASS"),
        "same_instant assert should pass"
    );
    assert!(
        stdout.contains("same_instant_ny            PASS"),
        "same_instant_ny assert should pass"
    );
    assert!(
        stdout.contains("display_preserves_instant  PASS"),
        "display_preserves_instant assert should pass"
    );
    assert!(
        stdout.contains("arith_works                PASS"),
        "arith_works assert should pass"
    );
}

#[test]
fn check_datetime_rejects_dst_gaps_and_folds() {
    let cases = [
        (
            "invalid/datetime_dst_gap.gcl",
            "graphcal::D024",
            "does not exist",
        ),
        (
            "invalid/datetime_dst_fold.gcl",
            "graphcal::D025",
            "occurs twice",
        ),
    ];
    for (path, code, message) in cases {
        let output = graphcal_bin()
            .args(["check", &fixture(path)])
            .output()
            .expect("failed to run graphcal");
        assert!(!output.status.success(), "{path} should fail checking");
        let stderr = String::from_utf8(output.stderr).unwrap();
        assert!(stderr.contains(code), "missing {code}: {stderr}");
        assert!(stderr.contains(message), "missing `{message}`: {stderr}");
    }
}

#[test]
fn eval_datetime_timezone_non_datetime_error() {
    let output = graphcal_bin()
        .args([
            "eval",
            &fixture("invalid/datetime_timezone_non_datetime.gcl"),
        ])
        .output()
        .expect("failed to run graphcal");

    assert!(
        !output.status.success(),
        "timezone display on non-Datetime should fail"
    );
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(
        stderr.contains("dimension mismatch") || stderr.contains("requires a Datetime"),
        "error should mention dimension mismatch or Datetime requirement"
    );
}

#[test]
fn eval_datetime_extract() {
    let output = graphcal_bin()
        .args(["eval", &fixture("valid/datetime_extract.gcl")])
        .output()
        .expect("failed to run graphcal");

    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8(output.stdout).unwrap();

    assert!(stdout.contains("y   = 2024"), "year should be 2024");
    assert!(stdout.contains("mo  = 11"), "month should be 11");
    assert!(stdout.contains("d   = 5"), "day should be 5");
    assert!(stdout.contains("h   = 14"), "hour should be 14");
    assert!(stdout.contains("mi  = 30"), "minute should be 30");
    assert!(stdout.contains("s   = 45"), "second should be 45");
    assert!(stdout.contains("wd  = 2"), "weekday should be 2 (Tuesday)");
    assert!(stdout.contains("doy = 310"), "day_of_year should be 310");
    assert!(!stdout.contains("FAIL"), "no assertions should fail");
}

#[test]
fn eval_datetime_extract_non_datetime_error() {
    let output = graphcal_bin()
        .args([
            "eval",
            &fixture("invalid/datetime_extract_non_datetime.gcl"),
        ])
        .output()
        .expect("failed to run graphcal");

    assert!(
        !output.status.success(),
        "extraction on non-Datetime should fail"
    );
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(
        stderr.contains("dimension mismatch") || stderr.contains("requires a Datetime"),
        "error should mention dimension mismatch or Datetime requirement"
    );
}

#[test]
fn eval_datetime_unix() {
    let output = graphcal_bin()
        .args(["eval", &fixture("valid/datetime_unix.gcl")])
        .output()
        .expect("failed to run graphcal");

    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8(output.stdout).unwrap();

    assert!(
        stdout.contains("unix_ts     = 1730808000"),
        "unix timestamp should be 1730808000"
    );
    assert!(!stdout.contains("FAIL"), "no assertions should fail");
}

// --- Instantiated import tests ---

#[test]
fn eval_instantiated_import_selective() {
    let output = graphcal_bin()
        .args([
            "eval",
            &fixture("valid/multi/instantiated_import/src/rocket/main.gcl"),
        ])
        .output()
        .expect("failed to run graphcal");

    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8(output.stdout).unwrap();
    // dry_mass=800, delta_v should be ~4719 m/s
    assert!(
        stdout
            .lines()
            .any(|l| l.contains("result") && l.contains("4719")),
        "expected result ~4719 in output: {stdout}"
    );
}

#[test]
fn eval_instantiated_include_resolves_libraries_own_unbound_index() {
    // #851: an instantiated include of a library that declares and uses its
    // own index must resolve the inlined `for s: Step` / `Dimensionless[Step]`
    // / `Step#A` bodies without the consumer binding `Step`. Binding is an
    // override mechanism, not a requirement.
    let output = graphcal_bin()
        .args([
            "eval",
            &fixture("valid/multi/include_uses_own_index/src/lib/main.gcl"),
        ])
        .output()
        .expect("failed to run graphcal");

    assert!(
        output.status.success(),
        "instantiated include of a library's own index should evaluate: stderr={}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8(output.stdout).unwrap();
    let has = |needle: &str| {
        assert!(
            stdout.lines().any(|l| l.contains(needle)),
            "expected `{needle}` in output:\n{stdout}"
        );
    };
    // scale=10 applied to vals {A:1, B:2}; first = vals[A]*scale; total = sum.
    has("s::scaled[A] = 10");
    has("s::scaled[B] = 20");
    has("s::first     = 10");
    has("s::total     = 30");
}

// --- Partial parameter-binding CLI tests ---

#[test]
fn eval_partial_param_uses_defaults() {
    // A partial --param list falls back to defaults for the remaining params.
    let output = graphcal_bin()
        .args([
            "eval",
            &fixture("valid/rocket.gcl"),
            "--param",
            "isp=450.0 s",
        ])
        .output()
        .expect("failed to run graphcal");

    assert!(
        output.status.success(),
        "partial --param should fall back to defaults: stderr={}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn eval_no_parameter_bindings_uses_defaults_freely() {
    // No CLI parameter bindings at all: defaults are used freely.
    let output = graphcal_bin()
        .args(["eval", &fixture("valid/rocket.gcl")])
        .output()
        .expect("failed to run graphcal");

    assert!(
        output.status.success(),
        "no parameter bindings should use defaults freely: stderr={}",
        String::from_utf8_lossy(&output.stderr)
    );
}

// --- Plot tests (Vega-Lite JSON) ---

fn parse_plot_json_stdout(stdout: &str) -> serde_json::Value {
    let json: serde_json::Value = serde_json::from_str(stdout).unwrap_or_else(|err| {
        panic!("expected --plot json stdout to be only JSON: {err}: {stdout}")
    });
    assert!(
        json.is_array(),
        "expected --plot json stdout to be a top-level array: {stdout}"
    );
    json
}

#[test]
fn eval_plot_json_output() {
    let output = graphcal_bin()
        .args(["eval", &fixture("valid/plot_basic.gcl"), "--plot", "json"])
        .output()
        .expect("failed to run graphcal");

    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8(output.stdout).unwrap();
    let _json = parse_plot_json_stdout(&stdout);
    // Vega-Lite specs: "mark": "line" and "mark": "bar"
    assert!(
        stdout.contains("\"mark\": \"line\""),
        "expected line mark in Vega-Lite JSON: {stdout}"
    );
    assert!(
        stdout.contains("\"mark\": \"bar\""),
        "expected bar mark in Vega-Lite JSON: {stdout}"
    );
    assert!(
        stdout.contains("vega-lite"),
        "expected Vega-Lite $schema: {stdout}"
    );
}

#[test]
fn eval_plot_json_suppresses_normal_eval_output_even_with_json_format() {
    let output = graphcal_bin()
        .args([
            "eval",
            &fixture("valid/plot_basic.gcl"),
            "--format",
            "json",
            "--plot",
            "json",
        ])
        .output()
        .expect("failed to run graphcal");

    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8(output.stdout).unwrap();
    let json = parse_plot_json_stdout(&stdout);
    assert!(
        json.get("param").is_none() && json.get("node").is_none(),
        "--plot json should print only the plot array, not eval JSON: {stdout}"
    );
}

/// CLI-5: `--plot json` reserves stdout for the figure array, but failing
/// nodes and assertions must still explain the non-zero exit on stderr.
#[test]
fn eval_plot_json_reports_failures_on_stderr() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("failing.gcl");
    std::fs::write(
        &file,
        "pub index Step = { A, B };\n\
         node y: Dimensionless[Step] = { Step#A: 1.0, Step#B: 2.0 };\n\
         plot curve = { mark: bar, encode: { x: for s: Step { s }, y: for s: Step { @y[s] } } };\n\
         assert never = 1.0 > 2.0;\n\
         node bad: Dimensionless = 1.0 / 0.0;\n",
    )
    .unwrap();

    let output = graphcal_bin()
        .args(["eval", file.to_str().unwrap(), "--plot", "json"])
        .output()
        .expect("failed to run graphcal");

    assert_eq!(output.status.code(), Some(1));
    let stdout = String::from_utf8(output.stdout).unwrap();
    let _json = parse_plot_json_stdout(&stdout);
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(
        stderr.contains("bad = ERROR: division by zero"),
        "expected the failing node on stderr: {stderr}"
    );
    assert!(
        stderr.contains("never  FAIL"),
        "expected the failing assertion on stderr: {stderr}"
    );
}

#[test]
fn eval_plot_scatter_json() {
    let output = graphcal_bin()
        .args(["eval", &fixture("valid/plot_scatter.gcl"), "--plot", "json"])
        .output()
        .expect("failed to run graphcal");

    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(
        stdout.contains("\"mark\": \"point\""),
        "expected point mark for scatter: {stdout}"
    );
}

#[test]
fn eval_plot_line_json() {
    let output = graphcal_bin()
        .args(["eval", &fixture("valid/plot_line.gcl"), "--plot", "json"])
        .output()
        .expect("failed to run graphcal");

    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(
        stdout.contains("\"mark\": \"line\""),
        "expected line mark: {stdout}"
    );

    // Coordinate-index data must plot as numeric values, not positional "#N"
    // variant labels (#839).
    let json = parse_plot_json_stdout(&stdout);
    let spec = &json[0]["spec"];
    assert_eq!(
        spec["encoding"]["x"]["type"].as_str(),
        Some("quantitative"),
        "expected quantitative x for coordinate-index data: {stdout}"
    );
    let values = spec["data"]["values"]
        .as_array()
        .expect("expected data values array");
    assert_eq!(values.len(), 5, "expected 5 time steps: {stdout}");
    assert_eq!(
        values[1]["x"].as_f64(),
        Some(0.5),
        "expected the second time step value 0.5 s: {stdout}"
    );
}

#[test]
fn eval_plot_display_units_scale_scalar_and_indexed_data() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("display_units.gcl");
    std::fs::write(
        &file,
        "index Sample = { A, B };\n\
         node speed: Velocity[Sample] = { Sample#A: 10.0 m/s, Sample#B: 20.0 m/s };\n\
         node distance: Length[Sample] = { Sample#A: 1000.0 m, Sample#B: 2000.0 m };\n\
         node reference_distance: Length = 3000.0 m;\n\
         pub plot converted = {\n\
             mark: line,\n\
             encode: {\n\
                 x: for sample: Sample { @speed[sample] -> km/h },\n\
                 y: for sample: Sample { @distance[sample] -> km },\n\
                 color: @reference_distance -> km,\n\
             },\n\
             y_label: \"Custom distance\",\n\
         };\n",
    )
    .unwrap();

    let output = graphcal_bin()
        .args(["eval", file.to_str().unwrap(), "--plot", "json"])
        .output()
        .expect("failed to run graphcal");

    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8(output.stdout).unwrap();
    let json = parse_plot_json_stdout(&stdout);
    let spec = &json[0]["spec"];
    let values = spec["data"]["values"]
        .as_array()
        .expect("expected data values array");
    assert_eq!(values[0]["x"].as_f64(), Some(36.0));
    assert_eq!(values[1]["x"].as_f64(), Some(72.0));
    assert_eq!(values[0]["y"].as_f64(), Some(1.0));
    assert_eq!(values[1]["y"].as_f64(), Some(2.0));
    assert_eq!(values[0]["color"].as_f64(), Some(3.0));
    assert_eq!(values[1]["color"].as_f64(), Some(3.0));
    assert_eq!(
        spec["encoding"]["x"]["title"].as_str(),
        Some("Velocity (km/h)")
    );
    assert_eq!(
        spec["encoding"]["y"]["title"].as_str(),
        Some("Custom distance"),
        "an explicit label must not change the converted y data"
    );
}

#[test]
fn eval_plot_display_units_resolve_imported_declarations() {
    let dir = tempfile::tempdir().unwrap();
    let root_dir = dir.path().join("src/plot_import");
    std::fs::create_dir_all(&root_dir).unwrap();
    std::fs::write(
        dir.path().join("graphcal.toml"),
        "[package]\nname = \"plot_import\"\n",
    )
    .unwrap();
    std::fs::write(
        root_dir.join("data.gcl"),
        "pub index Sample = { A, B };\n\
         pub const unit display_speed: Velocity = 1.0 km/h;\n\
         pub const node speed: Velocity[Sample] = {\n\
             Sample#A: 10.0 m/s,\n\
             Sample#B: 20.0 m/s,\n\
         };\n",
    )
    .unwrap();
    let main = root_dir.join("main.gcl");
    std::fs::write(
        &main,
        "import plot_import.data as data;\n\
         pub plot imported = {\n\
             mark: line,\n\
             encode: {\n\
                 x: for sample: data::Sample {\n\
                     @data::speed[sample] -> data::display_speed\n\
                 },\n\
                 y: for sample: data::Sample { @data::speed[sample] -> km/h },\n\
             },\n\
         };\n",
    )
    .unwrap();

    let output = graphcal_bin()
        .args(["eval", main.to_str().unwrap(), "--plot", "json"])
        .output()
        .expect("failed to run graphcal");

    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8(output.stdout).unwrap();
    let json = parse_plot_json_stdout(&stdout);
    let spec = &json[0]["spec"];
    let values = spec["data"]["values"]
        .as_array()
        .expect("expected data values array");
    assert_eq!(values[0]["x"].as_f64(), Some(36.0));
    assert_eq!(values[1]["x"].as_f64(), Some(72.0));
    assert_eq!(
        spec["encoding"]["x"]["title"].as_str(),
        Some("Velocity (data::display_speed)")
    );
}

#[test]
fn eval_plot_dynamic_display_unit_failure_is_reported() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("dynamic_display_unit.gcl");
    std::fs::write(
        &file,
        "base dim Money;\n\
         base unit USD: Money;\n\
         param rate: Dimensionless = 0.0;\n\
         unit EUR: Money = (@rate) USD;\n\
         node price: Money = 100.0 USD;\n\
         pub plot prices = {\n\
             mark: point,\n\
             encode: { x: 1.0, y: @price -> EUR },\n\
         };\n",
    )
    .unwrap();

    let output = graphcal_bin()
        .args(["eval", file.to_str().unwrap(), "--plot", "json"])
        .output()
        .expect("failed to run graphcal");

    assert_eq!(
        output.status.code(),
        Some(1),
        "presentation failure stays visible"
    );
    let figures = parse_plot_json_stdout(&String::from_utf8(output.stdout).unwrap());
    assert_eq!(figures[0]["spec"]["data"]["values"][0]["y"], 100.0);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("presentation:")
            && stderr.contains("channel y")
            && stderr.contains("dynamic unit scale must be greater than zero")
            && stderr.contains("SI value retained"),
        "expected the display-unit resolution diagnostic: {stderr}"
    );
}

#[test]
fn eval_plot_bar_json() {
    let output = graphcal_bin()
        .args(["eval", &fixture("valid/plot_bar.gcl"), "--plot", "json"])
        .output()
        .expect("failed to run graphcal");

    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(
        stdout.contains("\"mark\": \"bar\""),
        "expected bar mark: {stdout}"
    );
}

#[test]
fn eval_plot_heatmap_json() {
    let output = graphcal_bin()
        .args(["eval", &fixture("valid/plot_heatmap.gcl"), "--plot", "json"])
        .output()
        .expect("failed to run graphcal");

    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(
        stdout.contains("\"mark\": \"rect\""),
        "expected rect mark for heatmap: {stdout}"
    );

    // The 2D color comprehension drives a Subsystem × OpMode cross product;
    // the 1D x/y channels broadcast across the axis they do not mention
    // (#840).
    let json = parse_plot_json_stdout(&stdout);
    let spec = &json[0]["spec"];
    let values = spec["data"]["values"]
        .as_array()
        .expect("expected data values array");
    assert_eq!(values.len(), 9, "expected 3×3 heat-map cells: {stdout}");
    assert_eq!(values[0]["x"].as_str(), Some("Safe"));
    assert_eq!(values[0]["y"].as_str(), Some("Comms"));
    assert_eq!(values[0]["color"].as_f64(), Some(2.0));
    assert_eq!(values[8]["x"].as_str(), Some("Science"));
    assert_eq!(values[8]["y"].as_str(), Some("Payload"));
    assert_eq!(values[8]["color"].as_f64(), Some(35.0));
    assert_eq!(
        spec["encoding"]["color"]["type"].as_str(),
        Some("quantitative"),
        "color carries the cell values: {stdout}"
    );
}

#[test]
fn eval_plot_mismatched_channel_axes_is_an_error() {
    // Channels over unrelated indexes have no meaningful row pairing; static
    // checking must reject them before evaluation can zip or render rows.
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("mismatch.gcl");
    std::fs::write(
        &file,
        "pub index Step = { A, B, C, D };\n\
         pub index Pair = { L, R };\n\
         param values: Dimensionless[Step] = { Step#A: 1.0, Step#B: 2.0, Step#C: 4.0, Step#D: 8.0 };\n\
         param twos: Dimensionless[Pair] = { Pair#L: 10.0, Pair#R: 20.0 };\n\
         pub plot mismatch = {\n\
             mark: line,\n\
             encode: {\n\
                 x: for s: Step { @values[s] },\n\
                 y: for p: Pair { @twos[p] },\n\
             },\n\
         };\n",
    )
    .unwrap();

    let output = graphcal_bin()
        .args(["eval", file.to_str().unwrap(), "--plot", "json"])
        .output()
        .expect("failed to run graphcal");

    assert!(
        !output.status.success(),
        "mismatched channel axes must fail the run"
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("graphcal::D034")
            && stderr.contains("incompatible index axes")
            && stderr.contains("`x` ranges over `Step`")
            && stderr.contains("`y` ranges over `Pair`"),
        "expected a static axes mismatch report: {stderr}"
    );
    assert!(
        output.stdout.is_empty(),
        "compile failure must not emit plot rows: {}",
        String::from_utf8_lossy(&output.stdout)
    );
}

#[test]
fn eval_plot_indexed_bools_encode_like_unindexed_bools() {
    // Indexed Bool entries must encode as "true"/"false" labels, never as
    // index variant names (#840).
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("flags.gcl");
    std::fs::write(
        &file,
        "pub index Step = { A, B, C };\n\
         param values: Dimensionless[Step] = { Step#A: 1.0, Step#B: 2.0, Step#C: 3.0 };\n\
         node flags: Bool[Step] = for s: Step { @values[s] > 1.5 };\n\
         pub plot p = {\n\
             mark: point,\n\
             encode: { x: for s: Step { @values[s] }, y: for s: Step { @flags[s] } },\n\
         };\n",
    )
    .unwrap();

    let output = graphcal_bin()
        .args(["eval", file.to_str().unwrap(), "--plot", "json"])
        .output()
        .expect("failed to run graphcal");

    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8(output.stdout).unwrap();
    let json = parse_plot_json_stdout(&stdout);
    let values = json[0]["spec"]["data"]["values"]
        .as_array()
        .expect("expected data values array");
    let ys: Vec<&str> = values.iter().map(|v| v["y"].as_str().unwrap()).collect();
    assert_eq!(
        ys,
        ["false", "true", "true"],
        "expected bool labels: {stdout}"
    );
}

#[test]
fn eval_plot_negative_width_is_an_error() {
    // Sizes must be strictly positive; -500 was previously passed straight
    // through to the Vega-Lite spec (#845).
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("neg.gcl");
    std::fs::write(
        &file,
        "pub index Step = { A, B };\n\
         param vals: Dimensionless[Step] = { Step#A: 1.0, Step#B: 2.0 };\n\
         pub plot p = {\n\
             mark: line,\n\
             encode: { x: for s: Step { @vals[s] }, y: for s: Step { @vals[s] } },\n\
             width: -500.0,\n\
         };\n",
    )
    .unwrap();

    let output = graphcal_bin()
        .args(["eval", file.to_str().unwrap(), "--plot", "json"])
        .output()
        .expect("failed to run graphcal");

    assert!(!output.status.success(), "negative width must fail the run");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("`width` must be a positive number"),
        "expected positivity error: {stderr}"
    );
}

#[test]
fn check_rejects_typoed_plot_property() {
    // Mistyped property names must fail `graphcal check`, not vanish (#845).
    // `caption` is deliberately not a misspelling of a real property so the
    // typos pre-commit hook leaves it alone.
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("typo.gcl");
    std::fs::write(
        &file,
        "pub index Step = { A, B };\n\
         param vals: Dimensionless[Step] = { Step#A: 1.0, Step#B: 2.0 };\n\
         pub plot p = {\n\
             mark: line,\n\
             encode: { x: for s: Step { @vals[s] } },\n\
             caption: \"typo\",\n\
         };\n",
    )
    .unwrap();

    let output = graphcal_bin()
        .args(["check", file.to_str().unwrap()])
        .output()
        .expect("failed to run graphcal");

    assert!(
        !output.status.success(),
        "typo'd property must fail graphcal check"
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("caption"),
        "expected the typo'd name in the diagnostic: {stderr}"
    );
}

#[test]
fn eval_plot_no_plots_warns() {
    let output = graphcal_bin()
        .args(["eval", &fixture("valid/rocket.gcl"), "--plot", "json"])
        .output()
        .expect("failed to run graphcal");

    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert_eq!(
        stdout.trim(),
        "[]",
        "expected --plot json stdout to remain valid JSON when no plots exist: {stdout}"
    );
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(
        stderr.contains("no plot declarations found"),
        "expected warning about no plots: {stderr}"
    );
}

// --- Figure tests ---

#[test]
fn eval_figure_basic_json() {
    let output = graphcal_bin()
        .args(["eval", &fixture("valid/figure_basic.gcl"), "--plot", "json"])
        .output()
        .expect("failed to run graphcal");

    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8(output.stdout).unwrap();

    let json = parse_plot_json_stdout(&stdout);
    let arr = json.as_array().expect("expected JSON array");
    // 3 figures: curve_a (standalone), curve_b (standalone), comparison (figure)
    assert_eq!(
        arr.len(),
        3,
        "expected 3 figures (2 standalone + 1 combined): {stdout}"
    );
    assert_eq!(arr[0]["name"].as_str(), Some("curve_a"));
    assert_eq!(arr[1]["name"].as_str(), Some("curve_b"));
    assert_eq!(arr[2]["name"].as_str(), Some("comparison"));

    // Standalone curve_a should have a line mark
    let curve_a_spec = &arr[0]["spec"];
    assert_eq!(
        curve_a_spec["mark"].as_str(),
        Some("line"),
        "expected line mark for curve_a: {curve_a_spec}"
    );

    // Standalone curve_b should have a bar mark
    let bar_spec = &arr[1]["spec"];
    assert_eq!(
        bar_spec["mark"].as_str(),
        Some("bar"),
        "expected bar mark for curve_b: {bar_spec}"
    );

    // Comparison figure should use hconcat with 2 sub-specs
    let comparison_hconcat = arr[2]["spec"]["hconcat"]
        .as_array()
        .expect("expected hconcat array in comparison");
    assert_eq!(
        comparison_hconcat.len(),
        2,
        "expected 2 sub-specs in comparison hconcat"
    );
}

#[test]
fn eval_figure_hidden_json() {
    let output = graphcal_bin()
        .args([
            "eval",
            &fixture("valid/figure_hidden.gcl"),
            "--plot",
            "json",
        ])
        .output()
        .expect("failed to run graphcal");

    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8(output.stdout).unwrap();

    let json = parse_plot_json_stdout(&stdout);
    let arr = json.as_array().expect("expected JSON array");
    // Only 1 figure: comparison (hidden plots suppress standalone output)
    assert_eq!(
        arr.len(),
        1,
        "expected 1 figure (hidden plots suppressed): {stdout}"
    );
    assert_eq!(arr[0]["name"].as_str(), Some("comparison"));

    // The comparison figure should still contain both sub-specs via hconcat
    let comparison_hconcat = arr[0]["spec"]["hconcat"]
        .as_array()
        .expect("expected hconcat array in comparison");
    assert_eq!(
        comparison_hconcat.len(),
        2,
        "expected 2 sub-specs in comparison hconcat even though plots are hidden"
    );
}

#[test]
fn eval_plot_basic_standalone_figures() {
    // plot_basic.gcl has 2 plots, no figures — should produce 2 standalone figures
    let output = graphcal_bin()
        .args(["eval", &fixture("valid/plot_basic.gcl"), "--plot", "json"])
        .output()
        .expect("failed to run graphcal");

    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8(output.stdout).unwrap();

    let json = parse_plot_json_stdout(&stdout);
    let arr = json.as_array().expect("expected JSON array");
    assert_eq!(
        arr.len(),
        2,
        "expected 2 standalone figures from plot_basic.gcl: {stdout}"
    );
    assert_eq!(arr[0]["name"].as_str(), Some("my_line"));
    assert_eq!(arr[1]["name"].as_str(), Some("my_bar"));
}

#[test]
fn eval_plot_datetime_is_temporal_iso8601() {
    // Datetime values must plot as ISO 8601 strings with temporal encoding,
    // not nominal hifitime display strings (#846).
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("dt.gcl");
    std::fs::write(
        &file,
        "node t0: Datetime = datetime(\"2026-01-01T00:00:00Z\");\n\
         pub plot dt = {\n\
             mark: point,\n\
             encode: { x: @t0, y: 1.0 },\n\
         };\n",
    )
    .unwrap();

    let output = graphcal_bin()
        .args(["eval", file.to_str().unwrap(), "--plot", "json"])
        .output()
        .expect("failed to run graphcal");

    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8(output.stdout).unwrap();
    let json = parse_plot_json_stdout(&stdout);
    let spec = &json[0]["spec"];
    assert_eq!(
        spec["encoding"]["x"]["type"].as_str(),
        Some("temporal"),
        "expected temporal x encoding for Datetime: {stdout}"
    );
    assert_eq!(
        spec["data"]["values"][0]["x"].as_str(),
        Some("2026-01-01T00:00:00Z"),
        "expected RFC 3339 datetime string: {stdout}"
    );
}

#[test]
fn eval_plot_failure_reported_on_stderr() {
    // A plot skipped because a plotted node failed must be reported with the
    // plot name and root cause, not hidden behind "no plot declarations
    // found" (#842).
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("div.gcl");
    std::fs::write(
        &file,
        "pub index Step = { A, B, C };\n\
         param values: Dimensionless[Step] = { Step#A: 1.0, Step#B: 0.0, Step#C: 4.0 };\n\
         node inv: Dimensionless[Step] = for s: Step { 1.0 / @values[s] };\n\
         pub plot p = {\n\
             mark: line,\n\
             encode: { x: for s: Step { @values[s] }, y: for s: Step { @inv[s] } },\n\
         };\n",
    )
    .unwrap();

    let output = graphcal_bin()
        .args(["eval", file.to_str().unwrap(), "--plot", "json"])
        .output()
        .expect("failed to run graphcal");

    // The node error still drives the exit code.
    assert!(!output.status.success(), "expected exit code 1");
    // Stdout keeps the JSON contract: a single valid (empty) array.
    let stdout = String::from_utf8(output.stdout).unwrap();
    let json = parse_plot_json_stdout(&stdout);
    assert_eq!(json.as_array().map(Vec::len), Some(0));

    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("plot `p` not rendered"),
        "expected skipped-plot report naming the plot: {stderr}"
    );
    assert!(
        stderr.contains("inv"),
        "expected the failed dependency to be named: {stderr}"
    );
    assert!(
        stderr.contains("division by zero"),
        "expected the root cause in the report: {stderr}"
    );
    assert!(
        !stderr.contains("no plot declarations found"),
        "a plot declaration exists; the no-plots warning is misleading: {stderr}"
    );
}

#[test]
fn eval_plot_html_file_output() {
    // --plot <path>.html writes the self-contained HTML page to that path (#848)
    let dir = tempfile::tempdir().unwrap();
    let out_path = dir.path().join("plots.html");

    let output = graphcal_bin()
        .args([
            "eval",
            &fixture("valid/plot_basic.gcl"),
            "--plot",
            out_path.to_str().unwrap(),
        ])
        .output()
        .expect("failed to run graphcal");

    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let html = std::fs::read_to_string(&out_path).expect("expected HTML file to be written");
    assert!(
        html.contains("vegaEmbed"),
        "expected Vega-Embed HTML page: {html}"
    );
    // The page inlines the vendored Vega bundles: no network dependency, so it
    // renders offline and from `file://` paths.
    assert!(
        !html.contains("cdn.jsdelivr.net"),
        "expected a self-contained page without CDN script references"
    );
    // Normal evaluation output still goes to stdout in HTML file mode.
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(
        !stdout.trim().is_empty(),
        "expected normal eval output on stdout in HTML file mode"
    );
}

#[test]
fn eval_plot_html_file_with_no_plot_declarations_warns_and_writes_nothing() {
    // A plot-less model in HTML mode warns and succeeds; no artifact appears
    // and the run must not be treated as a plot failure.
    let dir = tempfile::tempdir().unwrap();
    let model = write_temp_file(
        dir.path(),
        "plain.gcl",
        "param x: Dimensionless = 1.0;\nnode y: Dimensionless = @x;\n",
    );
    let out_path = dir.path().join("plots.html");

    let output = graphcal_bin()
        .args(["eval"])
        .arg(&model)
        .args(["--plot"])
        .arg(&out_path)
        .output()
        .expect("failed to run graphcal");
    assert!(
        output.status.success(),
        "a plot-less model must not fail HTML plot mode; stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("no plot declarations found"),
        "stderr: {stderr}"
    );
    assert!(!out_path.exists());
}

#[test]
fn eval_plot_html_file_with_only_hidden_plots_fails_without_artifact() {
    // All-hidden plots leave nothing displayable: exit 1 and, critically,
    // no HTML artifact — an empty page must not masquerade as plot output.
    let dir = tempfile::tempdir().unwrap();
    let model = write_temp_file(
        dir.path(),
        "hidden.gcl",
        "#[hidden]\nplot p = { mark: line, encode: { x: 1.0, y: 2.0 } };\nnode y: Dimensionless = 1.0;\n",
    );
    let out_path = dir.path().join("plots.html");

    let output = graphcal_bin()
        .args(["eval"])
        .arg(&model)
        .args(["--plot"])
        .arg(&out_path)
        .output()
        .expect("failed to run graphcal");
    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("no displayed plots to render"),
        "stderr: {stderr}"
    );
    assert!(!out_path.exists());
}

/// Run `graphcal eval FIXTURE --plot <dir>/out.svg EXTRA...`, returning the
/// process output and the SVG path.
fn eval_plot_svg(
    fixture_name: &str,
    extra: &[&str],
) -> (std::process::Output, PathBuf, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let out_path = dir.path().join("out.svg");
    let output = graphcal_bin()
        .args(["eval", &fixture(fixture_name), "--plot"])
        .arg(&out_path)
        .args(extra)
        .output()
        .expect("failed to run graphcal");
    (output, out_path, dir)
}

#[test]
fn eval_plot_svg_writes_the_only_displayed_figure() {
    // figure_hidden.gcl displays only the `comparison` figure.
    let (output, out_path, _dir) = eval_plot_svg("valid/figure_hidden.gcl", &[]);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "stderr: {stderr}");
    assert!(
        stderr.contains("wrote figure `comparison`"),
        "stderr: {stderr}"
    );
    let svg = std::fs::read_to_string(&out_path).expect("expected SVG file to be written");
    assert!(
        svg.starts_with("<svg xmlns=\"http://www.w3.org/2000/svg\""),
        "{svg}"
    );
    assert!(
        !svg.contains("<script"),
        "SVG must not need JavaScript: {svg}"
    );
}

#[test]
fn eval_plot_svg_with_several_figures_requires_a_figure_name() {
    let (output, out_path, _dir) = eval_plot_svg("valid/figure_basic.gcl", &[]);
    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains(
            "3 figures are displayed; choose one with `--figure <NAME>` \
             (available: `curve_a`, `curve_b`, `comparison`)"
        ),
        "stderr: {stderr}"
    );
    assert!(!out_path.exists());
}

#[test]
fn eval_plot_svg_writes_the_named_figure() {
    let (output, out_path, _dir) =
        eval_plot_svg("valid/figure_basic.gcl", &["--figure", "curve_b"]);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "stderr: {stderr}");
    let svg = std::fs::read_to_string(&out_path).expect("expected SVG file to be written");
    assert!(
        svg.contains("Values Plus One"),
        "expected curve_b's title: {svg}"
    );
    assert!(
        !svg.contains("Values Squared"),
        "expected only curve_b: {svg}"
    );
}

#[test]
fn eval_plot_svg_rejects_an_unknown_figure_name() {
    let (output, out_path, _dir) = eval_plot_svg("valid/figure_basic.gcl", &["--figure", "nope"]);
    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("no displayed figure named `nope`"),
        "stderr: {stderr}"
    );
    assert!(!out_path.exists());
}

#[test]
fn eval_plot_figure_is_rejected_for_multi_figure_outputs() {
    let output = graphcal_bin()
        .args([
            "eval",
            &fixture("valid/figure_basic.gcl"),
            "--plot",
            "json",
            "--figure",
            "comparison",
        ])
        .output()
        .expect("failed to run graphcal");
    assert_eq!(output.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("`--figure` applies only to `--plot FILE.svg`"),
        "stderr: {stderr}"
    );
}

#[test]
fn eval_plot_rejects_non_html_path() {
    // Anything that is not browser/json/*.html is a CLI argument error (#848)
    let output = graphcal_bin()
        .args([
            "eval",
            &fixture("valid/plot_basic.gcl"),
            "--plot",
            "out.png",
        ])
        .output()
        .expect("failed to run graphcal");

    assert!(!output.status.success(), "expected argument parse failure");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("expected `browser`, `json`, or a path ending in `.html` or `.svg`"),
        "expected helpful --plot error message, got: {stderr}"
    );
}

// --- Unit definitions referencing imported units (#822) ---

#[test]
fn eval_unit_def_from_module_import() {
    let output = graphcal_bin()
        .args([
            "eval",
            &fixture("valid/multi/unit_def_from_import/src/app/main.gcl"),
        ])
        .output()
        .expect("failed to run graphcal");

    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8(output.stdout).unwrap();
    // halfmile = 0.5 u.mile, so 1609.344 m converts to 2 halfmile.
    assert!(
        stdout
            .lines()
            .any(|l| l.contains('b') && l.contains("2 halfmile")),
        "expected `b = 2 halfmile` in output: {stdout}"
    );
}

#[test]
fn eval_unit_def_from_selective_import() {
    let output = graphcal_bin()
        .args([
            "eval",
            &fixture("valid/multi/unit_def_from_import_selective/src/app/main.gcl"),
        ])
        .output()
        .expect("failed to run graphcal");

    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(
        stdout
            .lines()
            .any(|l| l.contains('b') && l.contains("2 halfmile")),
        "expected `b = 2 halfmile` in output: {stdout}"
    );
}

// --- Dynamic units retain concrete include-instance identity (#1517) ---

#[test]
fn include_accepts_a_dynamic_unit_namespace() {
    for fixture_path in [
        "valid/multi/dynamic_unit_include/src/app/main.gcl",
        "valid/multi/dynamic_unit_include_selective/src/app/main.gcl",
    ] {
        let output = graphcal_bin()
            .args(["check", &fixture(fixture_path)])
            .output()
            .expect("failed to run graphcal");

        assert!(
            output.status.success(),
            "fixture unexpectedly failed: {fixture_path}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
}

// --- Dynamic units ---

#[test]
fn eval_dynamic_units() {
    let output = graphcal_bin()
        .args(["eval", &fixture("valid/dynamic_units.gcl")])
        .output()
        .expect("failed to run graphcal");

    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8(output.stdout).unwrap();

    // price_eur = 100 EUR (100 * 1.08 = 108 USD in SI)
    assert!(stdout.contains("price_eur"), "missing price_eur");
    assert!(stdout.contains("EUR"), "missing EUR unit");

    // price_usd = 108 USD
    assert!(stdout.contains("price_usd"), "missing price_usd");
    assert!(stdout.contains("108"), "expected 108 USD");

    // total = 158 USD (108 + 50)
    assert!(stdout.contains("total"), "missing total");
    assert!(stdout.contains("158"), "expected 158 USD");
}

#[test]
fn eval_dynamic_units_with_parameter_binding() {
    let output = graphcal_bin()
        .args([
            "eval",
            &fixture("valid/dynamic_units.gcl"),
            "--param",
            "usd_per_eur=1.20",
        ])
        .output()
        .expect("failed to run graphcal");

    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8(output.stdout).unwrap();

    // With usd_per_eur=1.20: price_eur = 100 * 1.20 = 120 USD
    assert!(stdout.contains("120"), "expected 120 USD for price_usd");

    // total = 120 + 50 = 170 USD
    assert!(stdout.contains("170"), "expected 170 USD for total");
}

// ---------------------------------------------------------------------------
// Invariant: any fixture that fails `check` must also fail `eval`.
// `eval` runs the static check pipeline as its first stage, so this is
// currently maintained only by call-order in the CLI. If a future refactor
// lets `eval` skip part of the check pipeline, this test surfaces the
// regression rather than letting check-level diagnostics be silently
// bypassed.
// ---------------------------------------------------------------------------

fn collect_entry_points(dir: &Path, out: &mut Vec<PathBuf>) {
    let mut local_gcls: Vec<PathBuf> = Vec::new();
    let mut subdirs: Vec<PathBuf> = Vec::new();
    let mut has_main = false;
    for entry in std::fs::read_dir(dir).expect("read fixture dir") {
        let entry = entry.expect("dir entry");
        let path = entry.path();
        if path.is_dir() {
            subdirs.push(path);
        } else if path.is_file() && path.extension().is_some_and(|e| e == "gcl") {
            if path.file_name().is_some_and(|n| n == "main.gcl") {
                has_main = true;
            }
            local_gcls.push(path);
        } else {
            // skip non-gcl files (e.g. graphcal.toml, *.json fixtures)
        }
    }
    if has_main {
        out.extend(
            local_gcls
                .into_iter()
                .filter(|p| p.file_name().is_some_and(|n| n == "main.gcl")),
        );
    } else {
        out.extend(local_gcls);
    }
    subdirs.sort();
    for d in subdirs {
        collect_entry_points(&d, out);
    }
}

fn fixture_entry_points() -> Vec<PathBuf> {
    fixture_entry_points_by_category()
        .into_iter()
        .map(|(_, path)| path)
        .collect()
}

/// Collect `(category, entry_path)` pairs for every fixture entry point under
/// `tests/fixtures/{valid,valid_library,runtime_error,invalid}`, sorted by
/// path.
fn fixture_entry_points_by_category() -> Vec<(&'static str, PathBuf)> {
    let root = fixtures_root();
    let mut entries: Vec<(&'static str, PathBuf)> = Vec::new();
    for cat in ["valid", "valid_library", "runtime_error", "invalid"] {
        let mut cat_entries = Vec::new();
        collect_entry_points(&root.join(cat), &mut cat_entries);
        for path in cat_entries {
            entries.push((cat, path));
        }
    }
    entries.sort_by(|a, b| a.1.cmp(&b.1));
    entries
}

#[test]
fn check_failure_implies_eval_failure() {
    let entries = fixture_entry_points();
    assert!(
        entries.len() >= 100,
        "found only {} entry points",
        entries.len()
    );

    let root = fixtures_root();
    let mut violations: Vec<String> = Vec::new();
    for path in &entries {
        let check = graphcal_bin()
            .args(["check", path.to_str().unwrap()])
            .output()
            .expect("graphcal check failed to spawn");
        if check.status.success() {
            continue;
        }
        let eval = graphcal_bin()
            .args(["eval", path.to_str().unwrap()])
            .output()
            .expect("graphcal eval failed to spawn");
        if eval.status.success() {
            let rel = path.strip_prefix(&root).unwrap_or(path);
            violations.push(format!(
                "{}: check exit={:?}, eval exit={:?}",
                rel.display(),
                check.status.code(),
                eval.status.code()
            ));
        }
    }

    assert!(
        violations.is_empty(),
        "{} fixture(s) failed `check` but passed `eval` — invariant violated:\n{}",
        violations.len(),
        violations.join("\n")
    );
}

// ---------------------------------------------------------------------------
// Categorization: each fixture must live under the directory whose name
// matches its actual `check`/`eval` outcome:
//   tests/fixtures/valid/         → check passes, eval passes
//   tests/fixtures/valid_library/ → check passes (eval may pass or fail —
//                                   library files aren't designed to be
//                                   evaluated standalone, so eval result is
//                                   not load-bearing for this category)
//   tests/fixtures/runtime_error/ → check passes, eval fails
//   tests/fixtures/invalid/       → check fails
// Without this guard, fixtures can drift into the wrong bucket as language
// semantics change, silently weakening the implicit contract that snapshot
// and integration tests rely on.
// ---------------------------------------------------------------------------

/// Fixtures that are placed in the wrong category but kept there because
/// the source-of-truth intent matters more than the current `check`/`eval`
/// outcome. Each entry MUST carry a tracking issue so the allowlist shrinks
/// over time.
///
/// Format: `(relative_path, expected_category, actual_category, reason)`.
const KNOWN_MISCLASSIFIED: &[(&str, &str, &str, &str)] = &[];

/// Outcomes that a fixture's directory placement can accept. `valid_library`
/// is intentionally lenient on `eval` — see the comment block above.
fn category_accepts(expected: &str, actual: &str) -> bool {
    match expected {
        "valid_library" => actual == "valid" || actual == "runtime_error",
        _ => expected == actual,
    }
}

#[test]
fn fixtures_match_their_category() {
    let entries = fixture_entry_points_by_category();
    assert!(
        entries.len() >= 100,
        "found only {} entry points",
        entries.len()
    );

    let root = fixtures_root();
    let mut new_violations: Vec<String> = Vec::new();
    let mut stale_allowlist: Vec<String> = Vec::new();
    for (expected, path) in &entries {
        let check = graphcal_bin()
            .args(["check", path.to_str().unwrap()])
            .output()
            .expect("graphcal check failed to spawn");
        let actual = if check.status.success() {
            let eval = graphcal_bin()
                .args(["eval", path.to_str().unwrap()])
                .output()
                .expect("graphcal eval failed to spawn");
            if eval.status.success() {
                "valid"
            } else {
                "runtime_error"
            }
        } else {
            "invalid"
        };
        let rel = path.strip_prefix(&root).unwrap_or(path);
        let rel_str = rel.to_string_lossy().replace('\\', "/");
        let allowlisted = KNOWN_MISCLASSIFIED
            .iter()
            .find(|(p, _, _, _)| *p == rel_str);
        let accepted = category_accepts(expected, actual);
        match (accepted, allowlisted) {
            (true, None) => {}
            (true, Some((_, _, _, reason))) => {
                stale_allowlist.push(format!("{rel_str}: now categorized correctly ({reason})"));
            }
            (false, Some((_, exp, act, _))) if expected == exp && actual == *act => {}
            (false, Some((_, exp, act, _))) => {
                new_violations.push(format!(
                    "{rel_str}: allowlist says expected `{exp}` actual `{act}`, \
                     but observed expected `{expected}` actual `{actual}`"
                ));
            }
            (false, None) => {
                new_violations.push(format!(
                    "{rel_str}: expected `{expected}`, actual `{actual}`"
                ));
            }
        }
    }

    assert!(
        new_violations.is_empty(),
        "{} fixture(s) misclassified — move each to the matching directory, \
         fix the underlying regression, or add to KNOWN_MISCLASSIFIED with a \
         tracking note:\n{}",
        new_violations.len(),
        new_violations.join("\n")
    );
    assert!(
        stale_allowlist.is_empty(),
        "{} fixture(s) on KNOWN_MISCLASSIFIED now match their category — \
         remove them from the allowlist:\n{}",
        stale_allowlist.len(),
        stale_allowlist.join("\n")
    );
}

// ---------------------------------------------------------------------------
// Eval-idempotence: `graphcal format` must preserve `graphcal eval` output
// for every `valid/` fixture.
//
// The existing `idempotent_*` macros only check `format(format(x)) ==
// format(x)`; they happily accept a formatter that consistently changes
// semantics (issue #575 was exactly that). This stronger property test
// guards against any future paren-elision regression.
// ---------------------------------------------------------------------------

/// Walk up from `entry` until we hit either a directory containing
/// `graphcal.toml` (the package root for multi-file fixtures) or the
/// `valid/` parent (single-file fixture). Returns `(root_path,
/// entry_relative_to_root)` so the caller can mirror the structure into
/// a temp dir and re-run `graphcal eval` against the same logical entry.
fn fixture_format_scope(entry: &Path) -> (PathBuf, PathBuf) {
    let valid_root = fixtures_root().join("valid");
    let mut dir = entry.parent().expect("entry has parent").to_path_buf();
    while dir != valid_root {
        if dir.join("graphcal.toml").exists() {
            let rel = entry.strip_prefix(&dir).unwrap().to_path_buf();
            return (dir, rel);
        }
        let Some(parent) = dir.parent() else {
            break;
        };
        if parent == valid_root {
            // Single-file or single-dir fixture sitting directly under valid/.
            let rel = entry.strip_prefix(&dir).unwrap().to_path_buf();
            return (dir, rel);
        }
        dir = parent.to_path_buf();
    }
    // Single file directly under valid/.
    (
        entry.to_path_buf(),
        PathBuf::from(entry.file_name().unwrap()),
    )
}

fn copy_dir_recursive(src: &Path, dst: &Path) {
    std::fs::create_dir_all(dst).expect("create dst dir");
    for entry in std::fs::read_dir(src).expect("read src dir") {
        let entry = entry.expect("dir entry");
        let path = entry.path();
        let target = dst.join(path.file_name().unwrap());
        if path.is_dir() {
            copy_dir_recursive(&path, &target);
        } else {
            std::fs::copy(&path, &target).expect("copy file");
        }
    }
}

#[test]
fn eval_idempotent_under_format() {
    let entries = fixture_entry_points_by_category();
    let valid_entries: Vec<&PathBuf> = entries
        .iter()
        .filter_map(|(cat, p)| (*cat == "valid").then_some(p))
        .collect();
    assert!(
        valid_entries.len() >= 40,
        "expected many valid entry points, got {}",
        valid_entries.len()
    );

    let temp_root = std::env::temp_dir().join("graphcal_eval_idempotent");
    let _ = std::fs::remove_dir_all(&temp_root);
    std::fs::create_dir_all(&temp_root).expect("create temp root");

    let mut failures: Vec<String> = Vec::new();
    for (idx, entry) in valid_entries.iter().enumerate() {
        let original = graphcal_bin()
            .args(["eval", entry.to_str().unwrap()])
            .output()
            .expect("eval original");
        if !original.status.success() {
            // `valid` fixtures should eval cleanly; if not, the
            // categorization test catches it. Skip here so this property
            // test stays focused on its own invariant.
            continue;
        }

        let (scope_root, entry_rel) = fixture_format_scope(entry);
        let target_root = temp_root.join(format!("scope_{idx}"));
        let _ = std::fs::remove_dir_all(&target_root);
        if scope_root.is_file() {
            std::fs::create_dir_all(&target_root).expect("create scope dir");
            let target_file = target_root.join(scope_root.file_name().unwrap());
            std::fs::copy(&scope_root, &target_file).expect("copy single-file scope");
        } else {
            copy_dir_recursive(&scope_root, &target_root);
        }

        let format_target = if scope_root.is_file() {
            target_root.join(scope_root.file_name().unwrap())
        } else {
            target_root.clone()
        };
        let format_out = graphcal_bin()
            .args(["format", format_target.to_str().unwrap()])
            .output()
            .expect("graphcal format");
        if !format_out.status.success() {
            failures.push(format!(
                "{}: format failed: {}",
                entry.display(),
                String::from_utf8_lossy(&format_out.stderr)
            ));
            continue;
        }

        let new_entry = if scope_root.is_file() {
            target_root.join(scope_root.file_name().unwrap())
        } else {
            target_root.join(&entry_rel)
        };
        let after = graphcal_bin()
            .args(["eval", new_entry.to_str().unwrap()])
            .output()
            .expect("eval formatted");
        if !after.status.success() {
            failures.push(format!(
                "{}: eval-after-format failed: {}",
                entry.display(),
                String::from_utf8_lossy(&after.stderr)
            ));
            continue;
        }

        if original.stdout != after.stdout {
            failures.push(format!(
                "{}: eval output diverged after format",
                entry.display()
            ));
        }
    }

    let _ = std::fs::remove_dir_all(&temp_root);
    assert!(
        failures.is_empty(),
        "{} fixture(s) had eval output that differs after `graphcal format` \
         — formatter is not eval-idempotent:\n{}",
        failures.len(),
        failures.join("\n")
    );
}

// ---------------------------------------------------------------------------
// Invariant: every fixture we intend to be well-formed is already canonically
// formatted.
//
// The per-fixture `format_check_*` tests above only cover a hand-maintained
// list, so a newly added fixture in unformatted shape slips through. This test
// auto-discovers the `valid`/`valid_library`/`runtime_error` trees using the
// same `format::collect_gcl_files` walk and `format::format_status` decision
// the CLI uses, so there is nothing to keep in sync — and no process to spawn.
//
// `invalid/` is intentionally excluded: those fixtures exist to be rejected,
// and keeping them canonically formatted is not an invariant we want (some
// don't even parse). A `FormatStatus::Error` from this set would therefore be
// a fixture in the wrong directory, so we treat it as a violation too.
// ---------------------------------------------------------------------------

#[test]
fn well_formed_fixtures_are_formatted() {
    use graphcal::format::{FormatStatus, collect_gcl_files, format_status};

    let root = fixtures_root();
    let mut files = Vec::new();
    for category in ["valid", "valid_library", "runtime_error"] {
        let (mut found, failures) = collect_gcl_files(&root.join(category)).into_parts();
        assert!(failures.is_none(), "fixture discovery must be complete");
        files.append(&mut found);
    }
    assert!(
        files.len() >= 100,
        "expected to discover the well-formed fixture tree, found only {} files",
        files.len()
    );

    let mut violations: Vec<String> = Vec::new();
    for file in &files {
        let source = std::fs::read_to_string(file).expect("read fixture");
        let rel = file.strip_prefix(&root).unwrap_or(file).display();
        match format_status(&source) {
            FormatStatus::Unchanged => {}
            FormatStatus::Changed(_) => {
                violations.push(format!("{rel}: not canonically formatted"));
            }
            FormatStatus::Error(e) => {
                violations.push(format!("{rel}: does not parse ({e}) — belongs in invalid/"));
            }
        }
    }

    assert!(
        violations.is_empty(),
        "{} well-formed fixture(s) failed the formatting invariant — run \
         `graphcal format tests/fixtures`:\n{}",
        violations.len(),
        violations.join("\n")
    );
}

#[test]
fn check_rejects_empty_required_bracket_and_angle_lists() {
    let dir = tempfile::tempdir().unwrap();
    let cases = [
        ("indexed-type", "param value: Dimensionless[];\n"),
        ("type-arguments", "param value: Wrapper<>;\n"),
        (
            "call-arguments",
            "node value: Dimensionless = sqrt<>(4.0);\n",
        ),
        ("generic-parameters", "type Marker<> { Marker }\n"),
        ("index-access", "node value: Dimensionless = @values[];\n"),
    ];

    for (name, source) in cases {
        let path = write_temp_file(dir.path(), &format!("{name}.gcl"), source);
        let output = graphcal_bin()
            .args(["check", path.to_str().unwrap()])
            .output()
            .expect("failed to run graphcal check");
        assert!(
            !output.status.success(),
            "empty {name} list must be rejected"
        );
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            stderr.contains("graphcal::P001"),
            "empty {name} list must fail during parsing: {stderr}"
        );
    }
}

#[test]
fn check_accepts_non_empty_required_bracket_and_angle_lists() {
    let dir = tempfile::tempdir().unwrap();
    let source = "\
pub index I = { Only };
pub type Wrapper<D: Dim> { Wrapper(value: D) }
param values: Dimensionless[I] = { I#Only: 1.0 };
node picked: Dimensionless = @values[I#Only];
param wrapped: Wrapper<Dimensionless> = Wrapper<Dimensionless>(value: 1.0);
node time: Datetime<TT> = epoch<TT>(\"2024-11-05T12:00:00\");
";
    let path = write_temp_file(dir.path(), "non-empty-lists.gcl", source);
    let output = graphcal_bin()
        .args(["check", path.to_str().unwrap()])
        .output()
        .expect("failed to run graphcal check");
    assert!(
        output.status.success(),
        "valid non-empty lists must continue to check: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn format_check_fails_on_unparsable_file() {
    // Regression: `graphcal format --check` exited 0 when a file failed to
    // parse — CI passed silently on syntactically broken files while
    // `graphcal check` on the same file failed.
    let dir = tempfile::tempdir().unwrap();
    let path = write_temp_file(dir.path(), "broken.gcl", "node x: = ;\n");

    let output = graphcal_bin()
        .args(["format", "--check", path.to_str().unwrap()])
        .output()
        .expect("failed to run graphcal");
    assert!(
        !output.status.success(),
        "format --check must fail on a parse error"
    );

    // Plain `format` must also report failure.
    let output = graphcal_bin()
        .args(["format", path.to_str().unwrap()])
        .output()
        .expect("failed to run graphcal");
    assert!(
        !output.status.success(),
        "format must fail on a parse error"
    );
}

fn dot_statement_id_for_label<'a>(dot: &'a str, label_prefix: &str) -> &'a str {
    let marker = format!("label=\"{label_prefix}");
    dot.lines()
        .find(|line| line.contains(&marker))
        .and_then(|line| line.split('"').nth(1))
        .unwrap_or_else(|| panic!("DOT statement with label prefix `{label_prefix}`:\n{dot}"))
}

#[test]
fn graph_rocket_flat_dot_output() {
    let output = graphcal_bin()
        .args(["graph", &fixture("valid/rocket.gcl"), "--view", "flat"])
        .output()
        .expect("failed to run graphcal");

    assert!(output.status.success());

    // The experimental notice goes to stderr; stdout must stay a clean pipe
    // into `dot`.
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(
        stderr.contains("`graphcal graph` is experimental"),
        "expected experimental warning on stderr: {stderr}"
    );

    let stdout = String::from_utf8(output.stdout).unwrap();
    assert_eq!(
        stdout,
        r#"digraph graphcal {
    rankdir=LR;
    node [fontname="Helvetica,Arial,sans-serif"];
    "n0" [label="dry_mass\nMass", shape=ellipse];
    "n1" [label="fuel_mass\nMass", shape=ellipse];
    "n2" [label="isp\nTime", shape=ellipse];
    "n3" [label="g0\nAcceleration", shape=box, style=rounded];
    "n4" [label="v_exhaust\nVelocity", shape=box];
    "n5" [label="mass_ratio\nDimensionless", shape=box];
    "n6" [label="delta_v\nVelocity", shape=box];
    "n0" -> "n5";
    "n1" -> "n5";
    "n3" -> "n4";
    "n2" -> "n4";
    "n5" -> "n6";
    "n4" -> "n6";
}
"#
    );
}

#[test]
fn graph_default_view_is_grouped() {
    let output = graphcal_bin()
        .args(["graph", &fixture("valid/rocket.gcl")])
        .output()
        .expect("failed to run graphcal");

    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(stdout.contains("subgraph \"cluster_c0\" {"));
    assert!(stdout.contains("label=\"module rocket\\npackage rocket\";"));
}

#[test]
fn graph_explicit_dot_format_matches_default() {
    let default_out = graphcal_bin()
        .args(["graph", &fixture("valid/rocket.gcl")])
        .output()
        .expect("failed to run graphcal");
    let dot_out = graphcal_bin()
        .args(["graph", &fixture("valid/rocket.gcl"), "--format", "dot"])
        .output()
        .expect("failed to run graphcal");

    assert!(dot_out.status.success());
    assert_eq!(default_out.stdout, dot_out.stdout);
}

#[test]
fn graph_inline_dag_renders_cluster() {
    let output = graphcal_bin()
        .args([
            "graph",
            &fixture("valid/inline_dag_call_basic/main.gcl"),
            "--view",
            "grouped",
        ])
        .output()
        .expect("failed to run graphcal");

    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(
        stdout.contains("subgraph \"cluster_c1\" {"),
        "inline dag block should render as a real Graphviz cluster:\n{stdout}"
    );
    assert!(
        stdout.contains("label=\"dag main.scale\\npackage main\";"),
        "cluster should carry the qualified dag name as its label:\n{stdout}"
    );
    let input = dot_statement_id_for_label(&stdout, "v\\n");
    let result = dot_statement_id_for_label(&stdout, "result\\n");
    assert!(
        stdout.contains(&format!("\"{input}\" -> \"{result}\";")),
        "cluster-internal dataflow should be present:\n{stdout}"
    );
}

#[test]
fn graph_inline_dag_call_output_feeds_its_caller() {
    let output = graphcal_bin()
        .args([
            "graph",
            &fixture("valid/inline_dag_call_basic/main.gcl"),
            "--view",
            "grouped",
        ])
        .output()
        .expect("failed to run graphcal");

    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(
        stdout.contains("label=\"call scale(…)\\ntemplate main.scale\\npackage main\";"),
        "the call should render as an instance cluster:\n{stdout}"
    );
    let caller = dot_statement_id_for_label(&stdout, "doubled_result\\n");
    let read = stdout
        .lines()
        .filter(|line| line.contains("label=\"result\\n"))
        .filter_map(|line| line.split('"').nth(1))
        .filter(|output| stdout.contains(&format!("\"{output}\" -> \"{caller}\";")))
        .count();
    assert_eq!(
        read, 1,
        "the output the call reads should feed the caller:\n{stdout}"
    );

    // Without clusters, the output is named as the call reads it.
    let flat = graphcal_bin()
        .args([
            "graph",
            &fixture("valid/inline_dag_call_basic/main.gcl"),
            "--view",
            "flat",
        ])
        .output()
        .expect("failed to run graphcal");
    let flat = String::from_utf8(flat.stdout).unwrap();
    let read = dot_statement_id_for_label(&flat, "scale(…)::result\\n");
    let caller = dot_statement_id_for_label(&flat, "doubled_result\\n");
    assert!(
        flat.contains(&format!("\"{read}\" -> \"{caller}\";")),
        "{flat}"
    );
}

#[test]
fn graph_grouped_binding_edges_target_receiving_params() {
    let output = graphcal_bin()
        .args(["graph", &fixture("valid/inline_dag_namespace/main.gcl")])
        .output()
        .expect("failed to run graphcal");

    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout).unwrap();
    let provided = dot_statement_id_for_label(&stdout, "speed\\n");
    let bound_param_count = stdout
        .lines()
        .filter(|line| line.contains("label=\"v\\n"))
        .filter_map(|line| line.split('"').nth(1))
        .filter(|param| stdout.contains(&format!("\"{provided}\" -> \"{param}\";")))
        .count();

    assert_eq!(
        bound_param_count, 2,
        "each include binding should point to its receiving param node:\n{stdout}"
    );
}

#[test]
fn graph_grouped_view_distinguishes_repeated_include_instances() {
    let output = graphcal_bin()
        .args([
            "graph",
            &fixture("valid/multi/instantiated_import_multi/src/rocket/main.gcl"),
            "--view",
            "grouped",
        ])
        .output()
        .expect("failed to run graphcal");

    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(stdout.contains("include stage_1\\ntemplate rocket.lib\\npackage rocket"));
    assert!(stdout.contains("include stage_2\\ntemplate rocket.lib\\npackage rocket"));
    assert_eq!(stdout.matches("style=\"rounded,filled\"").count(), 2);
    let total = dot_statement_id_for_label(&stdout, "total_dv\\n");
    let instance_outputs = stdout
        .lines()
        .filter(|line| line.contains("label=\"delta_v\\n"))
        .filter_map(|line| line.split('"').nth(1))
        .collect::<Vec<_>>();
    assert_eq!(instance_outputs.len(), 2, "{stdout}");
    for output in instance_outputs {
        assert!(
            stdout.contains(&format!("\"{output}\" -> \"{total}\";")),
            "each instance output should feed the root result:\n{stdout}"
        );
    }
    assert!(!stdout.contains("lhead="));
    assert!(!stdout.contains("ltail="));
    assert!(!stdout.contains("::"));
}

#[test]
fn graph_max_depth_collapses_included_dag_internals() {
    let output = graphcal_bin()
        .args([
            "graph",
            &fixture("valid/multi/instantiated_import_multi/src/rocket/main.gcl"),
            "-L",
            "1",
        ])
        .output()
        .expect("failed to run graphcal");

    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(stdout.contains("\"s1\" [label=\"7 values hidden\""));
    assert!(stdout.contains("\"s2\" [label=\"7 values hidden\""));
    let total = dot_statement_id_for_label(&stdout, "total_dv\\n");
    assert!(stdout.contains(&format!("\"s1\" -> \"{total}\";")));
    assert!(stdout.contains(&format!("\"s2\" -> \"{total}\";")));
    assert!(!stdout.contains("mass_ratio\\nDimensionless"));
}

#[test]
fn graph_max_depth_expands_only_requested_composition_levels() {
    let output = graphcal_bin()
        .args([
            "graph",
            &fixture("valid/multi/diamond_assert/src/graph/main.gcl"),
            "-L",
            "2",
        ])
        .output()
        .expect("failed to run graphcal");

    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(stdout.contains("template graph.left\\npackage graph"));
    assert!(stdout.contains("template graph.right\\npackage graph"));
    assert!(stdout.contains("template graph.shared\\npackage graph"));
    assert!(stdout.contains("1 value hidden"));
    assert!(stdout.contains("doubled\\nDimensionless"));
}

#[test]
fn graph_max_depth_requires_grouped_view() {
    for view in ["flat", "module"] {
        let output = graphcal_bin()
            .args([
                "graph",
                &fixture("valid/rocket.gcl"),
                "--view",
                view,
                "-L",
                "1",
            ])
            .output()
            .expect("failed to run graphcal");

        assert_eq!(output.status.code(), Some(2));
        let stderr = String::from_utf8(output.stderr).unwrap();
        assert!(stderr.contains("can only be used with `--view grouped`"));
    }
}

#[test]
fn graph_zero_max_depth_is_rejected() {
    let output = graphcal_bin()
        .args(["graph", &fixture("valid/rocket.gcl"), "-L", "0"])
        .output()
        .expect("failed to run graphcal");

    assert_eq!(output.status.code(), Some(2));
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.contains("non-zero type"));
}

#[test]
fn graph_module_view_collapses_declaration_wiring() {
    let output = graphcal_bin()
        .args([
            "graph",
            &fixture("valid/multi/instantiated_import_multi/src/rocket/main.gcl"),
            "--view",
            "module",
        ])
        .output()
        .expect("failed to run graphcal");

    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(stdout.contains("include stage_1\\ntemplate rocket.lib\\npackage rocket"));
    assert!(stdout.contains("include stage_2\\ntemplate rocket.lib\\npackage rocket"));
    assert!(stdout.contains("label=\"instantiates\""));
    assert!(!stdout.contains("mass_ratio\\nDimensionless"));
    assert!(!stdout.contains("total_dv\\nVelocity"));
}

#[test]
fn graph_compile_error_exits_2() {
    let output = graphcal_bin()
        .args(["graph", &fixture("invalid/const_cycle.gcl")])
        .output()
        .expect("failed to run graphcal");

    assert_eq!(output.status.code(), Some(2));
}

#[test]
fn graph_imported_values_render_as_external_nodes() {
    let output = graphcal_bin()
        .args([
            "graph",
            &fixture("valid/multi/rocket_split/src/lib/main.gcl"),
            "--view",
            "flat",
        ])
        .output()
        .expect("failed to run graphcal");

    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout).unwrap();
    let external = dot_statement_id_for_label(&stdout, "lib.constants.g0\"");
    let dependent = dot_statement_id_for_label(&stdout, "v_exhaust\\n");
    assert!(
        stdout.contains(&format!(
            "\"{external}\" [label=\"lib.constants.g0\", shape=box, style=dashed];"
        )),
        "imported value should render as a dashed external node:\n{stdout}"
    );
    assert!(
        stdout.contains(&format!("\"{external}\" -> \"{dependent}\";")),
        "cross-file dataflow edge should be present:\n{stdout}"
    );
}

// --- Cross-file plots via include brace lists (#847) ---

/// Build a two-file project: a library with a pub plot and a main file with
/// the given contents. Returns (tempdir, main path).
fn plot_include_project(main_source: &str) -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let root_dir = dir.path().join("src/pkg");
    std::fs::create_dir_all(&root_dir).unwrap();
    std::fs::write(
        dir.path().join("graphcal.toml"),
        "[package]\nname = \"pkg\"\n",
    )
    .unwrap();
    std::fs::write(
        root_dir.join("lib.gcl"),
        "pub index Step = { A, B };\n\
         param vals: Dimensionless[Step] = { Step#A: 1.0, Step#B: 2.0 };\n\
         pub plot lib_plot = {\n\
             mark: line,\n\
             encode: { x: for s: Step { @vals[s] }, y: for s: Step { @vals[s] } },\n\
         };\n",
    )
    .unwrap();
    let main = root_dir.join("main.gcl");
    std::fs::write(&main, main_source).unwrap();
    (dir, main)
}

fn plot_names(main: &Path) -> (Vec<String>, std::process::Output) {
    let output = graphcal_bin()
        .args(["eval", main.to_str().unwrap(), "--plot", "json"])
        .output()
        .expect("failed to run graphcal");
    let stdout = String::from_utf8_lossy(&output.stdout).to_string();
    let json: serde_json::Value = serde_json::from_str(&stdout).unwrap();
    let names = json
        .as_array()
        .unwrap()
        .iter()
        .map(|figure| figure["name"].as_str().unwrap().to_string())
        .collect();
    (names, output)
}

#[test]
fn include_brace_plot_renders_under_alias() {
    let (_dir, main) = plot_include_project(
        "include pkg.lib()::{ lib_plot as lp };\n\
         param own: Dimensionless = 5.0;\n",
    );
    let (names, output) = plot_names(&main);
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(names, ["lp"], "included plot renders under its alias");
}

#[test]
fn unrequested_library_plots_do_not_render() {
    let (_dir, main) = plot_include_project(
        "include pkg.lib()::{ vals };\n\
         param own: Dimensionless = 5.0;\n",
    );
    let (names, output) = plot_names(&main);
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        names.is_empty(),
        "library plots not named in the brace list must not render: {names:?}"
    );
}

#[test]
fn hidden_include_item_composes_without_standalone_output() {
    let (_dir, main) = plot_include_project(
        "include pkg.lib()::{ #[hidden] lib_plot as lp };\n\
         figure combo = { plots: [lp] };\n\
         param own: Dimensionless = 5.0;\n",
    );
    let (names, output) = plot_names(&main);
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        names,
        ["combo"],
        "#[hidden] include item must compose without standalone output"
    );
}

#[test]
fn import_of_plot_is_an_error() {
    let (_dir, main) = plot_include_project(
        "import pkg.lib::{ lib_plot };\n\
         param own: Dimensionless = 5.0;\n",
    );
    let output = graphcal_bin()
        .args(["check", main.to_str().unwrap()])
        .output()
        .expect("failed to run graphcal");
    assert!(!output.status.success(), "import of a plot must fail");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("cannot `import` plot"),
        "expected the structured import-plot error: {stderr}"
    );
}

#[test]
fn empty_and_configured_include_plots_evaluate_against_their_instances() {
    let dir = tempfile::tempdir().unwrap();
    let root_dir = dir.path().join("src/pkg");
    std::fs::create_dir_all(&root_dir).unwrap();
    std::fs::write(
        dir.path().join("graphcal.toml"),
        "[package]\nname = \"pkg\"\n",
    )
    .unwrap();
    std::fs::write(
        root_dir.join("eng.gcl"),
        "param scale: Dimensionless = 1.0;\n\
         pub node doubled: Dimensionless = @scale * 2.0;\n\
         pub plot scaled_plot = { mark: point, encode: { x: @scale, y: @doubled } };\n",
    )
    .unwrap();
    let main = root_dir.join("main.gcl");
    std::fs::write(
        &main,
        "include pkg.eng()::{ scaled_plot as default_plot };\n\
         include pkg.eng(scale: 10.0)::{ scaled_plot as configured_plot };\n\
         param own: Dimensionless = 5.0;\n",
    )
    .unwrap();

    let output = graphcal_bin()
        .args(["eval", main.to_str().unwrap(), "--plot", "json"])
        .output()
        .expect("failed to run graphcal");
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8(output.stdout).unwrap();
    let json = parse_plot_json_stdout(&stdout);
    assert_eq!(json[0]["name"].as_str(), Some("default_plot"));
    assert_eq!(
        json[0]["spec"]["data"]["values"][0]["x"].as_f64(),
        Some(1.0),
        "default-bound plot must use its own instance: {stdout}"
    );
    assert_eq!(
        json[0]["spec"]["data"]["values"][0]["y"].as_f64(),
        Some(2.0)
    );
    assert_eq!(json[1]["name"].as_str(), Some("configured_plot"));
    assert_eq!(
        json[1]["spec"]["data"]["values"][0]["x"].as_f64(),
        Some(10.0),
        "configured plot must use its own instance: {stdout}"
    );
    assert_eq!(
        json[1]["spec"]["data"]["values"][0]["y"].as_f64(),
        Some(20.0)
    );
}

#[test]
fn hidden_on_non_plot_include_item_is_an_error() {
    let (_dir, main) = plot_include_project(
        "include pkg.lib()::{ #[hidden] vals };\n\
         param own: Dimensionless = 5.0;\n",
    );
    let output = graphcal_bin()
        .args(["check", main.to_str().unwrap()])
        .output()
        .expect("failed to run graphcal");
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("attribute `hidden` does not apply to include item"),
        "expected A018: {stderr}"
    );
}

// ---------------------------------------------------------------------------
// WASM plugins (#25 Phase B)
// ---------------------------------------------------------------------------

/// Build a minimal lerp plugin: WAT compiled at test time with the manifest
/// embedded through the ABI crate (no binary fixtures in the repository).
fn lerp_plugin_wasm() -> Vec<u8> {
    use graphcal_plugin_abi::{
        ManifestFunction, ManifestMonomial, ManifestParam, ManifestParamKind, ManifestRational,
        ManifestVarPower, PluginManifest,
    };

    let var = |name: &str| {
        ManifestParamKind::Quantity(ManifestMonomial {
            vars: vec![ManifestVarPower {
                var: name.to_string(),
                pow: ManifestRational { num: 1, den: 1 },
            }],
            fixed: Vec::new(),
        })
    };
    let manifest = PluginManifest {
        abi_version: graphcal_plugin_abi::ABI_VERSION,
        functions: vec![ManifestFunction {
            name: "lerp".to_string(),
            dim_vars: vec!["D".to_string()],
            index_vars: Vec::new(),
            params: vec![
                ManifestParam {
                    name: "a".to_string(),
                    kind: var("D"),
                },
                ManifestParam {
                    name: "b".to_string(),
                    kind: var("D"),
                },
                ManifestParam {
                    name: "t".to_string(),
                    kind: ManifestParamKind::Quantity(ManifestMonomial::default()),
                },
            ],
            result: var("D").into(),
        }],
    };
    let wasm = wat::parse_str(
        r#"
        (module
          (func (export "lerp") (param f64 f64 f64) (result f64)
            (f64.add
              (local.get 0)
              (f64.mul (f64.sub (local.get 1) (local.get 0)) (local.get 2)))))
        "#,
    )
    .unwrap();
    manifest.embed_into(&wasm).unwrap()
}

const PLUGIN_EVAL_SOURCE: &str = r#"
import plugin "plugins/demo.wasm" as demo {
    fn lerp<D: Dim>(a: D, b: D, t: Dimensionless) -> D;
}
node mid: Length = demo::lerp(1.0 m, 3.0 m, 0.5);
"#;

#[cfg(unix)]
fn scale_plugin_wasm(factor: u32) -> Vec<u8> {
    use graphcal_plugin_abi::{
        ManifestFunction, ManifestMonomial, ManifestParam, ManifestParamKind, PluginManifest,
    };
    let scalar = ManifestParamKind::Quantity(ManifestMonomial::default());
    let manifest = PluginManifest {
        abi_version: graphcal_plugin_abi::ABI_VERSION,
        functions: vec![ManifestFunction {
            name: "scale".to_string(),
            dim_vars: vec![],
            index_vars: vec![],
            params: vec![ManifestParam {
                name: "x".to_string(),
                kind: scalar.clone(),
            }],
            result: scalar.into(),
        }],
    };
    manifest.embed_into(&wat::parse_str(format!(r#"(module (func (export "scale") (param f64) (result f64) local.get 0 f64.const 0 f64.lt if loop $blocked br $blocked end end local.get 0 f64.const {factor} f64.mul))"#)).unwrap()).unwrap()
}

#[cfg(unix)]
fn dependency_report_fixture(
    directory: &std::path::Path,
) -> (std::path::PathBuf, std::path::PathBuf) {
    let kernels = directory.join("kernels");
    create_git_package(
        &kernels,
        "kernels",
        "import plugin \"plugins/kernel.wasm\" as k { fn scale(x: Dimensionless) -> Dimensionless; }\nparam x: Dimensionless = 1.0; pub node result: Dimensionless = k::scale(@x);\n",
    );
    let manifest_path = kernels.join("graphcal.toml");
    let manifest = std::fs::read_to_string(&manifest_path).unwrap();
    std::fs::write(
        manifest_path,
        format!("{manifest}\n[plugins]\nfuel_per_call = 2000000000\n"),
    )
    .unwrap();
    std::fs::create_dir_all(kernels.join("plugins")).unwrap();
    std::fs::write(kernels.join("src/checksum.dat"), [0, 255, 17, 33]).unwrap();
    std::fs::write(kernels.join("plugins/kernel.wasm"), scale_plugin_wasm(2)).unwrap();
    let first = commit_git_repo(&kernels, "first plugin");
    std::fs::write(kernels.join("plugins/kernel.wasm"), scale_plugin_wasm(3)).unwrap();
    let second = commit_git_repo(&kernels, "second plugin");
    let remote = test_remote_git_url(&kernels);
    let bridge = directory.join("bridge");
    create_git_package(
        &bridge,
        "bridge",
        "param x: Dimensionless = 1.0;\ninclude kernels.lib(x: @x)::{ result as scaled };\npub node result: Dimensionless = @scaled;\n",
    );
    let manifest = bridge.join("graphcal.toml");
    let text = std::fs::read_to_string(&manifest).unwrap();
    std::fs::write(
        manifest,
        format!("{text}\n[dependencies]\nkernels = {{ git = '{remote}', rev = '{first}' }}\n"),
    )
    .unwrap();
    let revision = commit_git_repo(&bridge, "bridge to first plugin");
    let bridge_remote = test_remote_git_url(&bridge);
    let project = directory.join("app");
    let main = write_package_project(
        &project,
        &format!(
            "[dependencies]\nfirst = {{ package = 'bridge', git = '{bridge_remote}', rev = '{revision}' }}\nsecond = {{ package = 'kernels', git = '{remote}', rev = '{second}' }}\n"
        ),
        "param input: Dimensionless = 4.0;\ninclude first.lib(x: @input)::{ result as first };\ninclude second.lib(x: @input)::{ result as later_result };\n",
    );
    let cache = directory.join("cache");
    let locked = graphcal_bin()
        .args(["deps", "lock", "--root"])
        .arg(&project)
        .env("GRAPHCAL_CACHE_DIR", &cache)
        .output()
        .unwrap();
    assert!(
        locked.status.success(),
        "{}",
        String::from_utf8_lossy(&locked.stderr)
    );
    (main, cache)
}

#[cfg(unix)]
#[test]
fn offline_dependency_reports_preserve_transitive_plugins_and_versions() {
    let directory = tempfile::tempdir().unwrap();
    let checkout = directory.path().join("checkout");
    std::fs::create_dir(&checkout).unwrap();
    let (main, cache) = dependency_report_fixture(&checkout);
    let report = directory.path().join("offline.html");
    let native = graphcal_bin()
        .env("GRAPHCAL_CACHE_DIR", &cache)
        .arg("eval")
        .arg(&main)
        .args(["--format", "json"])
        .output()
        .unwrap();
    assert!(
        native.status.success(),
        "{}",
        String::from_utf8_lossy(&native.stderr)
    );
    let values: serde_json::Value = serde_json::from_slice(&native.stdout).unwrap();
    assert_eq!(values["node"]["first"]["si_value"], 8.0);
    assert_eq!(values["node"]["later_result"]["si_value"], 12.0);
    let build = || {
        let output = graphcal_bin()
            .env("GRAPHCAL_CACHE_DIR", &cache)
            .args(["report", "build"])
            .arg(&main)
            .arg("--output")
            .arg(&report)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
    };
    build();
    let first = std::fs::read(&report).unwrap();
    build();
    assert!(
        first == std::fs::read(&report).unwrap(),
        "bundle construction must be deterministic"
    );
    std::fs::remove_dir_all(checkout).unwrap();
    let output = std::process::Command::new("node")
        .arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../internals/report-package-smoke.mjs"))
        .arg(&report)
        .output()
        .expect("Node is required for report engine tests");
    assert!(
        output.status.success(),
        "offline package report failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[cfg(unix)]
#[test]
fn dependency_plugin_versions_are_scoped_and_binary_changes_are_authenticated() {
    use graphcal_package::PackageSource;
    let binary = scale_plugin_wasm;
    let dir = tempfile::tempdir().unwrap();
    let repository = dir.path().join("kernels");
    create_git_package(
        &repository,
        "kernels",
        "import plugin \"plugins/kernel.wasm\" as k { fn scale(x: Dimensionless) -> Dimensionless; }\nparam x: Dimensionless = 1.0; pub node result: Dimensionless = k::scale(@x);\n",
    );
    std::fs::create_dir_all(repository.join("plugins")).unwrap();
    std::fs::write(repository.join("plugins/kernel.wasm"), binary(2)).unwrap();
    let first = commit_git_repo(&repository, "first binary");
    std::fs::write(repository.join("plugins/kernel.wasm"), binary(3)).unwrap();
    let second = commit_git_repo(&repository, "second binary");
    let remote = test_remote_git_url(&repository);
    let project = dir.path().join("app");
    let main = write_package_project(
        &project,
        &format!(
            "[dependencies]\nfirst = {{ package = 'kernels', git = '{remote}', rev = '{first}' }}\nsecond = {{ package = 'kernels', git = '{remote}', rev = '{second}' }}\n"
        ),
        "param input: Dimensionless = 4.0;\ninclude first.lib(x: @input)::{ result as first };\ninclude second.lib(x: @input)::{ result as later_result };\n",
    );
    let cache = dir.path().join("cache");
    let locked = graphcal_bin()
        .args(["deps", "lock", "--root"])
        .arg(&project)
        .env("GRAPHCAL_CACHE_DIR", &cache)
        .output()
        .unwrap();
    assert!(
        locked.status.success(),
        "{}",
        String::from_utf8_lossy(&locked.stderr)
    );
    let lock = graphcal_package::parse_lockfile_str(
        &std::fs::read_to_string(project.join("graphcal.lock")).unwrap(),
    )
    .unwrap();
    let sources: Vec<_> = lock
        .packages
        .iter()
        .filter_map(|package| match &package.source {
            PackageSource::Git {
                source,
                tree_hashes,
            } => Some((source.clone(), tree_hashes.sha256)),
            PackageSource::Root => None,
        })
        .collect();
    assert_eq!(sources.len(), 2);
    assert_ne!(
        sources[0].1, sources[1].1,
        "only the out-of-source binary changed"
    );
    let evaluate = || {
        graphcal_bin()
            .arg("eval")
            .arg(&main)
            .args(["--format", "json"])
            .env("GRAPHCAL_CACHE_DIR", &cache)
            .output()
            .unwrap()
    };
    let output = evaluate();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let values: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(values["node"]["first"]["si_value"], 8.0);
    assert_eq!(values["node"]["later_result"]["si_value"], 12.0);
    let cache_root = graphcal_project::package_cache::PackageCacheRoot::from_path(&cache).unwrap();
    let checkout = cache_root.git_checkout(&sources[0].0, &sources[0].1);
    std::fs::write(checkout.join("plugins/kernel.wasm"), binary(9)).unwrap();
    let output = evaluate();
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("hash mismatch"));
}

#[test]
fn eval_runs_a_vendored_wasm_plugin() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("plugins")).unwrap();
    std::fs::write(dir.path().join("plugins/demo.wasm"), lerp_plugin_wasm()).unwrap();
    let main = dir.path().join("main.gcl");
    std::fs::write(&main, PLUGIN_EVAL_SOURCE).unwrap();

    let output = graphcal_bin()
        .arg("eval")
        .arg(&main)
        .output()
        .expect("failed to run graphcal");
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(stdout.contains("mid"), "stdout: {stdout}");
    assert!(stdout.contains('2'), "stdout: {stdout}");
}

#[test]
fn eval_requires_a_lock_pin_in_package_projects() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("graphcal.toml"),
        "[package]\nname = \"proj\"\n",
    )
    .unwrap();
    std::fs::create_dir_all(dir.path().join("src/proj")).unwrap();
    std::fs::create_dir_all(dir.path().join("plugins")).unwrap();
    std::fs::write(dir.path().join("plugins/demo.wasm"), lerp_plugin_wasm()).unwrap();
    let main = dir.path().join("src/proj/main.gcl");
    std::fs::write(&main, PLUGIN_EVAL_SOURCE).unwrap();

    let output = graphcal_bin()
        .arg("eval")
        .arg(&main)
        .output()
        .expect("failed to run graphcal");
    assert!(
        !output.status.success(),
        "unpinned plugin must not evaluate"
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("not pinned") && stderr.contains("graphcal deps lock"),
        "stderr: {stderr}"
    );
}

// ---------------------------------------------------------------------------
// Prepared bindings and batch model server
// ---------------------------------------------------------------------------

#[test]
fn eval_param_rejects_arbitrary_computation() {
    let dir = tempfile::tempdir().unwrap();
    let model = write_temp_file(
        dir.path(),
        "closed.gcl",
        "param x: Int = 1; pub node positive: Bool = @x > 0;\n",
    );
    let output = graphcal_bin()
        .arg("eval")
        .arg(&model)
        .args(["--param", "x=1 + 2"])
        .output()
        .expect("failed to run graphcal");

    assert_eq!(output.status.code(), Some(2));
    assert_eq!(output.stdout, b"");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("not a closed value"), "stderr: {stderr}");
}

const BATCH_MODEL: &str = "pub index Mode = { A, B };\n\
     param load: Length(min: 0.0 m, max: 10.0 m);\n\
     param mode: Key<Mode>;\n\
     param factor: Dimensionless = 2.0;\n\
     pub node failure: Bool = @load * @factor > 8.0 m && @mode == Mode#B;\n\
     pub node margin: Length = 10.0 m - @load * @factor;\n";

fn describe_batch_model(model: &std::path::Path) -> graphcal_model_protocol::DescribeDocument {
    let output = graphcal_bin()
        .args(["model", "describe"])
        .arg(model)
        .output()
        .expect("failed to run graphcal");
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).expect("describe prints a describe document")
}

/// CLI-14: `model describe` and `model unit` render compile errors with
/// their file, line and snippet, as `check` does.
#[test]
fn model_describe_and_unit_render_compile_errors_with_location() {
    let dir = tempfile::tempdir().unwrap();
    let model = write_temp_file(
        dir.path(),
        "broken.gcl",
        "param load: Length = 1.0 m;\nnode y: Length = @missing;\n",
    );
    for arguments in [vec!["describe"], vec!["unit", "m"]] {
        let mut command = graphcal_bin();
        command.arg("model").arg(arguments[0]).arg(&model);
        command.args(&arguments[1..]);
        let output = command.output().expect("failed to run graphcal");
        assert_eq!(output.status.code(), Some(2), "{arguments:?}");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            stderr.contains("broken.gcl:2:") && stderr.contains("@missing"),
            "`model {}` must render the error location and snippet: {stderr}",
            arguments[0]
        );
    }
}

#[test]
fn model_describe_lists_ports_with_units_domains_and_fingerprint() {
    let dir = tempfile::tempdir().unwrap();
    let model = write_temp_file(dir.path(), "model.gcl", BATCH_MODEL);
    let output = graphcal_bin()
        .args(["model", "describe"])
        .arg(&model)
        .output()
        .expect("failed to run graphcal");
    assert!(output.status.success());
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(
        json["protocol_version"],
        graphcal_model_protocol::PROTOCOL_VERSION
    );
    assert!(
        json["interface_fingerprint"]
            .as_str()
            .is_some_and(|fingerprint| fingerprint.starts_with("sha256:"))
    );
    let load = &json["interface"]["parameters"][0];
    assert_eq!(load["name"], "load");
    assert_eq!(load["wire"]["unit"], "m");
    assert_eq!(load["domain"]["max"], 10.0);

    let document = describe_batch_model(&model);
    assert_eq!(document.interface().outputs().len(), 2);
}

#[test]
fn model_unit_rejects_spellings_with_surrounding_whitespace() {
    let dir = tempfile::tempdir().unwrap();
    let model = write_temp_file(dir.path(), "model.gcl", BATCH_MODEL);
    let output = graphcal_bin()
        .args(["model", "unit"])
        .arg(&model)
        .args(["--", " km "])
        .output()
        .expect("failed to run graphcal");
    assert_eq!(output.status.code(), Some(2));
    assert!(output.stdout.is_empty(), "a rejected unit prints nothing");
    assert!(String::from_utf8_lossy(&output.stderr).contains("leading or trailing whitespace"));
}

#[test]
fn model_serve_rejects_invalid_sessions_before_writing_stdout() {
    let dir = tempfile::tempdir().unwrap();
    let model = write_temp_file(dir.path(), "model.gcl", BATCH_MODEL);
    let cases: [(&[&str], &str); 6] = [
        (
            &[
                "--input",
                "load",
                "--input",
                "mode",
                "--output",
                "failure",
                "--unit",
                "load=s",
                "--skip-fingerprint-check",
            ],
            "cannot carry port `load`",
        ),
        (
            &[
                "--input",
                "load",
                "--input",
                "mode",
                "--output",
                "failure",
                "--unit",
                "load= kN",
                "--skip-fingerprint-check",
            ],
            "leading or trailing whitespace",
        ),
        (
            &[
                "--input",
                "load",
                "--input",
                "mode",
                "--output",
                "failure",
                "--unit",
                "load",
                "--skip-fingerprint-check",
            ],
            "expected NAME=UNIT",
        ),
        (
            &[
                "--input",
                "load",
                "--output",
                "failure",
                "--skip-fingerprint-check",
            ],
            "has no default",
        ),
        (
            &[
                "--input",
                "load",
                "--input",
                "mode",
                "--output",
                "nope",
                "--skip-fingerprint-check",
            ],
            "no public output named `nope`",
        ),
        (
            &[
                "--input",
                "load",
                "--input",
                "mode",
                "--output",
                "failure",
                "--expect-fingerprint",
                "sha256:0000000000000000000000000000000000000000000000000000000000000000",
            ],
            "describe the model again",
        ),
    ];
    for (arguments, expected) in cases {
        let output = graphcal_bin()
            .args(["model", "serve"])
            .arg(&model)
            .args(arguments)
            .output()
            .expect("failed to run graphcal");
        assert_eq!(output.status.code(), Some(2), "{arguments:?}");
        assert!(
            output.stdout.is_empty(),
            "setup failures must not contaminate Arrow stdout"
        );
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(stderr.contains(expected), "{arguments:?}: {stderr}");
    }
}

#[test]
fn model_serve_rejects_a_non_positive_request_timeout() {
    let dir = tempfile::tempdir().unwrap();
    let model = write_temp_file(dir.path(), "model.gcl", BATCH_MODEL);
    for timeout in ["0", "-1", "nan", "soon"] {
        let output = graphcal_bin()
            .args(["model", "serve"])
            .arg(&model)
            .args([
                "--input",
                "load",
                "--output",
                "failure",
                "--skip-fingerprint-check",
            ])
            .arg(format!("--request-timeout={timeout}"))
            .output()
            .expect("failed to run graphcal");
        assert_eq!(output.status.code(), Some(2), "{timeout}");
        assert!(
            output.stdout.is_empty(),
            "setup failures must not contaminate Arrow stdout"
        );
        assert!(
            String::from_utf8_lossy(&output.stderr).contains("--request-timeout"),
            "{timeout}"
        );
    }
}

#[test]
fn model_serve_cannot_read_fixed_parameter_values_from_stdin() {
    let dir = tempfile::tempdir().unwrap();
    let model = write_temp_file(dir.path(), "model.gcl", BATCH_MODEL);
    let output = graphcal_bin()
        .args(["model", "serve"])
        .arg(&model)
        .args([
            "--input",
            "load",
            "--output",
            "failure",
            "--params-json-file",
            "-",
            "--skip-fingerprint-check",
        ])
        .output()
        .expect("failed to run graphcal");
    assert_eq!(output.status.code(), Some(2));
    assert!(
        output.stdout.is_empty(),
        "setup failures must not contaminate Arrow stdout"
    );
    assert!(String::from_utf8_lossy(&output.stderr).contains("reads requests from stdin"));
}

#[test]
fn model_describe_and_serve_report_a_port_the_protocol_cannot_carry() {
    // A dimension without a canonical unit has no wire representation.
    let dir = tempfile::tempdir().unwrap();
    let model = write_temp_file(
        dir.path(),
        "model.gcl",
        "pub base dim Money;\n\
         node unpriced: Money = todo<Money> {};\n\
         param budget: Money = @unpriced;\n\
         param load: Length = 1.0 m;\n\
         pub node margin: Length = 10.0 m - @load;\n",
    );
    let output = graphcal_bin()
        .args(["model", "describe"])
        .arg(&model)
        .output()
        .expect("failed to run graphcal");
    assert!(output.status.success());
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(json["interface"]["parameters"][0]["name"], "budget");
    assert_eq!(
        json["interface"]["parameters"][0]["wire"]["kind"],
        "unsupported"
    );

    let output = graphcal_bin()
        .args(["model", "serve"])
        .arg(&model)
        .args([
            "--input",
            "budget",
            "--output",
            "margin",
            "--skip-fingerprint-check",
        ])
        .output()
        .expect("failed to run graphcal");
    assert_eq!(output.status.code(), Some(2));
    assert_eq!(output.stdout, b"");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("cannot be varied"), "{stderr}");
}

#[test]
fn model_serve_requires_an_explicit_fingerprint_choice() {
    let dir = tempfile::tempdir().unwrap();
    let model = write_temp_file(dir.path(), "model.gcl", BATCH_MODEL);
    let output = graphcal_bin()
        .args(["model", "serve"])
        .arg(&model)
        .args(["--input", "load", "--input", "mode", "--output", "failure"])
        .output()
        .expect("failed to run graphcal");
    assert_eq!(output.status.code(), Some(2));
    assert_eq!(output.stdout, b"");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("--expect-fingerprint") && stderr.contains("--skip-fingerprint-check"),
        "stderr: {stderr}"
    );
}

/// The position of the variant spelled `name` of a named key.
fn variant_position(
    key: &graphcal_model_protocol::KeyType,
    name: &str,
) -> graphcal_model_protocol::KeyPosition {
    let variant = graphcal_model_protocol::VariantName::new(name).unwrap();
    key.position(graphcal_model_protocol::KeyRef::Variant(&variant))
        .unwrap()
}

#[test]
fn model_serve_prints_the_exact_request_schema() {
    use arrow_ipc::reader::StreamReader;
    use graphcal_model_protocol::arrow::request_schema;
    use graphcal_model_protocol::{PortName, SessionSpec};

    let dir = tempfile::tempdir().unwrap();
    let model = write_temp_file(dir.path(), "model.gcl", BATCH_MODEL);
    let document = describe_batch_model(&model);
    let output = graphcal_bin()
        .args(["model", "serve"])
        .arg(&model)
        .args([
            "--input",
            "mode",
            "--input",
            "load",
            "--output",
            "failure",
            "--print-request-schema",
        ])
        .arg("--expect-fingerprint")
        .arg(document.interface_fingerprint().to_string())
        .output()
        .expect("failed to run graphcal");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let reader = StreamReader::try_new(std::io::Cursor::new(output.stdout), None).unwrap();
    let printed = reader.schema();
    assert_eq!(reader.count(), 0, "the stream holds only the schema");
    let name = |name: &str| PortName::new(name).unwrap();
    let session = document
        .interface()
        .configure(
            &SessionSpec::new(vec![name("load"), name("mode")], vec![name("failure")]),
            graphcal_model_protocol::CanonicalUnitsOnly,
        )
        .unwrap();
    assert_eq!(printed.as_ref(), request_schema(&session).as_ref());
}

#[test]
fn model_serve_subprocess_answers_request_batches() {
    use std::io::Read as _;
    use std::process::Stdio;
    use std::sync::Arc;

    use arrow_ipc::reader::StreamReader;
    use arrow_ipc::writer::StreamWriter;
    use graphcal_model_protocol::arrow::{request_schema, result_schema, validate_schema};
    use graphcal_model_protocol::{
        FiniteF64, InputColumn, PortName, RequestBatch, ResultBatch, RowFailure, RowOutcome,
        SessionSpec, ValueRef, WireType,
    };

    let dir = tempfile::tempdir().unwrap();
    let model = write_temp_file(dir.path(), "model.gcl", BATCH_MODEL);
    let document = describe_batch_model(&model);
    let name = |name: &str| PortName::new(name).unwrap();
    let schema = Arc::new(
        document
            .interface()
            .configure(
                &SessionSpec::new(
                    vec![name("mode"), name("load")],
                    vec![name("margin"), name("failure")],
                ),
                graphcal_model_protocol::CanonicalUnitsOnly,
            )
            .unwrap(),
    );

    let mut child = graphcal_bin()
        .args(["model", "serve"])
        .arg(&model)
        .args([
            "--input", "mode", "--input", "load", "--output", "margin", "--output", "failure",
        ])
        .arg("--expect-fingerprint")
        .arg(document.interface_fingerprint().to_string())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("failed to spawn the Graphcal model server");
    let stdout = child.stdout.take().unwrap();
    let mut results = StreamReader::try_new(stdout, None).unwrap();
    validate_schema(&result_schema(&schema), results.schema().as_ref()).unwrap();

    let WireType::Key(mode) = schema.inputs()[1].wire() else {
        panic!("mode is a key");
    };
    let b = variant_position(mode, "B");
    let load = |values: &[f64]| {
        InputColumn::Quantity(
            values
                .iter()
                .map(|value| FiniteF64::new(*value).unwrap())
                .collect(),
        )
    };
    let mut stdin = child.stdin.take().unwrap();
    let mut requests = StreamWriter::try_new(&mut stdin, &request_schema(&schema)).unwrap();
    for (values, modes) in [(vec![1.0, 5.0], vec![b, b]), (vec![12.0], vec![b])] {
        let request = RequestBatch::new(
            Arc::clone(&schema),
            vec![load(&values), InputColumn::Key(modes)],
        )
        .unwrap();
        requests.write(&request.to_record_batch().unwrap()).unwrap();
        // Each request is answered before the next one is sent.
        let result =
            ResultBatch::from_record_batch(Arc::clone(&schema), &results.next().unwrap().unwrap())
                .unwrap();
        assert_eq!(result.rows(), values.len());
        if values.len() == 2 {
            let failure = schema.output_slot("failure").unwrap();
            let margin = schema.output_slot("margin").unwrap();
            let RowOutcome::Success(row) = result.row(1).unwrap() else {
                panic!("row 1 succeeds");
            };
            assert_eq!(row.get(failure), Some(ValueRef::Bool(true)));
            assert_eq!(
                row.get(margin),
                Some(ValueRef::Quantity(FiniteF64::new(0.0).unwrap()))
            );
        } else {
            assert!(matches!(
                result.row(0),
                Some(RowOutcome::Failure(RowFailure::InputOutOfDomain { .. }))
            ));
        }
    }
    requests.finish().unwrap();
    drop(requests);
    drop(stdin);
    assert!(results.next().is_none());
    drop(results);

    let status = child.wait().unwrap();
    let mut stderr = String::new();
    child
        .stderr
        .take()
        .unwrap()
        .read_to_string(&mut stderr)
        .unwrap();
    assert!(status.success(), "stderr: {stderr}");
    assert!(stderr.is_empty(), "unexpected server stderr: {stderr}");
}

// --- graphcal report build (experimental auto-reports, #1410) ---

const REPORT_MODEL: &str = "\
/// Specific impulse of the qualified engine.
param isp: Time(min: 200.0 s, max: 460.0 s) = 320.0 s;
param dry_mass: Mass = 1200.0 kg;
param fuel_mass: Mass = 2800.0 kg;
const node g0: Acceleration = 9.80665 m/s^2;
node v_exhaust: Velocity = @isp * @g0;
/// Achievable delta-v at the current fuel load.
node delta_v: Velocity = @v_exhaust * ln((@dry_mass + @fuel_mass) / @dry_mass) -> km/s;
assert delta_v_positive = @delta_v > 0.0 m/s;
pub index Steps = { S1, S2 };
node per_step: Velocity[Steps] = for step: Steps { @delta_v / 2.0 };
plot dv_plot = {
    mark: line,
    encode: {
        x: for step: Steps { 1.0 },
        y: for step: Steps { @per_step[step] -> km/s },
    },
};
";

#[test]
fn report_build_writes_self_contained_html_and_markdown() {
    let dir = tempfile::tempdir().unwrap();
    let model = write_temp_file(dir.path(), "deltav.gcl", REPORT_MODEL);
    let html_path = dir.path().join("out.html");
    let md_path = dir.path().join("out.md");

    let output = graphcal_bin()
        .args(["report", "build", "--static"])
        .arg(&model)
        .args(["--output"])
        .arg(&html_path)
        .args(["--markdown"])
        .arg(&md_path)
        .output()
        .expect("failed to run graphcal");
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    let html = std::fs::read_to_string(&html_path).unwrap();
    // Controls/values/checks derived from the model alone, with doc captions.
    assert!(html.contains("data-decl=\"isp\""), "param card missing");
    assert!(html.contains("Specific impulse of the qualified engine."));
    assert!(html.contains("data-decl=\"delta_v\""));
    assert!(html.contains("data-check=\"delta_v_positive\""));
    assert!(html.contains("vegaEmbed"), "plot must render");
    // Self-contained: vendored Vega, no CDN, and a provenance footer.
    assert!(!html.contains("cdn.jsdelivr.net"));
    assert!(html.contains("sha256:"));
    assert!(html.contains("graphcal eval"));

    let markdown = std::fs::read_to_string(&md_path).unwrap();
    assert!(markdown.contains("## Inputs"));
    assert!(markdown.contains("- PASS `delta_v_positive`"));
}

#[test]
fn report_build_provenance_pins_source_digest_and_parameter_baseline() {
    use sha2::{Digest, Sha256};
    use std::fmt::Write;

    let dir = tempfile::tempdir().unwrap();
    let model = write_temp_file(dir.path(), "deltav.gcl", REPORT_MODEL);
    let html_path = dir.path().join("out.html");

    let output = graphcal_bin()
        .args(["report", "build", "--static"])
        .arg(&model)
        .args(["--param", "isp=450.0 s", "--output"])
        .arg(&html_path)
        .output()
        .expect("failed to run graphcal");
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let html = std::fs::read_to_string(&html_path).unwrap();

    // Root sources keep project-relative names, without a package prefix.
    assert!(html.contains("<li><code>deltav.gcl</code> <span class=\"sha\">"));

    // The digest is the real SHA-256 of the source, rendered as lowercase hex.
    let mut hasher = Sha256::new();
    hasher.update(REPORT_MODEL.as_bytes());
    let expected = hasher
        .finalize()
        .iter()
        .fold(String::new(), |mut out, byte| {
            let _ = write!(out, "{byte:02x}");
            out
        });
    assert!(
        html.contains(&format!("sha256:{expected}")),
        "provenance must carry the exact source digest: {html}"
    );

    // The baseline list itself (not just the value cards) records the
    // overridden parameter values.
    assert!(html.contains("<dt>Baseline</dt>"));
    assert!(
        html.contains("<li><code>isp</code> = 450 s</li>"),
        "provenance baseline must list the overridden param"
    );
}

#[test]
fn report_build_only_lists_externally_bindable_entry_inputs_and_baselines() {
    let dir = tempfile::tempdir().unwrap();
    write_temp_file(dir.path(), "graphcal.toml", "[package]\nname = \"demo\"\n");
    write_temp_file(
        dir.path(),
        "src/demo/lib.gcl",
        "\
pub dag double {
    param x: Length;
    param offset: Length = 2.0 m;
    pub node y: Length = @x * 2.0 + @offset;
}
",
    );
    let model = write_temp_file(
        dir.path(),
        "src/demo/entry.gcl",
        "\
param len: Length = 1.0 m;
include demo.lib.double(x: @len) as d;
node z: Length = @d::y;
",
    );
    let html_path = dir.path().join("out.html");
    let md_path = dir.path().join("out.md");
    for static_only in [true, false] {
        for binding in [None, Some("len=5.0 m")] {
            let mut command = graphcal_bin();
            command.args(["report", "build"]).arg(&model);
            if static_only {
                command.arg("--static");
            }
            if let Some(binding) = binding {
                command.args(["--param", binding]);
            }
            let output = command
                .arg("--output")
                .arg(&html_path)
                .arg("--markdown")
                .arg(&md_path)
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "stderr: {}",
                String::from_utf8_lossy(&output.stderr)
            );
            let markdown = std::fs::read_to_string(&md_path).unwrap();
            let inputs = markdown
                .split_once("## Inputs\n")
                .unwrap()
                .1
                .split_once("## Values")
                .unwrap()
                .0;
            let expected = if binding.is_some() { "5 m" } else { "1 m" };
            assert_eq!(inputs.trim(), format!("- `len` = {expected}"));
            let baseline = markdown
                .lines()
                .filter(|line| line.starts_with("- Baseline:"))
                .collect::<Vec<_>>();
            assert_eq!(baseline, [format!("- Baseline: `len` = {expected}")]);
            assert!(markdown.contains(&format!("- `d::x` = {expected}")));
            assert!(markdown.contains("- `d::offset` = 2 m"));
            let html = std::fs::read_to_string(&html_path).unwrap();
            let inputs = html
                .split_once("id=\"inputs\"")
                .unwrap()
                .1
                .split_once("id=\"values\"")
                .unwrap()
                .0;
            assert!(inputs.contains("data-decl=\"len\""));
            assert!(!inputs.contains("data-decl=\"d::"));
            let baseline = html
                .split_once("<dt>Baseline</dt>")
                .unwrap()
                .1
                .split_once("</ul>")
                .unwrap()
                .0;
            assert!(baseline.contains(&format!("<li><code>len</code> = {expected}</li>")));
            assert!(!baseline.contains("d::"));
        }
    }
    let output = graphcal_bin()
        .arg("eval")
        .arg(&model)
        .args(["--param", "d::x=5.0 m"])
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("unknown entry parameter `d::x`"));
}

#[test]
fn report_build_default_output_is_next_to_the_model() {
    let dir = tempfile::tempdir().unwrap();
    let model = write_temp_file(dir.path(), "deltav.gcl", REPORT_MODEL);

    let output = graphcal_bin()
        .args(["report", "build", "--static"])
        .arg(&model)
        .output()
        .expect("failed to run graphcal");
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(dir.path().join("deltav.report.html").is_file());
}

#[test]
fn report_build_is_byte_deterministic() {
    let dir = tempfile::tempdir().unwrap();
    let model = write_temp_file(dir.path(), "deltav.gcl", REPORT_MODEL);
    let first = dir.path().join("first.html");
    let second = dir.path().join("second.html");
    for path in [&first, &second] {
        let output = graphcal_bin()
            .args(["report", "build", "--static"])
            .arg(&model)
            .args(["--output"])
            .arg(path)
            .output()
            .expect("failed to run graphcal");
        assert!(output.status.success());
    }
    assert_eq!(
        std::fs::read(&first).unwrap(),
        std::fs::read(&second).unwrap(),
        "identical sources must produce byte-identical reports"
    );
}

#[test]
fn report_build_param_changes_baseline_and_repro_line() {
    let dir = tempfile::tempdir().unwrap();
    let model = write_temp_file(dir.path(), "deltav.gcl", REPORT_MODEL);
    let html_path = dir.path().join("out.html");

    let output = graphcal_bin()
        .args(["report", "build", "--static"])
        .arg(&model)
        .args(["--param", "isp=450.0 s", "--output"])
        .arg(&html_path)
        .output()
        .expect("failed to run graphcal");
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let html = std::fs::read_to_string(&html_path).unwrap();
    assert!(html.contains("450 s"), "overridden baseline must display");
    assert!(
        html.contains("--param"),
        "repro command must carry the parameter binding"
    );
}

#[test]
fn report_build_static_accepts_inline_json_and_records_repro_source() {
    let dir = tempfile::tempdir().unwrap();
    let model = write_temp_file(dir.path(), "deltav.gcl", REPORT_MODEL);
    let html_path = dir.path().join("out.html");

    let output = graphcal_bin()
        .args(["report", "build", "--static"])
        .arg(&model)
        .args([
            "--params-json",
            r#"{"isp":"450.0 s"}"#,
            "--params-json-max-bytes",
            "1024",
            "--output",
        ])
        .arg(&html_path)
        .output()
        .expect("failed to run graphcal");
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let html = std::fs::read_to_string(&html_path).unwrap();
    assert!(html.contains("450 s"), "JSON baseline must display");
    assert!(
        html.contains("--params-json"),
        "repro command must retain the inline JSON source"
    );
    assert!(
        html.contains("--params-json-max-bytes 1024"),
        "repro command must retain the explicit size limit"
    );
}

/// The reproduce command of a static report, HTML-unescaped.
fn report_repro_command(html: &str) -> String {
    const OPEN: &str = "<code class=\"repro\">";
    let start = html.find(OPEN).expect("repro command") + OPEN.len();
    let end = start + html[start..].find("</code>").expect("closed repro command");
    html_unescape(&html[start..end])
}

/// Decode the named and numeric character references of HTML text.
fn html_unescape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        rest = &rest[amp..];
        let Some(semi) = rest.find(';') else { break };
        let entity = &rest[1..semi];
        let decoded = match entity {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            _ => entity
                .strip_prefix("#x")
                .or_else(|| entity.strip_prefix("#X"))
                .map(|hex| u32::from_str_radix(hex, 16))
                .or_else(|| entity.strip_prefix('#').map(str::parse::<u32>))
                .and_then(Result::ok)
                .and_then(char::from_u32),
        };
        if let Some(ch) = decoded {
            out.push(ch);
            rest = &rest[semi + 1..];
        } else {
            out.push('&');
            rest = &rest[1..];
        }
    }
    out.push_str(rest);
    out
}

#[test]
fn html_unescape_decodes_named_and_numeric_references() {
    assert_eq!(
        html_unescape("&#x27;a&#39;&quot;&lt;&amp;lt;&gt;&#X41; & b&unknown;"),
        "'a'\"<&lt;>A & b&unknown;"
    );
}

#[test]
fn report_build_static_records_every_json_parameter_source() {
    let dir = tempfile::tempdir().unwrap();
    let model = write_temp_file(dir.path(), "deltav.gcl", REPORT_MODEL);
    let json = r#"{"isp":"450.0 s"}"#;
    let json_file = write_temp_file(dir.path(), "scenario.json", json);
    let json_file_arg = json_file.to_str().unwrap();
    for (arguments, stdin, expected) in [
        (
            vec!["--params-json", json],
            None,
            format!("--params-json '{json}'"),
        ),
        (
            vec!["--params-json-file", json_file_arg],
            None,
            format!("--params-json-file '{json_file_arg}'"),
        ),
        (
            vec!["--params-json-file", "-"],
            Some(json),
            "--params-json-file -".to_string(),
        ),
    ] {
        let html_path = dir.path().join("out.html");
        let mut command = graphcal_bin();
        command
            .args(["report", "build", "--static"])
            .arg(&model)
            .args(&arguments)
            .arg("--output")
            .arg(&html_path)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped());
        let mut child = command.spawn().expect("failed to run graphcal");
        {
            use std::io::Write as _;
            let mut input = child.stdin.take().expect("piped stdin");
            if let Some(stdin) = stdin {
                input.write_all(stdin.as_bytes()).unwrap();
            }
        }
        let output = child.wait_with_output().unwrap();
        assert!(
            output.status.success(),
            "{arguments:?} stderr: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        let html = std::fs::read_to_string(&html_path).unwrap();
        assert!(
            html.contains("450 s"),
            "{arguments:?}: JSON baseline must display"
        );
        let repro = report_repro_command(&html);
        assert!(repro.ends_with(&expected), "{arguments:?}: {repro}");
    }
}

#[test]
fn report_build_with_failing_assertion_still_writes_page_and_exits_1() {
    let dir = tempfile::tempdir().unwrap();
    let model = write_temp_file(
        dir.path(),
        "failing.gcl",
        "param x: Dimensionless = 1.0;\nnode y: Dimensionless = @x * 2.0;\nassert impossible = @y < 0.0;\n",
    );
    let html_path = dir.path().join("out.html");

    let output = graphcal_bin()
        .args(["report", "build", "--static"])
        .arg(&model)
        .args(["--output"])
        .arg(&html_path)
        .output()
        .expect("failed to run graphcal");
    assert_eq!(output.status.code(), Some(1));
    let html = std::fs::read_to_string(&html_path).unwrap();
    assert!(
        html.contains(">FAIL<"),
        "failed check must render as a badge"
    );
}

#[test]
fn report_build_compile_error_exits_2_without_artifact() {
    let dir = tempfile::tempdir().unwrap();
    let model = write_temp_file(
        dir.path(),
        "broken.gcl",
        "node bad: Dimensionless = 1.0 kg + 1.0 s;\n",
    );
    let html_path = dir.path().join("out.html");

    let output = graphcal_bin()
        .args(["report", "build", "--static"])
        .arg(&model)
        .args(["--output"])
        .arg(&html_path)
        .output()
        .expect("failed to run graphcal");
    assert_eq!(output.status.code(), Some(2));
    assert!(!html_path.exists());
}

fn write_fake_engine(dir: &Path) -> PathBuf {
    let engine_dir = dir.join("engine");
    std::fs::create_dir_all(&engine_dir).unwrap();
    std::fs::write(
        engine_dir.join("graphcal_wasm.js"),
        "var wasm_bindgen = function () {};\n",
    )
    .unwrap();
    std::fs::write(
        engine_dir.join("graphcal_wasm_bg.wasm"),
        b"\x00asm\x01\x00\x00\x00",
    )
    .unwrap();
    engine_dir
}

#[test]
fn report_build_hydrated_embeds_engine_project_and_runtime() {
    let dir = tempfile::tempdir().unwrap();
    let model = write_temp_file(dir.path(), "deltav.gcl", REPORT_MODEL);
    let engine_dir = write_fake_engine(dir.path());
    let html_path = dir.path().join("out.html");

    let output = graphcal_bin()
        .args(["report", "build"])
        .arg(&model)
        .args(["--engine-dir"])
        .arg(&engine_dir)
        .args(["--param", "isp=450.0 s", "--output"])
        .arg(&html_path)
        .output()
        .expect("failed to run graphcal");
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let html = std::fs::read_to_string(&html_path).unwrap();
    // Project sources, baseline bindings, engine payloads, and the runtime.
    assert!(html.contains("id=\"graphcal-project\""));
    // Exact project-relative naming: an absolute or fabricated entry name
    // would ship an artifact the browser engine rejects.
    assert!(html.contains("\"entry\":\"deltav.gcl\""));
    assert!(html.contains("id=\"graphcal-baseline\""));
    // The baseline binding payload itself carries the CLI value (the repro
    // line elsewhere also mentions it, so check the JSON fields).
    assert!(html.contains("\"name\":\"isp\""));
    assert!(html.contains("\"expr\":\"450.0 s\""));
    assert!(html.contains("id=\"graphcal-engine-glue\""));
    assert!(html.contains("id=\"graphcal-engine-wasm\""));
    // Both the shared runtime and the standalone bootstrap must be embedded.
    assert!(html.contains("global.GraphcalReport = { mount: mount }"));
    assert!(html.contains("window.GraphcalReport.mount({"));
    // The static baseline is intact underneath the hydration layer.
    assert!(html.contains("data-decl=\"delta_v\""));
    // Pan/zoom is bound on the continuous-axis figure.
    assert!(html.contains("graphcal_pan_zoom"));
}

#[test]
fn report_build_uses_release_engine_outside_source_checkout() {
    let dir = tempfile::tempdir().unwrap();
    let model = write_temp_file(dir.path(), "deltav.gcl", REPORT_MODEL);
    let html_path = dir.path().join("out.html");

    let output = graphcal_bin()
        .args(["report", "build"])
        .arg(&model)
        .args(["--output"])
        .arg(&html_path)
        .current_dir(dir.path())
        .output()
        .expect("failed to run graphcal");
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let html = std::fs::read_to_string(&html_path).unwrap();
    assert!(html.contains("id=\"graphcal-engine-glue\""));
    assert!(html.contains("id=\"graphcal-engine-wasm\""));
}

#[test]
fn report_build_engine_dir_with_partial_bundle_reports_engine_missing() {
    // One present file must not pass the bundle check: both the glue and the
    // wasm are required, and a half-present dir is "not found", not a read
    // error halfway through packaging.
    let dir = tempfile::tempdir().unwrap();
    let model = write_temp_file(dir.path(), "deltav.gcl", REPORT_MODEL);
    let engine_dir = dir.path().join("engine");
    std::fs::create_dir_all(&engine_dir).unwrap();
    std::fs::write(
        engine_dir.join("graphcal_wasm.js"),
        "var wasm_bindgen = function () {};\n",
    )
    .unwrap();

    let output = graphcal_bin()
        .args(["report", "build"])
        .arg(&model)
        .args(["--engine-dir"])
        .arg(&engine_dir)
        .output()
        .expect("failed to run graphcal");
    assert_eq!(output.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("was not found at"), "stderr: {stderr}");
}

/// CLI-10 (CodeRabbit): capture, loading and hydration share one project
/// root. A symlinked manifest would give the frozen bytes a second identity
/// (and, with an absolute `--root`, move the root the loader sees), so an
/// interactive build rejects it loudly; a static build is unaffected.
#[cfg(unix)]
#[test]
fn report_build_hydrated_rejects_symlinked_manifest() {
    let dir = tempfile::tempdir().unwrap();
    let project = std::path::absolute(dir.path().join("p")).unwrap();
    std::fs::create_dir_all(project.join("sub")).unwrap();
    std::fs::create_dir_all(project.join("src/demo")).unwrap();
    std::fs::write(
        project.join("sub/config.toml"),
        "[package]\nname = \"demo\"\n",
    )
    .unwrap();
    std::os::unix::fs::symlink("sub/config.toml", project.join("graphcal.toml")).unwrap();
    let main = project.join("src/demo/main.gcl");
    std::fs::write(
        &main,
        "param x: Length = 1.0 m;\npub node y: Length = 2.0 * @x;\n",
    )
    .unwrap();
    let engine_dir = write_fake_engine(dir.path());
    let html_path = dir.path().join("out.html");

    for root in [Some(project.as_path()), None] {
        let mut command = graphcal_bin();
        command.args(["report", "build"]).arg(&main);
        if let Some(root) = root {
            command.arg("--root").arg(root);
        }
        let output = command
            .arg("--engine-dir")
            .arg(&engine_dir)
            .arg("--output")
            .arg(&html_path)
            .output()
            .expect("failed to run graphcal");
        assert_eq!(output.status.code(), Some(2), "root: {root:?}");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            stderr.contains(
                "could not capture graphcal.toml: it must be a regular file in the project root, not a symlink"
            ) && stderr.contains("--static"),
            "root: {root:?}: {stderr}"
        );
        assert!(!html_path.exists());
    }

    let output = graphcal_bin()
        .args(["report", "build", "--static"])
        .arg(&main)
        .arg("--root")
        .arg(&project)
        .arg("--output")
        .arg(&html_path)
        .output()
        .expect("failed to run graphcal");
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn report_build_hydrated_ships_dependency_free_manifest() {
    // A manifest without [dependencies] is not a reason to refuse hydration:
    // it ships in the payload so browser module resolution matches disk.
    let dir = tempfile::tempdir().unwrap();
    let engine_dir = write_fake_engine(dir.path());
    let html_path = dir.path().join("out.html");

    let output = graphcal_bin()
        .args([
            "report",
            "build",
            &fixture("valid/multi/rocket_split/src/lib/main.gcl"),
        ])
        .args(["--engine-dir"])
        .arg(&engine_dir)
        .args(["--output"])
        .arg(&html_path)
        .output()
        .expect("failed to run graphcal");
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let html = std::fs::read_to_string(&html_path).unwrap();
    assert!(html.contains("\"entry\":\"src/lib/main.gcl\""));
    assert!(html.contains("\"path\":\"graphcal.toml\""));
}

#[cfg(unix)]
#[test]
fn report_build_hydrated_embeds_package_dependencies() {
    // Dependency sources ship inside isolated package snapshots, not fetched.
    let dir = tempfile::tempdir().unwrap();
    let dep_repo = dir.path().join("units-repo");
    let dep_rev = create_git_package(
        &dep_repo,
        "units",
        "pub const node one: Dimensionless = 1.0;\n",
    );
    let project = dir.path().join("mission");
    let main = write_package_project(
        &project,
        &format!(
            "[dependencies]\nunits_v1 = {{ package = \"units\", git = \"{}\", rev = \"{dep_rev}\" }}\n",
            test_remote_git_url(&dep_repo)
        ),
        "import units_v1.lib::{ one };\nnode two: Dimensionless = @one + 1.0;\n",
    );
    let cache = dir.path().join("cache");
    let lock = graphcal_bin()
        .args(["deps", "lock", "--root", project.to_str().unwrap()])
        .env("GRAPHCAL_CACHE_DIR", &cache)
        .output()
        .expect("failed to run graphcal");
    assert!(
        lock.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&lock.stderr)
    );

    let engine_dir = write_fake_engine(dir.path());
    let output = graphcal_bin()
        .args(["report", "build"])
        .arg(&main)
        .args(["--root", project.to_str().unwrap(), "--engine-dir"])
        .arg(&engine_dir)
        .env("GRAPHCAL_CACHE_DIR", &cache)
        .output()
        .expect("failed to run graphcal");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let html = std::fs::read_to_string(main.with_extension("report.html")).unwrap();
    let payload = html
        .split_once("<script id=\"graphcal-project\" type=\"application/json\">")
        .unwrap()
        .1
        .split_once("</script>")
        .unwrap()
        .0;
    let bundle = graphcal_project::project_bundle::ProjectBundle::from_json(payload).unwrap();
    assert_eq!(bundle.dependencies.len(), 1);
    // CLI-10: the captured metadata ships under its typed kind.
    let metadata: Vec<_> = bundle
        .files
        .iter()
        .filter_map(|artifact| match &artifact.content {
            graphcal_project::project_bundle::ArtifactContent::Manifest(_) => {
                Some((artifact.path.as_str(), "manifest"))
            }
            graphcal_project::project_bundle::ArtifactContent::Lockfile(_) => {
                Some((artifact.path.as_str(), "lockfile"))
            }
            _ => None,
        })
        .collect();
    assert_eq!(
        metadata,
        [("graphcal.lock", "lockfile"), ("graphcal.toml", "manifest")]
    );

    // The same project builds statically: the baseline is computed natively.
    let html_path = dir.path().join("out.html");
    let static_build = graphcal_bin()
        .args(["report", "build", "--static"])
        .arg(&main)
        .args(["--root", project.to_str().unwrap(), "--output"])
        .arg(&html_path)
        .env("GRAPHCAL_CACHE_DIR", &cache)
        .output()
        .expect("failed to run graphcal");
    assert!(
        static_build.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&static_build.stderr)
    );
    assert!(html_path.is_file());
}

#[test]
fn report_metadata_limits_preserve_large_valid_inputs_and_reject_io_errors() {
    let directory = tempfile::tempdir().unwrap();
    let project = directory.path().join("project");
    let main = write_package_project(&project, "", "node x: Dimensionless = 1.0;\n");
    let manifest_path = project.join("graphcal.toml");
    let manifest = std::fs::read_to_string(&manifest_path).unwrap();
    std::fs::write(
        &manifest_path,
        format!("{manifest}\n#{}\n", "x".repeat(4096)),
    )
    .unwrap();
    let locked = graphcal_bin()
        .args(["deps", "lock", "--root"])
        .arg(&project)
        .env("GRAPHCAL_CACHE_DIR", directory.path().join("cache"))
        .output()
        .unwrap();
    assert!(
        locked.status.success(),
        "{}",
        String::from_utf8_lossy(&locked.stderr)
    );
    let lock_path = project.join("graphcal.lock");
    let lock = std::fs::read_to_string(&lock_path).unwrap();
    std::fs::write(
        &lock_path,
        format!("{lock}\n#{}\n", "x".repeat(2 * 1024 * 1024)),
    )
    .unwrap();
    let engine = write_fake_engine(directory.path());
    let build = || {
        graphcal_bin()
            .args(["report", "build"])
            .arg(&main)
            .arg("--engine-dir")
            .arg(&engine)
            .output()
            .unwrap()
    };
    let output = build();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    std::fs::remove_file(&lock_path).unwrap();
    std::fs::create_dir(&lock_path).unwrap();
    let output = build();
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("could not capture graphcal.lock"));
    std::fs::remove_dir(&lock_path).unwrap();
    std::fs::write(
        manifest_path,
        format!("{manifest}\n#{}\n", "x".repeat(2 * 1024 * 1024)),
    )
    .unwrap();
    let output = build();
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("could not capture graphcal.toml"));
}

#[test]
fn report_build_with_missing_engine_override_fails_with_recovery_path() {
    let dir = tempfile::tempdir().unwrap();
    let model = write_temp_file(dir.path(), "deltav.gcl", REPORT_MODEL);
    let html_path = dir.path().join("out.html");

    let output = graphcal_bin()
        .args(["report", "build"])
        .arg(&model)
        .args(["--engine-dir"])
        .arg(dir.path().join("nonexistent"))
        .args(["--output"])
        .arg(&html_path)
        .output()
        .expect("failed to run graphcal");
    assert_eq!(output.status.code(), Some(2));
    assert!(!html_path.exists());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("bundle override"), "stderr: {stderr}");
    assert!(stderr.contains("bundled with the CLI"), "stderr: {stderr}");
}

#[test]
fn report_build_hydrated_rejects_json_parameter_file_baselines() {
    let dir = tempfile::tempdir().unwrap();
    let model = write_temp_file(dir.path(), "deltav.gcl", REPORT_MODEL);
    let engine_dir = write_fake_engine(dir.path());
    let input = dir.path().join("input.json");
    std::fs::write(&input, "{\"isp\": \"450.0 s\"}").unwrap();

    let output = graphcal_bin()
        .args(["report", "build"])
        .arg(&model)
        .args(["--engine-dir"])
        .arg(&engine_dir)
        .args(["--params-json-file"])
        .arg(&input)
        .output()
        .expect("failed to run graphcal");
    assert_eq!(output.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("--param"), "stderr: {stderr}");
    assert!(stderr.contains("--static"), "stderr: {stderr}");
}
