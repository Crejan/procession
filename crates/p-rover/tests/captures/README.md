# Captured ethtool output

Real output of `ethtool` from a host with a real NIC, one directory per
ethtool version (`6.1/`, `6.7/`, ...). The test `tests/ethtool_captures.rs`
reads every directory here. File names, for NIC `eth0`:

    -i.txt            from  ethtool -i eth0
    -S.txt            from  ethtool -S eth0
    --json_-S.txt     from  ethtool --json -S eth0      (spaces become _)
    -g.txt  --json_-g.txt  -c.txt  --json_-c.txt  -l.txt  --json_-l.txt
    --show-eee.txt  --json_--show-eee.txt  -k.txt  --json_-k.txt

Next to each, `<name>.code` holds the exit code (one number, no newline needed)
and `<name>.err` the standard error, when either is not empty/zero. Collect all on the host,
as any user (these only read), with `eth0` the NIC:

    ethtool --version
    mkdir cap
    cd cap
    for opt in -i -S -g -c -l --show-eee -k; do ethtool $opt eth0 > "$opt.txt" 2> "$opt.err"; echo $? > "$opt.code"; ethtool --json $opt eth0 > "--json_$opt.txt" 2> "--json_$opt.err"; echo $? > "--json_$opt.code"; done

Then copy `cap` here as the directory named by the version `ethtool --version`
printed. A command the NIC or the ethtool version refuses leaves a nonzero
`.code` and a message in `.err`; that is wanted, the parser must handle it.
Until a directory is here the test prints `SKIPPED` and counts as not run.
