use moon_pdk_test_utils::*;
use serde_json::{Value, json};
use starbase_sandbox::{Sandbox, create_empty_sandbox};
use std::path::Path;
use std::process::Command;
use std::sync::OnceLock;

/// Git settings for these tests and the git commands the plugin runs, instead
/// of the user's own.
fn use_test_git_config() {
    static CONFIG: OnceLock<Sandbox> = OnceLock::new();

    CONFIG.get_or_init(|| {
        let sandbox = create_empty_sandbox();

        sandbox.create_file(
            "gitconfig",
            "[user]\nname = Test\nemail = test@example.com\n\
             [init]\ndefaultBranch = main\n\
             [commit]\ngpgSign = false\n\
             [core]\nautocrlf = false\n\
             [protocol \"file\"]\nallow = always\n\
             [uploadpack]\nallowFilter = true\nallowAnySHA1InWant = true\n",
        );

        // SAFETY: runs once, before any test's git command or plugin call.
        unsafe {
            std::env::set_var("GIT_CONFIG_GLOBAL", sandbox.path().join("gitconfig"));
            std::env::set_var("GIT_CONFIG_NOSYSTEM", "1");
        }

        sandbox
    });
}

fn git(dir: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();

    assert!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

/// Commit a file, and return the commit.
fn commit(dir: &Path, content: &str) -> String {
    std::fs::write(dir.join("file.txt"), content).unwrap();
    git(dir, &["add", "."]);
    git(dir, &["commit", "--quiet", "-m", content]);
    git(dir, &["rev-parse", "HEAD"])
}

/// A clone of a parent repo with submodules at `paths`, none checked out. The
/// clone is a moon workspace.
struct Fixture {
    remotes: Sandbox,
    workspace: MoonWasmSandbox,
}

impl Fixture {
    fn new(paths: &[&str]) -> Self {
        use_test_git_config();

        let remotes = create_empty_sandbox();
        let parent = remotes.path().join("parent");

        std::fs::create_dir_all(&parent).unwrap();
        git(&parent, &["init", "--quiet"]);

        for (i, path) in paths.iter().enumerate() {
            let remote = remotes.path().join(format!("remote{i}"));

            std::fs::create_dir_all(&remote).unwrap();
            git(&remote, &["init", "--quiet"]);
            commit(&remote, "one");
            git(
                &parent,
                &["submodule", "--quiet", "add", &file_url(&remote), path],
            );
        }

        commit(&parent, "parent");

        let workspace = create_empty_moon_sandbox();

        git(workspace.path(), &["init", "--quiet"]);
        git(
            workspace.path(),
            &["pull", "--quiet", &file_url(&parent), "main"],
        );

        Self { remotes, workspace }
    }

    fn path(&self, path: &str) -> std::path::PathBuf {
        self.workspace.path().join(path)
    }

    fn is_checked_out(&self, path: &str) -> bool {
        self.path(path).join("file.txt").exists()
    }

    fn head(&self, path: &str) -> String {
        git(&self.path(path), &["rev-parse", "HEAD"])
    }

    /// Record a new commit for the first submodule in the parent repo, as if
    /// it was pulled, without updating the submodule.
    fn record_new_commit(&self, path: &str) -> String {
        let new = commit(&self.remotes.path().join("remote0"), "two");

        git(
            self.workspace.path(),
            &[
                "update-index",
                "--cacheinfo",
                &format!("160000,{new},{path}"),
            ],
        );

        new
    }

    /// Sync projects, in one plugin instance like one moon run.
    async fn try_sync(&self, sources: &[&str], config: Value) -> Result<(), String> {
        let plugin = self.workspace.create_extension("submodule").await;

        for source in sources {
            plugin
                .plugin
                .call_func_with::<_, SyncProjectInput, SyncOutput>(
                    "sync_project",
                    SyncProjectInput {
                        context: plugin.create_context(),
                        extension_config: config.clone(),
                        project: ProjectFragment {
                            id: Id::raw("project"),
                            source: (*source).into(),
                            ..Default::default()
                        },
                        ..Default::default()
                    },
                )
                .await
                .map(|output| assert!(output.changed_files.is_empty()))
                .map_err(|error| format!("{error:?}"))?;
        }

        Ok(())
    }

    async fn sync(&self, sources: &[&str], config: Value) {
        self.try_sync(sources, config).await.unwrap();
    }
}

fn file_url(path: &Path) -> String {
    let path = path.to_str().unwrap().replace('\\', "/");

    format!(
        "file://{}{path}",
        if path.starts_with('/') { "" } else { "/" }
    )
}

#[tokio::test(flavor = "multi_thread")]
async fn registers_metadata() {
    let sandbox = create_empty_moon_sandbox();
    let plugin = sandbox.create_extension("submodule").await;

    assert_eq!(plugin.metadata.name, "Submodule");
    assert_eq!(plugin.metadata.plugin_version, env!("CARGO_PKG_VERSION"));
}

mod missing {
    use super::*;

    #[tokio::test(flavor = "multi_thread")]
    async fn pulls_only_the_synced_projects_submodule() {
        let fixture = Fixture::new(&["libs/foo", "libs/foo-extra", "libs/bar"]);

        fixture.sync(&["libs/foo"], json!({})).await;

        assert!(fixture.is_checked_out("libs/foo"));
        assert!(!fixture.is_checked_out("libs/foo-extra"));
        assert!(!fixture.is_checked_out("libs/bar"));
        // At the recorded commit, leaving the parent repo unchanged.
        assert_eq!(git(fixture.workspace.path(), &["diff", "--stat"]), "");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn pulls_for_each_project_in_a_run() {
        let fixture = Fixture::new(&["libs/foo", "libs/bar"]);

        fixture
            .sync(&["app", "libs/foo", "libs/bar", "libs/foo"], json!({}))
            .await;

        assert!(fixture.is_checked_out("libs/foo"));
        assert!(fixture.is_checked_out("libs/bar"));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn pulls_a_submodule_inside_a_project() {
        let fixture = Fixture::new(&["app/vendor/sdk"]);

        fixture.sync(&["app"], json!({})).await;

        assert!(fixture.is_checked_out("app/vendor/sdk"));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn pulls_nothing_for_the_root_project() {
        let fixture = Fixture::new(&["libs/foo"]);

        fixture.sync(&["."], json!({})).await;

        assert!(!fixture.is_checked_out("libs/foo"));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn pulls_paths_with_special_characters() {
        let fixture = Fixture::new(&["libs/a [b] c"]);

        fixture.sync(&["libs/a [b] c"], json!({})).await;

        assert!(fixture.is_checked_out("libs/a [b] c"));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn pulls_despite_update_none() {
        let fixture = Fixture::new(&["libs/foo"]);

        git(
            fixture.workspace.path(),
            &["config", "submodule.libs/foo.update", "none"],
        );
        fixture.sync(&["libs/foo"], json!({})).await;

        assert!(fixture.is_checked_out("libs/foo"));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn fails_when_it_cant_pull() {
        let fixture = Fixture::new(&["libs/foo"]);

        std::fs::remove_dir_all(fixture.remotes.path().join("remote0")).unwrap();

        let error = fixture
            .try_sync(&["libs/foo"], json!({}))
            .await
            .unwrap_err();

        assert!(error.contains("Failed to pull submodule"), "{error}");
        assert!(error.contains("libs/foo"), "{error}");
        assert!(error.contains("fatal:"), "{error}");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn filters_clones_by_default() {
        let fixture = Fixture::new(&["libs/foo"]);

        fixture.sync(&["libs/foo"], json!({})).await;

        assert_eq!(
            git(
                &fixture.path("libs/foo"),
                &["config", "remote.origin.partialclonefilter"]
            ),
            "blob:none"
        );
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_null_filter_clones_everything() {
        let fixture = Fixture::new(&["libs/foo"]);

        fixture.sync(&["libs/foo"], json!({ "filter": null })).await;

        assert!(fixture.is_checked_out("libs/foo"));
        assert!(
            !git(&fixture.path("libs/foo"), &["config", "--list", "--local"])
                .contains("partialclonefilter")
        );
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn rejects_filters_that_drop_history() {
        let fixture = Fixture::new(&["libs/foo"]);
        let error = fixture
            .try_sync(&["libs/foo"], json!({ "filter": "tree:0" }))
            .await
            .unwrap_err();

        assert!(error.contains("tree:0"), "{error}");
        assert!(!fixture.is_checked_out("libs/foo"));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn rejects_unknown_settings() {
        let fixture = Fixture::new(&["libs/foo"]);
        let error = fixture
            .try_sync(&["libs/foo"], json!({ "filters": "tree:0" }))
            .await
            .unwrap_err();

        assert!(error.contains("filters"), "{error}");
    }
}

mod unfinished {
    use super::*;

    /// A cloned `libs/foo` whose checkout was interrupted, so it has no index.
    async fn interrupted() -> (Fixture, std::path::PathBuf) {
        let fixture = Fixture::new(&["libs/foo"]);

        fixture.sync(&["libs/foo"], json!({})).await;

        let git_dir = git(
            &fixture.path("libs/foo"),
            &["rev-parse", "--absolute-git-dir"],
        );
        let git_dir = std::path::PathBuf::from(git_dir);

        std::fs::remove_file(git_dir.join("index")).unwrap();
        std::fs::remove_file(fixture.path("libs/foo/file.txt")).unwrap();

        (fixture, git_dir)
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn finishes_a_checkout_without_files() {
        let (fixture, _) = interrupted().await;

        fixture.sync(&["libs/foo"], json!({})).await;

        assert!(fixture.is_checked_out("libs/foo"));
        assert_eq!(git(&fixture.path("libs/foo"), &["status", "--short"]), "");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn finishes_a_checkout_without_a_commit() {
        let (fixture, git_dir) = interrupted().await;
        // Needs a fetch too.
        let new = fixture.record_new_commit("libs/foo");

        std::fs::write(git_dir.join("HEAD"), "ref: refs/heads/none\n").unwrap();
        fixture.sync(&["libs/foo"], json!({})).await;

        assert!(fixture.is_checked_out("libs/foo"));
        assert_eq!(fixture.head("libs/foo"), new);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn never_overwrites_files_in_an_unfinished_checkout() {
        let (fixture, _) = interrupted().await;
        let file = fixture.path("libs/foo/file.txt");

        std::fs::write(&file, "mine").unwrap();

        let error = fixture
            .try_sync(&["libs/foo"], json!({}))
            .await
            .unwrap_err();

        assert!(error.contains("never finished"), "{error}");
        assert_eq!(std::fs::read_to_string(file).unwrap(), "mine");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn restores_deleted_files_without_moving_the_branch() {
        let fixture = Fixture::new(&["libs/foo"]);
        let submodule = fixture.path("libs/foo");

        fixture.sync(&["libs/foo"], json!({})).await;
        git(&submodule, &["checkout", "--quiet", "-b", "wip"]);

        let mine = commit(&submodule, "mine");

        std::fs::remove_file(submodule.join("file.txt")).unwrap();
        fixture.sync(&["libs/foo"], json!({})).await;

        assert!(fixture.is_checked_out("libs/foo"));
        assert_eq!(fixture.head("libs/foo"), mine);
        assert_eq!(git(&submodule, &["branch", "--show-current"]), "wip");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn fails_when_a_pull_checks_out_no_files() {
        let fixture = Fixture::new(&["libs/foo"]);
        let remote = fixture.remotes.path().join("remote0");

        git(&remote, &["rm", "--quiet", "file.txt"]);
        git(&remote, &["commit", "--quiet", "-m", "empty"]);

        let empty = git(&remote, &["rev-parse", "HEAD"]);

        git(
            fixture.workspace.path(),
            &[
                "update-index",
                "--cacheinfo",
                &format!("160000,{empty},libs/foo"),
            ],
        );

        let error = fixture
            .try_sync(&["libs/foo"], json!({}))
            .await
            .unwrap_err();

        assert!(error.contains("libs/foo"), "{error}");
        assert!(error.contains("no files"), "{error}");
    }
}

mod sparse {
    use super::*;

    #[tokio::test(flavor = "multi_thread")]
    async fn pulls_outside_the_parents_sparse_patterns() {
        let fixture = Fixture::new(&["libs/foo"]);

        git(
            fixture.workspace.path(),
            &["sparse-checkout", "set", "--cone", "--sparse-index", "app"],
        );
        assert!(!fixture.path("libs").exists());
        fixture.sync(&["libs/foo"], json!({})).await;

        assert!(fixture.is_checked_out("libs/foo"));
    }
}

mod without_submodules {
    use super::*;

    #[tokio::test(flavor = "multi_thread")]
    async fn does_nothing_without_a_repository() {
        let fixture = Fixture::new(&["libs/foo"]);

        // A copy of the sources, like in an image build.
        std::fs::remove_dir_all(fixture.path(".git")).unwrap();
        fixture.sync(&["libs/foo"], json!({})).await;

        assert!(!fixture.is_checked_out("libs/foo"));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn does_nothing_without_a_modules_file() {
        let fixture = Fixture::new(&[]);

        fixture.sync(&["libs/foo"], json!({})).await;
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn ignores_entries_that_arent_submodules() {
        let fixture = Fixture::new(&["libs/foo"]);

        git(
            fixture.workspace.path(),
            &["rm", "--quiet", "--cached", "libs/foo"],
        );
        fixture.sync(&["libs/foo"], json!({})).await;

        assert!(!fixture.is_checked_out("libs/foo"));
    }
}

mod checked_out {
    use super::*;

    /// A checked-out `libs/foo`, and the commits it's at and should be at.
    async fn outdated(config: &Value) -> (Fixture, String, String) {
        let fixture = Fixture::new(&["libs/foo"]);

        fixture.sync(&["libs/foo"], config.clone()).await;

        let old = fixture.head("libs/foo");
        let new = fixture.record_new_commit("libs/foo");

        assert_ne!(old, new);

        (fixture, old, new)
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn leaves_outdated_submodules_alone_by_default() {
        let (fixture, old, _) = outdated(&json!({})).await;

        fixture.sync(&["libs/foo"], json!({})).await;

        assert_eq!(fixture.head("libs/foo"), old);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn needs_no_remote_when_up_to_date() {
        let fixture = Fixture::new(&["libs/foo"]);

        fixture.sync(&["libs/foo"], json!({})).await;
        std::fs::remove_dir_all(fixture.remotes.path().join("remote0")).unwrap();
        fixture
            .sync(&["libs/foo"], json!({ "updateOutdated": true }))
            .await;
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn updates_clean_published_checkouts() {
        let config = json!({ "updateOutdated": true });
        let (fixture, _, new) = outdated(&config).await;

        fixture.sync(&["libs/foo"], config).await;

        assert_eq!(fixture.head("libs/foo"), new);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn fails_when_it_cant_update() {
        let config = json!({ "updateOutdated": true });
        let (fixture, old, _) = outdated(&config).await;

        std::fs::remove_dir_all(fixture.remotes.path().join("remote0")).unwrap();

        let error = fixture.try_sync(&["libs/foo"], config).await.unwrap_err();

        assert!(error.contains("libs/foo"), "{error}");
        assert_eq!(fixture.head("libs/foo"), old);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn never_updates_a_branch() {
        let config = json!({ "updateOutdated": true });
        let (fixture, old, _) = outdated(&config).await;
        let submodule = fixture.path("libs/foo");

        git(&submodule, &["checkout", "--quiet", "-b", "wip"]);
        fixture.sync(&["libs/foo"], config).await;

        assert_eq!(fixture.head("libs/foo"), old);
        assert_eq!(git(&submodule, &["branch", "--show-current"]), "wip");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn never_updates_uncommitted_changes() {
        let config = json!({ "updateOutdated": true });

        // Modified, then untracked. Settings that hide either don't matter.
        for file in ["file.txt", "new.txt"] {
            let (fixture, old, _) = outdated(&config).await;
            let submodule = fixture.path("libs/foo");

            git(&submodule, &["config", "status.showUntrackedFiles", "no"]);
            std::fs::write(submodule.join(file), "mine").unwrap();
            fixture.sync(&["libs/foo"], config.clone()).await;

            assert_eq!(fixture.head("libs/foo"), old, "{file}");
            assert_eq!(
                std::fs::read_to_string(submodule.join(file)).unwrap(),
                "mine"
            );
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn never_updates_unpublished_commits() {
        let config = json!({ "updateOutdated": true });
        let (fixture, ..) = outdated(&config).await;
        let mine = commit(&fixture.path("libs/foo"), "mine");

        fixture.sync(&["libs/foo"], config).await;

        assert_eq!(fixture.head("libs/foo"), mine);
    }
}
