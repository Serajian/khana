//! One Khana for each data folder: two would clear away what the other needs for Restore. A second
//! one hands its folders to the first and ends.

use std::ffi::OsString;
use std::fs::{self, File, TryLockError};
use std::io::{Read, Write};
use std::net::Shutdown;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, Result};
use async_channel::{Receiver, unbounded};

use super::store;

const PATIENCE: Duration = Duration::from_secs(3);

/// The right to use the data folder, for as long as this lives.
pub struct First {
    /// The folders that later ones were started with.
    pub asked: Receiver<Vec<PathBuf>>,
    _lock: File,
}

/// `None` means that a Khana is open already and has taken the paths.
pub fn first(data: &Path, paths: &[PathBuf]) -> Result<Option<First>> {
    store::make_folder(data)?;
    let socket = data.join("socket");
    let lock = File::create(data.join("lock"))?;
    match lock.try_lock() {
        Ok(()) => {}
        Err(TryLockError::WouldBlock) => {
            hand_over(&socket, paths).context("Khana is open already, but does not answer")?;
            return Ok(None);
        }
        Err(TryLockError::Error(error)) => return Err(error.into()),
    }
    let (sender, asked) = unbounded();
    // The one before has left its socket behind.
    let _ = fs::remove_file(&socket);
    let listener = UnixListener::bind(&socket)?;
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let mut text = Vec::new();
            let _ = stream.set_read_timeout(Some(PATIENCE));
            if stream.read_to_end(&mut text).is_err() {
                continue;
            }
            let paths = text.split(|byte| *byte == 0).filter(|path| !path.is_empty());
            let paths = paths.map(|path| OsString::from_vec(path.to_vec()).into()).collect();
            if sender.send_blocking(paths).is_err() {
                break;
            }
        }
    });
    Ok(Some(First { asked, _lock: lock }))
}

fn hand_over(socket: &Path, paths: &[PathBuf]) -> Result<()> {
    let mut stream = UnixStream::connect(socket).or_else(|_| {
        // It may have started only a moment ago.
        std::thread::sleep(PATIENCE / 3);
        UnixStream::connect(socket)
    })?;
    for path in paths {
        // The first one was started in another folder.
        stream.write_all(std::path::absolute(path)?.as_os_str().as_bytes())?;
        stream.write_all(&[0])?;
    }
    Ok(stream.shutdown(Shutdown::Write)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_second_one_hands_its_folders_to_the_first() {
        let data = tempfile::tempdir().unwrap();
        let one = first(data.path(), &[]).unwrap().expect("nobody else is here");
        assert!(first(data.path(), &["/a b".into(), "c".into()]).unwrap().is_none());
        let here = std::env::current_dir().unwrap().join("c");
        assert_eq!(one.asked.recv_blocking().unwrap(), [PathBuf::from("/a b"), here]);
        assert!(first(data.path(), &[]).unwrap().is_none());
        assert!(one.asked.recv_blocking().unwrap().is_empty(), "it only comes to the front");
        drop(one);
        // A program that another test starts right now holds the lock for a moment too.
        let free = || {
            (0..500).any(|_| {
                std::thread::sleep(Duration::from_millis(10));
                first(data.path(), &[]).unwrap().is_some()
            })
        };
        assert!(free());
    }
}
