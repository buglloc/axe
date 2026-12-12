//! Path cache

use crate::{error, variables};
use std::path::PathBuf;

/// A cache of paths associated with names.
#[derive(Clone, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct PathCache {
    /// The cache itself.
    cache: std::collections::HashMap<String, PathBuf>,
    #[cfg_attr(feature = "serde", serde(default))]
    path_revision: u64,
    #[cfg_attr(feature = "serde", serde(default))]
    relative_cwd: Option<PathBuf>,
}

impl PathCache {
    pub(crate) fn is_current(&self, path_revision: u64, cwd: &std::path::Path) -> bool {
        self.path_revision == path_revision
            && self.relative_cwd.as_deref().is_none_or(|old| old == cwd)
    }

    pub(crate) fn update_context(&mut self, path_revision: u64, relative_cwd: Option<PathBuf>) {
        self.reset();
        self.path_revision = path_revision;
        self.relative_cwd = relative_cwd;
    }

    /// Clears all elements from the cache.
    pub fn reset(&mut self) {
        self.cache.clear();
    }

    /// Returns the path associated with the given name.
    ///
    /// # Arguments
    ///
    /// * `name` - The name to lookup.
    pub fn get<S: AsRef<str>>(&self, name: S) -> Option<PathBuf> {
        self.cache.get(name.as_ref()).cloned()
    }

    /// Sets the path associated with the given name.
    ///
    /// # Arguments
    ///
    /// * `name` - The name to set.
    /// * `path` - The path to associate with the name.
    pub fn set<T: Into<String>>(&mut self, name: T, path: PathBuf) {
        self.cache.insert(name.into(), path);
    }

    /// Projects the cache into a shell value.
    pub fn to_value(&self) -> Result<variables::ShellValue, error::Error> {
        let pairs = self
            .cache
            .iter()
            .map(|(k, v)| (Some(k.to_owned()), v.to_string_lossy().to_string()))
            .collect::<Vec<_>>();

        variables::ShellValue::associative_array_from_literals(variables::ArrayLiteral(pairs))
    }

    /// Removes the path associated with the given name, if there is one.
    /// Returns whether or not an entry was removed.
    ///
    /// # Arguments
    ///
    /// * `name` - The name to remove.
    pub fn unset<S: AsRef<str>>(&mut self, name: S) -> bool {
        self.cache.remove(name.as_ref()).is_some()
    }
}

#[cfg(all(unix, feature = "serde"))]
pub(crate) mod worker_serde {
    use std::{borrow::Cow, collections::HashMap, ffi::OsString, path::PathBuf};

    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    use super::PathCache;

    #[derive(Serialize, Deserialize)]
    struct Snapshot<M, P> {
        cache: M,
        path_revision: u64,
        relative_cwd: Option<P>,
    }

    struct Entries<'a>(&'a HashMap<String, PathBuf>);

    impl Serialize for Entries<'_> {
        fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
            serializer.collect_map(self.0.iter().map(|(name, path)| (name, path.as_os_str())))
        }
    }

    pub(crate) fn serialize<S: Serializer>(
        data: &PathCache,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        Snapshot {
            cache: Entries(&data.cache),
            path_revision: data.path_revision,
            relative_cwd: data.relative_cwd.as_deref().map(std::path::Path::as_os_str),
        }
        .serialize(serializer)
    }

    pub(crate) fn deserialize<'de, 'a, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Cow<'a, PathCache>, D::Error> {
        let data = Snapshot::<HashMap<String, OsString>, OsString>::deserialize(deserializer)?;
        Ok(Cow::Owned(PathCache {
            cache: data
                .cache
                .into_iter()
                .map(|(name, path)| (name, path.into()))
                .collect(),
            path_revision: data.path_revision,
            relative_cwd: data.relative_cwd.map(PathBuf::from),
        }))
    }
}
