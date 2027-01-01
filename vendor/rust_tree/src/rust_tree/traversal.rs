use std::fs;
use std::fs::OpenOptions;
use std::io;
use std::io::{BufWriter, Write};
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

// Add import for Unix permissions
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;

use crate::rust_tree::display::{color_spec, Colors, Kind};
use crate::rust_tree::icons::IconManager;
// Conditionally import the permissions formatter only on Unix
#[cfg(unix)]
use crate::rust_tree::display::format_permissions_unix;
use crate::rust_tree::fromfile::{parse_file_listing, read_file_listing, FileEntry};
use crate::rust_tree::gitignore::{glob_text, GitignoreRules};
use crate::rust_tree::options::{ListingOptions, TreeOptions};
use crate::rust_tree::utils::bytes_to_human_readable;

fn format_date(time: SystemTime) -> String {
    let seconds = match time.duration_since(UNIX_EPOCH) {
        Ok(d) => i128::from(d.as_secs()),
        Err(e) => {
            -i128::from(e.duration().as_secs()) - i128::from(e.duration().subsec_nanos() != 0)
        }
    };
    let days = seconds.div_euclid(86400);
    let clock = seconds.rem_euclid(86400);
    // Each Gregorian 400-year cycle has exactly 146097 days.
    let mut year = 1970 + days.div_euclid(146097) * 400;
    let mut day = days.rem_euclid(146097);
    let leap = |y: i128| y % 4 == 0 && (y % 100 != 0 || y % 400 == 0);
    loop {
        let length = if leap(year) { 366 } else { 365 };
        if day < length {
            break;
        }
        day -= length;
        year += 1;
    }
    let feb = if leap(year) { 29 } else { 28 };
    let mut month = 1;
    for length in [31, feb, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31] {
        if day < length {
            break;
        }
        day -= length;
        month += 1;
    }
    format!(
        "{year:04}-{month:02}-{:02} {:02}:{:02}:{:02}",
        day + 1,
        clock / 3600,
        clock / 60 % 60,
        clock % 60
    )
}

#[test]
fn dates_span_epoch_and_centuries() {
    use std::time::Duration;
    assert_eq!(
        format_date(UNIX_EPOCH - Duration::from_millis(1)),
        "1969-12-31 23:59:59"
    );
    for (seconds, date) in [
        (951782400, "2000-02-29"),
        (3155760000, "2070-01-01"),
        (4107542400, "2100-03-01"),
    ] {
        assert_eq!(
            format_date(UNIX_EPOCH + Duration::from_secs(seconds)),
            format!("{date} 00:00:00")
        );
    }
}

pub struct EntryInfo {
    pub path: std::path::PathBuf,
    pub metadata: fs::Metadata,
    pub target: Option<Kind>,
    pub children: Vec<EntryInfo>,
}

impl EntryInfo {
    fn targets_dir(&self) -> bool {
        self.metadata.is_dir() || matches!(self.target, Some(Kind::Directory(_)))
    }

    pub fn name(&self) -> &std::ffi::OsStr {
        self.path.file_name().unwrap_or_default()
    }

    pub fn display_name(&self, options: &TreeOptions) -> &std::ffi::OsStr {
        if options.full_path {
            self.path.as_os_str()
        } else {
            self.name()
        }
    }
}

fn is_excluded(options: &TreeOptions, name: &str, relative_path: &Path) -> bool {
    let path_options = glob::MatchOptions {
        require_literal_separator: true,
        ..glob::MatchOptions::new()
    };
    options.exclude_patterns.iter().any(|pattern| {
        pattern.matches(name)
            || (pattern.as_str().contains(std::path::is_separator)
                && pattern.matches_with(&glob_text(relative_path.as_os_str()), path_options))
    })
}

