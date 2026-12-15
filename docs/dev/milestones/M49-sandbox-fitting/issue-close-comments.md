# M49 issue-close comments (held until 2.21.0 is pushed)

Each issue is closed with `gh issue close <n> --comment "<text>"` after the
push, once `git ls-remote` shows the tag.

## #27

Fixed in M49 phase 02 (4d752240), released in
[v2.21.0](https://github.com/ryanczak/daemoneye/releases/tag/v2.21.0).
- A host `wait: false` shell now closes once its outcome is known, so a completed background run no longer holds its shell.
- An exited shell (`close_shell` included) frees its per-owner cap slot at once, with no wait for the hourly sweep.

## #29

Fixed in M49 phase 03 (904b7deb), released in
[v2.21.0](https://github.com/ryanczak/daemoneye/releases/tag/v2.21.0).
A scheduled script job whose sandbox cannot be had is now recorded
`not_started`, like the other start refusals: a `Warning` notice, the job
rescheduled with `not started: sandbox unavailable: …`, and no failed-command
count.

## #33

Fixed in 23d1bcbe, released in
[v2.21.0](https://github.com/ryanczak/daemoneye/releases/tag/v2.21.0).
A scheduled script's sbx sandbox now has its egress read before teardown
(`ghost_sandbox::record_egress`, shared with ghost runs), so each run logs a
`sandbox_egress` event with its allowed and blocked hosts. Verified live at the
M49 close: a fitted job's run logged `httpbin.org:443` as allowed.

## #34

Fixed in fc2d200d, released in
[v2.21.0](https://github.com/ryanczak/daemoneye/releases/tag/v2.21.0).
`write_runbook`'s approval panel now diffs against the runbook file's whole
text, frontmatter included, so an unchanged frontmatter shows as context and a
changed key as a real `-`/`+` pair.
