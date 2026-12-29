use serde::Deserialize;

/// Settings for the submodule extension, configured in `.moon/extensions.yml`.
///
/// ```yaml
/// submodule:
///   plugin: "github://spaceribs/moon-plugins/submodule_extension"
///   updateOutdated: true
/// ```
#[derive(Clone, Debug, Deserialize, PartialEq, schematic::Schematic)]
#[serde(default, deny_unknown_fields, rename_all = "camelCase")]
pub struct SubmoduleExtensionConfig {
    /// Move a checked-out submodule to the commit the parent repo records,
    /// when that can't lose work: it has no uncommitted or untracked files, no
    /// branch is checked out, and its current commit is published.
    pub update_outdated: bool,

    /// The partial clone filter to pull with (`git clone --filter`), or `null`
    /// for full clones.
    pub filter: Option<String>,

    /// Register pulled submodules with Scalar, except in CI. This changes the
    /// user's global git config and schedules background maintenance.
    pub scalar: bool,

    /// Warn after a pull when `hasher.walkStrategy` isn't known to be `glob`.
    pub hash_warning: bool,
}

impl Default for SubmoduleExtensionConfig {
    fn default() -> Self {
        Self {
            update_outdated: false,
            filter: Some("blob:none".into()),
            scalar: false,
            hash_warning: true,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn parse(value: serde_json::Value) -> Result<SubmoduleExtensionConfig, serde_json::Error> {
        serde_json::from_value(value)
    }

    #[test]
    fn has_defaults() {
        let config = parse(json!({})).unwrap();

        assert_eq!(config, SubmoduleExtensionConfig::default());
        assert_eq!(config.filter.as_deref(), Some("blob:none"));
        assert!(!config.update_outdated);
        assert!(!config.scalar);
        assert!(config.hash_warning);
    }

    #[test]
    fn parses_settings() {
        assert_eq!(
            parse(json!({
                "updateOutdated": true,
                "filter": "tree:0",
                "scalar": true,
                "hashWarning": false,
            }))
            .unwrap(),
            SubmoduleExtensionConfig {
                update_outdated: true,
                filter: Some("tree:0".into()),
                scalar: true,
                hash_warning: false,
            }
        );
    }

    #[test]
    fn a_null_filter_disables_it() {
        assert_eq!(parse(json!({ "filter": null })).unwrap().filter, None);
    }

    #[test]
    fn rejects_unknown_settings() {
        let error = parse(json!({ "updateOutdate": true })).unwrap_err();

        assert!(error.to_string().contains("updateOutdate"), "{error}");
    }
}
