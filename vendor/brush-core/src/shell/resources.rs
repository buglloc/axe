//! Process attributes carried by each shell rather than changed in the host.

use crate::sys::resource;

impl<SE: crate::ShellExtensions> crate::Shell<SE> {
    /// Returns the file creation mask effective in this shell.
    pub fn umask(&self) -> std::io::Result<u32> {
        self.configured_umask()
            .map_or_else(resource::inherited_umask, Ok)
            .map(u32::from)
    }

    /// Sets the file creation mask for this shell and its children.
    pub fn set_umask(&mut self, mask: u32) -> Result<(), crate::Error> {
        self.process_attributes.umask = Some(
            libc::mode_t::try_from(mask & 0o777).map_err(|_| crate::ErrorKind::InvalidUmask)?,
        );
        Ok(())
    }

    pub(crate) const fn configured_umask(&self) -> Option<libc::mode_t> {
        self.process_attributes.umask
    }

    /// Returns the soft and hard resource limits effective in this shell.
    pub fn resource_limit(&self, resource: rlimit::Resource) -> std::io::Result<(u64, u64)> {
        self.process_attributes
            .limits
            .iter()
            .find_map(|&(item, soft, hard)| (item == resource).then_some((soft, hard)))
            .map_or_else(|| resource.get(), Ok)
    }

    /// Sets the resource limit for this shell and its children.
    pub fn set_resource_limit(
        &mut self,
        resource: rlimit::Resource,
        soft: u64,
        hard: u64,
    ) -> std::io::Result<()> {
        let entry = self
            .process_attributes
            .limits
            .iter_mut()
            .find(|entry| entry.0 == resource);
        let previous = entry.as_deref().map(|&(_, soft, hard)| (soft, hard));
        if previous == Some((soft, hard)) {
            return Ok(());
        }
        resource::validate_limit(resource, previous, soft, hard)?;
        if let Some(entry) = entry {
            *entry = (resource, soft, hard);
        } else {
            self.process_attributes.limits.push((resource, soft, hard));
        }
        Ok(())
    }

    pub(crate) fn configured_resource_limits(&self) -> &[(rlimit::Resource, u64, u64)] {
        &self.process_attributes.limits
    }
}