fn read_entry(
    entry: &fs::DirEntry,
    options: &ListingOptions<'_>,
    parent_matched: bool,
    rules: &GitignoreRules,
    root: &Path,
    lookup_type: impl FnOnce(&fs::DirEntry) -> io::Result<fs::FileType>,
) -> io::Result<Option<EntryInfo>> {
    let name = entry.file_name();
    if !options.base.all_files && name.as_encoded_bytes().starts_with(b".") {
        return Ok(None);
    }
    let name = glob_text(&name);
    let path = entry.path();
    let relative_path = || path.strip_prefix(root).unwrap_or(&path);
    if !options.base.exclude_patterns.is_empty()
        && is_excluded(options.base, &name, relative_path())
    {
        return Ok(None);
    }
    let file_type = match lookup_type(entry) {
        Ok(file_type) => file_type,
        Err(error) if options.base.dir_only || !rules.is_empty() => {
            eprintln!("Warning: Could not get file type for {path:?}: {error}");
            return Ok(None);
        }
        Err(error) => return Err(error),
    };
    if !rules.is_empty() && rules.is_ignored(relative_path(), file_type.is_dir()) {
        return Ok(None);
    }
    if !file_type.is_dir()
        && !parent_matched
        && options.has_includes()
        && !options.matches_include(&name)
    {
        return Ok(None);
    }
    let target = file_type.is_symlink().then(|| Kind::target(&path));
    if options.base.dir_only && !file_type.is_dir() && !matches!(target, Some(Kind::Directory(_))) {
        return Ok(None);
    }
    let metadata = entry.metadata()?;
    #[cfg(windows)]
    if !options.base.all_files {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_HIDDEN: u32 = 0x2;
        if metadata.file_attributes() & FILE_ATTRIBUTE_HIDDEN != 0 {
            return Ok(None);
        }
    }
    Ok(Some(EntryInfo {
        path,
        metadata,
        target,
        children: Vec::new(),
    }))
}

pub struct Names<'a> {
    pub icons: Option<&'a IconManager>,
    pub colors: Colors<'a>,
}

impl Names<'_> {
    pub fn write_entry(
        &self,
        writer: &mut impl Write,
        options: &ListingOptions<'_>,
        entry: &EntryInfo,
        display: &[u8],
    ) -> io::Result<()> {
        if let Some(icons) = self.icons {
            write!(
                writer,
                "{} ",
                icons.get_icon_for_entry(&entry.path, entry.targets_dir())
            )?;
        }
        let filename = entry.name();
        let kind = Kind::from(&entry.metadata);
        let code = match entry.target {
            Some(target) => self.colors.link_code(target, filename.as_encoded_bytes()),
            None => self.colors.code(kind, filename.as_encoded_bytes()),
        };
        let highlight = options.highlight
            && !options.base.no_color
            && (!entry.metadata.is_dir() || options.base.match_dirs)
            && options.matches_include(&glob_text(filename));
        self.colors.write(writer, display, code, highlight)
    }
}

fn write_entry_line(
    writer: &mut impl Write,
    info: &EntryInfo,
    listing: &ListingOptions<'_>,
    indent_state: &[bool],
    is_last: bool,
    names: &Names,
) -> io::Result<()> {
    let options = listing.base;
    let metadata = &info.metadata;
    #[cfg(unix)]
    if options.print_permissions {
        write!(
            writer,
            "{} ",
            format_permissions_unix(metadata.permissions().mode())
        )?;
    }
    if !options.no_indent {
        for &last in indent_state {
            writer.write_all(if last {
                b"    "
            } else if options.ascii {
                b"|   "
            } else {
                "│   ".as_bytes()
            })?;
        }
        writer.write_all(match (is_last, options.ascii) {
            (true, true) => b"`-- ",
            (false, true) => b"|-- ",
            (true, false) => "└── ".as_bytes(),
            (false, false) => "├── ".as_bytes(),
        })?;
    }
    names.write_entry(
        writer,
        listing,
        info,
        info.display_name(options).as_encoded_bytes(),
    )?;
    if options.classify {
        writer.write_all(Kind::from(metadata).indicator())?;
    }
    if !metadata.is_dir() && (options.print_size || options.human_readable) {
        let size = metadata.len();
        if options.human_readable {
            write!(writer, " [{}]", bytes_to_human_readable(size))?;
        } else {
            write!(writer, " [{size:5}B]")?;
        }
    }
    if options.print_mod_date {
        write!(writer, " [{}]", format_date(metadata.modified()?))?;
    }
    writeln!(writer)
}

fn has_pattern_filter(options: &ListingOptions<'_>) -> bool {
    options.has_includes() || !options.base.exclude_patterns.is_empty()
}

