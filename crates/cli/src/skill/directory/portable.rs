//! Portable path backend for a stable, caller-controlled destination.
//! Validate every package directory and leaf before publication. Platforms
//! without the Unix directory-handle backend require the directory tree to
//! stay in place during export.

use std::{
    fs::{self, File},
    io::{self, Write},
    path::{Path, PathBuf},
};

use super::{missing, read_file};

pub(crate) struct Directory(PathBuf);

impl Directory {
    pub(crate) fn open(path: &Path, create: bool) -> io::Result<Option<Self>> {
        let absolute = std::path::absolute(path)?;
        let ancestors: Vec<_> = absolute.ancestors().collect();
        for component in ancestors.into_iter().rev() {
            if create && component == absolute {
                match fs::create_dir(component) {
                    Ok(()) => {}
                    Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
                    Err(error) => return Err(error),
                }
            }
            let Some(metadata) = missing(fs::symlink_metadata(component))? else {
                return if create {
                    Err(io::Error::new(
                        io::ErrorKind::NotFound,
                        "skill destination parent does not exist",
                    ))
                } else {
                    Ok(None)
                };
            };
            if !metadata.file_type().is_dir() || is_link(&metadata) {
                return Err(io::Error::other("expected a directory without a link"));
            }
        }
        Ok(Some(Self(absolute.canonicalize()?)))
    }

    pub(crate) fn child(&self, name: &str, create: bool) -> io::Result<Option<Self>> {
        Self::open(&self.0.join(name), create)
    }

    pub(crate) fn read(&self, name: &str, max: usize) -> io::Result<Option<Vec<u8>>> {
        let path = self.0.join(name);
        let Some(metadata) = missing(fs::symlink_metadata(&path))? else {
            return Ok(None);
        };
        if !metadata.is_file() || is_link(&metadata) {
            return Err(io::Error::other("expected a regular file without a link"));
        }
        read_file(File::open(path)?, max).map(Some)
    }

    pub(crate) fn publish(&self, name: &str, bytes: &[u8], replace: bool) -> io::Result<()> {
        let mut temporary = tempfile::NamedTempFile::new_in(&self.0)?;
        temporary.write_all(bytes)?;
        temporary.as_file().sync_all()?;
        let path = self.0.join(name);
        if replace {
            temporary.persist(path)?;
        } else {
            temporary.persist_noclobber(path)?;
        }
        Ok(())
    }
}

fn is_link(metadata: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        // Reject all reparse points, including junctions.
        metadata.file_attributes() & 0x400 != 0
    }
    #[cfg(not(windows))]
    metadata.file_type().is_symlink()
}
