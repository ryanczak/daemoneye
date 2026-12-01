/// What a chunk of shell output is asking for, if anything.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PromptKind {
    /// A sudo password prompt carrying our sentinel.
    SudoPassword,
    /// A fingerprint prompt — it cannot be satisfied by typing, so the
    /// caller must give up rather than wait.
    Fingerprint,
    /// ssh's unknown-host-key question. Answerable, but **not with a
    /// secret** — the answer is `yes` — so it is never routed through the
    /// credential round-trip; the caller gives up and the trust decision is
    /// the new-host approval flow's (M21 row 06).
    SshHostKey,
    /// ssh's login password prompt (`user@host's password:`) — answerable
    /// with a credential.
    SshPassword,
    /// ssh's key-passphrase prompt (`Enter passphrase for …`) — answerable
    /// with a credential.
    SshPassphrase,
}
