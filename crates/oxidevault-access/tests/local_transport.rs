//! Native macOS qualification for the local socket boundary. Run in an environment
//! that permits Unix-domain sockets, including the installed desktop qualification.
// @see docs/specs/300-local-access/spec.md [FR-3] [FR-2]
// @see docs/specs/300-local-access/design.md [DES-WIRE]

#![cfg(target_os = "macos")]

use std::fs::{self, Permissions};
use std::io::{self, ErrorKind, Read as _, Write as _};
use std::os::unix::fs::{MetadataExt as _, PermissionsExt as _, symlink};
use std::os::unix::net::UnixListener;
use std::path::PathBuf;
use std::process::{Child, Command};
use std::thread::sleep;
use std::time::{Duration, Instant};

use oxidevault_access::transport::{LocalListener, connect};
use tempfile::tempdir_in;

const CHILD_DIR: &str = "OV_TRANSPORT_TEST_CHILD_DIRECTORY";
const REPLY_TIMEOUT: Duration = Duration::from_secs(5);

// @see docs/specs/300-local-access/spec.md [FR-3]
// @see docs/specs/300-local-access/design.md [DES-WIRE]
/// A separate instance of the integration-test executable plays the CLI, using the
/// product connector while another process owns the listening socket.
#[test]
fn peer_checks_and_duplicate_listener() -> io::Result<()> {
    if let Some(dir) = std::env::var_os(CHILD_DIR) {
        let dir = PathBuf::from(dir);
        assert!(matches!(LocalListener::bind(&dir), Err(err) if err.kind() == ErrorKind::AddrInUse));
        let mut stream = connect(&dir)?;
        stream.set_read_timeout(Some(REPLY_TIMEOUT))?;
        stream.write_all(b"PING")?;
        let mut response = [0u8; 4];
        stream.read_exact(&mut response)?;
        assert_eq!(&response, b"PONG");
        return Ok(());
    }

    // Darwin limits socket path length. The short system temp path is sticky.
    let parent = tempdir_in("/private/tmp")?;
    let dir = parent.path().join("r");
    let listener = LocalListener::bind(&dir)?;
    listener.set_nonblocking(true)?;
    assert_eq!(fs::metadata(&dir)?.mode() & 0o777, 0o700);
    assert_eq!(fs::metadata(dir.join("broker.sock"))?.mode() & 0o777, 0o600);
    assert_eq!(fs::metadata(dir.join("broker.lock"))?.mode() & 0o777, 0o600);
    let mut child = Command::new(std::env::current_exe()?)
        .args(["--exact", "peer_checks_and_duplicate_listener"])
        .env(CHILD_DIR, &dir)
        .spawn()?;
    let deadline = Instant::now() + REPLY_TIMEOUT;
    let mut stream = loop {
        match listener.accept() {
            Ok(stream) => break stream,
            Err(err) if err.kind() == ErrorKind::WouldBlock && Instant::now() < deadline => {
                if child.try_wait()?.is_some() {
                    return Err(io::Error::other("client exited before the handshake"));
                }
                sleep(Duration::from_millis(10));
            }
            Err(err) => {
                terminate(&mut child);
                return Err(err);
            }
        }
    };
    stream.set_read_timeout(Some(REPLY_TIMEOUT))?;
    let mut request = [0u8; 4];
    stream.read_exact(&mut request)?;
    assert_eq!(&request, b"PING");
    stream.write_all(b"PONG")?;
    assert!(child.wait()?.success());
    drop(listener);
    assert!(!dir.join("broker.sock").try_exists()?);
    Ok(())
}

fn terminate(child: &mut Child) {
    let _ = child.kill();
    let _ = child.wait();
}

