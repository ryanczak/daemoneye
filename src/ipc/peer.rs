// ---------------------------------------------------------------------------
// IPC peer authentication (C1)
// ---------------------------------------------------------------------------
// The daemon trusts only connections from the same local user.  There is no
// token or key exchanged over the socket — identity is derived from the
// kernel via SO_PEERCRED, which cannot be forged by a userspace attacker.

/// Return the effective UID of the process on the far end of `sock`, or `None`
/// if the kernel would not/could not answer (closed connection, non-Linux,
/// etc.).  The caller treats `None` as "reject".
pub(crate) fn peer_euid<S: std::os::fd::AsRawFd>(sock: &S) -> Option<u32> {
    let fd = sock.as_raw_fd();
    // SAFETY: `cred` is a plain C struct; getsockopt writes at most its own size.
    let mut cred: libc::ucred = unsafe { std::mem::zeroed() };
    let mut len = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
    // SAFETY: pointer points to a valid, writable libc::ucred of the right size.
    let rc = unsafe {
        libc::getsockopt(
            fd,
            libc::SOL_SOCKET,
            libc::SO_PEERCRED,
            &mut cred as *mut libc::ucred as *mut libc::c_void,
            &mut len,
        )
    };
    if rc == 0 && len >= std::mem::size_of::<libc::ucred>() as libc::socklen_t {
        Some(cred.uid)
    } else if rc == 0 {
        // Kernel gave less than a full ucred — treat as unknown.
        log::warn!(
            "SO_PEERCRED returned a truncated credential ({} bytes)",
            len
        );
        None
    } else {
        let err = std::io::Error::last_os_error();
        log::warn!("SO_PEERCRED failed on fd {}: {}", fd, err);
        None
    }
}

/// Reject connections whose peer euid differs from the daemon's euid.
/// Returns `Err` (caller should drop the connection) when identity cannot be
/// established or the peer is not our own user.
pub(crate) fn check_peer_identity<S: std::os::fd::AsRawFd>(stream: &S) -> anyhow::Result<()> {
    let daemon_euid = crate::util::effective_uid();
    match peer_euid(stream) {
        Some(uid) if uid == daemon_euid => Ok(()),
        Some(uid) => {
            log::warn!(
                "Rejecting IPC connection from uid {} (daemon euid {}): not the owning user",
                uid,
                daemon_euid
            );
            anyhow::bail!("IPC peer uid {} is not the daemon user", uid)
        }
        None => {
            log::warn!("Rejecting IPC connection: could not determine peer credentials");
            anyhow::bail!("could not determine IPC peer credentials")
        }
    }
}
