use std::ffi::CStr;
use std::ops::Range;

use onig::{
    EncodedBytes, MatchParam, Regex, RegexOptions, Region, SearchOptions, Syntax, SyntaxOperator,
};

use crate::error::Result;

pub(crate) struct PosixRegex {
    first: Regex,
    longest: Regex,
    utf8: bool,
}

pub(crate) struct Captures {
    region: Region,
    base: usize,
}

impl Captures {
    pub(crate) fn new() -> Self {
        Self {
            region: Region::new(),
            base: 0,
        }
    }

    pub(crate) fn pos(&self, group: usize) -> Option<(usize, usize)> {
        self.region
            .pos(group)
            .map(|(start, end)| (self.base + start, self.base + end))
    }
}

pub(crate) struct Matcher<'regex, 'input> {
    pair: &'regex PosixRegex,
    input: &'input [u8],
    utf8: bool,
    current: Option<Range<usize>>,
    next_span: usize,
    finished: bool,
}

/// Resolve the active character encoding through the C locale API.
///
/// Looking only at `LANG`/`LC_ALL` is wrong when a locale is unavailable: in
/// that case `setlocale` leaves the process in the C locale. This also avoids
/// guessing from locale names on musl, where locale support is deliberately
/// smaller than glibc's database.
pub(crate) fn utf8_locale() -> bool {
    #[cfg(unix)]
    {
        // SAFETY: newlocale accepts an empty name to resolve the environment.
        // The codeset belongs to this locale and is used only while it lives.
        unsafe {
            let locale = libc::newlocale(libc::LC_CTYPE_MASK, c"".as_ptr(), std::ptr::null_mut());
            if locale.is_null() {
                return false;
            }
            // libc on Darwin exposes nl_langinfo only for the current locale.
            let previous = libc::uselocale(locale);
            if previous.is_null() {
                libc::freelocale(locale);
                return false;
            }
            let codeset = libc::nl_langinfo(libc::CODESET);
            let utf8 = !codeset.is_null() && {
                let name = CStr::from_ptr(codeset).to_bytes();
                name.eq_ignore_ascii_case(b"UTF-8") || name.eq_ignore_ascii_case(b"UTF8")
            };
            libc::uselocale(previous);
            libc::freelocale(locale);
            utf8
        }
    }
    #[cfg(not(unix))]
    {
        false
    }
}

impl PosixRegex {
    pub(crate) fn new(
        pattern: &str,
        ignore_case: bool,
        multiline: bool,
        utf8: bool,
    ) -> Result<Self> {
        let mut syntax = *Syntax::ruby();
        syntax.enable_operators(SyntaxOperator::SYNTAX_OPERATOR_ESC_LTGT_WORD_BEGIN_END);
        let mut options = if multiline {
            RegexOptions::REGEX_OPTION_NONE
        } else {
            RegexOptions::REGEX_OPTION_SINGLELINE | RegexOptions::REGEX_OPTION_MULTILINE
        };
        if ignore_case {
            options |= RegexOptions::REGEX_OPTION_IGNORECASE;
        }
        let compile = |options| {
            if utf8 {
                Regex::with_options(pattern, options, &syntax)
            } else {
                Regex::with_options_and_encoding(
                    EncodedBytes::ascii(pattern.as_bytes()),
                    options,
                    &syntax,
                )
            }
        };
        Ok(Self {
            first: compile(options)?,
            longest: compile(options | RegexOptions::REGEX_OPTION_FIND_LONGEST)?,
            utf8,
        })
    }

    pub(crate) fn matcher<'regex, 'input>(
        &'regex self,
        input: &'input [u8],
    ) -> Matcher<'regex, 'input> {
        Matcher {
            pair: self,
            input,
            utf8: self.utf8,
            current: None,
            next_span: 0,
            finished: false,
        }
    }

    pub(crate) fn is_match(&self, input: &[u8]) -> Result<bool> {
        Ok(self.matcher(input).find_start(0)?.is_some())
    }
}

impl Matcher<'_, '_> {
    fn next_valid_span(&mut self) -> Option<Range<usize>> {
        if self.finished {
            return None;
        }
        let start = self.next_span;
        if self.utf8 {
            if let Err(error) = std::str::from_utf8(&self.input[start..]) {
                let end = start + error.valid_up_to();
                // Invalid bytes are unmatchable characters, not a change of
                // locale. Keep empty-match positions on both sides of each byte.
                self.next_span = end + 1;
                return Some(start..end);
            }
        }
        self.finished = true;
        Some(start..self.input.len())
    }

    fn search_options(&self, span: &Range<usize>) -> SearchOptions {
        let mut options = SearchOptions::SEARCH_OPTION_NONE;
        if span.start != 0 {
            options |= SearchOptions::SEARCH_OPTION_NOTBOL;
        }
        if span.end != self.input.len() {
            options |= SearchOptions::SEARCH_OPTION_NOTEOL;
        }
        options
    }

    fn find_start(&mut self, from: usize) -> Result<Option<usize>> {
        loop {
            if self.current.is_none() {
                self.current = self.next_valid_span();
            }
            let Some(span) = &self.current else {
                return Ok(None);
            };
            if from <= span.end {
                let input = &self.input[span.clone()];
                let start = self.pair.first.search_with_param(
                    EncodedBytes::from_parts(input, self.pair.first.encoding()),
                    from.saturating_sub(span.start),
                    input.len(),
                    self.search_options(span),
                    None,
                    MatchParam::default(),
                )?;
                if let Some(start) = start {
                    return Ok(Some(span.start + start));
                }
            }
            self.current = None;
        }
    }

    pub(crate) fn captures_at(&mut self, from: usize, captures: &mut Captures) -> Result<bool> {
        let Some(start) = self.find_start(from)? else {
            return Ok(false);
        };
        let Some(span) = self.current.as_ref() else {
            return Ok(false);
        };
        let input = &self.input[span.clone()];
        captures.region.clear();
        captures.base = span.start;
        let options = self.search_options(span)
            | SearchOptions::from_bits_retain(RegexOptions::REGEX_OPTION_FIND_LONGEST.bits());
        Ok(self
            .pair
            .longest
            .match_with_param(
                EncodedBytes::from_parts(input, self.pair.longest.encoding()),
                start - span.start,
                options,
                Some(&mut captures.region),
                MatchParam::default(),
            )?
            .is_some())
    }
}
