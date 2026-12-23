---
id: a-release-is-built-once-and-promoted
title: A release is built once, in a dry run that only a push to agent/candidate starts, and promoted by the operator; the Mac half runs on a runner that is a launchd job of its own account for one start
date: 2026-12-23
status: proposed
---

# A release is built once, in a dry run that only a push to agent/candidate starts, and promoted by the operator; the Mac half runs on a runner that is a launchd job of its own account for one start

Proposed on 2026-12-23. It records decisions the operator made on 2026-12-21 and 2026-12-22 as the mayor reported them,
and the designer's security reading of them. It is not accepted until the operator accepts it. What is built is said in
"Consequences"; what is exposed, what is not, and what is still unread on a Mac is said in "What is exposed".

The operator's goal, of 2026-12-21: the mayor prepares a procession release, and the operator only promotes it, with one
command, one Allow at the keychain and one word, the tag. What the dry run built and tested is what is signed and
published.

## Context

Before this, the operator's Mac built the Mac archive in the operator's own account, from the release's tag, and a dry run
by hand on `main` built the Linux files on GitHub. GitHub's hosted macOS runner gave the Mac job no runner
([`doc/mvp-install.md`](../mvp-install.md), section 15), so no part of the Mac's build or tests had run where the release
was decided, and a build on the operator's Mac came after the tag.

Procession is a public repository, and so is `agent/main`. A runner on the operator's Mac takes code of the repository and
runs it next to the keychain that holds the Developer ID. That is the exposure this decision weighs.

## Decision

Points 1 to 8 are the operator's answers, in the order they were made. Points 9 to 11 work out the operator's decision
of 2026-12-22 on how the runner runs, as the designer read it and the mayor decided.

**2026-12-21, a release is built once and promoted.**

1. The dry run is the only build. Its Linux job builds, tests and attests the Linux archive and the wheel on GitHub's own
   runner; its Mac job builds and tests the unsigned Mac archive and wheel on a runner on the operator's Mac. A tag's run
   builds nothing. The promotion, `ci/package/release.sh` on the operator's Mac, signs and notarizes exactly the Mac
   archive of that run and publishes everything of it. The Developer ID stays in the operator's keychain, and no Apple
   credential goes to GitHub or to the runner.
2. What binds the signed package to the tested archive is a digest. GitHub records the artifact's digest when the Mac job
   ends. The promotion checks the download against it, the files against the artifact's `SHA256SUMS` and against the lines
   the Mac job printed into its log, and `BUILD-INFO` against the commit. `sign-mac.sh` is given the commit and the
   archive's digest and signs nothing unless its copy has it. The release notes state three digests: the artifact's, the
   unsigned archive's and the package's.
3. The tag's name is fixed in the dry run and baked into the Mac archive (`pledge --version` names it); the promotion takes
   it whatever day it runs and stops where another commit has the name by then.
4. Signing and notarization come before the typed tag name, so that a failed notarization stops the release while nothing
   is public. The keychain asks at least once for each of the two identities.
5. The operator's answers of the same day on the runner: it takes jobs only on a push to an allowed ref and on a dispatch,
   never on `pull_request`; it runs one job at a time, under `taskpolicy -b` and with `CARGO_BUILD_JOBS` capped (macOS has
   no hard memory limit); it runs in an account of its own that the operator starts; the operator's home becomes `0700`;
   and code of `agent/main` that reaches the Mac runs there after a sync, not only when the operator starts `release.sh`.

**2026-12-22, which push starts the Mac job, how the runner is configured, and what stops its start.**

6. Only a push to `agent/candidate` starts the Mac job. The candidate is that ref, a commit of `agent/main` whose landing
   check was green, moved only forward by the mayor and carried to GitHub by the operator's sync. Both build jobs of the
   workflow run only on that ref (a push or a dispatch there); on any other ref both are skipped.
7. The runner is configured once per start, through the operator's own `gh`, for one job at repository scope. No
   registration token is typed and no long-lived credential is stored in the runner account.
8. The start refuses while the Mac has a route into a site's network. The list of prefixes lives in the workspace, not in
   this repository.

**2026-12-22, how the runner runs.**

