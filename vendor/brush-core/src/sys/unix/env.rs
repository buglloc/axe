//! Environment variable retrieval for Unix platforms.

/// Imports only entries representable as shell strings. Lossy conversion
/// could change a path or collapse two distinct names into one variable.
pub(crate) fn get_host_env_vars() -> impl Iterator<Item = (String, String)> {
    std::env::vars_os().filter_map(|(name, value)| {
        match (name.into_string(), value.into_string()) {
            (Ok(name), Ok(value)) => Some((name, value)),
            _ => {
                tracing::warn!("skipping non-UTF-8 environment entry");
                None
            }
        }
    })
}
