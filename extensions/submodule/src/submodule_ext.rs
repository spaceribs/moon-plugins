use crate::config::SubmoduleExtensionConfig;
use crate::git::{self, Checkout};
use crate::workspace;
use extism_pdk::*;
use moon_pdk::*;
use moon_pdk_api::*;
use std::fs;

#[host_fn]
extern "ExtismHost" {
    fn host_log(input: Json<HostLogInput>);
}

/// Set by git when it runs hooks, where moon may run tasks. They would point
/// every git command at the parent repo, whatever directory it runs in.
const GIT_HOOK_ENV: [&str; 6] = [
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_INDEX_FILE",
    "GIT_PREFIX",
    "GIT_COMMON_DIR",
    "GIT_OBJECT_DIRECTORY",
];

// Plugin variables, which last as long as the plugin instance: one moon run.
const HANDLED_VAR: &str = "handled";
const HASH_WARNED_VAR: &str = "hash-warned";
const REPO_VAR: &str = "repo";

#[plugin_fn]
pub fn register_extension(
    Json(_): Json<RegisterExtensionInput>,
) -> FnResult<Json<RegisterExtensionOutput>> {
    Ok(Json(RegisterExtensionOutput {
        name: "Submodule".into(),
        description: Some("Pull a project's git submodules before its tasks run.".into()),
        plugin_version: env!("CARGO_PKG_VERSION").into(),
    }))
}

#[plugin_fn]
pub fn define_extension_config() -> FnResult<Json<DefineExtensionConfigOutput>> {
    Ok(Json(DefineExtensionConfigOutput {
        schema: schematic::SchemaBuilder::build_root::<SubmoduleExtensionConfig>(),
    }))
}

/// moon runs this before a project's tasks, and for the projects it depends on.
///
/// A pull never changes files of the parent repo, so none are reported: moon
/// marks syncs that change files as invalid in CI.
#[plugin_fn]
pub fn sync_project(Json(input): Json<SyncProjectInput>) -> FnResult<Json<SyncOutput>> {
    let config = parse_extension_config::<SubmoduleExtensionConfig>(input.extension_config)?;
    let root = &input.context.workspace_root;

    config.validate().map_err(|error| anyhow!("{error}"))?;

    let mut output = SyncOutput::default();

    let Some(repo) = Repo::load(root)? else {
        output.skipped = true;

        return Ok(Json(output));
    };

    // Several projects can be in one submodule: handle it (and warn) once.
    let mut handled: Vec<String> = var::get::<Json<_>>(HANDLED_VAR)?
        .map(|Json(handled)| handled)
        .unwrap_or_default();

    for path in &repo.submodules {
        if !git::holds_source(path, input.project.source.as_str()) || handled.contains(path) {
            continue;
        }

        sync_submodule(root, &repo, path, &config)?;

        handled.push(path.to_owned());
        var::set(HANDLED_VAR, Json(&handled))?;
    }

    Ok(Json(output))
}

fn sync_submodule(
    root: &VirtualPath,
    repo: &Repo,
    path: &str,
    config: &SubmoduleExtensionConfig,
) -> AnyResult<()> {
    let repo_path = format!("{}{path}", repo.prefix);
    let staged = git_ok(
        &repo.root_args(),
        &["ls-files", "-z", "--stage", "--", &repo_path],
        root,
    )?;

    // Listed in `.gitmodules`, but not (or no longer) a submodule.
    let Some(recorded) = git::parse_recorded_commit(&staged, &repo_path) else {
        return Ok(());
    };

    let state = inspect_checkout(root, path, &recorded)?;

    match state {
        State::Missing | State::Unfinished => {
            host_log!(stderr, "Pulling submodule <path>{path}</path>");

            if state == State::Missing {
                pull(root, repo, path, &repo_path, config)?;
            } else {
                finish(root, path, &recorded)?;
            }

            verify(root, path, &recorded)?;

            if config.scalar {
                apply_scalar_settings(root, path)?;
            }

            return warn_about_hashing(root, config);
        }
        State::Partial => {
            return Err(anyhow!(
                "Submodule <path>{path}</path> has files, but its checkout never finished. If there's nothing to keep in <path>{path}</path>, delete the folder and run this again"
            ));
        }
        State::Emptied => {
            // Restores from the index, so staged changes and the branch stay.
            host_log!(
                stderr,
                "Restoring the files of submodule <path>{path}</path>"
            );
            git_ok(&["-C", path], &["checkout-index", "--all"], root)?;
        }
        State::CheckedOut => {}
    }

    let head = head_commit(root, path)?.unwrap_or_default();
    let head = head.as_str();

    if head == recorded {
        return Ok(());
    }

    let risk = inspect(root, path)?.update_risk();

    if config.update_outdated && risk.is_none() {
        host_log!(stderr, "Updating submodule <path>{path}</path>");
        pull(root, repo, path, &repo_path, config)?;
        verify(root, path, &recorded)?;

        return warn_about_hashing(root, config);
    }

    let mut message = format!(
        "<caution>Submodule <path>{path}</path> is at {}, but the parent repo records {}.</caution>",
        short(head),
        short(&recorded),
    );

    if config.update_outdated {
        message.push_str(" It wasn't updated.");
    }

    if let Some(risk) = risk {
        message.push_str(&format!(" {risk}."));
    }

    host_log!(
        stderr,
        "{message} To check out the recorded commit, run <shell>git submodule update {}</shell>",
        git::quote(path),
    );

    Ok(())
}

