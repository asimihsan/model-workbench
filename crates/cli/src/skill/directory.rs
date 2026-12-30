//! Directory-relative skill publication. Fixed package names never come from disk.

#[cfg(unix)]
mod unix;
#[cfg(unix)]
pub(super) use unix::Directory;

#[cfg(not(unix))]
mod portable;
#[cfg(not(unix))]
pub(super) use portable::Directory;

use std::{
    fs::File,
    io::{self, Read},
};

fn read_file(file: File, max: usize) -> io::Result<Vec<u8>> {
    if !file.metadata()?.is_file() {
        return Err(io::Error::other("expected a regular file"));
    }
    let mut bytes = Vec::new();
    file.take(max as u64 + 1).read_to_end(&mut bytes)?;
    Ok(bytes)
}

fn missing<T>(result: io::Result<T>) -> io::Result<Option<T>> {
    match result {
        Ok(value) => Ok(Some(value)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}
