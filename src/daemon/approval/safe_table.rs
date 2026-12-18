//! The built-in read-only allowlist: which commands are plain, and which
//! words each command denies.

/// Commands whose every argument is read-only.
pub(crate) const PLAIN: &[&str] = &[
    "ls",
    "cat",
    "head",
    "tail",
    "wc",
    "grep",
    "egrep",
    "fgrep",
    "stat",
    "basename",
    "dirname",
    "realpath",
    "readlink",
    "cut",
    "tr",
    "column",
    "diff",
    "cmp",
    "md5sum",
    "sha1sum",
    "sha256sum",
    "jq",
    "echo",
    "pwd",
    "cd",
    "which",
    "du",
    "df",
    "whoami",
    "id",
    "groups",
    "uname",
    "uptime",
    "free",
    "nproc",
    "ps",
    "pgrep",
    "w",
    "who",
    "last",
    "lsblk",
    "lscpu",
    "lsmod",
    "lspci",
    "lsusb",
    "lsof",
    "netstat",
    "printenv",
];

pub(crate) const FIND_DENIED: &[&str] = &[
    "-exec", "-execdir", "-ok", "-okdir", "-delete", "-fprint", "-fprint0", "-fprintf", "-fls",
];

pub(crate) const DMESG_DENIED: &[&str] = &[
    "-c",
    "-C",
    "-D",
    "-E",
    "-n",
    "--clear",
    "--read-clear",
    "--console-off",
    "--console-on",
    "--console-level",
];

pub(crate) const JOURNALCTL_DENIED: &[&str] = &[
    "--rotate",
    "--flush",
    "--sync",
    "--relinquish-var",
    "--smart-relinquish-var",
    "--setup-keys",
    "--update-catalog",
    "--cursor-file",
];

pub(crate) const GIT_SUBCOMMANDS: &[&str] = &[
    "status",
    "log",
    "diff",
    "show",
    "rev-parse",
    "ls-files",
    "ls-tree",
    "cat-file",
    "blame",
    "describe",
    "shortlog",
    "grep",
];

pub(crate) const SYSTEMCTL_SUBCOMMANDS: &[&str] = &[
    "status",
    "is-active",
    "is-enabled",
    "is-failed",
    "list-units",
    "list-unit-files",
    "list-timers",
    "list-sockets",
    "show",
    "cat",
];

/// `systemctl` options that take no separate value, so they may precede
/// the subcommand.
pub(crate) const SYSTEMCTL_VALUELESS: &[&str] = &[
    "--user",
    "--system",
    "--global",
    "--no-pager",
    "--no-legend",
    "--no-ask-password",
    "--plain",
    "--all",
    "-a",
    "--full",
    "-l",
    "--quiet",
    "-q",
];

pub(crate) const KUBECTL_SUBCOMMANDS: &[&str] = &[
    "get",
    "describe",
    "logs",
    "top",
    "version",
    "api-resources",
    "api-versions",
    "explain",
    "cluster-info",
];

/// `kubectl` long options that send credentials elsewhere, run a plugin,
/// or write a file.
pub(crate) const KUBECTL_DENIED_LONG: &[&str] = &[
    "server",
    "kubeconfig",
    "token",
    "cache-dir",
    "log-file",
    "log-dir",
    "profile",
    "profile-output",
    "output-directory",
];

pub(crate) const DOCKER_SUBCOMMANDS: &[&str] = &[
    "ps", "images", "logs", "inspect", "version", "info", "top", "port", "stats",
];

pub(crate) const IP_OBJECTS: &[&str] = &[
    "addr", "address", "a", "route", "r", "link", "l", "neigh", "n", "rule",
];

/// `ip` options that take no separate value, so they may precede the
/// object.
pub(crate) const IP_VALUELESS: &[&str] = &[
    "-br",
    "-brief",
    "-4",
    "-6",
    "-0",
    "-o",
    "-oneline",
    "-s",
    "-stats",
    "-statistics",
    "-j",
    "-json",
    "-p",
    "-pretty",
    "-c",
    "-color",
];
