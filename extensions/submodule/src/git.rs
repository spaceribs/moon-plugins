//! Reading git's output, and deciding which submodules a project needs.

/// Submodule paths, relative to the repository root, from
/// `git config -z --file .gitmodules --get-regexp '\.path$'`. Each entry is
/// `<key>\n<value>\0`.
pub fn parse_submodule_paths(output: &str) -> Vec<String> {
    output
        .split('\0')
        .filter_map(|entry| entry.split_once('\n'))
        .map(|(_, path)| path.trim_end_matches('/').to_owned())
        .filter(|path| !path.is_empty())
        .collect()
}

/// The commit the parent repo records for a submodule, from
/// `git ls-files -z --stage -- <path>`. `None` when the path isn't a submodule
/// in the index, or is in a merge conflict.
pub fn parse_recorded_commit(output: &str, path: &str) -> Option<String> {
    output.split('\0').find_map(|entry| {
        let (info, entry_path) = entry.split_once('\t')?;
        let mut info = info.split(' ');

        (entry_path == path && info.next()? == "160000" && info.clone().nth(1)? == "0")
            .then(|| info.next().map(str::to_owned))?
    })
}

/// Rebase repository paths onto the moon workspace, whose place in the
/// repository is `prefix` (`git rev-parse --show-prefix`: empty, or ending in
/// `/`). Submodules outside the workspace are dropped: no project's source can
/// be in them.
pub fn to_workspace_paths(paths: Vec<String>, prefix: &str) -> Vec<String> {
    paths
        .into_iter()
        .filter_map(|path| path.strip_prefix(prefix).map(str::to_owned))
        .collect()
}

/// Whether a submodule holds a project's source: it contains, equals, or is
/// inside it. The root project contains every submodule, so it never counts.
pub fn holds_source(submodule: &str, source: &str) -> bool {
    let source = source.trim_start_matches("./").trim_end_matches('/');

    if source.is_empty() || source == "." {
        return false;
    }

    is_same_or_inside(source, submodule) || is_same_or_inside(submodule, source)
}

fn is_same_or_inside(path: &str, parent: &str) -> bool {
    path.strip_prefix(parent)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

/// A submodule that's checked out at another commit than the recorded one.
#[derive(Clone, Debug, Default)]
pub struct Checkout {
    /// The branch that's checked out, if any.
    pub branch: Option<String>,
    /// Has uncommitted changes or untracked files.
    pub dirty: bool,
    /// Its commit is on a remote-tracking branch.
    pub published: bool,
}

impl Checkout {
    /// What updating it could lose or displace, as a sentence without its full
    /// stop, or `None` when it's safe.
    pub fn update_risk(&self) -> Option<String> {
        if self.dirty {
            Some("It has uncommitted changes or untracked files".into())
        } else if let Some(branch) = &self.branch {
            Some(format!("Updating would leave branch {branch}"))
        } else if !self.published {
            Some("Its commit isn't on any remote branch".into())
        } else {
            None
        }
    }
}

/// The hash of an empty tree, in the hash format `commit` uses.
pub fn empty_tree(commit: &str) -> &'static str {
    if commit.len() == 64 {
        "6ef19b41225c5369f1c104d45d8d85efa9b057b53b14b4b9b939dd74decc5321"
    } else {
        "4b825dc642cb6eb9a060e54bf8d69288fbee4904"
    }
}

/// Whether git's output says it couldn't sign in to a remote. Hosts also
/// report private repositories as missing.
pub fn is_auth_failure(output: &str) -> bool {
    let output = output.to_lowercase();

    [
        "could not read username",
        "could not read password",
        "terminal prompts disabled",
        "authentication failed",
        "permission denied (publickey",
        "repository not found",
    ]
    .iter()
    .any(|text| output.contains(text))
}

