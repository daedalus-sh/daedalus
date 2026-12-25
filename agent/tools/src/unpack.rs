//! A download unpacked into a new, empty folder. Files and folders alone:
//! a link, a path that leaves the folder and a name twice are refused.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Component, Path, PathBuf};

use crate::file::Packed;

/// The most a download may unpack to, and into how many files.
const MAX_BYTES: u64 = 8 << 30;
const MAX_FILES: usize = 100_000;

/// `name` as a path that stays inside the folder it is unpacked into, on
/// every system.
pub fn inside(name: &str) -> Result<PathBuf, String> {
    let no = || format!("it holds the path {name:?}, which leaves its folder");
    if name.contains(['\\', ':', '\0']) {
        return Err(no());
    }
    let mut out = PathBuf::new();
    for c in Path::new(name).components() {
        match c {
            Component::Normal(p) => out.push(p),
            Component::CurDir => {}
            _ => return Err(no()),
        }
    }
    Ok(out)
}

/// A failure in words a person reads.
pub fn said(e: &io::Error) -> String {
    if e.kind() == io::ErrorKind::StorageFull {
        return "the disk is full".into();
    }
    e.to_string()
}

struct Out<'a> {
    dir: &'a Path,
    bytes: u64,
    files: usize,
}

impl Out<'_> {
    fn folder(&self, name: &str) -> Result<(), String> {
        fs::create_dir_all(self.dir.join(inside(name)?)).map_err(|e| said(&e))
    }

    /// One new file, on the disk before this returns.
    fn file(&mut self, name: &str, runs: bool, from: &mut dyn Read) -> Result<(), String> {
        let to = self.dir.join(inside(name)?);
        if to == self.dir {
            return Err("it holds a file without a name".into());
        }
        self.files += 1;
        if self.files > MAX_FILES {
            return Err("it holds too many files".into());
        }
        if let Some(d) = to.parent() {
            fs::create_dir_all(d).map_err(|e| said(&e))?;
        }
        let mut opts = OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(if runs { 0o755 } else { 0o644 });
        }
        #[cfg(not(unix))]
        let _ = runs;
        let mut f = opts.open(&to).map_err(|e| match e.kind() {
            io::ErrorKind::AlreadyExists => format!("it holds {name:?} twice"),
            _ => said(&e),
        })?;
        let left = MAX_BYTES - self.bytes;
        let n = io::copy(&mut from.take(left + 1), &mut f).map_err(|e| said(&e))?;
        if n > left {
            return Err("it unpacks to more than a tool is".into());
        }
        self.bytes += n;
        f.flush().and_then(|()| f.sync_all()).map_err(|e| said(&e))
    }
}

/// Unpack `from` into `dir`, which exists and is empty. `program` names the
/// one file of a `Packed::Zst`.
pub fn unpack(from: &Path, packed: Packed, program: &str, dir: &Path) -> Result<(), String> {
    let f = File::open(from).map_err(|e| said(&e))?;
    let f = io::BufReader::new(f);
    let mut out = Out {
        dir,
        bytes: 0,
        files: 0,
    };
    match packed {
        Packed::Zst => {
            let mut r = ruzstd::decoding::StreamingDecoder::new(f)
                .map_err(|e| format!("it does not unpack: {e}"))?;
            out.file(program, true, &mut r)?;
        }
        Packed::TarGz => tar(flate2::bufread::GzDecoder::new(f), &mut out)?,
        Packed::Zip => zip(f, &mut out)?,
    }
    folders_kept(dir).map_err(|e| said(&e))
}

fn tar(from: impl Read, out: &mut Out) -> Result<(), String> {
    use tar::EntryType as T;
    let mut a = tar::Archive::new(from);
    let broken = |e: io::Error| format!("it does not unpack: {}", said(&e));
    for entry in a.entries().map_err(broken)? {
        let mut e = entry.map_err(broken)?;
        let name = String::from_utf8(e.path_bytes().into_owned())
            .map_err(|_| "it holds a name that is not text".to_string())?;
        let mode = e.header().mode().unwrap_or(0o644);
        match e.header().entry_type() {
            T::Directory => out.folder(&name)?,
            T::Regular | T::Continuous => out.file(&name, mode & 0o111 != 0, &mut e)?,
            T::XGlobalHeader => {}
            _ => {
                return Err(format!(
                    "it holds {name:?}, which is not a file or a folder"
                ))
            }
        }
    }
    Ok(())
}

fn zip(from: io::BufReader<File>, out: &mut Out) -> Result<(), String> {
    let broken = |e: zip::result::ZipError| format!("it does not unpack: {e}");
    let mut a = zip::ZipArchive::new(from).map_err(broken)?;
    for i in 0..a.len() {
        let mut e = a.by_index(i).map_err(broken)?;
        let name = e.name().to_string();
        let mode = e.unix_mode();
        // The type bits, where the file has them: a folder, a file or nothing.
        let kind = mode.map_or(0, |m| m & 0o170_000);
        if e.is_dir() {
            out.folder(&name)?;
        } else if e.is_symlink() || !matches!(kind, 0 | 0o100_000) {
            return Err(format!(
                "it holds {name:?}, which is not a file or a folder"
            ));
        } else {
            out.file(&name, mode.is_some_and(|m| m & 0o111 != 0), &mut e)?;
        }
    }
    Ok(())
}

/// Each folder's own list of names on the disk too, so a power cut after the
/// move to its place finds the whole of it.
fn folders_kept(dir: &Path) -> io::Result<()> {
    for e in fs::read_dir(dir)? {
        let e = e?;
        if e.file_type()?.is_dir() {
            folders_kept(&e.path())?;
        }
    }
    keep(dir)
}

