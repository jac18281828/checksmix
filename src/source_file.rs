//! Reading MMIXAL source files from disk.

use std::fs;
use std::io;
use std::path::Path;

/// Reads a source file, which must be UTF-8. A carriage return may only end a
/// line: the next byte is a line feed or another carriage return, or the file
/// ends there.
///
/// # Errors
///
/// A file that cannot be read, and, of kind [`io::ErrorKind::InvalidData`]:
///
/// * a file that is not UTF-8, giving the line and the file offset, counted
///   from 0, of its first bad byte;
/// * a carriage return within a line, giving the line.
pub fn read_source(path: &Path) -> io::Result<String> {
    let text = String::from_utf8(fs::read(path)?).map_err(|err| {
        let offset = err.utf8_error().valid_up_to();
        let bytes = err.as_bytes();
        invalid_data(format!(
            "line {}: byte #{:02X} at offset {offset} is not valid UTF-8",
            line_at(bytes, offset),
            bytes[offset]
        ))
    })?;
    if let Some(offset) = stray_carriage_return(text.as_bytes()) {
        return Err(invalid_data(format!(
            "line {}: a carriage return within the line; save the file with LF or CRLF line endings",
            line_at(text.as_bytes(), offset)
        )));
    }
    Ok(text)
}

pub(crate) fn stray_carriage_return(bytes: &[u8]) -> Option<usize> {
    bytes
        .windows(2)
        .position(|pair| pair[0] == b'\r' && !matches!(pair[1], b'\n' | b'\r'))
}

fn line_at(bytes: &[u8], offset: usize) -> usize {
    1 + bytes[..offset].iter().filter(|&&b| b == b'\n').count()
}

fn invalid_data(message: String) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}