fn dir_matches_pattern(path: &Path, options: &ListingOptions<'_>) -> bool {
    options.base.match_dirs
        && path
            .file_name()
            .is_some_and(|name| options.matches_include(&glob_text(name)))
}

/// Append the children of an already selected directory. A true indent entry
/// marks a last ancestor. Limits govern descent from the supplied depth.
#[allow(clippy::too_many_arguments)]
pub fn traverse_directory<P: AsRef<Path>, W: Write>(
    writer: &mut W,
    root_path: P,
    current_path: &Path,
    options: &TreeOptions,
    depth: usize,
    stats: &mut (u64, u64),
    indent_state: &[bool],
    icon_manager: &IconManager,
) -> std::io::Result<bool> {
    let listing = ListingOptions::new(options);
    let spec = color_spec(options);
    let walk = Walk {
        root: root_path.as_ref(),
        options: &listing,
        names: Names {
            icons: options.icons.then_some(icon_manager),
            colors: Colors::parse(&spec),
        },
    };
    let reader = fs::read_dir(current_path).map_err(|error| {
        eprintln!("Error reading directory {current_path:?}: {error}");
        error
    })?;
    walk.run(
        writer,
        raw_entries(reader, current_path, None),
        depth,
        stats,
        indent_state,
        depth > 0 && dir_matches_pattern(current_path, &listing),
        &GitignoreRules::new(),
    )
}

fn raw_entries(reader: fs::ReadDir, path: &Path, file_limit: Option<u64>) -> Vec<fs::DirEntry> {
    let mut entries = Vec::new();
    for (index, result) in (0u64..).zip(reader) {
        if let Err(error) = &result {
            eprintln!("Warning: Could not read entry in {path:?}: {error}");
        }
        if file_limit.is_some_and(|limit| index >= limit) {
            return Vec::new();
        }
        if let Ok(entry) = result {
            entries.push(entry);
        }
    }
    entries
}

pub struct Walk<'a> {
    pub root: &'a Path,
    pub options: &'a ListingOptions<'a>,
    pub names: Names<'a>,
}

