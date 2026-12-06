//! Source-derived discovery for cmux 0.65.2 build 113 (12023d89feb5425c766ba05e8d8e4cfc176e3991).
//! See upstream `Packages/macOS/CmuxSettings/Sources/CmuxSettings/SocketControl/`
//! (`SocketPathMarkerFiles.swift`, `SocketPathVariant.swift`, `SocketControlSettings.swift`).
//! Stable sockets and markers live in ~/.local/state/cmux, with legacy /tmp
//! sockets and per-variant /tmp markers. Tagged variants are found via markers.
//! Application Support is deliberately not probed: this pin moved sockets out
//! of it to avoid macOS cross-application data-access prompts.
//! Implicit discovery passed the step-4 native smoke check on the recorded host;
//! other installations/variants still need their own validation.
//! No environment variables, credentials, connection probes, or logging are used.
//!
//! Filesystem checks are advisory: the transport must authenticate the connected
//! peer's UID. Returning a path cannot prevent replacement before connect, nor
//! establish liveness. Final-component symlinks are rejected; parent aliases
//! (notably macOS /tmp -> /private/tmp) are permitted.

use crate::Error;
use nix::unistd::Uid;
use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::io::{self, Read};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{FileTypeExt, MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

const MAX_MARKER_BYTES: usize = 4096;
const MAX_DIRECTORY_ENTRIES: usize = 4096;
const VARIANTS: [&str; 4] = ["nightly", "rc", "staging", "dev"];

/// Inputs supplied by the composition root, never inferred from the environment.
/// Intentionally does not implement Debug: these paths may contain private data.
#[derive(Clone, Default)]
pub struct SocketConfig {
    pub explicit_path: Option<PathBuf>,
    /// Real account home; None disables all home-relative candidates.
    pub home: Option<PathBuf>,
}

impl SocketConfig {
    /// Resolve exactly one current-user Unix socket. An explicit path is exclusive:
    /// any failure is returned without consulting home, markers, or defaults.
    /// Missing implicit candidates (including stale marker targets) are ignored;
    /// unsafe, unreadable, malformed or oversized evidence fails closed.
    pub fn resolve(&self) -> Result<PathBuf, Error> {
        let uid = Uid::current().as_raw();
        if let Some(path) = &self.explicit_path {
            validate_socket(path, uid)?;
            return Ok(path.clone());
        }
        if let Some(home) = &self.home {
            validate_absolute(home)?;
        }
        let (sockets, directories) = candidates(self.home.as_deref(), Path::new("/tmp"), uid);
        resolve_candidates(sockets, directories, uid)
    }
}

fn candidates(home: Option<&Path>, tmp: &Path, uid: u32) -> (Vec<PathBuf>, Vec<PathBuf>) {
    let mut sockets = vec![tmp.join("cmux.sock"), tmp.join(format!("cmux-{uid}.sock"))];
    for variant in ["nightly", "rc", "staging", "debug"] {
        sockets.push(tmp.join(format!("cmux-{variant}.sock")));
    }
    let mut directories = Vec::new();
    if let Some(home) = home {
        let state = home.join(".local/state/cmux");
        sockets.push(state.join("cmux.sock"));
        sockets.push(state.join(format!("cmux-{uid}.sock")));
        directories.push(state);
    }
    directories.push(tmp.to_path_buf());
    (sockets, directories)
}

fn resolve_candidates(
    sockets: Vec<PathBuf>,
    directories: Vec<PathBuf>,
    uid: u32,
) -> Result<PathBuf, Error> {
    let mut found = BTreeMap::new();
    for path in sockets {
        add_socket(&mut found, path, uid)?;
    }
    for directory in directories {
        let entries = match fs::read_dir(&directory) {
            Ok(entries) => entries,
            Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
            Err(e) => return Err(io_error(e)),
        };
        for (index, entry) in entries.enumerate() {
            if index >= MAX_DIRECTORY_ENTRIES {
                return Err(Error::Oversized);
            }
            let entry = entry.map_err(io_error)?;
            let name = entry.file_name();
            let Some(name) = name.to_str() else { continue };
            let is_tmp = directory.file_name().is_some_and(|name| name == "tmp");
            if marker_name(name, is_tmp) {
                // A disappeared marker is harmless; invalid present evidence is not.
                match read_marker(&entry.path(), uid) {
                    Ok(path) => add_socket(&mut found, path, uid)?,
                    Err(Error::Absent) => (),
                    Err(error) => return Err(error),
                }
            }
        }
    }
    match found.len() {
        0 => Err(Error::Absent),
        1 => Ok(found.into_values().next().expect("one candidate")),
        _ => Err(Error::Ambiguous),
    }
}

fn marker_name(name: &str, tmp: bool) -> bool {
    let name = if tmp {
        let Some(name) = name.strip_prefix("cmux-") else {
            return false;
        };
        name
    } else {
        name
    };
    if name == "last-socket-path" {
        return true;
    }
    let Some(prefix) = name.strip_suffix("-last-socket-path") else {
        return false;
    };
    VARIANTS.iter().any(|variant| {
        prefix == *variant
            || prefix.strip_prefix(variant).is_some_and(|suffix| {
                suffix.strip_prefix('-').is_some_and(|slug| {
                    !slug.is_empty()
                        && slug
                            .bytes()
                            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
                })
            })
    })
}

fn validate_absolute(path: &Path) -> Result<(), Error> {
    if !path.is_absolute() || path.as_os_str().as_bytes().contains(&0) {
        return Err(Error::InvalidConfiguration);
    }
    Ok(())
}

fn validate_socket(path: &Path, uid: u32) -> Result<(u64, u64), Error> {
    validate_absolute(path)?;
    let metadata = fs::symlink_metadata(path).map_err(io_error)?;
    if metadata.uid() != uid || metadata.file_type().is_symlink() {
        return Err(Error::Denied);
    }
    if !metadata.file_type().is_socket() {
        return Err(Error::InvalidConfiguration);
    }
    Ok((metadata.dev(), metadata.ino()))
}

fn add_socket(
    found: &mut BTreeMap<(u64, u64), PathBuf>,
    path: PathBuf,
    uid: u32,
) -> Result<(), Error> {
    match validate_socket(&path, uid) {
        Ok(identity) => {
            found.entry(identity).or_insert(path);
            Ok(())
        }
        Err(Error::Absent) => Ok(()),
        Err(error) => Err(error),
    }
}

fn read_marker(path: &Path, uid: u32) -> Result<PathBuf, Error> {
    validate_absolute(path)?;
    let before = fs::symlink_metadata(path).map_err(io_error)?;
    validate_marker_metadata(&before, uid)?;
    // NOFOLLOW closes the final-component symlink race; NONBLOCK prevents a
    // replacement FIFO from hanging discovery before fstat can reject it.
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(nix::libc::O_NOFOLLOW | nix::libc::O_NONBLOCK)
        .open(path)
        .map_err(io_error)?;
    let after = file.metadata().map_err(io_error)?;
    validate_marker_metadata(&after, uid)?;
    if (before.dev(), before.ino()) != (after.dev(), after.ino()) {
        return Err(Error::Denied);
    }
    let mut bytes = Vec::new();
    file.take((MAX_MARKER_BYTES + 1) as u64)
        .read_to_end(&mut bytes)
        .map_err(io_error)?;
    if bytes.len() > MAX_MARKER_BYTES {
        return Err(Error::Oversized);
    }
    let text = std::str::from_utf8(&bytes).map_err(|_| Error::InvalidConfiguration)?;
    let text = text.trim();
    if text.is_empty() || text.chars().any(char::is_control) {
        return Err(Error::InvalidConfiguration);
    }
    let target = PathBuf::from(text);
    validate_absolute(&target)?;
    Ok(target)
}

fn validate_marker_metadata(metadata: &fs::Metadata, uid: u32) -> Result<(), Error> {
    if metadata.uid() != uid || metadata.file_type().is_symlink() || metadata.mode() & 0o022 != 0 {
        return Err(Error::Denied);
    }
    if !metadata.is_file() {
        return Err(Error::InvalidConfiguration);
    }
    if metadata.len() > MAX_MARKER_BYTES as u64 {
        return Err(Error::Oversized);
    }
    Ok(())
}

fn io_error(error: io::Error) -> Error {
    match error.kind() {
        io::ErrorKind::NotFound => Error::Absent,
        io::ErrorKind::PermissionDenied => Error::Denied,
        _ => Error::InvalidConfiguration,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::{PermissionsExt, symlink};
    use std::os::unix::net::UnixListener;
    use std::sync::atomic::{AtomicU64, Ordering};

    struct Fixture(PathBuf);
    impl Fixture {
        fn new() -> Self {
            static NEXT: AtomicU64 = AtomicU64::new(0);
            // Fixed /tmp rather than ambient TMPDIR; short enough for sun_path.
            let path = PathBuf::from(format!(
                "/tmp/monk-discovery-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir(&path).unwrap();
            Self(path)
        }
        fn socket(&self, name: &str) -> PathBuf {
            let path = self.0.join(name);
            let _listener = UnixListener::bind(&path).unwrap();
            path
        }
        fn resolve(&self) -> Result<PathBuf, Error> {
            let (sockets, directories) =
                candidates(Some(&self.0), &self.0.join("tmp"), Uid::current().as_raw());
            resolve_candidates(sockets, directories, Uid::current().as_raw())
        }
        fn marker(&self, name: &str, bytes: &[u8]) -> PathBuf {
            let directory = self.0.join(".local/state/cmux");
            fs::create_dir_all(&directory).unwrap();
            let path = directory.join(name);
            fs::write(&path, bytes).unwrap();
            fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
            path
        }
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn explicit_is_exclusive_even_with_invalid_home() {
        let f = Fixture::new();
        let socket = f.socket("socket");
        let mut config = SocketConfig {
            explicit_path: Some(socket.clone()),
            home: Some("relative".into()),
        };
        assert_eq!(config.resolve().unwrap(), socket);
        config.explicit_path = Some(f.0.join("missing"));
        assert!(matches!(config.resolve(), Err(Error::Absent)));
        config.explicit_path = Some("relative".into());
        assert!(matches!(config.resolve(), Err(Error::InvalidConfiguration)));
        config.explicit_path = None;
        assert!(matches!(config.resolve(), Err(Error::InvalidConfiguration)));
    }

    #[test]
    fn socket_type_symlink_and_owner_are_checked() {
        let f = Fixture::new();
        let socket = f.socket("socket");
        let uid = Uid::current().as_raw();
        assert!(matches!(
            validate_socket(&socket, uid.wrapping_add(1)),
            Err(Error::Denied)
        ));
        let link = f.0.join("link");
        symlink(&socket, &link).unwrap();
        assert!(matches!(validate_socket(&link, uid), Err(Error::Denied)));
        let file = f.0.join("file");
        fs::write(&file, b"").unwrap();
        assert!(matches!(
            validate_socket(&file, uid),
            Err(Error::InvalidConfiguration)
        ));
        assert!(matches!(
            validate_socket(&f.0, uid),
            Err(Error::InvalidConfiguration)
        ));
    }

    #[test]
    fn stale_markers_are_absent_and_duplicates_are_not_ambiguous() {
        let f = Fixture::new();
        assert!(matches!(f.resolve(), Err(Error::Absent)));
        f.marker(
            "last-socket-path",
            f.0.join("missing").as_os_str().as_bytes(),
        );
        assert!(matches!(f.resolve(), Err(Error::Absent)));
        let socket = f.socket("socket");
        f.marker(
            "last-socket-path",
            format!("{}\n", socket.display()).as_bytes(),
        );
        f.marker(
            "nightly-tag-last-socket-path",
            socket.as_os_str().as_bytes(),
        );
        assert_eq!(f.resolve().unwrap(), socket);
        let other = f.socket("other");
        f.marker("dev-last-socket-path", other.as_os_str().as_bytes());
        assert!(matches!(f.resolve(), Err(Error::Ambiguous)));
    }

    #[test]
    fn aliases_are_deduplicated_by_inode() {
        let f = Fixture::new();
        let socket = f.socket("socket");
        let mut found = BTreeMap::new();
        let uid = Uid::current().as_raw();
        add_socket(&mut found, socket.clone(), uid).unwrap();
        add_socket(&mut found, f.0.join("./socket"), uid).unwrap();
        assert_eq!(found.len(), 1);
    }

    #[test]
    fn unsafe_or_malformed_markers_fail_closed() {
        let f = Fixture::new();
        let uid = Uid::current().as_raw();
        for bytes in [
            b"".as_slice(),
            b"relative",
            b"/tmp/a\n/tmp/b",
            b"/tmp/a\0",
            b"\xff",
        ] {
            let marker = f.marker("last-socket-path", bytes);
            assert!(matches!(
                read_marker(&marker, uid),
                Err(Error::InvalidConfiguration)
            ));
        }
        let marker = f.marker("last-socket-path", b"/tmp/socket");
        assert!(matches!(
            read_marker(&marker, uid.wrapping_add(1)),
            Err(Error::Denied)
        ));
        fs::set_permissions(&marker, fs::Permissions::from_mode(0o666)).unwrap();
        assert!(matches!(read_marker(&marker, uid), Err(Error::Denied)));
        fs::remove_file(&marker).unwrap();
        symlink(f.0.join("missing"), &marker).unwrap();
        assert!(matches!(read_marker(&marker, uid), Err(Error::Denied)));
        assert!(matches!(f.resolve(), Err(Error::Denied)));
        fs::remove_file(&marker).unwrap();
        fs::create_dir(&marker).unwrap();
        assert!(matches!(
            read_marker(&marker, uid),
            Err(Error::InvalidConfiguration)
        ));
    }

    #[test]
    fn oversized_marker_is_bounded() {
        let f = Fixture::new();
        let path = f.marker("last-socket-path", &vec![b'a'; MAX_MARKER_BYTES + 1]);
        assert!(matches!(
            read_marker(&path, Uid::current().as_raw()),
            Err(Error::Oversized)
        ));
    }

    #[test]
    fn implicit_default_locations_and_tmp_markers() {
        let f = Fixture::new();
        let uid = Uid::current().as_raw();
        let tmp = f.0.join("tmp");
        let state = f.0.join(".local/state/cmux");
        fs::create_dir_all(&tmp).unwrap();
        fs::create_dir_all(&state).unwrap();
        for path in [
            state.join("cmux.sock"),
            state.join(format!("cmux-{uid}.sock")),
            tmp.join("cmux.sock"),
            tmp.join(format!("cmux-{uid}.sock")),
            tmp.join("cmux-nightly.sock"),
            tmp.join("cmux-rc.sock"),
            tmp.join("cmux-staging.sock"),
            tmp.join("cmux-debug.sock"),
        ] {
            let listener = UnixListener::bind(&path).unwrap();
            assert_eq!(f.resolve().unwrap(), path);
            drop(listener);
            fs::remove_file(path).unwrap();
        }
        let socket = f.socket("tagged-socket");
        for name in ["cmux-last-socket-path", "cmux-dev-tag-last-socket-path"] {
            let marker = tmp.join(name);
            fs::write(&marker, socket.as_os_str().as_bytes()).unwrap();
            fs::set_permissions(&marker, fs::Permissions::from_mode(0o600)).unwrap();
            assert_eq!(f.resolve().unwrap(), socket);
            fs::remove_file(marker).unwrap();
        }
    }

    #[test]
    fn no_home_means_only_tmp_and_legacy_application_support_is_ignored() {
        let f = Fixture::new();
        let (sockets, directories) = candidates(None, &f.0.join("tmp"), 42);
        assert_eq!(sockets.len(), 6);
        assert_eq!(directories, vec![f.0.join("tmp")]);
        let legacy = f.0.join("Library/Application Support/cmux");
        fs::create_dir_all(&legacy).unwrap();
        // Invalid evidence in an unsupported directory must not be consulted.
        fs::write(legacy.join("last-socket-path"), b"relative").unwrap();
        assert!(matches!(f.resolve(), Err(Error::Absent)));
    }

    #[test]
    fn invalid_explicit_paths_never_fall_back_to_valid_evidence() {
        let f = Fixture::new();
        let socket = f.socket("socket");
        f.marker("last-socket-path", socket.as_os_str().as_bytes());
        assert_eq!(f.resolve().unwrap(), socket);
        let file = f.0.join("file");
        fs::write(&file, b"").unwrap();
        for path in [
            f.0.join("missing"),
            file,
            PathBuf::from("relative"),
            PathBuf::from("/tmp/a\0b"),
        ] {
            let config = SocketConfig {
                explicit_path: Some(path),
                home: Some(f.0.clone()),
            };
            assert!(config.resolve().is_err());
        }
    }

    #[test]
    fn malformed_present_evidence_is_not_hidden_by_a_valid_socket() {
        let f = Fixture::new();
        let state = f.0.join(".local/state/cmux");
        fs::create_dir_all(&state).unwrap();
        let _listener = UnixListener::bind(state.join("cmux.sock")).unwrap();
        f.marker("last-socket-path", b"relative");
        assert!(matches!(f.resolve(), Err(Error::InvalidConfiguration)));
    }

    #[test]
    fn directory_scan_is_bounded() {
        let f = Fixture::new();
        let directory = f.0.join("tmp");
        fs::create_dir(&directory).unwrap();
        for index in 0..=MAX_DIRECTORY_ENTRIES {
            fs::write(directory.join(index.to_string()), b"").unwrap();
        }
        assert!(matches!(f.resolve(), Err(Error::Oversized)));
    }

    #[test]
    fn marker_limit_is_inclusive() {
        let f = Fixture::new();
        let mut contents = vec![b'a'; MAX_MARKER_BYTES];
        contents[0] = b'/';
        let marker = f.marker("last-socket-path", &contents);
        let path = read_marker(&marker, Uid::current().as_raw()).unwrap();
        assert_eq!(path.as_os_str().as_bytes(), contents);
    }

    #[test]
    fn pinned_names_and_locations() {
        for name in [
            "last-socket-path",
            "dev-last-socket-path",
            "nightly-x_1-last-socket-path",
            "rc-last-socket-path",
            "staging-last-socket-path",
        ] {
            assert!(marker_name(name, false));
            assert!(marker_name(&format!("cmux-{name}"), true));
        }
        for name in [
            "debug-last-socket-path",
            "dev--last-socket-path",
            "dev-../last-socket-path",
            "other-last-socket-path",
        ] {
            assert!(!marker_name(name, false));
        }
        let (sockets, dirs) = candidates(Some(Path::new("/home/example")), Path::new("/tmp"), 42);
        assert!(sockets.contains(&PathBuf::from(
            "/home/example/.local/state/cmux/cmux-42.sock"
        )));
        assert!(sockets.contains(&PathBuf::from("/tmp/cmux-debug.sock")));
        assert_eq!(
            dirs,
            vec![
                PathBuf::from("/home/example/.local/state/cmux"),
                PathBuf::from("/tmp")
            ]
        );
    }
}