9. The runner starts as a launchd job in the runner account's own domain, loaded only for the run: no daemon, and no file in
   `LaunchDaemons` or `LaunchAgents`. The start command writes the job's plist as root into a root-owned directory outside
   the account's home and outside every `LaunchAgents` directory, bootstraps the job, deletes the file, and at the end,
   on Ctrl-C and at the wall limit boots out the service and then the account's domain. The job has its own audit session,
   background priority, runs once and is never kept alive. Its hook is a root-owned copy outside the home, so that the
   account cannot change the program that decides whether a job runs a step.
10. The hook ends a job before its first step unless the repository, the event (`push` or `workflow_dispatch`), the ref
    (`refs/heads/agent/candidate`) and the workflow's own ref are the allowed ones.
11. Before and after a run, an agent of the account's domain is told by what the account cannot forge: launchd lists its
    process as a service of the domain, that service's definition lies on the sealed system volume, and the running code
    satisfies Apple's anchor. A name or a path in `ps` is never what decides. Anything else is a leftover, and the next
    start refuses while one is there.

**Two values a job's account holds.** The dry run's Mac job needs the operator's team and the key holder's provisioning
profile. The start copies both into the runner account's home, after it has been emptied. Both are public (every release
publishes them) and let that account neither sign nor reach a keychain item; the harm would be a changed value. So
`sign-mac.sh` takes both from the operator's own values file, never from the archive, and checks them before it signs
anything. That is the property `a_signed_package_carries_only_the_operators_own_team_and_holder_profile`.

```mermaid
flowchart LR
  subgraph guest["the city's guest"]
    M["mayor: agent/candidate"]
  end
  subgraph gh["GitHub"]
    L["Linux job: build, test, attest"]
    A["artifacts, digest recorded"]
    T["tag's run: verify, publish Linux files"]
  end
  subgraph mac["the operator's Mac"]
    R["runner account: Mac job, one start"]
    O["operator's account: release.sh, keychain"]
  end
  M -->|"operator's sync"| gh
  gh -->|"push, job for one start"| R
  R -->|"artifact arm64-darwin"| A
  A -->|"download, digest checked"| O
  O -->|"typed tag, main and tag pushed"| T
  O -->|"mac-unsigned-TAG, mac-TAG"| gh
```

## Consequences

### What is exposed

From the designer's reading of 2026-12-22 and 2026-12-23. What rests on GitHub's or Apple's documentation or on memory, and
not on a run, is named in the last paragraph of this part.

- **Fork pull requests and the other events.** A fork's pull request brings its own workflow file and can name the
  runner's labels. Closed twice: by the repository setting that requires approval for fork workflows of all external
  contributors, and by the hook, which refuses `pull_request`. `pull_request_target`, `issue_comment`, `issues`, `watch`,
  `fork`, `discussion`, `workflow_run` and `schedule` run workflow files of the default branch; they are closed by the hook
  and by the check of the workflow file, which allows exactly three triggers (`push` to `agent/candidate`, tags
  `release-*`, `workflow_dispatch`). A changed workflow file on another branch, and a dispatch on another ref, are closed
  by the hook's ref and workflow-ref conditions and by the job's own ref condition.
- **Open after the operator's answers:** everyone who holds write access to the repository can run code on the Mac by a push
  to `agent/candidate`. That list is the collaborators, deploy keys with write, installed GitHub Apps with `contents:
  write`, and every token of the operator. It is not read here, because the guest cannot see GitHub's settings.
- **A dependency that turns hostile at build time.** `cargo fetch --locked` checks each crate against `Cargo.lock`; a
  crate the lock names whose `build.rs` or proc-macro turns hostile runs in the runner account, as it ran in the
  operator's own account before. The runner narrows this and does not close it.
- **Secrets.** A job on an allowed ref gets the repository's secrets if it names them. The repository is meant to hold none
  and no environment with one; that is not read here.
- **Attestation from the runner.** The Mac job has no `id-token` and no attestation permission; the tag's run verifies with
  `--deny-self-hosted-runners`, so a self-hosted runner cannot vouch for a file. Both are checked on the workflow file.
- **The runner's update channel.** The start fetches GitHub's newest runner release each time and checks its SHA256 against
  the release notes. Its home is emptied before every start, so there is nothing for its own update to update.
- **What the code of a job reaches in the account.** Its own home, `/tmp`, `/Users/Shared`, other accounts' world-readable
  files, volumes whose ownership is ignored, the process list, and the network the Mac routes, including a tunnel into a
  site while one is up (refused at the start by decision 8, which holds only for the prefixes listed). Not the operator's
  home once it is `0700`, not the keychain of the console user, not `sudo`.
