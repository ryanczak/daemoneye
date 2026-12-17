fn main() {
    let cases = vec![
        ("ls > out.txt", "Redirection"),
        ("cat a >> b", "Redirection"),
        ("ls 2>/tmp/err", "Redirection"),
        ("ls >/dev/null2", "Redirection"),
        ("cat <<EOF\nx\nEOF", "Redirection"),
        ("cat /proc/meminfo 2>/dev/null", "safe"),
        ("ls missing 2>&1", "safe"),
        ("wc -l < /etc/passwd", "safe"),
        ("ls -l;", "safe"),
        ("ls; rm x", "NotListed(rm)"),
        ("ls >/dev/null; rm x", "NotListed(rm)"),
        ("ls &", "Background"),
        ("ls &  ls", "Background"),
        ("df -h && free -m", "safe"),
        ("ls || rm x", "NotListed(rm)"),
        ("grep 'pipe|char' f", "safe"),
        ("cd /srv && ls", "safe"),
        ("echo $HOME", "safe"),
        ("ls *.txt", "safe"),
        ("find . -name x -delete", "Denied(find,-delete)"),
        ("find . -fls out", "Denied(find,-fls)"),
        ("date -s '2020-01-01'", "Denied(date,-s)"),
        ("dmesg -C", "Denied(dmesg,-C)"),
        ("dmesg --console-level=x", "Denied(dmesg,--console-level=x)"),
        ("rg --pre-glob g p", "Denied(rg,--pre-glob)"),
        ("file -C", "Denied(file,-C)"),
        ("sort --output=o in", "Denied(sort,--output=o)"),
        ("git -c core.pager=sh log", "Denied(git,-c)"),
        ("git log --output=/tmp/x", "Denied(git,--output=/tmp/x)"),
        ("git --exec-path log", "Denied(git,--exec-path)"),
        ("git push", "NotListed(git push)"),
        ("git branch -D main", "NotListed(git branch)"),
        ("systemctl restart nginx", "NotListed(systemctl restart)"),
        ("systemctl --user list-units", "safe"),
        ("kubectl -n prod get pods", "NotListed(kubectl prod)"),
        ("kubectl delete pod x", "NotListed(kubectl delete)"),
        ("docker rm x", "NotListed(docker rm)"),
        ("docker logs -f x", "safe"),
        ("ip link set eth0 down", "NotListed(ip link set)"),
        ("ip -br addr show", "safe"),
        ("ip route", "safe"),
        ("ip neigh", "safe"),
        ("ip a show eth0", "safe"),
        ("ip rule add x", "NotListed(ip rule add)"),
        ("env rm x", "Denied(env,rm)"),
        ("env", "safe"),
        ("hostname", "safe"),
        ("uniq -c", "safe"),
        ("uniq a b", "Denied(uniq,b)"),
        ("journalctl --rotate", "Denied(journalctl,--rotate)"),
        ("journalctl -u nginx --since today", "safe"),
        ("sudo ls", "Elevation"),
        ("s'u'do ls", "Elevation"),
        ("grep 'sudo' /var/log/auth.log", "Elevation"),
        ("grep sudo /var/log/auth.log", "safe"),
        ("ls | sudo tee f", "Elevation"),
        ("echo $(rm x)", "Substitution"),
        ("echo `id`", "Substitution"),
        ("echo \"$(id)\"", "Substitution"),
        ("diff <(ls a) <(ls b)", "Substitution"),
        ("diff >(ls b) a", "Substitution"),
        ("", "Empty"),
        ("   ", "Empty"),
        (";", "Empty"),
        ("(ls)", "Compound"),
        ("{ ls; }", "Compound"),
        ("if true; then ls; fi", "Compound"),
        ("while true; do ls; done", "Compound"),
        ("! ls", "Compound"),
        ("function f() { ls; }", "Compound"),
        ("FOO=1 ls", "Assignment"),
        ("LD_PRELOAD=/tmp/x.so cat f", "Assignment"),
        ("/tmp/ls", "Path"),
        ("./ls", "Path"),
        ("$CMD -la", "Unresolvable"),
        ("echo then sudo", "safe"),
        ("which sudo", "safe"),
        ("uptime\nwhoami", "safe"),
        ("cat <<'EOF'", "Redirection"),
        ("ps aux | grep nginx | wc -l", "safe"),
        ("grep -E 'error|fail' /var/log/syslog | tail -n 50", "safe"),
        ("sort -n sizes.txt | uniq -c", "safe"),
        ("dmesg -T | tail", "safe"),
        ("find /var/log -name '*.gz' -mtime +7", "safe"),
    ];
    let mut bad = 0;
    for (cmd, want) in &cases {
        let got = match daemoneye::daemon::approval::safe::classify_command(cmd, &[], &[]) {
            Ok(()) => "safe".to_string(),
            Err(e) => format!("{e:?}"),
        };
        let want: &str = want;
        let ok = match want {
            "safe" => got == "safe",
            "Redirection" => got.contains("Redirection"),
            "Background" => got.contains("Background"),
            "Substitution" => got.contains("Substitution"),
            "Empty" => got.contains("Empty"),
            "Compound" => got.contains("Compound"),
            "Assignment" => got.contains("Assignment"),
            "Path" => got.contains("Path"),
            "Unresolvable" => got.contains("Unresolvable"),
            "Elevation" => got.contains("Elevation"),
            w if w.starts_with("NotListed(") => {
                got.contains("NotListed") && got.contains(&w[10..w.len() - 1])
            }
            w if w.starts_with("Denied(") => {
                let inner = &w[7..w.len() - 1];
                let mut parts = inner.splitn(2, ',');
                let command = parts.next().unwrap_or("");
                let word = parts.next().unwrap_or("");
                got.contains(command) && got.contains(word)
            }
            _ => false,
        };
        if !ok {
            bad += 1;
            println!("MISMATCH {cmd:?}: want {want}, got {got}");
        }
    }
    println!("{bad} mismatches out of {}", cases.len());
}
