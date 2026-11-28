# russh patches

Source: the `russh` 0.65.4 crate from crates.io, upstream revision
`4977b1afba8802137ac93f3e2c8bf916c35f437c` (path `russh`). The release
manifest declares Apache-2.0; the license text is included here.

- Add opt-in server receive credit tied to reads from a byte-bounded channel
  stream. The dispatcher can continue processing sibling channels while the
  peer waits for credit on a slow channel. EOF drains buffered bytes; full
  CLOSE separately cancels the stream. The default non-AXE behavior is unchanged.
- Keep feature-disabled decompression and key-decoding builds warning-free.
- Exclude the upstream standalone lockfile. `just vendor-test` skips the
  upstream dev-dependency graph; AXE exercises this mode in the SSH loopback
  tests in `crates/axe/src/applets/sshd.rs`.
