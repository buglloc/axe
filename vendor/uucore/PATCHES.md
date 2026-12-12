# AXE patches to uucore 0.13.0

Source: `uucore` 0.13.0 from the pinned uutils/coreutils source checkout, commit `07b76df463390fd56856725201ae52df5df0a063`.

The standalone manifest resolves the workspace dependencies and pins
`uucore_procs` to the same coreutils revision. The build script reads the
multicall locale inventory (en-US and fr-FR, including shared core and error
messages) from `locale-source/`. It mirrors the tagged source, except for the
AXE ptx English help wording.

- Use the applet's argument position for diagnostics and usage, including
  `axe --applet NAME` and shell dispatch through `--invoke-bundled`.
- Missing-mode canonicalization detects repeated symlink components before
  expansion and keeps the unresolved component, allowing later `..` traversal.
  Normal and existing-only modes still reject cycles. This also preserves
  the correct relative target for `ln -sr` pointing at a cyclic symlink.
- Unicode escape output follows `LC_CTYPE`: UTF-8 stays UTF-8, C/POSIX
  escapes unrepresentable code points, and other codesets use conversion.
- The shell can collect numeric `printf` diagnostics per invocation instead
  of changing the process-wide exit code. Standalone utilities keep their
  existing diagnostic handler.
- Group delivery of SIGKILL bypasses handler installation, which the kernel
  rejects for an uncatchable signal. Non-foreground `timeout -s KILL` therefore
  preserves the group termination status.
- Linux musl reads local glibc-format utmp and wtmp files directly because its
  libc iteration functions are stubs. The reader streams complete records
  using the glibc x86-64 (384-byte) or AArch64 (400-byte) layout.

`just vendor-test` skips upstream test targets that require the non-member package's dev-dependency graph. AXE integration regressions exercise the bundled consumer.