/// Quote a path for the commands shown in messages.
pub fn quote(path: &str) -> String {
    if path.contains(char::is_whitespace) {
        format!("\"{path}\"")
    } else {
        path.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_paths() {
        assert_eq!(
            parse_submodule_paths(
                "submodule.foo.path\nlibs/foo\0submodule.with space.path\nlibs/with space\0"
            ),
            ["libs/foo", "libs/with space"]
        );
        assert!(parse_submodule_paths("").is_empty());
    }

    #[test]
    fn parses_the_recorded_commit() {
        assert_eq!(
            parse_recorded_commit("160000 abc123 0\tlibs/foo\0", "libs/foo").as_deref(),
            Some("abc123")
        );
        assert_eq!(
            parse_recorded_commit("160000 abc123 0\tlibs/a b\0", "libs/a b").as_deref(),
            Some("abc123")
        );
    }

    #[test]
    fn no_recorded_commit_for_files_conflicts_or_nothing() {
        assert_eq!(parse_recorded_commit("", "libs/foo"), None);
        assert_eq!(
            parse_recorded_commit("100644 abc123 0\tlibs/foo/a\0", "libs/foo"),
            None
        );
        assert_eq!(
            parse_recorded_commit(
                "160000 abc 1\tlibs/foo\x00160000 def 2\tlibs/foo\0",
                "libs/foo"
            ),
            None
        );
    }

    #[test]
    fn rebases_onto_a_nested_workspace() {
        let paths = || vec!["web/libs/foo".to_owned(), "other".to_owned()];

        assert_eq!(to_workspace_paths(paths(), ""), paths());
        assert_eq!(to_workspace_paths(paths(), "web/"), ["libs/foo"]);
    }

    #[test]
    fn matches_submodules_to_a_source() {
        // Equal, containing, and inside.
        assert!(holds_source("libs/foo", "libs/foo"));
        assert!(holds_source("libs/foo", "libs/foo/packages/a"));
        assert!(holds_source("app/vendor/sdk", "app"));
        assert!(holds_source("libs/with space", "libs/with space"));

        assert!(!holds_source("libs/foo-extra", "libs/foo"));
        assert!(!holds_source("libs/foo", "libs/foo-extra"));
        assert!(!holds_source("libs/bar", "libs/foo"));
    }

    #[test]
    fn the_root_project_needs_no_submodule() {
        assert!(!holds_source("libs/foo", "."));
        assert!(!holds_source("libs/foo", ""));
        assert!(!holds_source("libs/foo", "./"));
    }

    #[test]
    fn only_clean_detached_published_checkouts_are_safe_to_move() {
        let safe = Checkout {
            published: true,
            ..Default::default()
        };

        assert_eq!(safe.update_risk(), None);

        for checkout in [
            Checkout {
                dirty: true,
                ..safe.clone()
            },
            Checkout {
                branch: Some("wip".into()),
                ..safe.clone()
            },
            Checkout {
                published: false,
                ..safe
            },
        ] {
            assert!(checkout.update_risk().is_some(), "{checkout:?}");
        }
    }

    #[test]
    fn picks_the_empty_tree_by_hash_format() {
        assert_eq!(empty_tree(&"a".repeat(40)).len(), 40);
        assert_eq!(empty_tree(&"a".repeat(64)).len(), 64);
    }

    #[test]
    fn recognizes_auth_failures() {
        assert!(is_auth_failure(
            "fatal: could not read Username for 'https://github.com': terminal prompts disabled"
        ));
        assert!(is_auth_failure(
            "git@github.com: Permission denied (publickey)."
        ));
        assert!(is_auth_failure("remote: Repository not found."));
        assert!(!is_auth_failure(
            "fatal: '/missing' does not appear to be a git repository"
        ));
    }

    #[test]
    fn quotes_paths_with_spaces() {
        assert_eq!(quote("libs/foo"), "libs/foo");
        assert_eq!(quote("libs/a b"), "\"libs/a b\"");
    }
}
