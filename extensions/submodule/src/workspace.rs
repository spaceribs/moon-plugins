//! Reading moon's workspace config file. Plugins can't read the resolved
//! config, so this is a best effort: settings inherited through `extends`, or
//! in formats other than YAML, aren't seen.

use serde_norway::Value;

/// Where moon's YAML workspace config can be, relative to the workspace root.
pub const CONFIG_FILES: [&str; 4] = [
    ".moon/workspace.yml",
    ".moon/workspace.yaml",
    ".config/moon/workspace.yml",
    ".config/moon/workspace.yaml",
];

/// Whether the config file sets `hasher.walkStrategy` to `glob`.
pub fn walks_with_globs(config: &str) -> bool {
    serde_norway::from_str::<Value>(config)
        .ok()
        .and_then(|config| {
            config
                .get("hasher")?
                .get("walkStrategy")?
                .as_str()
                .map(|strategy| strategy == "glob")
        })
        .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_walk_strategy() {
        assert!(walks_with_globs("hasher:\n  walkStrategy: 'glob'\n"));
        assert!(!walks_with_globs("hasher:\n  walkStrategy: vcs\n"));
        assert!(!walks_with_globs("hasher: {}\n"));
        assert!(!walks_with_globs("projects: ['libs/*']\n"));
        assert!(!walks_with_globs(""));
        assert!(!walks_with_globs("hasher: [\n"));
    }
}