/// How far a submodule's checkout got.
#[derive(PartialEq)]
enum State {
    /// Has no `.git`.
    Missing,
    /// Was cloned, but the checkout was interrupted before it wrote any files.
    Unfinished,
    /// Like `Unfinished`, but some files are there. They could be the user's.
    Partial,
    /// Was checked out, but its files were deleted.
    Emptied,
    CheckedOut,
}

/// An interrupted `git submodule update` leaves a `.git` that makes the
/// submodule look checked out, with no index, or no commit in `HEAD`.
fn inspect_checkout(root: &VirtualPath, path: &str, recorded: &str) -> AnyResult<State> {
    if !root.join(path).join(".git").exists() {
        return Ok(State::Missing);
    }

    let has_files = has_files(root, path)?;

    Ok(
        if head_commit(root, path)?.is_none() || is_index_empty(root, path, recorded)? {
            if has_files {
                State::Partial
            } else {
                State::Unfinished
            }
        } else if has_files {
            State::CheckedOut
        } else {
            State::Emptied
        },
    )
}

/// Whether the submodule's folder has anything besides `.git`.
fn has_files(root: &VirtualPath, path: &str) -> AnyResult<bool> {
    for entry in fs::read_dir(root.join(path))? {
        if entry?.file_name() != ".git" {
            return Ok(true);
        }
    }

    Ok(false)
}

fn head_commit(root: &VirtualPath, path: &str) -> AnyResult<Option<String>> {
    let head = git(
        &["-C", path],
        &["rev-parse", "--quiet", "--verify", "HEAD^{commit}"],
        root,
    )?;

    Ok((head.exit_code == 0).then(|| head.stdout.trim().to_owned()))
}

/// Compares with an empty tree instead of listing files, which large
/// repositories have too many of.
fn is_index_empty(root: &VirtualPath, path: &str, commit: &str) -> AnyResult<bool> {
    let result = git(
        &["-C", path],
        &["diff-index", "--cached", "--quiet", git::empty_tree(commit)],
        root,
    )?;

    match result.exit_code {
        0 => Ok(true),
        1 => Ok(false),
        _ => Err(anyhow!(
            "Failed to read submodule <path>{path}</path>: {}",
            result.get_output().trim()
        )),
    }
}

/// Finish an interrupted checkout. `git submodule update` can't: it fails
/// without a commit in `HEAD`, and does nothing when `HEAD` is already right.
/// Only used when there are no files that `--force` could overwrite.
fn finish(root: &VirtualPath, path: &str, recorded: &str) -> AnyResult<()> {
    let at = ["-C", path];
    let commit = format!("{recorded}^{{commit}}");

    if git(&at, &["cat-file", "-e", &commit], root)?.exit_code != 0 {
        check_pull(path, &git(&at, &["fetch"], root)?)?;
    }

    check_pull(
        path,
        &git(&at, &["checkout", "--force", "--detach", recorded], root)?,
    )
}