- **What the account must never hold:** a GitHub token wider than one job's `GITHUB_TOKEN` with `contents: read`, the
  Developer ID, the notary's profile, `gh` signed in, an ssh key with access anywhere, a site's store or bundle, and more of
  the operator's values than the team and the key holder's profile.
- **The signature.** What the runner builds, the operator signs and notarizes, and every person's Mac then trusts by team
  and identifier. Whoever controls the runner account during the candidate's job controls what is signed; notarization is a
  malware scan, not a review. The digest shows that the signed bytes are the bytes the job made, and not that the job was
  honest. It is what a build in the operator's own account gave as well. Two things keep it equal: no path for code that is
  not the city's (the points above), and no persistence from one start to the next. A rebuild in the operator's account
  with a comparison of digests would show more; it needs a reproducible Mac build, which is not established, and it costs
  the build the design takes off the operator. It is not recommended now.
- **After the upload,** the account can change nothing of the artifact, as long as the start ends its processes and empties
  its home before the next start. It cannot reach the operator's account, where the signing runs. Runner-built code does run
  there once: `sign-mac.sh` runs the signed copy's `pledge --version`, which is the code the signing puts on every Mac.
- **The two values** (above) hold only if `sign-mac.sh`'s checks hold: the profile in the bundle is the operator's file byte
  for byte, the entitlements are exactly the three built from the operator's team, the profile is of that team and has not
  expired, and each signature reads back with that team. The team compiled into the key holder's program is not read back;
  it comes from the same value as the entitlements, and a holder whose signature is not of that team refuses to start.

**Not read on a Mac or on GitHub.** Whether the Mac's test steps pass in an account that no person logs in to, and what
they take of time, memory and disk. Whether a job started from a plist in the account's own domain is its own responsible
process for TCC (Apple documents no rule), that nothing of the domain outlives the job but Apple's own agents, that a
failing hook ends the job before its first step and which variables it sees, and whether launchd keeps a Background Items
entry after the job. GitHub's repository settings, the collaborator and key lists above, and how the real `generate-jitconfig`
and artifact endpoints behave. The first real run.

### What is built

Built and landed: the workflow `.github/workflows/release.yml`, `ci/package/mac-dry-run.sh`, the promotion
`ci/package/release.sh` and the options of `sign-mac.sh` and `build-mac.sh` it needs, each against stand-ins. The checks are
named for what they protect: `the_promotion_signs_only_the_bytes_whose_digest_the_dry_run_recorded`,
`the_tag_name_is_the_one_baked_into_the_dry_runs_mac_archive`,
`a_release_publishes_only_attestations_made_on_githubs_own_runners` and
`a_job_outside_the_allowed_events_refs_and_workflow_never_runs_a_step_on_the_mac` (the workflow's half) run in the sweep's
step `release-script-test` and are on the gate's list, `ci/package/release-gate.list`.
`a_signed_package_carries_only_the_operators_own_team_and_holder_profile` runs in `ci/package/tests/run-tests.sh`, which runs
on a Mac only and has not run; it has no line on the gate's list.

Not built: the runner's start command and its hook, two scripts in `ci/runner/`, with the properties
`the_runner_runs_only_while_started_and_leaves_nothing_of_its_account_behind`,
`the_runner_runs_outside_the_persons_session` and the hook's half of
`a_job_outside_the_allowed_events_refs_and_workflow_never_runs_a_step_on_the_mac`; and the sync's carrying of
`agent/candidate`, which belongs to the city. Until the start exists, the Mac job of a dry run finds no runner and the
promotion stops with the command that starts it.

The runner needs the operator's home to be `0700` before its first job, and the start refuses while it is not. The
controller account of fundament clones the operator's checkout by path in one trial step, which `0700` stops; the order of
the two is for fundament and the mayor, and the design does not depend on it.

The pages that describe this are `ci/package/README.md`, `ci/linux/README.md` and [`doc/mvp-install.md`](../mvp-install.md),
sections 2, 4 and 15. The rule that decides which red test stops the dry run is
[`a-red-test-stops-a-step-only-where-it-protects-a-confirmed-durable-property`](a-red-test-stops-a-step-only-where-it-protects-a-confirmed-durable-property.md).