impl Walk<'_> {
    pub fn root_entries(&self) -> io::Result<(Vec<EntryInfo>, GitignoreRules)> {
        let rules = if self.options.gitignore {
            GitignoreRules::load_for_root(self.root)
        } else {
            GitignoreRules::new()
        };
        let reader = fs::read_dir(self.root)?;
        let raw = if self.options.base.level == Some(0) {
            Vec::new()
        } else {
            raw_entries(reader, self.root, None)
        };
        Ok((self.prepare(raw, 0, false, &rules)?, rules))
    }

    pub fn prune(&self) -> bool {
        self.options.base.prune
            && !self.options.base.dir_only
            && (has_pattern_filter(self.options) || self.options.gitignore)
    }

    fn prepare(
        &self,
        raw: Vec<fs::DirEntry>,
        depth: usize,
        matched: bool,
        rules: &GitignoreRules,
    ) -> io::Result<Vec<EntryInfo>> {
        let options = self.options;
        let mut entries = Vec::new();
        for entry in raw {
            if let Some(info) = read_entry(
                &entry,
                options,
                matched,
                rules,
                self.root,
                fs::DirEntry::file_type,
            )? {
                entries.push(info);
            }
        }
        entries.sort_by(|a, b| {
            if options.base.dirs_first && a.targets_dir() != b.targets_dir() {
                return b.targets_dir().cmp(&a.targets_dir());
            }
            let by_name = || a.path.file_name().cmp(&b.path.file_name());
            let order = if options.base.sort_by_time {
                let time = |info: &EntryInfo| info.metadata.modified().unwrap_or(UNIX_EPOCH);
                time(a).cmp(&time(b)).then_with(by_name)
            } else {
                by_name()
            };
            if options.base.reverse {
                order.reverse()
            } else {
                order
            }
        });
        if self.prune() {
            for info in &mut entries {
                if info.metadata.is_dir() {
                    info.children = self.children(&info.path, depth, rules)?.0;
                }
            }
            entries.retain(|info| {
                !info.metadata.is_dir()
                    || !info.children.is_empty()
                    || dir_matches_pattern(&info.path, options)
            });
        }
        Ok(entries)
    }

    pub fn children(
        &self,
        path: &Path,
        depth: usize,
        rules: &GitignoreRules,
    ) -> io::Result<(Vec<EntryInfo>, Option<GitignoreRules>)> {
        if self
            .options
            .base
            .level
            .is_some_and(|limit| depth + 1 >= limit as usize)
        {
            return Ok((Vec::new(), None));
        }
        let raw = raw_entries(fs::read_dir(path)?, path, self.options.base.file_limit);
        if raw.is_empty() {
            return Ok((Vec::new(), None));
        }
        let nested = if self.options.gitignore {
            rules.extend_with_dir(path, self.root)
        } else {
            None
        };
        let entries = self.prepare(
            raw,
            depth + 1,
            dir_matches_pattern(path, self.options),
            nested.as_ref().unwrap_or(rules),
        )?;
        Ok((entries, nested))
    }

    #[allow(clippy::too_many_arguments)]
    fn run(
        &self,
        writer: &mut impl Write,
        raw: Vec<fs::DirEntry>,
        depth: usize,
        stats: &mut (u64, u64),
        indent: &[bool],
        matched: bool,
        rules: &GitignoreRules,
    ) -> io::Result<bool> {
        let entries = self.prepare(raw, depth, matched, rules)?;
        let found = !entries.is_empty();
        self.emit(writer, entries, depth, stats, &mut indent.to_vec(), rules)?;
        Ok(found)
    }

    fn emit(
        &self,
        writer: &mut impl Write,
        entries: Vec<EntryInfo>,
        depth: usize,
        stats: &mut (u64, u64),
        indent: &mut Vec<bool>,
        rules: &GitignoreRules,
    ) -> io::Result<()> {
        let count = entries.len();
        for (i, info) in entries.into_iter().enumerate() {
            let last = i + 1 == count;
            write_entry_line(writer, &info, self.options, indent, last, &self.names)?;
            if self.prune() && info.metadata.is_dir() {
                // A partial write must not credit the caller with a pruned subtree.
                let mut subtree = (1, 0);
                indent.push(last);
                self.emit(
                    writer,
                    info.children,
                    depth + 1,
                    &mut subtree,
                    indent,
                    rules,
                )?;
                indent.pop();
                stats.0 += subtree.0;
                stats.1 += subtree.1;
                continue;
            }
            if info.targets_dir() {
                stats.0 += 1;
            } else {
                stats.1 += 1;
            }
            if !info.metadata.is_dir()
                || self
                    .options
                    .base
                    .level
                    .is_some_and(|limit| depth + 1 >= limit as usize)
            {
                continue;
            }
            indent.push(last);
            let (children, nested) = self.children(&info.path, depth, rules)?;
            self.emit(
                writer,
                children,
                depth + 1,
                stats,
                indent,
                nested.as_ref().unwrap_or(rules),
            )?;
            indent.pop();
        }
        Ok(())
    }
}

pub fn list_directory<P: AsRef<Path>>(path: P, options: &TreeOptions) -> io::Result<()> {
    ListingOptions::new(options).list_directory(path)
}

/// Lists the directory structure and returns it as a String instead of writing to stdout.
///
/// # Arguments
/// * `path` - The path to list
/// * `options` - TreeOptions to control the output format
///
/// # Returns
/// * `Ok(String)` - The formatted directory tree as a string
/// * `Err(io::Error)` - If an error occurs during traversal
///
/// # Example
/// ```rust,no_run
/// use rust_tree::rust_tree::options::TreeOptions;
/// use rust_tree::rust_tree::traversal::list_directory_as_string;
///
/// let options = TreeOptions::default();
/// let tree_output = list_directory_as_string(".", &options).unwrap();
/// ```
pub fn list_directory_as_string<P: AsRef<Path>>(
    path: P,
    options: &TreeOptions,
) -> std::io::Result<String> {
    ListingOptions::new(options).list_directory_as_string(path)
}

