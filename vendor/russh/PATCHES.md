# russh patches

Source: the `russh` 0.67.1 crate from crates.io, upstream revision
`44cdd087752f990b02e32ed6558c39050d3bc715` (path `russh`). The release
manifest declares Apache-2.0; the license text is included here.
Archive SHA-256: `40833aaf5f9a97e05238fc541e7439389c61588b5b9249bc74bf93e13821b50f`.

- Expose `ChannelReadHalf::closed()` so a tunnel can stop reading its local
  socket on SSH CLOSE while draining buffered input. EOF alone leaves the
  other direction open. The upstream queue handles receive window updates.
- Keep encrypted PKCS#5 key decoding warning-free when RSA is disabled.
- Exclude the upstream standalone lockfile. `just vendor-test` skips the
  upstream dev-dependency graph; AXE exercises this mode in the SSH loopback
  tests in `crates/axe/src/applets/sshd.rs`.
