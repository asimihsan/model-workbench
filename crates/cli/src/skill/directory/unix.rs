use std::{
    fs::File,
    io::{self, Write},
    path::{Component, Path},
};

use rustix::fs::{self, AtFlags, Mode, OFlags};
use rustix::io::Errno;

use super::{missing, read_file};

pub(crate) struct Directory(File);

const OPEN_DIRECTORY: OFlags = OFlags::RDONLY
    .union(OFlags::DIRECTORY)
    .union(OFlags::NOFOLLOW)
    .union(OFlags::CLOEXEC);
const DIRECTORY_MODE: Mode = Mode::from_bits_truncate(0o777);
const FILE_MODE: Mode = Mode::from_bits_truncate(0o644);

impl Directory {
    pub(crate) fn open(path: &Path, create: bool) -> io::Result<Option<Self>> {
        let start = if path.is_absolute() { "/" } else { "." };
        let mut directory = Self(fs::open(start, OPEN_DIRECTORY, Mode::empty())?.into());
        let mut components = path.components().peekable();
        while let Some(component) = components.next() {
            let (name, may_create) = match component {
                Component::Normal(name) => (Path::new(name), create && components.peek().is_none()),
                Component::ParentDir => return Err(io::Error::other("parent directory component")),
                Component::CurDir | Component::RootDir => continue,
                Component::Prefix(_) => return Err(io::Error::other("invalid skill path prefix")),
            };
            let Some(next) = directory.open_relative(name, may_create)? else {
                return if create {
                    Err(io::Error::new(
                        io::ErrorKind::NotFound,
                        "skill destination parent does not exist",
                    ))
                } else {
                    Ok(None)
                };
            };
            directory = next;
        }
        Ok(Some(directory))
    }

    pub(crate) fn child(&self, name: &str, create: bool) -> io::Result<Option<Self>> {
        self.open_relative(Path::new(name), create)
    }

    fn open_relative(&self, path: &Path, create: bool) -> io::Result<Option<Self>> {
        if create {
            match fs::mkdirat(&self.0, path, DIRECTORY_MODE) {
                Ok(()) | Err(Errno::EXIST) => {}
                Err(error) => return Err(error.into()),
            }
        }
        missing(
            fs::openat(&self.0, path, OPEN_DIRECTORY, Mode::empty())
                .map(|descriptor| Self(descriptor.into()))
                .map_err(Into::into),
        )
    }

    pub(crate) fn read(&self, name: &str, max: usize) -> io::Result<Option<Vec<u8>>> {
        let flags = OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC;
        let file = missing(
            fs::openat(&self.0, name, flags, Mode::empty())
                .map(File::from)
                .map_err(Into::into),
        )?;
        file.map(|file| read_file(file, max)).transpose()
    }

    pub(crate) fn publish(&self, name: &str, bytes: &[u8], replace: bool) -> io::Result<()> {
        let flags = OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::CLOEXEC;
        for attempt in 0..64 {
            let temporary = format!(".workbench-skill-{}-{attempt}", std::process::id());
            let mut file = match fs::openat(&self.0, temporary.as_str(), flags, FILE_MODE) {
                Ok(descriptor) => File::from(descriptor),
                Err(Errno::EXIST) => continue,
                Err(error) => return Err(error.into()),
            };
            let mut publish = || -> io::Result<()> {
                file.write_all(bytes)?;
                file.sync_all()?;
                if replace {
                    fs::renameat(&self.0, temporary.as_str(), &self.0, name)?;
                } else {
                    fs::linkat(&self.0, temporary.as_str(), &self.0, name, AtFlags::empty())?;
                }
                Ok(())
            };
            let result = publish();
            if result.is_err() || !replace {
                let cleanup = fs::unlinkat(&self.0, temporary.as_str(), AtFlags::empty());
                if result.is_ok() {
                    cleanup?;
                }
            }
            return result;
        }
        Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "cannot reserve a temporary skill file",
        ))
    }
}