impl ListingOptions<'_> {
    /// Write the listing to the configured output file or stdout.
    pub fn list_directory(&self, path: impl AsRef<Path>) -> io::Result<()> {
        let path = path.as_ref();
        if self.base.from_file {
            let entries = parse_file_listing(read_file_listing(path)?);
            display_virtual_tree_with_writer(path, &entries, self, create_writer(self.base)?)
        } else {
            if self.base.output_file.is_some() || self.base.full_path {
                fs::read_dir(path)?;
            }
            list_from_filesystem_with_writer(path, self, create_writer(self.base)?)
        }
    }

    /// Capture the listing as text, including any requested highlighting.
    pub fn list_directory_as_string(&self, path: impl AsRef<Path>) -> io::Result<String> {
        let path = path.as_ref();
        let mut buffer = Vec::new();
        if self.base.from_file {
            let entries = parse_file_listing(read_file_listing(path)?);
            display_virtual_tree_with_writer(path, &entries, self, &mut buffer)?;
        } else {
            list_from_filesystem_with_writer(path, self, &mut buffer)?;
        }
        String::from_utf8(buffer).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
    }
}

fn create_writer(options: &TreeOptions) -> std::io::Result<Box<dyn Write>> {
    match &options.output_file {
        Some(filename) => {
            let file = OpenOptions::new()
                .write(true)
                .create(true)
                .truncate(true)
                .open(filename)?;
            Ok(Box::new(BufWriter::new(file)))
        }
        None => Ok(Box::new(BufWriter::new(io::stdout()))),
    }
}

fn write_root(
    writer: &mut impl Write,
    path: &Path,
    options: &TreeOptions,
    colors: &Colors<'_>,
) -> io::Result<()> {
    let kind = Kind::from(&path.symlink_metadata()?);
    colors.write(
        writer,
        path.as_os_str().as_encoded_bytes(),
        colors.code(kind, b""),
        false,
    )?;
    if options.classify {
        writer.write_all(kind.indicator())?;
    }
    writeln!(writer)
}

fn list_from_filesystem_with_writer<W: Write>(
    current_path: &Path,
    options: &ListingOptions<'_>,
    mut writer: W,
) -> std::io::Result<()> {
    let spec = color_spec(options.base);
    let icon_manager = options.base.icons.then(IconManager::new);
    let walk = Walk {
        root: current_path,
        options,
        names: Names {
            icons: icon_manager.as_ref(),
            colors: Colors::parse(&spec),
        },
    };
    write_root(&mut writer, current_path, options.base, &walk.names.colors)?;
    let (entries, rules) = walk.root_entries()?;
    let mut stats = (u64::from(!entries.is_empty()), 0);
    walk.emit(&mut writer, entries, 0, &mut stats, &mut Vec::new(), &rules)?;

    if !options.base.no_report {
        let dir_str = if stats.0 == 1 {
            "directory"
        } else {
            "directories"
        };
        if options.base.dir_only {
            writeln!(writer, "\n{} {}", stats.0, dir_str)?;
        } else {
            let file_str = if stats.1 == 1 { "file" } else { "files" };
            writeln!(
                writer,
                "\n{} {}, {} {}",
                stats.0, dir_str, stats.1, file_str
            )?;
        }
    }

    writer.flush()?;
    Ok(())
}

fn display_virtual_tree_with_writer<W: Write>(
    input_path: &Path,
    entries: &[FileEntry],
    options: &ListingOptions<'_>,
    mut writer: W,
) -> std::io::Result<()> {
    use std::collections::HashMap;

    let spec = color_spec(options.base);
    let colors = Colors::parse(&spec);
    write_root(&mut writer, input_path, options.base, &colors)?;

    // Build hierarchy
    let mut children: HashMap<String, Vec<&FileEntry>> = HashMap::new();

    for entry in entries {
        if entry.path.is_empty() {
            continue;
        }

        let parent = if let Some(pos) = entry.path.rfind('/') {
            entry.path[..pos].to_string()
        } else {
            String::new()
        };

        children.entry(parent).or_default().push(entry);
    }

    // Sort entries in each directory
    for child_list in children.values_mut() {
        child_list.sort_by(|a, b| {
            // --dirs-first groups regardless of sort direction; the filesystem
            // renderer reverses within each group, so do the same here.
            if options.base.dirs_first && a.is_dir != b.is_dir {
                return if a.is_dir {
                    std::cmp::Ordering::Less
                } else {
                    std::cmp::Ordering::Greater
                };
            }
            let ordering = a.path.cmp(&b.path);
            if options.base.reverse {
                ordering.reverse()
            } else {
                ordering
            }
        });
    }

    let mut stats = (0, 0); // (directories, files)

    // Create icon manager
    let icon_manager = options.base.icons.then(IconManager::new);

    // Display tree starting from root
    if let Some(root_children) = children.get("") {
        display_virtual_entries(
            &mut writer,
            root_children,
            &children,
            options,
            &mut stats,
            &Names {
                icons: icon_manager.as_ref(),
                colors,
            },
        )?;
        stats.0 += u32::from(stats.0 != 0 || stats.1 != 0);
    }

    if !options.base.no_report {
        let dir_str = if stats.0 == 1 {
            "directory"
        } else {
            "directories"
        };
        if options.base.dir_only {
            writeln!(writer, "\n{} {}", stats.0, dir_str)?;
        } else {
            let file_str = if stats.1 == 1 { "file" } else { "files" };
            writeln!(
                writer,
                "\n{} {}, {} {}",
                stats.0, dir_str, stats.1, file_str
            )?;
        }
    }

    writer.flush()?;
    Ok(())
}

