# brush-builtins patches

Source: the `brush-builtins` 0.3.0 package from the `reubeno/brush` git
repository, revision `8d5f3af0ce2ead1149b0cea3ec3750f0c08e5b06` (path
`brush-builtins`; the same fork revision is recorded in the root
`[workspace.metadata.brush-fork]`). Everything not listed below is upstream
source at that revision.

- `wait PID`: resolves the PID through `JobManager::resolve_process_id` from
  the patched `brush-core` and waits for that job; an unknown PID reports
  `not a child of this shell` with status 127. Upstream still returns
  "unimplemented: wait with process IDs". The patched job manager also makes
  task-backed jobs and shell-local tasks waitable through `%N`; waiting takes
  the job's exit status without propagating its shell control flow.
- `read`: Bash-compatible readiness probes, zero counts, control bytes on
  redirected input, backslash continuations and IFS field splitting; accepts
  array-element destinations and rejects invalid variable names.
- `printf` writes numeric conversion diagnostics to the command's stderr.
  Concurrent pipeline stages do not share an exit status.
- `cd`: searches `CDPATH`, prints the resulting absolute directory when it
  uses a search entry, and lets `-L` override `set -P`. `-Pe` performs
  physical resolution before changing directories.
- `export -f`: lists functions rather than variables and treats only
  function names as operands.
- `unset`: handles `[@]` and `[*]` subscripts according to the array type,
  expands associative subscripts, and skips subscripts for missing variables.
- `disown` removes selected jobs without stopping them, or keeps them
  listed with `-h` to protect them from `huponexit`.
- `logout` exits a top-level login shell and rejects non-login shells and
  subshells without exiting them.
- `shift` returns 1 for a count exceeding the positional argument count;
  `shopt -s shift_verbose` also reports that count on stderr.
- `dirs`, `pushd`, and `popd` support directory stack positions counted from
  either end. A failed `popd` directory change leaves the stack intact.
- `declare`, `typeset`, `local`, `readonly`, `export`, `read`, and
  `mapfile` evaluate assignments to integer variables as arithmetic.
- Uses uutils `uucore` 0.13 for shell builtins so AXE and the coreutils
  provider use one coreutils release.
- Standalone manifest without upstream workspace lockfiles, CI, examples,
  benches, or workspace-only metadata; AXE owns the shared lock.

Upstreamability: `wait PID` fixes upstream behavior. No upstream issue or PR
is recorded.

AXE consumer regressions are in `crates/axe/tests/smoke.rs`
(`shell_tracks_bundled_background_process_lifecycle`,
`shell_exposes_compound_background_jobs_as_waitable_process_ids`).
Stateful builtin regressions are in `crates/axe/tests/shell_stateful_builtins.rs`.
Job detachment regressions are in `crates/axe/tests/shell_disown.rs`.