/// git can exit successfully without checking anything out, and tasks could
/// then pass without their sources.
fn verify(root: &VirtualPath, path: &str, recorded: &str) -> AnyResult<()> {
    let head = head_commit(root, path)?;

    if head.as_deref() != Some(recorded) {
        return Err(anyhow!(
            "Failed to pull submodule <path>{path}</path>: git succeeded, but the submodule is at {} instead of {}",
            short(head.as_deref().unwrap_or_default()),
            short(recorded),
        ));
    }

    if !has_files(root, path)? || is_index_empty(root, path, recorded)? {
        return Err(anyhow!(
            "Failed to pull submodule <path>{path}</path>: git succeeded, but checked out no files"
        ));
    }

    Ok(())
}

fn check_pull(path: &str, result: &ExecCommandOutput) -> AnyResult<()> {
    if result.exit_code == 0 {
        return Ok(());
    }

    let output = result.get_output();
    let hint = if git::is_auth_failure(&output) {
        "\n\nThe pull runs before any task, so it doesn't get a task's `env` or `envFile`. Git credentials must come from your git config, or from the environment moon runs in."
    } else {
        ""
    };

    Err(anyhow!(
        "Failed to pull submodule <path>{path}</path>: {}{hint}",
        output.trim()
    ))
}

/// Check a submodule out at its recorded commit.
fn pull(
    root: &VirtualPath,
    repo: &Repo,
    path: &str,
    repo_path: &str,
    config: &SubmoduleExtensionConfig,
) -> AnyResult<()> {
    let filter = config
        .filter
        .as_ref()
        .map(|filter| format!("--filter={filter}"));
    // `--checkout` overrides a configured `update = none`, `merge`, or custom
    // command: the project's tasks need the recorded commit.
    let mut args = vec!["submodule", "update", "--init", "--checkout"];

    args.extend(filter.as_deref());
    args.extend(["--", repo_path]);

    check_pull(path, &git(&repo.root_args(), &args, root)?)
}

fn inspect(root: &VirtualPath, path: &str) -> AnyResult<Checkout> {
    let at = ["-C", path];
    let branch = git(&at, &["symbolic-ref", "--quiet", "--short", "HEAD"], root)?;

    Ok(Checkout {
        branch: (branch.exit_code == 0).then(|| branch.stdout.trim().to_owned()),
        // Explicit options, so the user's git config can't hide changes.
        dirty: !git_ok(
            &at,
            &[
                "status",
                "--porcelain",
                "--untracked-files=normal",
                "--ignore-submodules=none",
            ],
            root,
        )?
        .trim()
        .is_empty(),
        published: !git_ok(
            &at,
            &[
                "for-each-ref",
                "--count=1",
                "--contains=HEAD",
                "refs/remotes",
            ],
            root,
        )?
        .trim()
        .is_empty(),
    })
}

/// Apply the settings that make most of Scalar's difference, only in the
/// submodule's own config: `scalar register` also changes the user's global
/// config and schedules maintenance. Problems never stop a task.
fn apply_scalar_settings(root: &VirtualPath, path: &str) -> AnyResult<()> {
    if get_host_env_var("CI")?.is_some() {
        return Ok(());
    }

    let at = ["-C", path];
    let mut commands = vec![
        vec!["config", "--local", "core.untrackedCache", "true"],
        vec!["config", "--local", "index.version", "4"],
        // The setting only applies to new indexes.
        vec!["update-index", "--index-version", "4"],
    ];

    // Not every platform's git has the file monitor. Set last, because later
    // commands would start its daemon.
    if git(&[], &["version", "--build-options"], root)?
        .stdout
        .contains("fsmonitor--daemon")
    {
        commands.push(vec!["config", "--local", "core.fsmonitor", "true"]);
    }

    for command in commands {
        let result = git(&at, &command, root)?;

        if result.exit_code != 0 {
            host_log!(
                stderr,
                "<caution>Failed to apply Scalar's settings to <path>{path}</path>:</caution> {}",
                result.get_output().trim()
            );

            break;
        }
    }

    Ok(())
}

