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

    if !root.join(path).join(".git").exists() {
        host_log!(stderr, "Pulling submodule <path>{path}</path>");
        pull(root, repo, path, &repo_path, config)?;

        if config.scalar {
            register_with_scalar(root, path)?;
        }

        return warn_about_hashing(root, config);
    }

    let at = ["-C", path];
    let head = git(&at, &["rev-parse", "--verify", "HEAD"], root)?;
    let head = head.stdout.trim();

    if head == recorded {
        return Ok(());
    }

    let risk = inspect(root, path)?.update_risk();

    if config.update_outdated && risk.is_none() {
        host_log!(stderr, "Updating submodule <path>{path}</path>");
        pull(root, repo, path, &repo_path, config)?;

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

    let result = git(&repo.root_args(), &args, root)?;

    if result.exit_code != 0 {
        return Err(anyhow!(
            "Failed to pull submodule <path>{path}</path>: {}",
            result.get_output().trim()
        ));
    }

    Ok(())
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

/// Scalar only makes git faster, so problems with it never stop a task.
fn register_with_scalar(root: &VirtualPath, path: &str) -> AnyResult<()> {
    if get_host_env_var("CI")?.is_some() {
        return Ok(());
    }

    if !command_exists(get_host_environment()?, "scalar") {
        host_log!(
            stderr,
            "<caution>Can't register <path>{path}</path> with Scalar: <shell>scalar</shell> isn't on PATH.</caution>"
        );

        return Ok(());
    }

    let result = exec(clean_env(
        ExecCommandInput::pipe("scalar", ["register", path]).cwd(root.clone()),
    ))?;

    if result.exit_code != 0 {
        host_log!(
            stderr,
            "<caution>Failed to register <path>{path}</path> with Scalar:</caution> {}",
            result.get_output().trim()
        );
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