/// Children to descend into for a virtual directory, or `None` when
/// `--filelimit` says the directory has too many entries to expand.
fn virtual_children<'a, 'b>(
    entry: &FileEntry,
    all_children: &'a std::collections::HashMap<String, Vec<&'b FileEntry>>,
    options: &ListingOptions<'_>,
) -> Option<&'a [&'b FileEntry]> {
    let children = all_children.get(&entry.path)?;
    match options.base.file_limit {
        Some(limit) if children.len() as u64 > limit => None,
        _ => Some(children),
    }
}

fn virtual_name(entry: &FileEntry) -> &str {
    // Imported listings can contain literal "." and ".." directory names.
    entry.path.rsplit('/').next().unwrap_or_default()
}

fn collect_virtual_entries<'a>(
    entries: &[&'a FileEntry],
    all_children: &std::collections::HashMap<String, Vec<&'a FileEntry>>,
    options: &ListingOptions<'_>,
    depth: usize,
    matched: bool,
    visible: &mut Vec<(&'a FileEntry, usize, bool)>,
) -> io::Result<()> {
    if options
        .base
        .level
        .is_some_and(|limit| depth >= limit as usize)
    {
        return Ok(());
    }
    let prune = options.base.prune && has_pattern_filter(options) && !options.base.dir_only;
    let mut previous: Option<usize> = None;
    for &entry in entries {
        if should_skip_virtual_entry(entry, options, matched)? {
            continue;
        }
        let index = visible.len();
        visible.push((entry, depth, true));
        if entry.is_dir {
            let child_matched = options.base.match_dirs && {
                let filename = virtual_name(entry);
                options.matches_include(filename)
            };
            if let Some(children) = virtual_children(entry, all_children, options) {
                collect_virtual_entries(
                    children,
                    all_children,
                    options,
                    depth + 1,
                    child_matched,
                    visible,
                )?;
            }
            if prune && !child_matched && visible.len() == index + 1 {
                visible.pop();
                continue;
            }
        }
        if let Some(sibling) = previous.replace(index) {
            visible[sibling].2 = false;
        }
    }
    Ok(())
}

fn display_virtual_entries<W: Write>(
    writer: &mut W,
    entries: &[&FileEntry],
    all_children: &std::collections::HashMap<String, Vec<&FileEntry>>,
    options: &ListingOptions<'_>,
    stats: &mut (u32, u32),
    names: &Names,
) -> io::Result<()> {
    let mut visible = Vec::new();
    collect_virtual_entries(entries, all_children, options, 0, false, &mut visible)?;
    let mut indent = Vec::new();
    for (entry, depth, last) in visible {
        indent.truncate(depth);
        let size = match entry.size {
            Some(0) if entry.is_dir && all_children.contains_key(&entry.path) => None,
            size => size,
        };
        display_virtual_entry(writer, entry, size, options, &indent, last, names)?;
        if entry.is_dir {
            stats.0 += 1;
            indent.push(!last);
        } else {
            stats.1 += 1;
        }
    }
    Ok(())
}

fn display_virtual_entry<W: Write>(
    writer: &mut W,
    entry: &FileEntry,
    size: Option<u64>,
    listing: &ListingOptions<'_>,
    indent_state: &[bool],
    is_last: bool,
    names: &Names,
) -> std::io::Result<()> {
    let options = listing.base;
    // Build prefix
    let mut prefix = String::new();
    if !options.no_indent {
        for &has_sibling in indent_state {
            if options.ascii {
                prefix.push_str(if has_sibling { "|   " } else { "    " });
            } else {
                prefix.push_str(if has_sibling { "│   " } else { "    " });
            }
        }

        if options.ascii {
            prefix.push_str(if is_last { "`-- " } else { "|-- " });
        } else {
            prefix.push_str(if is_last { "└── " } else { "├── " });
        }
    }

    writer.write_all(prefix.as_bytes())?;
    if options.print_size || options.human_readable {
        if let Some(size) = size {
            if options.human_readable {
                write!(writer, "[{}]  ", bytes_to_human_readable(size))?;
            } else {
                write!(writer, "[{size}]  ")?;
            }
        }
    }
    if let Some(icons) = names.icons {
        write!(
            writer,
            "{} ",
            icons.get_icon_for_entry(Path::new(&entry.path), entry.is_dir)
        )?;
    }
    let filename = virtual_name(entry);
    let display = if options.full_path {
        &entry.path
    } else {
        filename
    };
    let kind = if entry.is_dir {
        Kind::Directory(0)
    } else {
        Kind::File(0)
    };
    let code = names.colors.code(kind, filename.as_bytes());
    let highlight = listing.highlight
        && !options.no_color
        && (!entry.is_dir || options.match_dirs)
        && listing.matches_include(filename);
    names
        .colors
        .write(writer, display.as_bytes(), code, highlight)?;
    if options.classify && entry.is_dir {
        writer.write_all(b"/")?;
    }
    writeln!(writer)
}

fn should_skip_virtual_entry(
    entry: &FileEntry,
    options: &ListingOptions<'_>,
    parent_matched: bool,
) -> std::io::Result<bool> {
    let filename = virtual_name(entry);

    let is_hidden = filename.starts_with('.');
    if !options.base.all_files && is_hidden {
        return Ok(true);
    }

    if is_excluded(options.base, filename, Path::new(&entry.path)) {
        return Ok(true);
    }

    if entry.is_dir {
        return Ok(false);
    }

    if !parent_matched && options.has_includes() {
        let matches_any = options.matches_include(filename);

        if !matches_any {
            return Ok(true);
        }
    }

    Ok(options.base.dir_only)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn type_lookup_errors_skip_entries_with_ignore_rules_or_dir_only() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path();
        fs::write(path.join(".gitignore"), "*.log").unwrap();
        fs::write(path.join("unreadable"), "").unwrap();
        fs::create_dir(path.join("sibling")).unwrap();
        let rules = GitignoreRules::load_for_root(path);
        let empty = GitignoreRules::new();
        let lookup = |entry: &fs::DirEntry| {
            if entry.file_name() == "unreadable" {
                Err(io::ErrorKind::PermissionDenied.into())
            } else {
                entry.file_type()
            }
        };
        let base = TreeOptions::default();
        let mut ignore = ListingOptions::new(&base);
        ignore.gitignore = true;
        let directories = TreeOptions {
            dir_only: true,
            ..Default::default()
        };
        for (options, rules) in [
            (&ignore, &rules),
            (&ListingOptions::new(&directories), &empty),
        ] {
            let mut visible = Vec::new();
            for entry in fs::read_dir(path).unwrap() {
                let entry = entry.unwrap();
                let info = read_entry(&entry, options, false, rules, path, lookup).unwrap();
                if let Some(info) = info {
                    visible.push(info.path);
                }
            }
            assert_eq!(visible, [path.join("sibling")]);

            assert!(options
                .list_directory_as_string(path.join("missing"))
                .is_err());
            let mut full = &mut [][..];
            assert!(list_from_filesystem_with_writer(path, options, &mut full).is_err());
        }

        let unreadable = fs::read_dir(path)
            .unwrap()
            .map(Result::unwrap)
            .find(|entry| entry.file_name() == "unreadable")
            .unwrap();
        for options in [&ListingOptions::new(&base), &ignore] {
            let result = read_entry(&unreadable, options, false, &empty, path, lookup);
            assert!(matches!(result, Err(e) if e.kind() == io::ErrorKind::PermissionDenied));
        }
    }
}