fn warn_about_hashing(root: &VirtualPath, config: &SubmoduleExtensionConfig) -> AnyResult<()> {
    if !config.hash_warning || var::get::<String>(HASH_WARNED_VAR)?.is_some() {
        return Ok(());
    }

    let globs = workspace::CONFIG_FILES
        .iter()
        .find_map(|file| fs::read_to_string(root.join(file)).ok())
        .is_some_and(|config| workspace::walks_with_globs(&config));

    if !globs {
        host_log!(
            stderr,
            "<caution>moon may restore wrong cached results for submodules pulled during a run.</caution> Set <property>hasher.walkStrategy: glob</property> in <file>.moon/workspace.yml</file>, or <property>hashWarning: false</property> on this extension if it's set elsewhere."
        );

        var::set(HASH_WARNED_VAR, "true")?;
    }

    Ok(())
}

/// The git repository the workspace is in, and its submodules.
#[derive(serde::Deserialize, serde::Serialize)]
#[serde(crate = "serde")]
struct Repo {
    /// Path from the workspace to the repository root: empty, or `../` parts.
    up: String,
    /// Path from the repository root to the workspace: empty, or ends in `/`.
    prefix: String,
    /// Submodules in the workspace, relative to it.
    submodules: Vec<String>,
}

impl Repo {
    /// `None` when there's no repository or it has no submodules. Runs git
    /// once per moon run, not once per project.
    fn load(root: &VirtualPath) -> AnyResult<Option<Self>> {
        if let Some(Json(repo)) = var::get::<Json<Option<Self>>>(REPO_VAR)? {
            return Ok(repo);
        }

        let repo = Self::detect(root)?;

        var::set(REPO_VAR, Json(&repo))?;

        Ok(repo)
    }

    fn detect(root: &VirtualPath) -> AnyResult<Option<Self>> {
        let has_modules = root.join(".gitmodules").exists();

        // The common case without submodules needs no git. The repository root
        // can also be above the workspace, which only git can tell.
        if root.join(".git").exists() && !has_modules {
            return Ok(None);
        }

        // Running a missing command would abort the plugin.
        if !command_exists(get_host_environment()?, "git") {
            return if has_modules {
                Err(anyhow!(
                    "The submodule extension needs <shell>git</shell>, but it isn't on PATH"
                ))
            } else {
                Ok(None)
            };
        }

        let location = git(&[], &["rev-parse", "--show-cdup", "--show-prefix"], root)?;

        if location.exit_code != 0 {
            return Ok(None);
        }

        let mut lines = location.stdout.lines();
        let mut repo = Self {
            up: lines.next().unwrap_or_default().to_owned(),
            prefix: lines.next().unwrap_or_default().to_owned(),
            submodules: vec![],
        };

        // Fails when there's no such file, or no submodules in it.
        let paths = git(
            &repo.root_args(),
            &[
                "config",
                "-z",
                "--file",
                ".gitmodules",
                "--get-regexp",
                r"^submodule\..*\.path$",
            ],
            root,
        )?;

        repo.submodules =
            git::to_workspace_paths(git::parse_submodule_paths(&paths.stdout), &repo.prefix);

        Ok((!repo.submodules.is_empty()).then_some(repo))
    }

    /// Options that make git run from the repository root.
    fn root_args(&self) -> Vec<&str> {
        if self.up.is_empty() {
            vec![]
        } else {
            vec!["-C", &self.up]
        }
    }
}

fn git(options: &[&str], args: &[&str], root: &VirtualPath) -> AnyResult<ExecCommandOutput> {
    let mut input = ExecCommandInput::pipe(
        "git",
        options
            .iter()
            .chain(["--literal-pathspecs"].iter())
            .chain(args),
    )
    .cwd(root.clone());

    // Fail instead of waiting for credentials.
    input.env.insert("GIT_TERMINAL_PROMPT".into(), "0".into());

    exec(clean_env(input))
}

/// Run git and return its output, or an error when it fails.
fn git_ok(options: &[&str], args: &[&str], root: &VirtualPath) -> AnyResult<String> {
    let result = git(options, args, root)?;

    if result.exit_code != 0 {
        return Err(anyhow!(
            "<shell>git {}</shell> failed: {}",
            args.join(" "),
            result.get_output().trim()
        ));
    }

    Ok(result.stdout)
}

fn clean_env(mut input: ExecCommandInput) -> ExecCommandInput {
    for name in GIT_HOOK_ENV {
        // A trailing `!` removes the variable.
        input.env.insert(format!("{name}!"), String::new());
    }

    input
}

fn short(commit: &str) -> &str {
    commit.get(..10).unwrap_or("an unknown commit")
}