/// What a folder holds, on the disk.
pub(crate) fn keep(dir: &Path) -> io::Result<()> {
    #[cfg(unix)]
    File::open(dir)?.sync_all()?;
    #[cfg(not(unix))]
    let _ = dir;
    Ok(())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn folder(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("daedalus-tools-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    /// A tar.gz of (path, type, mode, content or the link's end).
    pub(crate) fn tgz(entries: &[(&str, tar::EntryType, u32, &str)]) -> Vec<u8> {
        let gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        let mut b = tar::Builder::new(gz);
        for (path, kind, mode, text) in entries {
            let mut h = tar::Header::new_gnu();
            // Written as it is: `set_path` refuses what is tested here.
            h.as_old_mut().name[..path.len()].copy_from_slice(path.as_bytes());
            h.set_entry_type(*kind);
            h.set_mode(*mode);
            let link = matches!(kind, tar::EntryType::Symlink | tar::EntryType::Link);
            if link {
                h.set_link_name(text).unwrap();
            }
            let body: &[u8] = if link { b"" } else { text.as_bytes() };
            h.set_size(body.len() as u64);
            h.set_cksum();
            b.append(&h, body).unwrap();
        }
        b.into_inner().unwrap().finish().unwrap()
    }

    fn zipped(entries: &[(&str, u32, &str)], link: Option<&str>) -> Vec<u8> {
        let mut z = zip::ZipWriter::new(io::Cursor::new(Vec::new()));
        for (name, mode, text) in entries {
            let o = zip::write::SimpleFileOptions::default().unix_permissions(*mode);
            z.start_file(*name, o).unwrap();
            z.write_all(text.as_bytes()).unwrap();
        }
        if let Some(l) = link {
            z.add_symlink(l, "/etc", zip::write::SimpleFileOptions::default())
                .unwrap();
        }
        z.finish().unwrap().into_inner()
    }

    fn run(name: &str, bytes: &[u8], packed: Packed) -> (Result<(), String>, PathBuf) {
        let d = folder(name);
        let from = d.join("download");
        fs::write(&from, bytes).unwrap();
        let to = d.join("to");
        fs::create_dir(&to).unwrap();
        (unpack(&from, packed, "tool", &to), to)
    }

    #[test]
    fn files_and_folders_are_unpacked_with_what_runs() {
        use tar::EntryType as T;
        let bytes = tgz(&[
            ("t/", T::Directory, 0o755, ""),
            ("t/bin/tool", T::Regular, 0o755, "run"),
            ("./t/read.me", T::Regular, 0o644, "text"),
        ]);
        let (r, to) = run("tar-good", &bytes, Packed::TarGz);
        r.unwrap();
        assert_eq!(fs::read(to.join("t/bin/tool")).unwrap(), b"run");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = |p: &str| fs::metadata(to.join(p)).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode("t/bin/tool") & 0o100, 0o100);
            assert_eq!(mode("t/read.me") & 0o111, 0);
        }
        let bytes = zipped(
            &[("t/tool.exe", 0o755, "run"), ("t/a.txt", 0o644, "a")],
            None,
        );
        let (r, to) = run("zip-good", &bytes, Packed::Zip);
        r.unwrap();
        assert_eq!(fs::read(to.join("t/tool.exe")).unwrap(), b"run");
    }

    #[test]
    fn what_leaves_its_folder_is_refused_and_writes_nothing_there() {
        use tar::EntryType as T;
        for (i, (path, kind, text)) in [
            ("../out", T::Regular, "x"),
            ("t/../../out", T::Regular, "x"),
            ("/tmp/daedalus-out", T::Regular, "x"),
            ("..\\out", T::Regular, "x"),
            ("C:/out", T::Regular, "x"),
            ("t/link", T::Symlink, "/etc"),
            ("t/link", T::Symlink, "tool"),
            ("t/hard", T::Link, "tool"),
            ("t/pipe", T::Fifo, ""),
            ("t/dev", T::Char, ""),
        ]
        .into_iter()
        .enumerate()
        {
            let bytes = tgz(&[
                ("t/tool", T::Regular, 0o755, "run"),
                (path, kind, 0o644, text),
            ]);
            let (r, to) = run(&format!("tar-bad-{i}"), &bytes, Packed::TarGz);
            assert!(r.is_err(), "{path}");
            assert!(!to.parent().unwrap().join("out").exists(), "{path}");
        }
        assert!(!Path::new("/tmp/daedalus-out").exists());
        for (i, name) in ["../out", "/out", "a\\..\\out"].into_iter().enumerate() {
            let (r, _) = run(
                &format!("zip-bad-{i}"),
                &zipped(&[(name, 0o644, "x")], None),
                Packed::Zip,
            );
            assert!(r.is_err(), "{name}");
        }
        let (r, _) = run("zip-link", &zipped(&[], Some("t/link")), Packed::Zip);
        assert!(r.unwrap_err().contains("not a file"));
    }

    #[test]
    fn the_same_name_twice_and_a_broken_download_are_refused() {
        use tar::EntryType as T;
        let two = tgz(&[
            ("tool", T::Regular, 0o755, "one"),
            ("tool", T::Regular, 0o755, "two"),
        ]);
        let (r, _) = run("tar-twice", &two, Packed::TarGz);
        assert!(r.unwrap_err().contains("twice"));
        let whole = tgz(&[("tool", T::Regular, 0o755, &"x".repeat(5000))]);
        for (i, packed) in [Packed::TarGz, Packed::Zip, Packed::Zst]
            .into_iter()
            .enumerate()
        {
            let (r, _) = run(&format!("broken-{i}"), &whole[..whole.len() / 2], packed);
            assert!(r.is_err());
        }
    }
}
