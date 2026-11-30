// Included by the build scripts of p-age, p-layer and p-ledge: the commit a binary was built from, found as p-robe's
// build.rs finds it. `PROBE_BUILT_FROM` if the packager set it; else `git rev-parse --short=12 HEAD`, with `-dirty`
// when tracked files differ from it; else `unknown`.

fn git(args: &[&str]) -> Option<String> {
    let out = std::process::Command::new("git").args(args).current_dir(env!("CARGO_MANIFEST_DIR")).output().ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).trim().to_string())
}

fn built_from() -> String {
    println!("cargo:rerun-if-env-changed=PROBE_BUILT_FROM");
    println!("cargo:rerun-if-changed=../../crates");
    println!("cargo:rerun-if-changed=../../Cargo.lock");
    if let Some(head) = git(&["rev-parse", "--git-path", "HEAD"]) {
        let head = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(head);
        println!("cargo:rerun-if-changed={}", head.display());
    }
    std::env::var("PROBE_BUILT_FROM").ok().filter(|v| !v.is_empty()).unwrap_or_else(|| {
        match git(&["rev-parse", "--short=12", "HEAD"]) {
            Some(commit) => {
                let dirty = git(&["status", "--porcelain", "--untracked-files=no"]).is_some_and(|s| !s.is_empty());
                if dirty { format!("{commit}-dirty") } else { commit }
            }
            None => "unknown".to_string(),
        }
    })
}
