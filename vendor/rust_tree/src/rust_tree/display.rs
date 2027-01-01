use std::borrow::Cow;
use std::collections::HashMap;
use std::env;
use std::ffi::OsStr;
use std::fs::Metadata;
use std::io::{self, IsTerminal, Write};

use super::options::TreeOptions;

const DEFAULT_COLORS: &str = concat!(
    "no=00:fi=00:di=01;34:ln=01;36:pi=40;33:so=01;35:bd=40;33;01:cd=40;33;01:or=40;31;01:ex=01;32:",
    "*.bat=01;32:*.BAT=01;32:*.btm=01;32:*.BTM=01;32:*.cmd=01;32:*.CMD=01;32:",
    "*.com=01;32:*.COM=01;32:*.dll=01;32:*.DLL=01;32:*.exe=01;32:*.EXE=01;32:",
    "*.arj=01;31:*.bz2=01;31:*.deb=01;31:*.gz=01;31:*.lzh=01;31:*.rpm=01;31:",
    "*.tar=01;31:*.taz=01;31:*.tb2=01;31:*.tbz2=01;31:*.tbz=01;31:*.tgz=01;31:",
    "*.tz2=01;31:*.z=01;31:*.Z=01;31:*.zip=01;31:*.ZIP=01;31:*.zoo=01;31:",
    "*.asf=01;35:*.ASF=01;35:*.avi=01;35:*.AVI=01;35:*.bmp=01;35:*.BMP=01;35:",
    "*.flac=01;35:*.FLAC=01;35:*.gif=01;35:*.GIF=01;35:*.jpg=01;35:*.JPG=01;35:",
    "*.jpeg=01;35:*.JPEG=01;35:*.m2a=01;35:*.M2a=01;35:*.m2v=01;35:*.M2V=01;35:",
    "*.mov=01;35:*.MOV=01;35:*.mp3=01;35:*.MP3=01;35:*.mpeg=01;35:*.MPEG=01;35:",
    "*.mpg=01;35:*.MPG=01;35:*.ogg=01;35:*.OGG=01;35:*.ppm=01;35:*.rm=01;35:",
    "*.RM=01;35:*.tga=01;35:*.TGA=01;35:*.tif=01;35:*.TIF=01;35:*.wav=01;35:",
    "*.WAV=01;35:*.wmv=01;35:*.WMV=01;35:*.xbm=01;35:*.xpm=01;35:"
);

pub fn color_spec(options: &TreeOptions) -> Cow<'static, OsStr> {
    let off = Cow::Borrowed(OsStr::new(""));
    if env::var_os("TERM").is_none() {
        return off;
    }
    let disabled = options.no_color || env::var_os("NO_COLOR").is_some_and(|s| !s.is_empty());
    let forced = options.color || (!disabled && env::var_os("CLICOLOR_FORCE").is_some());
    if !forced && (disabled || !io::stdout().is_terminal()) {
        return off;
    }
    match env::var_os("TREE_COLORS").or_else(|| env::var_os("LS_COLORS")) {
        Some(spec) if !spec.is_empty() => Cow::Owned(spec),
        _ if forced || env::var_os("CLICOLOR").is_some() => {
            Cow::Borrowed(OsStr::new(DEFAULT_COLORS))
        }
        _ => off,
    }
}

#[derive(Clone, Copy)]
pub enum Kind {
    Directory(u32),
    File(u32),
    Link,
    Missing,
    Special(&'static [u8; 2]),
}

impl Kind {
    pub fn indicator(self) -> &'static [u8] {
        match self {
            Self::Directory(_) => b"/",
            Self::Link => b"@",
            Self::Special(b"pi") => b"|",
            Self::Special(b"so") => b"=",
            Self::File(mode) if mode & 0o111 != 0 => b"*",
            _ => b"",
        }
    }

    pub fn target(path: &std::path::Path) -> Self {
        path.metadata()
            .as_ref()
            .map(Self::from)
            .unwrap_or(Self::Missing)
    }
}

impl From<&Metadata> for Kind {
    fn from(metadata: &Metadata) -> Self {
        #[cfg(unix)]
        let mode = {
            use std::os::unix::fs::{FileTypeExt, PermissionsExt};
            let ty = metadata.file_type();
            if ty.is_fifo() {
                return Self::Special(b"pi");
            } else if ty.is_socket() {
                return Self::Special(b"so");
            } else if ty.is_block_device() {
                return Self::Special(b"bd");
            } else if ty.is_char_device() {
                return Self::Special(b"cd");
            }
            metadata.permissions().mode()
        };
        #[cfg(not(unix))]
        let mode = 0;
        if metadata.is_dir() {
            Self::Directory(mode)
        } else if metadata.is_symlink() {
            Self::Link
        } else if metadata.is_file() {
            Self::File(mode)
        } else {
            Self::Special(b"no")
        }
    }
}

