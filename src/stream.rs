//! Reads one JSON object member by member through a reusable window.
//!
//! `serde_json::from_reader` handles one byte at a time, which costs more than half of the
//! throughput of its slice parser. Here the slice parser runs on complete members in the window
//! instead, so memory follows the largest member and not the input.

use std::fmt;
use std::io::{Read, Take};

use serde::de::{DeserializeOwned, Deserializer as _, Visitor};

/// Initial size of the window. It fits the L2 cache and holds many typical members.
pub const WINDOW_BYTES: usize = 256 * 1024;

#[derive(Debug, PartialEq, Eq)]
pub enum StreamError {
    /// The input cannot be read, is too large, or is not UTF-8.
    Read(String),
    /// The input is not the expected JSON.
    Parse(String),
}

type Result<T> = std::result::Result<T, StreamError>;

/// Calls `on_member` with every member of the JSON object in `reader`, in input order.
///
/// Errors match those of parsing the whole input at once: read errors come first, then the size
/// limit, invalid UTF-8, and invalid JSON, with positions in the whole input. `expected`
/// describes the object when the input holds another JSON type.
pub fn read_object<T: DeserializeOwned>(
    reader: impl Read,
    max_bytes: u64,
    window_bytes: usize,
    expected: &'static str,
    on_member: impl FnMut(String, T),
) -> Result<()> {
    let mut stream = Stream {
        reader: reader.take(max_bytes + 1),
        max_bytes,
        capacity: window_bytes.max(1),
        window: Vec::new(),
        consumed: 0,
        validated: 0,
        window_offset: 0,
        window_position: Position { line: 1, column: 0 },
        eof: false,
    };
    match stream.object(expected, on_member) {
        Err(StreamError::Parse(message)) => {
            // An input that fails as a whole reports that, even after a syntax error.
            stream.discard_rest()?;
            Err(StreamError::Parse(message))
        }
        result => result,
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Position {
    line: usize,
    column: usize,
}

impl Position {
    /// The position `line` and `column` lead to when they count from this position.
    fn join(self, line: usize, column: usize) -> Self {
        Self {
            line: self.line + line - 1,
            column: if line == 1 {
                self.column + column
            } else {
                column
            },
        }
    }

    fn after(self, bytes: &[u8]) -> Self {
        // Sums of at most 255 bytes fit u8, which lets the compiler vectorize the count.
        let newlines: usize = bytes
            .chunks(255)
            .map(|chunk| usize::from(chunk.iter().map(|&b| u8::from(b == b'\n')).sum::<u8>()))
            .sum();
        let column = if newlines == 0 {
            bytes.len()
        } else {
            bytes.iter().rev().take_while(|&&b| b != b'\n').count()
        };
        self.join(newlines + 1, column)
    }
}

struct Stream<R> {
    reader: Take<R>,
    max_bytes: u64,
    /// Number of bytes the window holds after a refill, unless the input ends.
    capacity: usize,
    window: Vec<u8>,
    /// Length of the parsed start of the window.
    consumed: usize,
    /// Length of the start of the window that is known to be UTF-8.
    validated: usize,
    /// Offset and position of the window in the input.
    window_offset: u64,
    window_position: Position,
    eof: bool,
}

impl<R: Read> Stream<R> {
    fn object<T: DeserializeOwned>(
        &mut self,
        expected: &'static str,
        mut on_member: impl FnMut(String, T),
    ) -> Result<()> {
        if self.peek()? != Some(b'{') {
            return Err(self.not_an_object(expected)?);
        }
        self.consumed += 1;

        let mut next = self.peek()?;
        while next != Some(b'}') {
            match next {
                Some(b'"') => {}
                Some(_) => return Err(self.syntax_error("key must be a string")),
                None => return Err(self.syntax_error("EOF while parsing an object")),
            }
            let key = self.value()?;
            match self.peek()? {
                Some(b':') => self.consumed += 1,
                Some(_) => return Err(self.syntax_error("expected `:`")),
                None => return Err(self.syntax_error("EOF while parsing an object")),
            }
            on_member(key, self.value()?);

            next = self.peek()?;
            if next == Some(b',') {
                self.consumed += 1;
                next = self.peek()?;
                match next {
                    Some(b'}') => return Err(self.syntax_error("trailing comma")),
                    Some(_) => {}
                    None => return Err(self.syntax_error("EOF while parsing a value")),
                }
            } else if next.is_some_and(|byte| byte != b'}') {
                return Err(self.syntax_error("expected `,` or `}`"));
            }
        }
        self.consumed += 1;

        match self.peek()? {
            Some(_) => Err(self.syntax_error("trailing characters")),
            None => Ok(()),
        }
    }

    /// Skips whitespace and returns the byte after it, or `None` at the end of the input.
    fn peek(&mut self) -> Result<Option<u8>> {
        loop {
            let rest = &self.window[self.consumed..];
            if let Some(length) = rest
                .iter()
                .position(|byte| !matches!(byte, b' ' | b'\n' | b'\t' | b'\r'))
            {
                self.consumed += length;
                return Ok(Some(rest[length]));
            }
            self.consumed = self.window.len();
            if self.eof {
                return Ok(None);
            }
            self.refill()?;
        }
    }

    /// Parses the next value. A value cut off by the end of the window is parsed again from its
    /// start after a refill.
    fn value<T: DeserializeOwned>(&mut self) -> Result<T> {
        if self.peek()?.is_none() {
            return Err(self.syntax_error("EOF while parsing a value"));
        }
        loop {
            let rest = &self.window[self.consumed..];
            let mut values = serde_json::Deserializer::from_slice(rest).into_iter();
            let result = values.next();
            let length = values.byte_offset();
            match result {
                // A number that reaches the end of the window may go on after it.
                Some(Ok(value)) if self.eof || length < rest.len() => {
                    self.consumed += length;
                    return Ok(value);
                }
                Some(Err(error)) => {
                    if length > 0 {
                        // The value is fine, but the byte after it cannot follow a value. The
                        // caller reports that byte.
                        let value = serde_json::from_slice(&rest[..length]);
                        self.consumed += length;
                        return value.map_err(|error| self.json_error(&error));
                    }
                    // More input can also change an error at the end of the window, such as a
                    // number that is out of range without its exponent.
                    let incomplete = !self.eof
                        && (error.is_eof()
                            || self.position_of(&error) == self.position(self.window.len()));
                    if !incomplete {
                        return Err(self.json_error(&error));
                    }
                }
                _ => {}
            }
            self.refill()?;
        }
    }

    fn not_an_object(&mut self, expected: &'static str) -> Result<StreamError> {
        struct Expected(&'static str);

        impl Visitor<'_> for Expected {
            type Value = ();

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str(self.0)
            }
        }

        // The message quotes a scalar in full.
        while !self.eof {
            self.refill()?;
        }
        let rest = &self.window[self.consumed..];
        let result = serde_json::Deserializer::from_slice(rest).deserialize_map(Expected(expected));
        Ok(match result {
            Err(error) => self.json_error(&error),
            Ok(()) => self.syntax_error(expected),
        })
    }

    /// Drops the consumed bytes and fills the window with the bytes after them.
    fn refill(&mut self) -> Result<()> {
        self.window_position = self.position(self.consumed);
        self.window_offset += self.consumed as u64;
        self.validated -= self.consumed;
        self.window.drain(..self.consumed);
        self.consumed = 0;

        // Members that are large for the window would often be cut off and parsed twice.
        if self.window.len() > self.capacity / 8 {
            self.capacity *= 2;
        }
        self.read()?;

        if let Err(error) = std::str::from_utf8(&self.window[self.validated..]) {
            self.validated += error.valid_up_to();
            // The rest of a character that is cut off comes with the next refill.
            if error.error_len().is_some() || self.eof {
                let index = self.window_offset + self.validated as u64;
                while !self.eof {
                    self.window.clear();
                    self.read()?;
                }
                return Err(StreamError::Read(match error.error_len() {
                    Some(length) => {
                        format!("invalid utf-8 sequence of {length} bytes from index {index}")
                    }
                    None => format!("incomplete utf-8 byte sequence from index {index}"),
                }));
            }
        } else {
            self.validated = self.window.len();
        }
        Ok(())
    }

    fn read(&mut self) -> Result<()> {
        // The capacity never needs to exceed what is left of the input.
        let wanted = (self.capacity - self.window.len()) as u64;
        let wanted = wanted.min(self.reader.limit());
        self.window.reserve_exact(wanted as usize);
        let count = self
            .reader
            .by_ref()
            .take(wanted)
            .read_to_end(&mut self.window)
            .map_err(|error| StreamError::Read(error.to_string()))?;
        if self.reader.limit() == 0 {
            return Err(StreamError::Read(format!(
                "exceeds maximum size of {} bytes",
                self.max_bytes
            )));
        }
        self.eof = (count as u64) < wanted;
        Ok(())
    }

    fn discard_rest(&mut self) -> Result<()> {
        while !self.eof {
            // The start of a cut off character stays, to be checked with its rest.
            self.consumed = self.validated;
            self.refill()?;
        }
        Ok(())
    }

    fn position(&self, index: usize) -> Position {
        self.window_position.after(&self.window[..index])
    }

    fn position_of(&self, error: &serde_json::Error) -> Position {
        self.position(self.consumed)
            .join(error.line(), error.column())
    }

    fn json_error(&self, error: &serde_json::Error) -> StreamError {
        let message = error.to_string();
        let suffix = format!(" at line {} column {}", error.line(), error.column());
        let message = message.strip_suffix(&suffix).unwrap_or(&message);
        parse_error(message, self.position_of(error))
    }

    /// An error at the next byte, or at the end of the input.
    fn syntax_error(&self, message: &str) -> StreamError {
        let end = self.window.len().min(self.consumed + 1);
        parse_error(message, self.position(end))
    }
}

fn parse_error(message: &str, position: Position) -> StreamError {
    let Position { line, column } = position;
    StreamError::Parse(format!("{message} at line {line} column {column}"))
}
