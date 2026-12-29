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

    /// The partial clone filter to pull with (`git clone --filter`):
    /// `blob:none`, `blob:limit=<size>`, or `null` for full clones.
    pub filter: Option<String>,

    /// Tune pulled submodules, except in CI, with the main settings Scalar
    /// uses, in each submodule's own git config. Scalar itself isn't needed.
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

impl SubmoduleExtensionConfig {
    /// Only filters that keep every commit and tree are allowed: moon diffs
    /// submodules to find what's affected, and would otherwise fetch trees one
    /// by one while it does.
    pub fn validate(&self) -> Result<(), String> {
        match self.filter.as_deref() {
            None | Some("blob:none") => Ok(()),
            Some(filter)
                if filter
                    .strip_prefix("blob:limit=")
                    .is_some_and(|size| size.starts_with(|c: char| c.is_ascii_digit())) =>
            {
                Ok(())
            }
            Some(filter) => Err(format!(
                "Unsupported `filter` \"{filter}\" for the submodule extension: use \"blob:none\", \"blob:limit=<size>\", or null for full clones"
            )),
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
                "filter": "blob:limit=1m",
                "scalar": true,
                "hashWarning": false,
            }))
            .unwrap(),
            SubmoduleExtensionConfig {
                update_outdated: true,
                filter: Some("blob:limit=1m".into()),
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
    fn only_allows_filters_that_keep_history() {
        let validate =
            |filter: serde_json::Value| parse(json!({ "filter": filter })).unwrap().validate();

        for filter in [json!(null), json!("blob:none"), json!("blob:limit=100k")] {
            assert_eq!(validate(filter), Ok(()));
        }

        for filter in [
            "tree:0",
            "sparse:oid=abc",
            "blob:limit=",
            "combine:blob:none+tree:0",
            "",
        ] {
            assert!(validate(json!(filter)).is_err(), "{filter}");
        }
    }

    #[test]
    fn rejects_unknown_settings() {
        let error = parse(json!({ "updateOutdate": true })).unwrap_err();

        assert!(error.to_string().contains("updateOutdate"), "{error}");
    }
}