#[test]
fn crash_recovery_preserves_live_and_replaced_endpoints() -> io::Result<()> {
    if let Some(dir) = std::env::var_os(CHILD_DIR) {
        let _listener = LocalListener::bind(&PathBuf::from(dir))?;
        // The kernel closes the socket and lock but the socket pathname survives.
        std::process::exit(0);
    }
    let parent = tempdir_in("/private/tmp")?;
    let dir = parent.path().join("r");
    let status = Command::new(std::env::current_exe()?)
        .args(["--exact", "crash_recovery_preserves_live_and_replaced_endpoints"])
        .env(CHILD_DIR, &dir)
        .status()?;
    assert!(status.success());
    let endpoint = dir.join("broker.sock");
    assert!(endpoint.try_exists()?);
    // Reproduce a startup interrupted after bind and before tightening the socket mode.
    fs::set_permissions(&endpoint, Permissions::from_mode(0o755))?;
    assert_eq!(
        connect(&dir)
            .expect_err("clients reject incompletely initialized socket")
            .kind(),
        ErrorKind::PermissionDenied
    );
    let recovered = LocalListener::bind(&dir)?;
    fs::rename(&endpoint, dir.join("original.sock"))?;
    let replacement = UnixListener::bind(&endpoint)?;
    fs::set_permissions(&endpoint, Permissions::from_mode(0o600))?;
    let inode = fs::symlink_metadata(&endpoint)?.ino();
    drop(recovered);
    assert_eq!(fs::symlink_metadata(&endpoint)?.ino(), inode);
    assert!(matches!(LocalListener::bind(&dir), Err(err) if err.kind() == ErrorKind::AddrInUse));
    assert_eq!(fs::symlink_metadata(&endpoint)?.ino(), inode);
    drop(replacement);
    Ok(())
}

#[test]
fn refuses_unsafe_directory_and_endpoint() -> io::Result<()> {
    let parent = tempdir_in("/private/tmp")?;
    let dir = parent.path().join("r");
    fs::create_dir(&dir)?;
    fs::set_permissions(&dir, Permissions::from_mode(0o755))?;
    assert!(matches!(LocalListener::bind(&dir), Err(err) if err.kind() == ErrorKind::PermissionDenied));
    fs::set_permissions(&dir, Permissions::from_mode(0o700))?;
    let link = parent.path().join("link");
    symlink(&dir, &link)?;
    assert!(matches!(LocalListener::bind(&link), Err(err) if err.kind() == ErrorKind::PermissionDenied));
    let endpoint = dir.join("broker.sock");
    fs::write(&endpoint, b"existing file")?;
    assert!(matches!(LocalListener::bind(&dir), Err(err) if err.kind() == ErrorKind::PermissionDenied));
    assert!(matches!(connect(&dir), Err(err) if err.kind() == ErrorKind::PermissionDenied));
    assert_eq!(fs::read(endpoint)?, b"existing file");
    Ok(())
}

#[test]
fn credential_save_load_and_permissions() -> io::Result<()> {
    use oxidevault_access::credential;
    use oxidevault_access::protocol::Bearer;
    let parent = tempdir_in("/private/tmp")?;
    let dir = parent.path().join("private");
    let synthetic = Bearer::new("ed".repeat(32))?;
    credential::save(&dir, &synthetic)?;
    let file = dir.join("terminal.pair");
    assert_eq!(fs::metadata(&file)?.mode() & 0o777, 0o600);
    assert_eq!(credential::load(&dir)?.expose(), synthetic.expose());
    fs::set_permissions(&file, Permissions::from_mode(0o644))?;
    assert_eq!(
        credential::load(&dir).expect_err("insecure pair file").kind(),
        ErrorKind::PermissionDenied
    );
    fs::remove_file(&file)?;
    let other = parent.path().join("unrelated");
    fs::write(&other, b"unrelated")?;
    symlink(&other, &file)?;
    assert!(credential::load(&dir).is_err());
    credential::save(&dir, &synthetic)?;
    assert_eq!(fs::read(&other)?, b"unrelated");
    credential::remove(&dir)?;
    assert_eq!(
        credential::load(&dir).expect_err("unenrolled").kind(),
        ErrorKind::NotFound
    );
    Ok(())
}

#[test]
fn liveness_check_preserves_bytes_and_detects_eof() -> io::Result<()> {
    use oxidevault_access::transport::{awaiting_reply, is_connected};
    use std::os::unix::net::UnixStream;
    let (mut a, mut b) = UnixStream::pair()?;
    assert!(is_connected(&a));
    assert!(awaiting_reply(&a));
    b.write_all(b"x")?;
    assert!(is_connected(&a));
    assert!(!awaiting_reply(&a));
    let mut payload = [0];
    a.read_exact(&mut payload)?;
    assert_eq!(payload, *b"x");
    drop(b);
    assert!(!is_connected(&a));
    Ok(())
}
