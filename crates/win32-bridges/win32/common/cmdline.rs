//! Pure `#![no_std]`-compatible UTF-16 Win32 command-line parser and fixed-capacity buffer.
//!
//! Intentionally omits `#![no_std]` so it can be `#[path]`-included both by each
//! `win32/<bridge>/main.rs` (`#![no_std]` Windows PE) and by host Linux unit tests.

#![allow(dead_code)]

pub const ERR_BAD_ARGS: u32 = 2;
pub const ERR_BUFFER_OVERFLOW: u32 = 3;

/// Fixed-capacity NUL-terminated UTF-16 buffer (no heap allocation).
pub struct WideBuf<const N: usize> {
    buf: [u16; N],
    len: usize,
}

impl<const N: usize> WideBuf<N> {
    pub const fn new() -> Self {
        Self {
            buf: [0; N],
            len: 0,
        }
    }

    pub fn clear(&mut self) {
        self.len = 0;
        if N > 0 {
            self.buf[0] = 0;
        }
    }

    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub fn as_slice(&self) -> &[u16] {
        &self.buf[..self.len]
    }

    pub fn as_ptr(&self) -> *const u16 {
        self.buf.as_ptr()
    }

    pub fn as_mut_ptr(&mut self) -> *mut u16 {
        self.buf.as_mut_ptr()
    }

    pub fn push(&mut self, unit: u16) -> Result<(), u32> {
        if self.len + 1 >= N {
            return Err(ERR_BUFFER_OVERFLOW);
        }
        self.buf[self.len] = unit;
        self.len += 1;
        self.buf[self.len] = 0;
        Ok(())
    }

    pub fn push_slice(&mut self, slice: &[u16]) -> Result<(), u32> {
        for &unit in slice {
            self.push(unit)?;
        }
        Ok(())
    }

    pub fn push_ascii(&mut self, s: &str) -> Result<(), u32> {
        for &b in s.as_bytes() {
            self.push(u16::from(b))?;
        }
        Ok(())
    }

    /// Appends `arg` formatted according to Win32 `CommandLineToArgvW` quoting rules.
    pub fn push_quoted_arg(&mut self, arg: &[u16]) -> Result<(), u32> {
        let needs_quotes = arg.is_empty()
            || arg
                .iter()
                .any(|&c| c == u16::from(b' ') || c == u16::from(b'\t') || c == u16::from(b'"'));

        if !needs_quotes {
            return self.push_slice(arg);
        }

        self.push(u16::from(b'"'))?;
        let mut backslashes: usize = 0;
        for &c in arg {
            if c == u16::from(b'\\') {
                backslashes += 1;
            } else if c == u16::from(b'"') {
                for _ in 0..(backslashes * 2 + 1) {
                    self.push(u16::from(b'\\'))?;
                }
                self.push(u16::from(b'"'))?;
                backslashes = 0;
            } else {
                for _ in 0..backslashes {
                    self.push(u16::from(b'\\'))?;
                }
                self.push(c)?;
                backslashes = 0;
            }
        }
        for _ in 0..(backslashes * 2) {
            self.push(u16::from(b'\\'))?;
        }
        self.push(u16::from(b'"'))
    }
}

/// Streaming Win32 `CommandLineToArgvW`-compatible UTF-16 command-line parser (zero heap).
pub struct Win32CmdParser<'a> {
    input: &'a [u16],
    pos: usize,
}

impl<'a> Win32CmdParser<'a> {
    pub const fn new(input: &'a [u16]) -> Self {
        Self { input, pos: 0 }
    }

    /// Parses the next argument into `out`.
    /// Returns `Ok(true)` if an argument was parsed, `Ok(false)` at end of input,
    /// or `Err(ERR_BUFFER_OVERFLOW)` if `out` capacity is exceeded.
    pub fn next_arg<const N: usize>(&mut self, out: &mut WideBuf<N>) -> Result<bool, u32> {
        out.clear();

        while self.pos < self.input.len() {
            let c = self.input[self.pos];
            if c == 0 {
                return Ok(false);
            }
            if c == u16::from(b' ') || c == u16::from(b'\t') {
                self.pos += 1;
            } else {
                break;
            }
        }

        if self.pos >= self.input.len() || self.input[self.pos] == 0 {
            return Ok(false);
        }

        let mut in_quotes = false;
        while self.pos < self.input.len() {
            let c = self.input[self.pos];
            if c == 0 {
                break;
            }
            if !in_quotes && (c == u16::from(b' ') || c == u16::from(b'\t')) {
                break;
            }

            if c == u16::from(b'\\') {
                let mut backslashes = 0usize;
                while self.pos < self.input.len() && self.input[self.pos] == u16::from(b'\\') {
                    backslashes += 1;
                    self.pos += 1;
                }
                if self.pos < self.input.len() && self.input[self.pos] == u16::from(b'"') {
                    for _ in 0..(backslashes / 2) {
                        out.push(u16::from(b'\\'))?;
                    }
                    if backslashes % 2 == 1 {
                        out.push(u16::from(b'"'))?;
                        self.pos += 1;
                    } else if in_quotes
                        && self.pos + 1 < self.input.len()
                        && self.input[self.pos + 1] == u16::from(b'"')
                    {
                        out.push(u16::from(b'"'))?;
                        self.pos += 2;
                    } else {
                        in_quotes = !in_quotes;
                        self.pos += 1;
                    }
                } else {
                    for _ in 0..backslashes {
                        out.push(u16::from(b'\\'))?;
                    }
                }
            } else if c == u16::from(b'"') {
                if in_quotes
                    && self.pos + 1 < self.input.len()
                    && self.input[self.pos + 1] == u16::from(b'"')
                {
                    out.push(u16::from(b'"'))?;
                    self.pos += 2;
                } else {
                    in_quotes = !in_quotes;
                    self.pos += 1;
                }
            } else {
                out.push(c)?;
                self.pos += 1;
            }
        }

        Ok(true)
    }
}

/// Case-sensitive comparison between a UTF-16 slice and an ASCII `&str`.
pub fn wide_eq_ascii(wide: &[u16], ascii: &str) -> bool {
    let bytes = ascii.as_bytes();
    if wide.len() != bytes.len() {
        return false;
    }
    let mut i = 0;
    while i < bytes.len() {
        if wide[i] != u16::from(bytes[i]) {
            return false;
        }
        i += 1;
    }
    true
}

/// Returns the parent directory slice of a Windows UTF-16 path, or `&[]` if none exists.
pub fn parent_dir_slice(path: &[u16]) -> &[u16] {
    let mut last_sep: Option<usize> = None;
    let mut i = 0;
    while i < path.len() {
        if path[i] == u16::from(b'\\') || path[i] == u16::from(b'/') {
            last_sep = Some(i);
        }
        i += 1;
    }
    match last_sep {
        None => &[],
        Some(0) => &path[..=0],
        Some(2) if path[1] == u16::from(b':') => &path[..=2],
        Some(idx) => &path[..idx],
    }
}

/// Parses an unsigned decimal integer from a UTF-16 slice.
pub fn parse_wide_u32(wide: &[u16]) -> Option<u32> {
    if wide.is_empty() {
        return None;
    }
    let mut value: u32 = 0;
    let mut i = 0;
    while i < wide.len() {
        let ch = wide[i];
        if ch < u16::from(b'0') || ch > u16::from(b'9') {
            return None;
        }
        let digit = (ch - u16::from(b'0')) as u32;
        value = value.checked_mul(10)?.checked_add(digit)?;
        i += 1;
    }
    Some(value)
}