// tree prints the codes verbatim, including zeroes and non-ANSI delimiters.
// Converting them to terminal styles would lose those bytes.
#[derive(Default)]
pub struct Colors<'a> {
    codes: HashMap<&'a [u8], &'a [u8]>,
    suffixes: Vec<(&'a [u8], &'a [u8])>,
    link_target: bool,
}

impl<'a> Colors<'a> {
    pub fn parse(spec: &'a OsStr) -> Self {
        let mut colors = Self::default();
        for rule in spec.as_encoded_bytes().split(|&b| b == b':') {
            let mut fields = rule.split(|&b| b == b'=').filter(|s| !s.is_empty());
            let (Some(key), Some(value)) = (fields.next(), fields.next()) else {
                continue;
            };
            if let Some(suffix) = key.strip_prefix(b"*") {
                colors.suffixes.push((suffix, value));
            } else if key == b"ln" && value.eq_ignore_ascii_case(b"target") {
                colors.link_target = true;
                colors.codes.insert(key, b"01;36");
            } else if key.len() == 2 {
                colors.codes.insert(key, value);
            }
        }
        colors
    }

    fn get(&self, key: &[u8]) -> Option<&'a [u8]> {
        self.codes.get(key).copied()
    }

    pub fn code(&self, kind: Kind, name: &[u8]) -> Option<&'a [u8]> {
        match kind {
            Kind::Directory(mode) => {
                let special = match mode & 0o1002 {
                    0o1002 => self.get(b"tw").or_else(|| self.get(b"ow")),
                    0o1000 => self.get(b"st"),
                    0o0002 => self.get(b"ow"),
                    _ => None,
                };
                special.or_else(|| self.get(b"di"))
            }
            Kind::File(mode) => {
                for (mask, key) in [(0o4000, b"su"), (0o2000, b"sg"), (0o111, b"ex")] {
                    if mode & mask != 0 {
                        if let Some(code) = self.get(key) {
                            return Some(code);
                        }
                    }
                }
                self.suffixes
                    .iter()
                    .rev()
                    .find_map(|(suffix, code)| name.ends_with(suffix).then_some(*code))
                    .or_else(|| self.get(b"fi"))
            }
            Kind::Link => self.get(b"ln"),
            Kind::Missing => self.get(b"mi").or_else(|| self.get(b"no")),
            Kind::Special(key) => self.get(key),
        }
    }

    pub fn link_code(&self, target: Kind, name: &[u8]) -> Option<&'a [u8]> {
        if matches!(target, Kind::Missing) {
            return self
                .get(b"or")
                .or_else(|| self.get(if self.link_target { b"no" } else { b"ln" }));
        }
        self.code(if self.link_target { target } else { Kind::Link }, name)
    }

    pub fn write(
        &self,
        writer: &mut impl Write,
        name: &[u8],
        code: Option<&[u8]>,
        highlight: bool,
    ) -> io::Result<()> {
        if code.is_none() && !highlight {
            return writer.write_all(name);
        }
        let left = self.get(b"lc").unwrap_or(b"\x1b[");
        let right = self.get(b"rc").unwrap_or(b"m");
        if let Some(code) = code {
            writer.write_all(left)?;
            writer.write_all(code)?;
            writer.write_all(right)?;
        }
        if highlight {
            let start = name.iter().rposition(|&b| b == b'/').map_or(0, |i| i + 1);
            writer.write_all(&name[..start])?;
            writer.write_all(b"\x1b[4m")?;
            writer.write_all(&name[start..])?;
            if code.is_none() {
                return writer.write_all(b"\x1b[0m");
            }
            writer.write_all(b"\x1b[24m")?;
        } else {
            writer.write_all(name)?;
        }
        if let Some(end) = self.get(b"ec") {
            return writer.write_all(end);
        }
        writer.write_all(left)?;
        writer.write_all(self.get(b"rs").unwrap_or(b"0"))?;
        writer.write_all(right)
    }
}

#[cfg(unix)]
pub fn format_permissions_unix(mode: u32) -> String {
    let mut result = String::with_capacity(12);
    result.push('[');
    result.push(match mode & 0o170000 {
        0o010000 => 'p',
        0o020000 => 'c',
        0o040000 => 'd',
        0o060000 => 'b',
        0o120000 => 'l',
        0o140000 => 's',
        _ => '-',
    });
    for (shift, flag, special) in [(6, 0o4000, 's'), (3, 0o2000, 's'), (0, 0o1000, 't')] {
        let bits = mode >> shift;
        result.push(if bits & 4 != 0 { 'r' } else { '-' });
        result.push(if bits & 2 != 0 { 'w' } else { '-' });
        result.push(match (mode & flag != 0, bits & 1 != 0) {
            (true, true) => special,
            (true, false) => special.to_ascii_uppercase(),
            (false, true) => 'x',
            (false, false) => '-',
        });
    }
    result.push(']');
    result
}
