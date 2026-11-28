# brush-builtins patches

Source: the `brush-builtins` 0.3.0 package from the `reubeno/brush` git
repository, revision `c10a42388bced8949a905fb784040ca31eb1ae93` (path
`brush-builtins`; the same fork revision is recorded in the root
`[workspace.metadata.brush-fork]`). Everything not listed below is upstream
source at that revision.

- `wait PID`: resolves the PID through `JobManager::resolve_process_id` from
  the patched `brush-core` and waits for that job; an unknown PID reports
  `not a child of this shell` with status 127. Upstream still returns
  "unimplemented: wait with process IDs". The patched job manager also makes
  task-backed jobs and shell-local tasks waitable through `%N`; waiting takes
  the job's exit status without propagating its shell control flow.
- Uses uutils `uucore` 0.13 for shell builtins so AXE and the coreutils
  provider use one coreutils release.
- Standalone manifest without upstream workspace lockfiles, CI, examples,
  benches, or workspace-only metadata; AXE owns the shared lock.

Upstreamability: `wait PID` fixes upstream behavior. No upstream issue or PR
is recorded.

AXE consumer regressions are in `crates/axe/tests/smoke.rs`
(`shell_tracks_bundled_background_process_lifecycle`,
`shell_exposes_internal_background_jobs_as_waitable_job_specs`).
