+++
title = "Changelog"
+++

## [v0.25.1](https://github.com/buglloc/axe/releases/tag/v0.25.1) — 2027-01-01

### Changes

- Building AXE from source now requires Rust 1.101.0 or later, up from 1.98.0 ([bf92dd9](https://github.com/buglloc/axe/commit/bf92dd942afb843e172dfe0a4a528adc2bc6d5d4)).

## [v0.25.0](https://github.com/buglloc/axe/releases/tag/v0.25.0) — 2027-01-01

### Highlights

- `tree --gitignore` now respects nested `.gitignore` and `.ignore` files, including rules that restore files excluded by a parent directory ([aeb7d21](https://github.com/buglloc/axe/commit/aeb7d21bced38e4f55b94284805537e614a19623)).
- `tree` now accepts multiple `-P` and `-I` patterns and can underline direct matches with `--highlight`. These options work on both directory listings and `--fromfile` input ([aeb7d21](https://github.com/buglloc/axe/commit/aeb7d21bced38e4f55b94284805537e614a19623)).
- The shell now follows Bash evaluation order for compound integer array assignments. Later elements can refer to values assigned earlier in the same declaration ([85f8d10](https://github.com/buglloc/axe/commit/85f8d101d6a316e2cf4a42ae00492e3cf5ae1d99)).

### Changes

- The interactive shell now uses Reedline 0.54.0 ([625ef30](https://github.com/buglloc/axe/commit/625ef3062955565e0663e38efa925552bdb839a8)).
- AXE Store updates OpenSSH clients to 10.7p2, `rsync` to 3.5.3, `xh` to 0.26.4 and Yandex Cloud CLI to 1.59.0 ([ebe8f32](https://github.com/buglloc/axe/commit/ebe8f3208537e0da06f22e175b8f558d03851a87), [6ba7e9b](https://github.com/buglloc/axe/commit/6ba7e9bd5ecd8d0348e973a0eec6848307687336), [6dc262a](https://github.com/buglloc/axe/commit/6dc262abdface7f555cfd81fbd2f758f3c44c662), [1608d26](https://github.com/buglloc/axe/commit/1608d26e8acffdf63e6728672b7d6264b10a9d2e)).
- Store updates for Linux include `ip` and `ss` from iproute2 7.4.0, `strace` 7.4, and `objdump` and `readelf` from GNU Binutils 2.47 ([c02f1ad](https://github.com/buglloc/axe/commit/c02f1ad65268d8edb1e8a3080c5aa4863989a923), [9c036fe](https://github.com/buglloc/axe/commit/9c036fe08a898d6104e39d6197e77d953642c1ed), [cedd7ac](https://github.com/buglloc/axe/commit/cedd7acdddd815b0f834c242f3ef287fd32e4110)).
- Store editors and terminal tools now include Vim 9.2.1646, tmux 3.8b, Zellij 0.46.2 and `fzf` 0.77.0 ([43024a7](https://github.com/buglloc/axe/commit/43024a7b029f22c9768bac626896718b15be8137), [f8125e2](https://github.com/buglloc/axe/commit/f8125e217ce892bb53666d62ff18da6384818c23), [930ee26](https://github.com/buglloc/axe/commit/930ee26e2463c24a8d168a7be8092433b75ef50b), [07658ad](https://github.com/buglloc/axe/commit/07658ad86cc454aaec6033ccc1179680a9dd8ce3)).
- AXE Store updates 7-Zip to 26.07, `broot` to 1.64.0 and `usql` to 0.22.2 ([615c901](https://github.com/buglloc/axe/commit/615c901c90efd481c17a15178375fa0bca6d18ea), [eb3c3fd](https://github.com/buglloc/axe/commit/eb3c3fd9d30a4a3d21cd6016e49a2a6de60de7b2), [18368f8](https://github.com/buglloc/axe/commit/18368f81602f1988b73bc08def086cc463b61633)).
- Store security tools now include OSV-Scanner 2.8.1, `interactsh-client` 1.4.1 and Nuclei templates 10.5.5 ([63de06e](https://github.com/buglloc/axe/commit/63de06e1b53761427816db716cac0de7c7893af8), [1e78192](https://github.com/buglloc/axe/commit/1e78192429f2d3c690beb085bc3cfaaee7e62aa6), [841023d](https://github.com/buglloc/axe/commit/841023d5bb6fbc2cf1459482680037e2067bd90c)).

### Fixes

- `mapfile` preserves control bytes such as `0x03` and `0x04` when reading redirected input ([85f8d10](https://github.com/buglloc/axe/commit/85f8d101d6a316e2cf4a42ae00492e3cf5ae1d99)).
- The shell evaluates default assignments to integer variables only once, so an expression such as `${n:=i++}` increments `i` just once ([85f8d10](https://github.com/buglloc/axe/commit/85f8d101d6a316e2cf4a42ae00492e3cf5ae1d99)).
- `tree` checks that it can open the input directory before creating or truncating the output file ([aeb7d21](https://github.com/buglloc/axe/commit/aeb7d21bced38e4f55b94284805537e614a19623)).
- `axe-store` reports XML encoding errors before sending a request to complete an S3 multipart upload ([c6b9a04](https://github.com/buglloc/axe/commit/c6b9a04206e50ecd5de179e099399b75ed28953f)).

## [v0.24.0](https://github.com/buglloc/axe/releases/tag/v0.24.0) — 2026-12-20

### Highlights

- `ps` can now list processes on Linux systems where `/proc/self` is unavailable. It looks up the controlling terminal only when process selection requires it ([4490b98](https://github.com/buglloc/axe/commit/4490b98db5219cc81a976b315098e0586d393fda)).
- `sshd --daemon` now reports the cause of startup failures, such as an address already in use. If the worker exits before reporting readiness, the launcher shows its exit status ([1b4f1be](https://github.com/buglloc/axe/commit/1b4f1be64c1833a752cde91fc4bb0955e053c324)).
- AXE Store now offers Betterleaks 2.0.3, OSV-Scanner 2.8.0, GDB and `gdbserver` 18.1, and Python 3.14.11 with updated web libraries ([8b30a07](https://github.com/buglloc/axe/commit/8b30a078a78d4f29055333a8b6e2b25c416e48b8), [fcd7540](https://github.com/buglloc/axe/commit/fcd7540ffa6466a2473b698ed242c0fcf0ae9aba), [c86bb3e](https://github.com/buglloc/axe/commit/c86bb3e7ab5a99a6659f732c74bdd652b4448cae), [1aa09f6](https://github.com/buglloc/axe/commit/1aa09f6a428e2282c5fbd7f1cbe2fe1131da2772)).

### Changes

- AXE Store updates Docker CLI to 29.10.2, `kubectl` to 1.38.0, `layerx` to 1.7.0 and Yandex Cloud CLI to 1.54.0 ([ed79200](https://github.com/buglloc/axe/commit/ed7920054053e2d077c06d9fba15ac7554b8f0fb), [092ff80](https://github.com/buglloc/axe/commit/092ff80296f3bef51fcee2aa799912df3dacf288), [e496b3b](https://github.com/buglloc/axe/commit/e496b3bb8dd4cb181d3b5686f4a1666a924a9bb9), [e82913e](https://github.com/buglloc/axe/commit/e82913ece3eb0f30bcd79368954fddfdd2e8ad31)).
- Store networking tools now include curl 8.24.0, OpenSSL 3.5.10, `dig` from BIND 9.20.32, `valkey-cli` 9.2.2, and `tshark` and `dumpcap` from Wireshark 5.0.1 ([e91292f](https://github.com/buglloc/axe/commit/e91292fa0674ac9002702f83cbd8bd9f11eeffca), [85c18e9](https://github.com/buglloc/axe/commit/85c18e9b46ac02f615bd471bd725388719a317b7), [934e292](https://github.com/buglloc/axe/commit/934e292ac8eefec164e3e54207e081e0625936cd), [2e27fe9](https://github.com/buglloc/axe/commit/2e27fe902d1c648becb1203cde7c11f4be3dc375)).
- Store updates for text and data processing include SQLite 3.55.0, `yq` 4.55.1 and `ast-grep` 0.51.4 ([e9b7d2f](https://github.com/buglloc/axe/commit/e9b7d2f8423ebbefeb0337e3d60547b8db65e5fc), [5f3a9ff](https://github.com/buglloc/axe/commit/5f3a9ffa052bc543dd40bdbfa1844b53c18cf29f), [ff8d094](https://github.com/buglloc/axe/commit/ff8d0943f731d9b55ba2af0f9b4bda30bb7a259c)).
- Store editors and terminal tools now include Vim 9.2.1536, Ox 0.8.0, tmux 3.8a and `fzf` 0.76.0 ([e3ce9cf](https://github.com/buglloc/axe/commit/e3ce9cfe70d01aaf2beffdfb3dd3bce75370e4a9), [cb6b490](https://github.com/buglloc/axe/commit/cb6b4908d148ed994636a3882d826dbf452f2864), [c1b7c2d](https://github.com/buglloc/axe/commit/c1b7c2d47e1c76383ee1ee17bb820f291f4405bb), [ee6e42b](https://github.com/buglloc/axe/commit/ee6e42bc867acb2d8da599a3d95ce0c7d2b5b07b)).
- Store file management tools now include Rat Commander 1.10.2, `broot` 1.63.0 and `rclone` 1.76.1 ([7d950e3](https://github.com/buglloc/axe/commit/7d950e30872a624d2bb826ac3df84bf1af478162), [8f9435d](https://github.com/buglloc/axe/commit/8f9435d646a26bfa92b1b69e9ddf02824c542438), [7e7737e](https://github.com/buglloc/axe/commit/7e7737ebde67b9eeca57a958ba0fa17800838739)).

### Fixes

- `sed` reuses the last regular expression in execution order. An empty pattern with no previous expression now produces a script error with exit status 2 ([a48eadc](https://github.com/buglloc/axe/commit/a48eadc6fa117a02b746678c1f38192700e0515b)).
- `sed` handles raw byte escapes in regular expression alternatives and backreferences without matching individual bytes inside valid UTF-8 characters ([163a3f7](https://github.com/buglloc/axe/commit/163a3f787c7e30019910b44899bf2708f188cd56)).
- `axe-store` retries transient failures when starting S3 multipart uploads, including HTTP 503 responses and disconnects while reading the upload ID. HTTP 403 still stops the upload immediately ([bdca583](https://github.com/buglloc/axe/commit/bdca58356fd5ab1231e32a0e548f0a181810769e)).

## [v0.23.0](https://github.com/buglloc/axe/releases/tag/v0.23.0) — 2026-12-12

### Highlights

- Background jobs, pipelines and coprocesses now report real Unix PIDs. Asynchronous shell commands preserve shell variables, functions, file descriptor mappings and `$$` ([0070797](https://github.com/buglloc/axe/commit/007079717db506c891b6667c0a0780171abac8ee)).
- The shell now supports `wait -n` to wait for the next eligible job, `wait -p` to record which job finished, and `disown` and `disown -h` to control how jobs are handled at logout ([f19a4ca](https://github.com/buglloc/axe/commit/f19a4ca6e96620357c9fecc7d0e25092d198aadb), [b79ca88](https://github.com/buglloc/axe/commit/b79ca885679096cc464c0e7940339729b8556d54)).
- AXE Store now offers Rat Commander and `rcedit` on Linux amd64 and arm64. Rat Commander keeps command history in memory unless you enable `persist_command_history` ([e8a298d](https://github.com/buglloc/axe/commit/e8a298d8f583e07086bee6bada52113a49de0836)).
- Static Linux builds now read native login records for `who`, `users` and `last` on x86-64 and AArch64 ([c65f0a4](https://github.com/buglloc/axe/commit/c65f0a43c33219cc4c23cfb6f2c0c7a2775bd9d7)).

### Changes

- `w` can group processes by terminal even without `utmp` records and report container uptime based on PID 1. It checks real and effective UIDs when selecting foreground jobs unless you pass `-u` ([aebe1ed](https://github.com/buglloc/axe/commit/aebe1ed73dc52da62b843406aa068dda885294e5)).
- `jq` supports `@tsv` for flat arrays of JSON scalars, with field escaping and explicit errors for nested arrays and objects ([fb6768f](https://github.com/buglloc/axe/commit/fb6768f6a4bc7ee47b8411e88b972a7736d13dbc)).
- `lsof -d` selects file descriptors and works with `-a` to combine descriptor, PID and path filters ([b7f3f28](https://github.com/buglloc/axe/commit/b7f3f28ded829c0e63db615b93196d710ecc051b)).
- `pidwait -F -` reads the first pidfile line from standard input and checks the redirected descriptor when a lock is required ([f2adf4c](https://github.com/buglloc/axe/commit/f2adf4c79531270a1651c0998b86870f83f1e489)).
- `top` honors display width in batch and interactive modes without splitting grapheme clusters. `more` accepts legacy numeric page sizes ([260ff57](https://github.com/buglloc/axe/commit/260ff571da98d67c4b540ffa719b5acf7598a3a7), [260ff57](https://github.com/buglloc/axe/commit/260ff571da98d67c4b540ffa719b5acf7598a3a7)).
- Scripts can record and replay history entries without a history file. When writing history to disk, the shell applies its umask to new files and preserves existing file permissions ([bc08d61](https://github.com/buglloc/axe/commit/bc08d6171882dec8f72b9f8793127fe299bf5a5a), [ea74607](https://github.com/buglloc/axe/commit/ea74607b35afd5cf9de717e43832b78c73c4b3a8)).
- `find` compares file timestamps at nanosecond precision and reads the requested reference timestamp for `-newerXY` ([11f84f1](https://github.com/buglloc/axe/commit/11f84f144a693962258b910bbee9bb1cf0e90f45)).
- `tree` honors terminal color settings for filenames and symbolic links, with file type indicators outside color escape sequences ([6a9de55](https://github.com/buglloc/axe/commit/6a9de55d26292e4ad4c7e412b23109123b89a159)).

### Fixes

- The shell keeps terminal control with the foreground job and preserves background pipeline exit statuses across `bg`, `fg` and `disown` ([73e1400](https://github.com/buglloc/axe/commit/73e14009a3dbadbec58dc1d51a104de7db5adf70), [b79ca88](https://github.com/buglloc/axe/commit/b79ca885679096cc464c0e7940339729b8556d54)).
- `read` no longer consumes input unexpectedly during readiness checks or zero-length reads. The shell also handles escapes and `IFS` splitting more consistently ([dce8fe5](https://github.com/buglloc/axe/commit/dce8fe5b5c041700eb5c9a2cb1ea51bbc94dd5ee)).
- `cd` honors `CDPATH`, explicit `-L` and `-P` options, and readonly `PWD` and `OLDPWD` variables. A failed `popd` leaves the directory stack intact ([7365af5](https://github.com/buglloc/axe/commit/7365af5b67eb29a6c5753aedbcec7d8790f9c685)).
- `grep` stops at the requested match limit without waiting for the input pipe to close ([15155e4](https://github.com/buglloc/axe/commit/15155e4fe3fa24d2ff50493ccb811d773c709a66)).
- `sed` processes mixed `-e` and `-f` arguments in command-line order, emits replacement text once per `c` range and handles bracket expressions more accurately ([952fd9f](https://github.com/buglloc/axe/commit/952fd9fa12aed7cc969328989f938fed281b2f58), [7b5fe7f](https://github.com/buglloc/axe/commit/7b5fe7f9e52ae2ad49fa6dd5869ccfea43a8f88e)).
- `hexdump -s` works on pipes and other non-seekable inputs, including when combined with `-n` ([e305782](https://github.com/buglloc/axe/commit/e3057822d5b67b0306fa62ccd96d960634ad9ba4)).
- `last` pairs login and logout records before filtering and checks for stale sessions before reporting a user as still logged in ([6f6e8a9](https://github.com/buglloc/axe/commit/6f6e8a929702800127dcb6fbdf8b0520a0eec8c1)).
- `dmesg` applies strict time bounds, respects explicit UTC offsets and preserves time deltas across filtered records ([dc94981](https://github.com/buglloc/axe/commit/dc949819601f85281ee8c728a40f144b0b70bc73)).
- `fuser` writes PIDs to standard output and file labels to standard error. `lsblk` accepts combined short options and attached values ([3076dba](https://github.com/buglloc/axe/commit/3076dba24932c4c9ee92c4533956d869dd8b2519)).
- `tar` writes portable permission bits and trailing slashes on directory names. `xz` honors compression preset `-0` ([10c998b](https://github.com/buglloc/axe/commit/10c998bd6310a24d37894e6c5124f796e9f7b74b), [8abee59](https://github.com/buglloc/axe/commit/8abee59275dc7ad64b70707b292da802956e62dd)).
- `sshd` finishes forwarding buffered tunnel data after an SSH channel closes, with a timeout if the local consumer stops reading ([4f47044](https://github.com/buglloc/axe/commit/4f470444662571a63f7f054cf2a705f34f920746)).
- SFTP rejects file opens before touching the file when no handles are available ([31897a8](https://github.com/buglloc/axe/commit/31897a85502e04b852c78fe072793dbbfc882179)).

## [v0.22.0](https://github.com/buglloc/axe/releases/tag/v0.22.0) — 2026-12-08

### Highlights

- The web tools catalog now shows AXE Store package versions from the same release tag as the command list. Bundled commands do not get version labels. ([51b9755](https://github.com/buglloc/axe/commit/51b97557e5d1ea10d6dc3c5720bf77785964e696))
- AXE Store ships Wireshark CLI 5.0.0 (`tshark` and `dumpcap`). This version drops support for direct `TCP@` capture input. ([186fbaa](https://github.com/buglloc/axe/commit/186fbaa4aae45e4994a72905b19274bc3642786c))

### Changes

- The bundled `sshd` uses russh 0.66.1 and retains receive backpressure and its existing set of cipher and key algorithms. ([ec73bff](https://github.com/buglloc/axe/commit/ec73bff29a3ff1237ce41f8018f265a6d01616fe))
- AXE Store updates `age` to 1.4.0 and documents a compatibility requirement for hardware plugins. ([96ee058](https://github.com/buglloc/axe/commit/96ee05889d9f0140ebdabd152303fae429275b0b))
- File and text tools: broot 1.62.0, fd 10.5.2, fzf 0.75.0, ripgrep 16.0.0, ast-grep 0.51.3, Difftastic 0.72.0, and Superfile 1.6.1. ([8bf9200](https://github.com/buglloc/axe/commit/8bf9200221e2f5f0b5b3053242cfe4d42ea1fd5b), [12fa922](https://github.com/buglloc/axe/commit/12fa9225dc08eaab3f1dd3cb59a6243b983b2a43), [36670da](https://github.com/buglloc/axe/commit/36670da7430d6697d2a499f9c50f6696ed1aeccc), [5c91bc3](https://github.com/buglloc/axe/commit/5c91bc3b7b6a6c7b4ab00a75f7a479c6141557c5), [298fc61](https://github.com/buglloc/axe/commit/298fc6117d895f363df05e9bc6fda1962ac59bce), [d9170ea](https://github.com/buglloc/axe/commit/d9170ea8e2ace04c028482b144767f857cfd1984), [1e2c07b](https://github.com/buglloc/axe/commit/1e2c07b147b123cb098eac5b1eb083d81bc8ab07))
- Container and cloud tools: Bubblewrap 0.13.1, Podman remote 6.2.1, Layerx 1.6.4, kubectl 1.37.3, stern 1.35.0, and Yandex Cloud CLI 1.51.0. ([9383ab0](https://github.com/buglloc/axe/commit/9383ab0caa3755f8f3457cc3ef9430e7b8d1aaae), [94b0695](https://github.com/buglloc/axe/commit/94b06955d147ff4f90f24cef559c48d2c260ebe5), [b2f5076](https://github.com/buglloc/axe/commit/b2f5076755c3065a30809f6db43c0c41fc0519fb), [b7d4a45](https://github.com/buglloc/axe/commit/b7d4a45bf064244cec781605c3e424c0a4226683), [d416172](https://github.com/buglloc/axe/commit/d416172e9a295573d879ecdfb7b90069de8dfef2), [ea0304b](https://github.com/buglloc/axe/commit/ea0304bd0674794d9bf5d662bf694f4f5e4a1ad4))
- Network and security tools: HTTPX 1.13.1, Naabu 2.8.0, Katana 1.9.0, ZDNS 2.1.1, and bundled Nuclei templates 10.5.4. ([d3bfbb1](https://github.com/buglloc/axe/commit/d3bfbb16795537dd037b17c1e7608b11bca7171d), [197df41](https://github.com/buglloc/axe/commit/197df41334b9b5e8bb3a3908dffd3db9c8818494), [2c57319](https://github.com/buglloc/axe/commit/2c573197f2833b863ff9ee33f1045ef0c1902c9d), [7467339](https://github.com/buglloc/axe/commit/7467339ab764cf7422749f22f950ce890157b5b7), [e85cbfb](https://github.com/buglloc/axe/commit/e85cbfb38c31892049c35c4580580a6804b425b4))
- Other Store updates: Zellij 0.46.1, Gori 0.10.0, fio 3.43, and fsmon 0.5.7. ([1966e88](https://github.com/buglloc/axe/commit/1966e881ee8600cc564b731b178f05fee3fb421e), [5d35bb4](https://github.com/buglloc/axe/commit/5d35bb4c5e2b7d5c696202d9ed7a389e8ea9918f), [89d768a](https://github.com/buglloc/axe/commit/89d768a3fac4b22761d93dad48063c3c9b074a30), [ac5f128](https://github.com/buglloc/axe/commit/ac5f128fbda145c9f085ba2b1be64d7e4f8cd879))

### Fixes

- Updated rustls to 0.23.48 for TLS handshake validation fixes, curve25519-dalek to 5.1.0 for the AVX-512 arithmetic fix in RUSTSEC-2026-0620, and serde_json to 1.0.157 for RUSTSEC-2026-0649 and RUSTSEC-2026-0650. ([ee7c0d4](https://github.com/buglloc/axe/commit/ee7c0d445fc4433557d096f697706420e41095e3), [a9eda1b](https://github.com/buglloc/axe/commit/a9eda1b4410ece326eba48b062b9c16b790ac8a2), [a646532](https://github.com/buglloc/axe/commit/a646532d1c9dad53dd22dafc0b51114ac3e1d655))
- Helm 4.3.3 fixes OCI credential scoping and chart dependency verification. ([42f3933](https://github.com/buglloc/axe/commit/42f3933e2820195e054206fe7173caf7ada72dc2))
- Gitoxide 0.62.0 includes repository trust fixes and brings all three Store targets to the same version. ([981ad4f](https://github.com/buglloc/axe/commit/981ad4f8e7ab1a8d7ea714455a056836be7a10e6))
- restic 0.20.0 fixes restore handling for malformed trees, unresolved ownership names, and unreadable directories. ([9451566](https://github.com/buglloc/axe/commit/9451566499c41a2a70fe39508814dece257962b8))
- Vim 9.2.1491 includes the `tagsecure` fix for GHSA-j6wv-2276-36jq. ([6e17f0e](https://github.com/buglloc/axe/commit/6e17f0e276e9fe85ec5661b1d88e897c5d886914))
- Refreshed the Store Python archives to include OpenSSL 3.5.10 and updated Soup Sieve to 4.1.4 for CVE-2026-126190. ([bcd6bdf](https://github.com/buglloc/axe/commit/bcd6bdfc5b35655615e27a57eaaeb475bda286ab))

## [v0.21.0](https://github.com/buglloc/axe/releases/tag/v0.21.0) — 2026-12-03

### Highlights

- AXE Store adds OSV-Scanner 2.7.1 for scanning project dependencies and container images for known vulnerabilities. Dependency scans can run online or offline. ([4409501](https://github.com/buglloc/axe/commit/44095018441791b27109b1952a30a62134c1c834))

### Changes

- `gzip -l` streams compressed input from files and standard input instead of loading it all into memory. ([c1f4b28](https://github.com/buglloc/axe/commit/c1f4b2847135455a1e3c0c7684279c018f507b8a))
- Socket-only `lsof` queries skip probes for working directories, root directories, executables, and mapped files. ([1243006](https://github.com/buglloc/axe/commit/1243006bd93cf558ab02ac1673e8f3f87b27b189))

### Fixes

- On Linux, AXE can determine whether an executable’s mount is `noexec` without `/proc/self/mountinfo`. The check follows symlinks to the executable. ([26ff189](https://github.com/buglloc/axe/commit/26ff189d591953c631df9a130e39535ad9317e4c))
- `tar` detects compression even when the signature arrives across several short reads, such as on piped input. ([23876ad](https://github.com/buglloc/axe/commit/23876ad348c750d8351fe8a38dea8a35d979ee68))
- `vzik cgroup inspect` reads the current cgroup’s properties from its visible cgroup v2 mount, including delegated mounts outside `/sys/fs/cgroup`. ([57d0b36](https://github.com/buglloc/axe/commit/57d0b3617dd33b7bfe8db58027188b189dbd96dc))
- Vzik tracks internet sockets with inode zero by their local and remote endpoints, so one TCP `TIME_WAIT` socket can disappear without masking another. ([66aa08b](https://github.com/buglloc/axe/commit/66aa08b3b108d4f8d00ef76c9e79aca7c2be9b7e))
- Vzik monitoring ends when the last provider exits. If one provider fails while others are still active, monitoring continues. ([ef0cba4](https://github.com/buglloc/axe/commit/ef0cba4a4fe3ad48d26179f81c492b7ac38bc810))
- `fuser -I` matches files by both device and inode. Hard links still match, but files on different devices with the same inode number do not. ([0cdf32a](https://github.com/buglloc/axe/commit/0cdf32a12d366687251893bb6e554d2a2331a114))
- In compact output, `pstree` groups identical sibling subtrees even when they are not adjacent, and keeps branches separate when their visible thread names or counts differ. ([52af79a](https://github.com/buglloc/axe/commit/52af79a318c187b14c2731d1fe81dc8b2500dd37))

## [v0.20.0](https://github.com/buglloc/axe/releases/tag/v0.20.0) — 2026-11-28

### Highlights

- AXE now embeds Brush 0.5.0 and bundles coreutils 0.13.0. Updating Brush preserves AXE’s command dispatch, job control, and terminal integration. ([c49d229](https://github.com/buglloc/axe/commit/c49d229595d01e96ec0a8370416c495570bc737c), [9d87d0f](https://github.com/buglloc/axe/commit/9d87d0fdb85635c9d81072c0de1bd30996056f88))
- SSH uploads pause when the receiver falls behind instead of dropping channel data. SFTP drains pending requests after channel EOF and reports the result. ([aaf19a7](https://github.com/buglloc/axe/commit/aaf19a724b6484304232e5281d928bc8a577da5e), [bdfeaa6](https://github.com/buglloc/axe/commit/bdfeaa67fb55bdc00babc05eb86a6ea0f2125a13))
- AXE Store looks across cache roots for verified metadata, retaining newer fallback Index generations and checking other roots when a cached manifest is missing or corrupt. ([5f38059](https://github.com/buglloc/axe/commit/5f380592844645ed68ffc8144cd80d964794108f))

### Changes

- `strings` streams qualifying single-byte runs from standard input. `xz` seeks directly to stream metadata when listing seekable files and still supports listings from standard input. ([2a0271d](https://github.com/buglloc/axe/commit/2a0271d757823e050834da00f08f63a41be8afd7), [4978964](https://github.com/buglloc/axe/commit/4978964cc7822e8e66382c6dc7c6430528104ec7))
- AXE builds its command catalog only when requested and sorts names only when listing commands or installing the PATH bridge. Command resolution order is unchanged. ([4bce2f2](https://github.com/buglloc/axe/commit/4bce2f2c8ded2c53a3f91c331ab272e942bbd6f3))
- Updated Hickory DNS to 0.26.4, `url` to 2.5.9, and `zstd` to 0.14.5 with libzstd 1.6.0. ([bc8fbee](https://github.com/buglloc/axe/commit/bc8fbee4ce2fa369455a6150442073d7e07473a0), [201e936](https://github.com/buglloc/axe/commit/201e9367ee43d5a93bac109c39070d8697ac730c), [1027b2d](https://github.com/buglloc/axe/commit/1027b2d54d77785ba0f0bfd1119c789411f1c052))
- Store sync skips multipart uploads for objects it has already verified, checks multipart completion responses and manifest objects before committing the Index, and saves the exact Index bytes it committed. ([8cc75f0](https://github.com/buglloc/axe/commit/8cc75f0bd4a1f242afe2d4edde7d7a39107a2145), [7a42090](https://github.com/buglloc/axe/commit/7a42090221c2e2cb2afee305f114c123757792b3), [4a91f98](https://github.com/buglloc/axe/commit/4a91f98257e28331ce37c57fe47961123f28df69), [d35fa42](https://github.com/buglloc/axe/commit/d35fa4234961d17eaff72d3782cce884896aa6a1))

### Fixes

- Background jobs become waitable before potentially blocking setup and keep numeric PIDs when ordinary file redirects allow launch to finish. `wait` also tracks process substitutions created while preparing pipeline stages. ([872849b](https://github.com/buglloc/axe/commit/872849b1ec3423fc3642b1a6362db33979103959), [fa0182c](https://github.com/buglloc/axe/commit/fa0182c5754fce1653620deba82c4ca89e75374d), [57bdd31](https://github.com/buglloc/axe/commit/57bdd31fccbd2b00763b4680798a31882691d0b1))
- Here-documents and here-strings no longer stall when their contents exceed pipe capacity. `read` and `mapfile` wait for nonblocking input while preserving partial UTF-8 and any read deadline. ([3f23226](https://github.com/buglloc/axe/commit/3f232262283ca6d512a3d8cb32cc23bc95c7a755), [a8558f2](https://github.com/buglloc/axe/commit/a8558f277d94b6cd84961315505b92b091617c23), [97bdede](https://github.com/buglloc/axe/commit/97bdede792b0142943f22dc6e5f2a7f63f87035d))
- Shell command lookup respects one-shot `PATH` assignments and resolves relative `PATH` entries against the shell’s working directory. Descriptor moves such as `n>&m-` close the source descriptor without clobbering persistent descriptors during process substitution. ([947c87a](https://github.com/buglloc/axe/commit/947c87a3ea9d1271ea4ab094161cf6fb51dbe77e), [323e48e](https://github.com/buglloc/axe/commit/323e48e2e8eeb69b26815fe96aa08c26c416445a))
- Subshells apply their own file-creation masks and resource limits to native children. A successful `exec` in a subshell ends that subshell with the replacement command’s exit status. ([665d2c1](https://github.com/buglloc/axe/commit/665d2c102680ccd393f408b506ea12aec2e70ce2))
- SSH forwarding preserves the registered reverse TCP address on the wire and concrete listen addresses for relay targets. The relay retries transient TCP accept failures without disconnecting existing tunnels. ([47eed1e](https://github.com/buglloc/axe/commit/47eed1e5ab12693f6fa21a1913be3fdfdb8aba69), [d4848d6](https://github.com/buglloc/axe/commit/d4848d6d49cc038fbdcd02ff1c6bb66cafd4ff2c), [f6d591c](https://github.com/buglloc/axe/commit/f6d591c9aa1923b663f74766fbaab4565c06ce5f))
- Store Index refreshes report failures even when a verified fallback is available. A transient retry no longer hides an invalid Index response; a verified replacement clears the error. Cached Index bytes and HTTP validators are updated together. ([d33f4b6](https://github.com/buglloc/axe/commit/d33f4b659f4844cc66e96dffa3f43eacb0e8689f), [d73fcf5](https://github.com/buglloc/axe/commit/d73fcf504e3ae8e1b213eee763054ecc46194edf), [19a70ab](https://github.com/buglloc/axe/commit/19a70ab660494caada3b3e141b72bab2e6a123ad))
- Store downloads can retry at another destination after a local write failure without triggering network backoff. The Store’s `xh` package initializes its TLS provider before making HTTPS requests. ([f3c4d5c](https://github.com/buglloc/axe/commit/f3c4d5c7cb59c79df8da90fca4a61ad7e1ee76f4), [69669f2](https://github.com/buglloc/axe/commit/69669f26053923dbc666f0a73f314e17e415d1f7))
- `tar` skips the output archive and its hard links when walking the input tree. It checks compressed streams through EOF, rejecting missing or invalid trailers without discarding completed listings or extracted data. ([8e625a7](https://github.com/buglloc/axe/commit/8e625a79e749dbfc4bd5ac8e54a2f715e7898749), [b1e0288](https://github.com/buglloc/axe/commit/b1e0288db359e742e488710261b3d3675a15b9f3))
- `tar` restores signed PAX modification times at nanosecond precision for files, symlinks, and directories unless `-m` is set. It range-checks the seconds field before passing it to `utimensat`. ([a62b017](https://github.com/buglloc/axe/commit/a62b017958b96e64898cb4ee3ee503fd0a2c2bec), [f89a07e](https://github.com/buglloc/axe/commit/f89a07ed27fedfe3af335c0f614af273588d1a92))
- Recursive compression commands report path errors without skipping the remaining work. `lsof` reports failed operands without suppressing matches and preserves raw bytes in file and directory selectors. ([ab60d5f](https://github.com/buglloc/axe/commit/ab60d5f9ac84d9e4df09af58dd577425ceaec365), [1791193](https://github.com/buglloc/axe/commit/1791193349400bb65fb393354e35afae916b97cf), [719267c](https://github.com/buglloc/axe/commit/719267cb3df8eb1097a6098ad465c344bcd3b096))
- `env` distinguishes empty signal-option values from omitted ones, leaves child arguments alone, and applies quoting to NUL-delimited output. The `[` applet parses its operands once regardless of how AXE invokes it. ([3db5478](https://github.com/buglloc/axe/commit/3db54781b8fe5017f7b886c822907094a36eb21e), [a7c6d22](https://github.com/buglloc/axe/commit/a7c6d225614157ca1e0b0e28a6917a07e71abe9d), [43ec8b9](https://github.com/buglloc/axe/commit/43ec8b9259c64926384e72b235bfb11f09450d89))
- Vzik preserves empty process arguments and raw Unix socket names, distinguishes bound sockets from listeners, and reports when a network table hits its byte limit. ([51aa089](https://github.com/buglloc/axe/commit/51aa0893f69113bb045dd1edfb39709e11d02ccc), [b28317a](https://github.com/buglloc/axe/commit/b28317a16aafb0aa64c9eabd12de4edfebbf4c86), [0e02ad0](https://github.com/buglloc/axe/commit/0e02ad0def79d50f8a4333bfd4fd8e359b879889), [8fe0b7a](https://github.com/buglloc/axe/commit/8fe0b7adde425449d12282f2eeec8c2a4c2d1764))
- Vzik seals capture streams even when diagnostics exhaust the acquisition budget. Capture summaries report the resolved artifact paths, and a stdout failure leaves sealed artifacts intact. ([30d3fd4](https://github.com/buglloc/axe/commit/30d3fd4f67cfe72b96887e988ab2cc531358053a), [b2ba142](https://github.com/buglloc/axe/commit/b2ba142c534dacc6ba51b9d0993f8ea60a7f2700), [1da82c1](https://github.com/buglloc/axe/commit/1da82c15da5d00fb9f137dc991acc2f3f920d7f4))

## [v0.19.0](https://github.com/buglloc/axe/releases/tag/v0.19.0) — 2026-11-19

### Highlights

- If you build AXE with a custom edition, move `edition.json` to `config/edition.json` under `AXE_EDITION_ROOT`; the build no longer reads the manifest from the edition root itself ([ddf4878](https://github.com/buglloc/axe/commit/ddf48783eb4b9f8ee213bf52a5ba1bd56d426d5a)).

### Changes

- Simplified the guides without changing command examples, option behavior, or operational safeguards ([e5b4cd4](https://github.com/buglloc/axe/commit/e5b4cd47448f37b8c2c6dbd6bb80abc7b437c4e8)).

### Fixes

- On Linux, AXE Store checks cache paths for `noexec` without scanning the mount table and discovers fallback cache roots only when needed. It still prefers executable cache roots and retains the sealed `memfd` fallback ([af91eb5](https://github.com/buglloc/axe/commit/af91eb5d8088f4b88d3e26176998864647541e34)).

## [v0.18.2](https://github.com/buglloc/axe/releases/tag/v0.18.2) — 2026-11-15

### Changes

- Reworked the runtime survivability, Vzik, and SSH/relay guides around user-visible behavior; moved Vzik protocol and monitor schema details to skill references ([82e1c09](https://github.com/buglloc/axe/commit/82e1c0937b177bb21a03881528aba0288444e427)).

### Fixes

- Fixed Darwin builds missing the bundled `hexdump` command and its `hd` alias for canonical hex/ASCII output ([a29448d](https://github.com/buglloc/axe/commit/a29448dc323dafcdd4192518498d794a58377e45)).

## [v0.18.1](https://github.com/buglloc/axe/releases/tag/v0.18.1) — 2026-11-15

### Changes

- Vendored `uucore` uptime code now represents boot timestamps as `i64` Unix seconds on all platforms, replacing deprecated `time_t` usage ([655b812](https://github.com/buglloc/axe/commit/655b812d3a0298d2cfab710ea539212a3998d587)).

## [v0.18.0](https://github.com/buglloc/axe/releases/tag/v0.18.0) — 2026-11-15

### Highlights

- `jq` now supports incremental `--stream` and `--stream-errors` input, including sequence recovery and unbuffered output ([7c0a55e](https://github.com/buglloc/axe/commit/7c0a55eca1ea723f6f8dfb8a346d9245719f2c2a)).
- `zstd -l` / `--list` reports frame structure, sizes, ratios and checksum presence without decompression or whole-file reads. Listing checks structure, not payload integrity ([dca045f](https://github.com/buglloc/axe/commit/dca045f14a01ce1ffcdcb07375628adfa63029ba)), ([0c36c7a](https://github.com/buglloc/axe/commit/0c36c7ad47a5f3b297be48c5b89944f8e31aff87)).
- `tar` creates genuine USTAR and POSIX/PAX archives alongside the default GNU format. PAX handles extended paths, link targets and overflowing metadata; USTAR rejects values it cannot represent ([bca0d5e](https://github.com/buglloc/axe/commit/bca0d5e40455c3a3ddc918d579fac15e6e65c124)).

### Changes

- Updated Brush to `6a688f19` and migrated shell and builtin argument parsing to `winnow-args` ([437b922](https://github.com/buglloc/axe/commit/437b92270b99777a992ce24e648a9e2f1b38abb9)).
- Updated findutils to 0.11.0 and refreshed procps and util-linux providers. `pidof` now accepts `%PPID` ([3d68b91](https://github.com/buglloc/axe/commit/3d68b91a33e615a87dcb02bdd0de1656e46e5d91)).
- Updated runtime, SSH/SFTP, QUIC, HTTP, cryptography, compression and host-query dependencies while preserving certificate-only SSH authentication ([49140de](https://github.com/buglloc/axe/commit/49140dea536020a6676c768a67a6c1fa7fdbf6f6)).
- Updated Store networking tools: curl 8.23.0, OpenSSH clients 10.6p2, Nmap and Ncat 7.993, and naabu 2.7.0 ([02167ce](https://github.com/buglloc/axe/commit/02167ceeac96ce63d1980efa2236d8402ebb0a9b)), ([58ccb50](https://github.com/buglloc/axe/commit/58ccb5025ce131594908af131c4c158c6d35bc87)), ([04052be](https://github.com/buglloc/axe/commit/04052bebc51030903190b1a54dd086a6a1924f50)), ([2ec635d](https://github.com/buglloc/axe/commit/2ec635d9c85fdd5b07f9ae4b880b4b7871ca6160)).
- Updated Store security tools: Betterleaks 1.10.1, including its Brotli security fix; YARA and yarac 4.6.0; and bundled Nuclei templates 10.5.2. The Nuclei engine remains at 3.11.1 ([2356642](https://github.com/buglloc/axe/commit/2356642d9db7f16414097fdbf58c6e5c77dc39a3)), ([9744db9](https://github.com/buglloc/axe/commit/9744db934ebd9fe640444cd73a584eb0c6f70c2f)), ([71fe16f](https://github.com/buglloc/axe/commit/71fe16ffe6becd3935889ea16b52be7793ecd2a5)).
- Updated Store transfer and service tools: rsync 3.5.2, rclone 1.76.0, Caddy 2.11.9, and Podman remote 6.2.0 ([2da5cef](https://github.com/buglloc/axe/commit/2da5cef4afff5f230bd17343c2560e66512ba6ac)), ([39f31b3](https://github.com/buglloc/axe/commit/39f31b37cb3607681ed693ea061f89c3998c9326)), ([4aa1c9b](https://github.com/buglloc/axe/commit/4aa1c9bf0c7b31ef03f7d2cc88321c4cf2afa5cc)), ([29b939c](https://github.com/buglloc/axe/commit/29b939cb9fa794be6932c51f48380611199bc82e)).
- Updated Store packages 7-Zip to 26.06, yq to 4.54.3, and Vim to 9.2.1351, including Vim runtime security fixes ([545f7ce](https://github.com/buglloc/axe/commit/545f7ce404c5fd4ee9c6531ec722796b4895d9e7)), ([4fe925f](https://github.com/buglloc/axe/commit/4fe925ff73651f30cd25fdf97f5784137c5379e3)), ([a50d7ac](https://github.com/buglloc/axe/commit/a50d7ac60dbd721b82cc7beff77bdbfa23bd5a7e)).

### Fixes

- `tail` preserves descriptor-follow behavior across aliases, supports regular-file stdin, and reconciles name-follow targets across symlink rotation and bind mounts ([7ad17e1](https://github.com/buglloc/axe/commit/7ad17e14302e9a515371cd6982e4917ca36713d5)).
- `sshd` defaults sessions to `LANG=C.UTF-8` only when `LC_ALL`, `LC_CTYPE` and `LANG` are all empty or absent, preserving explicit locale settings ([4d44fe0](https://github.com/buglloc/axe/commit/4d44fe0684e0eb7f5399bbbdc28bf970276981c6)).
- `diff` and `sdiff` compare case using the active locale and support GNU BRE backreferences in ignore patterns. `sdiff -s` suppresses ignored one-sided edits, and differing binary files return status 1 rather than an error status ([9f76b19](https://github.com/buglloc/axe/commit/9f76b1912ba5393c0bdb450032e08b45a188ad08)), ([d03053f](https://github.com/buglloc/axe/commit/d03053f55111700a789216bfe619bdafd16ed9a1)), ([7cc3de0](https://github.com/buglloc/axe/commit/7cc3de0ce5db750c8a95e35910cce832c7318f48)), ([0f30b00](https://github.com/buglloc/axe/commit/0f30b008cd0e8810867f0791e907d2aa5b41c842)).
- `grep` honors C-locale byte semantics and NUL record boundaries in binary mode. UTF-8 matching preserves context around invalid bytes and can print valid `-o` matches beside them ([2cdafe4](https://github.com/buglloc/axe/commit/2cdafe4381549d6ffc0384172b5c1d223a2e3d00)), ([3bfc195](https://github.com/buglloc/axe/commit/3bfc1950a9dc8f96becc55bcbb12d448979a103d)), ([2a514b0](https://github.com/buglloc/axe/commit/2a514b0516151f713fe3dcfab4fa45040857e8f8)), ([f50b6ca](https://github.com/buglloc/axe/commit/f50b6caf00ea5fd50f92a8d6e4ef2e3627d65d29)).
- `awk` exposes exact consumed record separators through `RT`, binds exponentiation above unary signs, and accepts signed `inf` and `nan` in AXE’s `strtonum` builtin ([14f53be](https://github.com/buglloc/axe/commit/14f53beca9fed5d569a1a83b9d700a38b1865928)), ([86b71d2](https://github.com/buglloc/axe/commit/86b71d2a15a159b3ae76a0ee1d5c67e0a0758582)), ([28403c6](https://github.com/buglloc/axe/commit/28403c6ca7cea3f2860bbaec91dde2ff0afaf6f5)).
- `jq` accepts `[:]`, returns null when slicing null, and rounds integer arithmetic operands through doubles without changing untouched literals or integral indices ([119cf24](https://github.com/buglloc/axe/commit/119cf245997e2caba5276dcada4db40a376c4b1a)), ([7fb991e](https://github.com/buglloc/axe/commit/7fb991edb83d76ae6cc97812e69635b1e063fa92)), ([3afd52c](https://github.com/buglloc/axe/commit/3afd52ca7d4bdfcc36252d1dff5d590702b5cc84)).
- `jq` uses jq’s regex `m` flag semantics, retains global empty matches, and discards potentially truncated numeric records in JSON sequences ([22e7d2d](https://github.com/buglloc/axe/commit/22e7d2d4500fe8c4c19615920b815c88bf7041c6)), ([7e2e70f](https://github.com/buglloc/axe/commit/7e2e70f1d5de5245eba599d4880b61d8c42ac1bb)), ([ebb087c](https://github.com/buglloc/axe/commit/ebb087c8406c61183daa0e80249368521f24f490)).
- `cp -H` recursively follows command-line directory symlinks. Backups preserve destination inode topology, and recursive directory permission restoration respects the umask ([8965397](https://github.com/buglloc/axe/commit/8965397726db2222b26de995c081a1ccbed176f5)), ([9b640da](https://github.com/buglloc/axe/commit/9b640dae52b50387a466cb0b532ff75005c1e226)), ([1c9e5fb](https://github.com/buglloc/axe/commit/1c9e5fbb3df50d9b4cd5f6e8d7561ac7f4aaae59)).
- `mv` honors no-clobber and backup options for dangling or cyclic destination symlinks, and treats same-inode destinations as successful no-ops under `-n` ([5dfc8b4](https://github.com/buglloc/axe/commit/5dfc8b446fe6d79c63d2849c42cd5735f082d48f)), ([082dbcb](https://github.com/buglloc/axe/commit/082dbcb7e2da8025999a1eb5724cf304e9bb1698)).
- `install` checks entry identity before mutation, distinguishes hardlinks from source path aliases, backs up unresolved destination symlinks, and rejects repeated writes to freshly installed destinations within one invocation ([1a5e27e](https://github.com/buglloc/axe/commit/1a5e27e894ac0240d1abd78cc81e2d8efaca7a67)), ([5600bbc](https://github.com/buglloc/axe/commit/5600bbc911b3ce90c05665c2b13e52ff1f3a052a)), ([8bf524c](https://github.com/buglloc/axe/commit/8bf524c30c8db2da42e647c6556cc70e4e63e852)), ([d63abab](https://github.com/buglloc/axe/commit/d63abab718664eb83263a6600d0613546003fa2b)).
- `rm` follows GNU traversal behavior for explicitly slash-terminated directory symlink operands while leaving descendant symlinks unfollowed and preserving root checks ([6b35710](https://github.com/buglloc/axe/commit/6b35710dfc06167d37b2e9c00b35cee55dd2b12b)).
- `wc` counts characters according to the input locale and applies GNU word-separator rules, including the `POSIXLY_CORRECT` distinction for GNU extensions ([80aac18](https://github.com/buglloc/axe/commit/80aac1872e6aedaeb6f210ac6a10e40a6894c10d)), ([6432f82](https://github.com/buglloc/axe/commit/6432f82eda767b902c04a1ebf982ac3751fb9351)).
- `expand` uses locale-appropriate display columns, accepts extended tab-stop intervals, and retains logical line state across input boundaries. Both `expand` and `unexpand` preserve explicit stdin operands ([af15953](https://github.com/buglloc/axe/commit/af1595394a7304857d592092fa1e980cc05b106d)), ([eab44fe](https://github.com/buglloc/axe/commit/eab44fe7787530031b205762b829496f707cd008)), ([9a86d6f](https://github.com/buglloc/axe/commit/9a86d6fb303420d65cb5163215bbf0c24bf2092e)), ([b33b2ce](https://github.com/buglloc/axe/commit/b33b2cef14c8ec61a586e473d6ee742b21a98580)).
- `printf` encodes Unicode escapes in the active locale and reports malformed escape errors while preserving completed `%b` output. Malformed `echo` escapes remain literal bytes ([7c6c1ee](https://github.com/buglloc/axe/commit/7c6c1ee2c7995c89267e18ce06c76f07dcba6586)), ([432856d](https://github.com/buglloc/axe/commit/432856d5aafbdb97b537135d3b0a3f09aca70057)), ([4476297](https://github.com/buglloc/axe/commit/44762975cfc1e3394d20d0c62fdcbb963ac28245)).
- `xargs` executes completed fields before reporting a later quote error. In quoted input, it warns once about NUL bytes and passes each field’s prefix; `-0` retains separate NUL-delimited arguments ([85ef4af](https://github.com/buglloc/axe/commit/85ef4af6658990421fab8fb8e34a69cb4cd32364)), ([0d1d320](https://github.com/buglloc/axe/commit/0d1d32075bf3113e515bd226b5bd283d25c2fe44)).
- `comm` releases the stdin lock between records, allowing repeated stdin operands, and performs default order checks as the merge advances ([0938242](https://github.com/buglloc/axe/commit/09382427e6c2a4a1dae5129124e1d55819eaefc7)), ([6aabc1d](https://github.com/buglloc/axe/commit/6aabc1d013142538cf178955c15d34246153b253)).
- Base decoders reject carriage returns unless garbage is ignored. Base32 distinguishes incomplete padded EOF tails from valid prefixes terminated by invalid bytes, and `basenc` accepts unpadded base64url tails ([885fb64](https://github.com/buglloc/axe/commit/885fb6430c6072ef10dbf0537b1298b64746c8c6)), ([8d91b88](https://github.com/buglloc/axe/commit/8d91b88334ec599535cca32d8e3c57fe8842389d)), ([39b1768](https://github.com/buglloc/axe/commit/39b1768b7827b41c510151e9bd85e67834fcbb5d)).
- `zstd` passes plaintext tails through in forced stdout mode while retaining errors for recognized corrupt frames. Incomplete XZ and Zstandard magic prefixes are treated as plaintext in that mode, and `zstd --list -- -` distinguishes a literal dash filename from stdin ([e018276](https://github.com/buglloc/axe/commit/e01827635ded1d3b891f0c991f45fa21c5e2022e)), ([bbff662](https://github.com/buglloc/axe/commit/bbff662839d57384eaf410b7a77bf7bf37639188)), ([b398a52](https://github.com/buglloc/axe/commit/b398a52efceb5045a9720fab91312ab42a03c32d)).
- `gzip` withholds listing rows for trailing-junk inputs and includes framing bytes when calculating concatenated-file listing ratios ([58ca796](https://github.com/buglloc/axe/commit/58ca796285101e50ed98714e904aa280d6c4a8e7)), ([d576497](https://github.com/buglloc/axe/commit/d5764979275cac4d426e726a994ee04cb7e7e671)).
- `timeout` delivers `SIGKILL` to the monitored process group. `pstree -a` omits the redundant executable argument, and `lsof` selects directory entries by inode rather than path prefix ([381b849](https://github.com/buglloc/axe/commit/381b849c3b3cbacf189227305d03bd7cc27aa842)), ([1c46cb2](https://github.com/buglloc/axe/commit/1c46cb2ee93250cb88044e90f7e8a88b068da922)), ([2e0ade9](https://github.com/buglloc/axe/commit/2e0ade90533b522ceaaf90bbc5a245a2c33ce05e)).

## [v0.17.0](https://github.com/buglloc/axe/releases/tag/v0.17.0) — 2026-11-15

### Highlights

- SSH sessions now support per-session agent forwarding. ([b646cb4](https://github.com/buglloc/axe/commit/b646cb4dc344e0862fe6f2d9a810ebac035ed6b1))
- SFTP adds OpenSSH extensions for atomic replacement rename, hard links, file synchronization, filesystem statistics, and transfer limits. ([b646cb4](https://github.com/buglloc/axe/commit/b646cb4dc344e0862fe6f2d9a810ebac035ed6b1))

### Changes

- `sshd --accept-env` controls accepted client environment variables with `*` and `?` patterns; the default is `LANG,LC_*`. Variables remain isolated between sessions, while session identity and Store policy remain server-controlled. ([b646cb4](https://github.com/buglloc/axe/commit/b646cb4dc344e0862fe6f2d9a810ebac035ed6b1))
- SSH PTYs apply requested terminal modes. SSH signals reach the session’s process group, signal termination is reported to clients, and session cleanup stops remaining processes in that group. ([b646cb4](https://github.com/buglloc/axe/commit/b646cb4dc344e0862fe6f2d9a810ebac035ed6b1))

### Fixes

- Relay registrations cap active tunnels at 128. Excess traffic waits for capacity instead of tearing down the registration, and disconnects close session-owned tunnels. ([016848c](https://github.com/buglloc/axe/commit/016848c78d666015e6392a1bff56c80f18a356f1))
- Relay registration deadlines now include port allocation. Short-lived registrations increase reconnect backoff instead of resetting it. ([016848c](https://github.com/buglloc/axe/commit/016848c78d666015e6392a1bff56c80f18a356f1))
- Darwin builds deduplicate framework linker arguments, preventing duplicate CoreFoundation library loads. ([bb48033](https://github.com/buglloc/axe/commit/bb480337c211c347abbfab8998ab5e7e5829e4c1))
- `printf` compiler probes run in Cargo’s output directory, preventing Darwin cross-build probes from leaving `a.o` in the vendored source tree. ([729a36b](https://github.com/buglloc/axe/commit/729a36bfdd5198405c61a33ac84e62c3aa28a8cb))

## [v0.16.2](https://github.com/buglloc/axe/releases/tag/v0.16.2) — 2026-11-10

### Highlights

- Interactive shell prompts now begin with a blank line, separating them from command output. ([8cfafee](https://github.com/buglloc/axe/commit/8cfafee858eb4d91906719a9fa114fb5be7e44ac))

### Changes

- Expanded and corrected the website’s Store patch descriptions, including first-start behavior, OpenSSH host-key defaults, and bundled CA roots. ([1400216](https://github.com/buglloc/axe/commit/1400216450adda7ec30b4344e1e6cd3aa3c752e0))
- Release-note generation now omits empty sections and uses a consistent commit-link format. ([ccaf614](https://github.com/buglloc/axe/commit/ccaf614585010d51d5eb6903e1518ce522df1ea4))

### Fixes

- Website navigation and failure-table labels remain visible on narrow screens. Download and bootstrap copy buttons now have descriptive screen-reader labels. ([1400216](https://github.com/buglloc/axe/commit/1400216450adda7ec30b4344e1e6cd3aa3c752e0))
- Corrected changelog commit links and removed generator residue and the stale Unreleased section. ([1400216](https://github.com/buglloc/axe/commit/1400216450adda7ec30b4344e1e6cd3aa3c752e0))

## [v0.16.1](https://github.com/buglloc/axe/releases/tag/v0.16.1) — 2026-11-08

### Changes

- The release workflow now commits and pushes generated release metadata automatically after publication and can resume an interrupted metadata push. ([bcf6f2d](https://github.com/buglloc/axe/commit/bcf6f2d6688bc9b5571c52da3ff91524ad9c20cd))

## [v0.16.0](https://github.com/buglloc/axe/releases/tag/v0.16.0) — 2026-11-08

### Highlights

- Added `ast-grep` 0.51.0 to the AXE Store for syntax-aware source-code search, linting, and rewriting on supported targets. ([5f2be1b](https://github.com/buglloc/axe/commit/5f2be1beac075e6f40ef60a9bca4ce2758088afc))

### Changes

- Improved `axe-relay` error messages with API endpoints, URLs, request context, and relay bind configuration details. ([38210e9](https://github.com/buglloc/axe/commit/38210e93ac668173e9093e7785f5b65bcf3df35d))

## [v0.15.1](https://github.com/buglloc/axe/releases/tag/v0.15.1) — 2026-11-07

### Changes

- `axe-relay` now accepts its API endpoint through `AXE_RELAY_API_URL`; without this variable, it continues to use `http://127.0.0.1:7000`. ([d389dd2](https://github.com/buglloc/axe/commit/d389dd277c0729a233e0d4e84c3e089ca6432b12))

## [v0.15.0](https://github.com/buglloc/axe/releases/tag/v0.15.0) — 2026-11-07

### Highlights

- Relay API endpoints now require a matching `Authorization: Bearer <token>` header; unauthorized requests return HTTP 401. ([266787c](https://github.com/buglloc/axe/commit/266787c4463abb0951ff908775943b6640cd4fc0))
- The relay dashboard now accepts a bearer token and uses it for API requests. ([266787c](https://github.com/buglloc/axe/commit/266787c4463abb0951ff908775943b6640cd4fc0))

### Changes

- The dashboard/API can bind beyond loopback, with bearer-token protection for API access. Relay API clients accept HTTP and HTTPS origins. ([266787c](https://github.com/buglloc/axe/commit/266787c4463abb0951ff908775943b6640cd4fc0))

## [v0.14.0](https://github.com/buglloc/axe/releases/tag/v0.14.0) — 2026-11-06

### Highlights

- Interactive AXE shells now use the `[axe] \u@\H:\w\n\$ ` prompt and start without user Bash or Brush startup files. ([e8ad3d0](https://github.com/buglloc/axe/commit/e8ad3d04f7ba2490c370f2562fb400a581b724ca))
- Added `gix` 0.59.0 to the AXE Store for `aarch64-darwin`, `aarch64-linux`, and `x86_64-linux`. ([d1ffedc](https://github.com/buglloc/axe/commit/d1ffedc899664f0d9440902f941ea3cda57948e6))

### Changes

- SSH-launched shell sessions no longer pass `--norc`; they continue to pass `--noprofile` and `--no-config`. ([e8ad3d0](https://github.com/buglloc/axe/commit/e8ad3d04f7ba2490c370f2562fb400a581b724ca))

## [v0.13.1](https://github.com/buglloc/axe/releases/tag/v0.13.1) — 2026-11-04

### Highlights

- Updated the AXE Store package set. The refreshed packages include `bpftool` 7.8.1, `dig` 9.20.30, `docker` 29.9.2, `gori` 0.9.1, `podman` 6.1.4, Python 3.14.10-web.1, `strace` 7.3, and `xh` 0.26.3. ([53476fc](https://github.com/buglloc/axe/commit/53476fc7ca72bb116f2a9f0520bcec50be5c9317))
- Improved `xh` portability by rewriting build-configuration paths and enabling its Rustls ring provider. ([53476fc](https://github.com/buglloc/axe/commit/53476fc7ca72bb116f2a9f0520bcec50be5c9317), [1fb23b5](https://github.com/buglloc/axe/commit/1fb23b540193c6a6ba567609e1a9a1e865cde3e9))

### Changes

- Refreshed Store bootstrap metadata for the updated package versions. ([53476fc](https://github.com/buglloc/axe/commit/53476fc7ca72bb116f2a9f0520bcec50be5c9317))
- Updated the `gori` package to Crystal 1.22.2 and refreshed its pinned Crystal shard dependencies. ([53476fc](https://github.com/buglloc/axe/commit/53476fc7ca72bb116f2a9f0520bcec50be5c9317))
- Updated the Caddy packaging patch to restore the local embedded-CA implementation and copy the bundled AXE CA bundle during configuration. ([53476fc](https://github.com/buglloc/axe/commit/53476fc7ca72bb116f2a9f0520bcec50be5c9317))

### Fixes

- Fixed the `xh` build. ([a359ea2](https://github.com/buglloc/axe/commit/a359ea2fa83d04a1233c0f9f92a87b7e81b20d33))
- Fixed portable `xh` binary paths. ([1fb23b5](https://github.com/buglloc/axe/commit/1fb23b540193c6a6ba567609e1a9a1e865cde3e9))

## [v0.13.0](https://github.com/buglloc/axe/releases/tag/v0.13.0) — 2026-11-01

### Highlights

- Vzik now uses protocol v5. Valid UTF-8 byte fields are emitted as JSON strings; invalid byte fields use `{display, base64}` so their original bytes remain available. Vzik JSON output includes `schema` and `schema_version`. ([7957f8f](https://github.com/buglloc/axe/commit/7957f8f618caefa46f1e4b89aeb85a2552e2e001))
- Added modular Vzik monitor commands for files, processes, and sockets. ([aa5e4c3](https://github.com/buglloc/axe/commit/aa5e4c33e5daf31013660a8bc0c683b275df111a))
- Added `tracee` to the AXE Store package set. ([cf4e8c0](https://github.com/buglloc/axe/commit/cf4e8c0b05256977a650713708a7bffd0ec75dd1))
- Moved `ip` from the bundled command set to the AXE Store. ([108b3d4](https://github.com/buglloc/axe/commit/108b3d4e3cf5863a7bdab2c55589fb30c7df3918))

### Changes

- Vzik diagnostics no longer include the redundant `status` field. Source failure codes no longer use the `source_` prefix, and process-source availability uses the same codes. The collect profile is now named `baseline`. ([7957f8f](https://github.com/buglloc/axe/commit/7957f8f618caefa46f1e4b89aeb85a2552e2e001))
- Monitor records now include `seq` and use `provider` instead of `source`. `stream_start` records use `classes`; `completion` and `checkpoint_sequence` were removed. Each inotify setup gap is emitted once. ([7957f8f](https://github.com/buglloc/axe/commit/7957f8f618caefa46f1e4b89aeb85a2552e2e001))
- `axe doctor` now emits schema v5 for cgroup path encoding. ([7957f8f](https://github.com/buglloc/axe/commit/7957f8f618caefa46f1e4b89aeb85a2552e2e001))
- Native bootstrap loader bytes are embedded in `bootstrap.json`. ([d5aa376](https://github.com/buglloc/axe/commit/d5aa376b3dbcf244361928b5514d4fa4785152eb))
- Website bootstrap instructions now separate curl or wget commands, pasted scripts, and the Native ELF loader, and show command lengths. ([939937a](https://github.com/buglloc/axe/commit/939937ad977cd5ab3b16b60c989b993a46c0dbf1))
- The website now prioritizes x86_64 in its bootstrap presentation. ([bc41482](https://github.com/buglloc/axe/commit/bc41482e988a92f9c26cb8025ff8771478abd4d2))

### Fixes

- Corrected the README quick-start stable download command. ([6d1fa4c](https://github.com/buglloc/axe/commit/6d1fa4c79ec2637765ea0c2a0093ba14802a2178))
- Corrected the documented Native bootstrap ELF layout. ([660c607](https://github.com/buglloc/axe/commit/660c60772345dff8d93155f4cf4170b5a5fa5a84))

## [v0.12.0](https://github.com/buglloc/axe/releases/tag/v0.12.0) — 2026-10-29

### Highlights

- Added bootstrap loaders for hosts without AXE: universal Shell, Python, Node.js, and Perl scripts, plus freestanding Native ELF loaders for Linux x86_64 and aarch64. Each loader downloads and runs the corresponding static `axe` release. ([956b142](https://github.com/buglloc/axe/commit/956b142e1f9552e7a0209609b8ad8da349d78bb2))
- Bootstrap loaders connect to pinned Store addresses, prefer IPv6 without DNS, verify the expected payload size and digest, and do not execute a mismatching download. Scripts use SHA-256; Native ELF loaders use Ascon-Hash256. ([956b142](https://github.com/buglloc/axe/commit/956b142e1f9552e7a0209609b8ad8da349d78bb2))

### Changes

- Added release assets under immutable `releases/v<VERSION>/b/` keys with stable `b/` aliases: Shell, Python, Node.js, Perl, and per-target Native ELF loaders. ([956b142](https://github.com/buglloc/axe/commit/956b142e1f9552e7a0209609b8ad8da349d78bb2))
- Added configurable bootstrap `default_args` for invocations without arguments. ([956b142](https://github.com/buglloc/axe/commit/956b142e1f9552e7a0209609b8ad8da349d78bb2))
- Added bootstrap commands to the website, with target and runtime selection and displayed artifact sizes. ([956b142](https://github.com/buglloc/axe/commit/956b142e1f9552e7a0209609b8ad8da349d78bb2), [040b65a](https://github.com/buglloc/axe/commit/040b65a59d78206670bfd89a99cc5ca7523b1f52))
- The website command list moved to `/tools/`. It shows command aliases, links to each command, and keeps search and filters in the page URL. ([8a688c0](https://github.com/buglloc/axe/commit/8a688c03c03d11c00d7e3b2c30c0879e093bb553), [040b65a](https://github.com/buglloc/axe/commit/040b65a59d78206670bfd89a99cc5ca7523b1f52))
- The release publisher now verifies that the plain-HTTP Native payload endpoint serves the object directly without redirecting to HTTPS. ([956b142](https://github.com/buglloc/axe/commit/956b142e1f9552e7a0209609b8ad8da349d78bb2))
- Python cache directories are now ignored by version control. ([34bba4e](https://github.com/buglloc/axe/commit/34bba4e2e3d6e07c1e0afe2878d135689368202a))

### Fixes

- `axe NAME` now names the applet in diagnostics and `--version` output instead of `axe` or the full executable path. For example, `axe cat missing` reports `cat: missing: No such file or directory`, and `axe dmesg --version` prints `dmesg 0.0.1`. ([029cef6](https://github.com/buglloc/axe/commit/029cef60a2caf5a09e653b199842e32882ff3a93))

## [v0.11.0](https://github.com/buglloc/axe/releases/tag/v0.11.0) — 2026-10-28

### Highlights

- `lsof` now lists file-backed memory mappings once per device and inode, reports deleted mappings, preserves embedded whitespace in mapped paths, and supports selecting mapped files by device and inode. ([8a18722](https://github.com/buglloc/axe/commit/8a18722df48734cc5a15db64c91ef5c750b4e8a9))
- AXE Store adds the `fsmon` package. ([8846059](https://github.com/buglloc/axe/commit/8846059a374e1cf60decf2b009cc89630db837d7))
- Vzik expands process inspection and exposes socket-owner file descriptors. ([dbca256](https://github.com/buglloc/axe/commit/dbca25687315f7e53fb13bd0b1619a0dd9dea607), [143e024](https://github.com/buglloc/axe/commit/143e0243d09bea2a0e699aaeac6cdaabfa3c9f3f))

### Changes

- Linux process and mount introspection now shares byte-oriented parsing primitives through `vzik::procfs`. ([f3574d4](https://github.com/buglloc/axe/commit/f3574d4ec48f19ee5e16d4dc6b68489e6f8c6c29))
- `pstree`, `fuser`, `lslocks`, `lsblk`, and `lsof` use locale-independent escaping for process, thread, argument, and mount-point bytes. ([f3574d4](https://github.com/buglloc/axe/commit/f3574d4ec48f19ee5e16d4dc6b68489e6f8c6c29))
- `lsof -F` now prints the access field for every file set, including a space when no access mode is present. ([8a18722](https://github.com/buglloc/axe/commit/8a18722df48734cc5a15db64c91ef5c750b4e8a9))
- SSH session environment handling was normalized, and OpenSSH client defaults for AXE Store were patched. ([b117621](https://github.com/buglloc/axe/commit/b117621df60c5a5c6df5b0104f8341f480a4f098), [e590813](https://github.com/buglloc/axe/commit/e5908130027806f6f23089b30f173bcfec8c9e21))
- The OpenSSH client `LogLevel` override was removed. ([47f56cd](https://github.com/buglloc/axe/commit/47f56cde9446124472b3ca84970d0b3273905b43))
- The Store bootstrap index was refreshed. ([a3bc1b2](https://github.com/buglloc/axe/commit/a3bc1b2bd94ae7f99ab56731011750df7fc9f0c9))
- Valkey tests were disabled. ([c6b3954](https://github.com/buglloc/axe/commit/c6b39549a47871bcf6f26c8fca7c67f0c3f8968c))

### Fixes

- `pstree` no longer drops processes and their subtrees when process names are not UTF-8. `lsof` no longer reports UID 0 for such processes. ([f3574d4](https://github.com/buglloc/axe/commit/f3574d4ec48f19ee5e16d4dc6b68489e6f8c6c29))
- `fuser -m`, `lslocks`, and `lsblk` now match non-ASCII mount points using byte-oriented mountinfo parsing. ([f3574d4](https://github.com/buglloc/axe/commit/f3574d4ec48f19ee5e16d4dc6b68489e6f8c6c29))
- Executable memory mappings are skipped only when their device and inode identify the process executable. ([6daa8a6](https://github.com/buglloc/axe/commit/6daa8a6f4792316e8a7114b2ee973a4d0f7495ad))

## [v0.10.0](https://github.com/buglloc/axe/releases/tag/v0.10.0) — 2026-10-27

### Highlights

- Added five bundled Linux diagnostic applets: `namei`, `fuser`, `lslocks`, `pstree`, and `lsblk`. ([7549d69](https://github.com/buglloc/axe/commit/7549d6933f5bc56bc3ff1664b5c5bb0d2341e688))

### Changes

- Added `namei` support for resolving pathname components, displaying symbolic links, and reporting modes, owners, mount points, and resolution errors. ([7549d69](https://github.com/buglloc/axe/commit/7549d6933f5bc56bc3ff1664b5c5bb0d2341e688))
- Added `fuser` support for identifying processes using files, filesystems, and TCP or UDP sockets, with user, verbose, namespace, filtering, and signal options. ([7549d69](https://github.com/buglloc/axe/commit/7549d6933f5bc56bc3ff1664b5c5bb0d2341e688))
- Added `lslocks` support for listing locks from `/proc/locks` with configurable columns, PID filtering, raw and byte output, and JSON output. ([7549d69](https://github.com/buglloc/axe/commit/7549d6933f5bc56bc3ff1664b5c5bb0d2341e688))
- Added `pstree` support for displaying the process hierarchy from `/proc`, including PID or user selection, arguments, process groups, threads, namespace information, UID changes, and security contexts. ([7549d69](https://github.com/buglloc/axe/commit/7549d6933f5bc56bc3ff1664b5c5bb0d2341e688))
- Added `lsblk` support for discovering Linux block devices from sysfs, showing device relationships, mount points, filesystem information, topology, discard data, and JSON or key-value output. ([7549d69](https://github.com/buglloc/axe/commit/7549d6933f5bc56bc3ff1664b5c5bb0d2341e688))

## [v0.9.1](https://github.com/buglloc/axe/releases/tag/v0.9.1) — 2026-10-27

### Highlights

- Added bundled `fsnotifywait` and `fsnotifywatch` applets for waiting on filesystem events and collecting fanotify event statistics. ([49051c4](https://github.com/buglloc/axe/commit/49051c485f779cfd4dc886a95467794896aa167b))
- Added fanotify selection and scope options to `inotifywait` and `inotifywatch`, including `--fanotify`, `--inotify`, `--filesystem`, and `--mount`. ([49051c4](https://github.com/buglloc/axe/commit/49051c485f779cfd4dc886a95467794896aa167b))

### Changes

- `file` now reports more ELF details, including class, byte order, file type, machine, version, ABI, linkage, interpreter, build ID, debug information, and stripped status when available. ([a325a23](https://github.com/buglloc/axe/commit/a325a23701ba82d39e10e71292f3316155853c28))
- Recursive inotify setup now skips inaccessible subtrees while continuing to watch accessible paths. ([49051c4](https://github.com/buglloc/axe/commit/49051c485f779cfd4dc886a95467794896aa167b))
- Refreshed the AXE Store bootstrap index. ([269096b](https://github.com/buglloc/axe/commit/269096b8ff174868e1f0990d39e1c492165843e1))

### Fixes

- `grep` now enables line buffering when its output is a terminal, unless `--line-buffered` was already specified, so matching output is available before the process exits. ([13544bd](https://github.com/buglloc/axe/commit/13544bd768af8ca45d2ba4921d69488111c5133f))
- `ox` no longer starts the configuration assistant solely because the user has no configuration file. The assistant runs only with `--config-assist`, and bootstrap now tolerates an unset `HOME`. ([4b6beb0](https://github.com/buglloc/axe/commit/4b6beb0da8f169ea3fed35be7afb31378aefbf5e))

## [v0.9.0](https://github.com/buglloc/axe/releases/tag/v0.9.0) — 2026-10-26

### Highlights

- Added `usql` to the AXE Store for `aarch64-darwin`, `aarch64-linux`, and `x86_64-linux`. It supports PostgreSQL, MySQL, SQLite, and ClickHouse databases. ([2046208](https://github.com/buglloc/axe/commit/204620842df00e584b455610db53a09588ffd572))
- Added `valkey-cli` to the AXE Store for `aarch64-linux` and `x86_64-linux`. It connects to Valkey and Redis-compatible servers with TLS support. ([2046208](https://github.com/buglloc/axe/commit/204620842df00e584b455610db53a09588ffd572))

### Changes

- `usql` embeds the AXE CA bundle and uses it for PostgreSQL connections with `sslmode=verify-full` when no explicit root certificate is provided. ([2046208](https://github.com/buglloc/axe/commit/204620842df00e584b455610db53a09588ffd572))
- `valkey-cli` embeds the AXE CA bundle and uses it for TLS certificate verification when no external CA path is configured. ([2046208](https://github.com/buglloc/axe/commit/204620842df00e584b455610db53a09588ffd572))
- Refreshed the signed Store bootstrap index and inventory to include `usql` version `0.21.6` and `valkey-cli` version `9.1.2`. ([7486bf1](https://github.com/buglloc/axe/commit/7486bf188f3583188a75e3720fa2722989367c84))

## [v0.8.1](https://github.com/buglloc/axe/releases/tag/v0.8.1) — 2026-10-26

### Highlights

- Added `less` to the AXE Store for `aarch64-linux` and `x86_64-linux`. It pages through files and command output. ([dc312c4](https://github.com/buglloc/axe/commit/dc312c4675db6dad8c85fc528af02980ac72ed26))

### Changes

- Built the Store `less` package with static ncurses and compiled-in descriptions for common terminals, including Kitty and Ghostty, so it does not depend solely on a host terminfo database. ([dc312c4](https://github.com/buglloc/axe/commit/dc312c4675db6dad8c85fc528af02980ac72ed26))
- Refreshed the signed Store bootstrap index and inventory to include `less` version `710`. ([59ec18f](https://github.com/buglloc/axe/commit/59ec18fd95773eaf107529cf12d81224ef3f8658))

## [v0.8.0](https://github.com/buglloc/axe/releases/tag/v0.8.0) — 2026-10-25

### Highlights

- Added bundled `sdiff` with side-by-side comparison, merge mode, interactive conflict selection, and atomic output publication. ([41ccfcc](https://github.com/buglloc/axe/commit/41ccfcc009c4b45c3f34ab57b4c346ddacdefd8e))
- Improved `diff` compatibility with GNU context horizons, `--horizon-lines`, shifted hunk boundaries, missing-final-newline handling, and byte- or display-width-aware side-by-side output. ([d500cde](https://github.com/buglloc/axe/commit/d500cdef41302380584ccbfbeef3c1e499e9eac1))
- Added the portable `difft` Store package based on difftastic. ([22ba6b2](https://github.com/buglloc/axe/commit/22ba6b29cd7adfaef7c8f79064b68cc4ce5786f6))
- Updated all vendored Brush crates to upstream revision `e37b3c91`, including fixes for builtin help output, empty-array expansion, and globbing after empty quotes. ([741c1f4](https://github.com/buglloc/axe/commit/741c1f482956058f50bce2817686ac5a49ad4b40))
- Added portable Store packages for Vim, asciinema, micro, ox, broot, and spf. ([a72afa7](https://github.com/buglloc/axe/commit/a72afa76188f832dd0d47382a865169c99cabe83), [ce45980](https://github.com/buglloc/axe/commit/ce45980e8edaf6eba7aef9568b33384267ad079b), [9a17438](https://github.com/buglloc/axe/commit/9a17438f663f76fc6cfff1dd74c66d1c157e6752), [89229ea](https://github.com/buglloc/axe/commit/89229eabd540f4f46392aab2938be255f59a0d21))

### Changes

- Removed the bundled `diff3` applet because its generic merge implementation misclassified conflicts and could panic on valid input. ([4bed2f4](https://github.com/buglloc/axe/commit/4bed2f40d8092427bbdbcccc354fc142686d27ca))
- `diff` now supports `-E`, `-Z`, `--strip-trailing-cr`, `-d`/`--minimal`, `--unidirectional-new-file`, `-T`, `--left-column`, and `--suppress-common-lines`; its edit scripts use gix-imara-diff with raw-byte line tokenization. ([10e3b08](https://github.com/buglloc/axe/commit/10e3b08e14f9ca141ece7ccce88d344334bda6fb))
- `tar` now accepts byte-oriented `--files-from` lists, including `-T -`, `--null`, non-UTF-8 names, and in-list `-C`/`--directory` directives. ([548cf28](https://github.com/buglloc/axe/commit/548cf28f6f5a422f9b0ffb3fdada442ce57f56c6))
- `gzip` and XZ compression now preserve source ownership where permitted, clean up staging files after termination signals, support `-S`/`--suffix`, and recursively process directories with `-r`. ([cf7214d](https://github.com/buglloc/axe/commit/cf7214d368bfac119f51377f42fa26b9876eea7b))
- `awk` now skips missing `ARGV` entries and bounds dynamically sized fields and field indices, returning a runtime error instead of hanging or panicking on extreme values. ([b16904f](https://github.com/buglloc/axe/commit/b16904f92ffc16cfffae4df3136f873a37c56c63))
- `jq` input handling now preserves a lazy byte stream across files and stdin, validates JSON boundaries, canonicalizes numbers, and aligns `halt_error` status and payload behavior with jq. ([3258b2b](https://github.com/buglloc/axe/commit/3258b2be38e6fb1d32d394f0f0b9f3cba894c264))
- `sed` now keeps scripts, operands, patterns, replacements, transliteration tables, labels, and filenames byte-oriented; resolves transliteration behavior from the active locale; and opens `w`/`W` and substitution output files at startup. ([debc6ee](https://github.com/buglloc/axe/commit/debc6ee942bfb65c6f8a24e549e2f07d3996a11e))
- `xargs` now supports GNU logical EOF options `-E`, legacy `-e`, and `--eof`, including raw markers and the documented record-boundary behavior. ([c89784d](https://github.com/buglloc/axe/commit/c89784d302904d9bf4c0faebb918306850b535d8))
- The release adds a vendored provenance audit and a `vendor-test` target covering vendored packages against the locked workspace dependency graph. ([2aa9fbb](https://github.com/buglloc/axe/commit/2aa9fbb5a11aab9c851bfbb68786eeeec1530ff3))

### Fixes

- AXE now preserves inherited SIGPIPE behavior across standalone applets, shell builtins, external children, and bundled self-exec children; in-process broken-pipe failures map to shell status 141 without an extra diagnostic. ([5036f04](https://github.com/buglloc/axe/commit/5036f0478e64d6bd6f6affaac60239e10a5dd7b1))
- `cmp` now reports stdout write failures with status 2 and flushes its `-l` output before returning. ([ffa7e9e](https://github.com/buglloc/axe/commit/ffa7e9e8727da6b0bb2aa11ce5a23c4365e686af))
- `mkdir` restores all special mode bits through a pinned parent-relative descriptor, avoiding pathname substitution races and preserving the sticky bit. ([914aba9](https://github.com/buglloc/axe/commit/914aba98440ac18c3a3005420c61ca4edc21ab5f))
- `blkid` now rejects truncated LUKS1 probes and reports swap, LUKS, exFAT, GPT, MBR, FAT12, and partition-table identifiers according to the documented compatibility behavior. ([678fa26](https://github.com/buglloc/axe/commit/678fa26cab0434c43da27d5b61c4e91a192e1dd9), [7d785f1](https://github.com/buglloc/axe/commit/7d785f1690afb738939574620920ebbb2f0ce261))
- `stty` now accepts arbitrary Linux `termios2` speeds through BOTHER while retaining standard names and aliases. ([a995af5](https://github.com/buglloc/axe/commit/a995af5a70aae630c604470bbb37d2ac73cf3d2f))
- `find` preserves raw Unix pathname bytes in formatters and regular-expression operands, and propagates output write failures instead of panicking. ([899ad63](https://github.com/buglloc/axe/commit/899ad633700a7217e5955f91e88a1f69a0cfa979))
- `tree` now supports raw-name and question-mark modes, locale-specific escaping, and `-N`; its `-h` behavior is also aligned with GNU tree. ([30fd83b](https://github.com/buglloc/axe/commit/30fd83be49feb62259f98d70a482e1ae59d7fafd), [237f3bd](https://github.com/buglloc/axe/commit/237f3bd7cde2dabdeeb3cb5a809975b9082ab7ba))
- `ps`, `ip`, `arp`, and `ifconfig` received compatibility fixes for field widths, route and address rendering, option bundling, missing-device errors, and broken-pipe handling. ([c404ed3](https://github.com/buglloc/axe/commit/c404ed3ff25cc3531c1b3277607f7a588033b9ae), [d82cb06](https://github.com/buglloc/axe/commit/d82cb0683f37c57cddbcae7cc27731b6ae3edcdb), [2228565](https://github.com/buglloc/axe/commit/2228565a05765577a107c0944de4c9083324c0f0))
- `umount` now supports recursive and filtered unmount selection, lazy and forced modes, read-only remount on busy targets, and verbose reporting. ([b1492ea](https://github.com/buglloc/axe/commit/b1492ead8cca02676ebd7d1cf7cc3262942b5e4b))
- `ping` now includes mean deviation in its `rtt min/avg/max/mdev` summary. ([de48a9d](https://github.com/buglloc/axe/commit/de48a9d3290fa6c21c2a93d8366675d915b14865))
- `gzip -f` and `zcat -f` now pass non-gzip input through unchanged with status 0; without `-f`, invalid gzip input remains an error. ([a4bfcc5](https://github.com/buglloc/axe/commit/a4bfcc50fd19d738b827951e47a1ed490d614e4a))
- `blockdev --report` now lists available block devices when no device is specified, and `--setro`/`--setrw` pass the ioctl argument in the expected form. ([ff0a898](https://github.com/buglloc/axe/commit/ff0a8987371bb7c07afdcb31b6487da335dff281))

## [v0.7.0](https://github.com/buglloc/axe/releases/tag/v0.7.0) — 2026-10-23

### Highlights

- The bundled `mount` now mounts filesystems as well as listing them. ([f9b342d](https://github.com/buglloc/axe/commit/f9b342d1faed4fe31413ee186a70bc6986d9d70e))
- `mount` supports loop devices. Image files mount through autoclear loop devices, as in util-linux. ([7d6b2b1](https://github.com/buglloc/axe/commit/7d6b2b1b9188bc36d5c67e77f9b1ce2420a39e0f))

### Changes

- New filesystems are mounted through `fsopen`/`fsconfig`/`fsmount`/`move_mount`. On older kernels without that API, `mount` uses `mount(2)`. Option errors now carry the kernel's message, for example `fsconfig() failed: tmpfs: Unknown parameter 'bogusopt'.` ([f9b342d](https://github.com/buglloc/axe/commit/f9b342d1faed4fe31413ee186a70bc6986d9d70e))
- A remount or `remount,bind` keeps every flag that was not specified. A bind mount given flags applies them with a follow-up `remount,bind`. ([f9b342d](https://github.com/buglloc/axe/commit/f9b342d1faed4fe31413ee186a70bc6986d9d70e))
- Loop-device behavior ([7d6b2b1](https://github.com/buglloc/axe/commit/7d6b2b1b9188bc36d5c67e77f9b1ce2420a39e0f)):
  - Supported options: `-o loop`, `loop=/dev/loopN`, `offset=` and `sizelimit=`. A regular-file source mounted as a block filesystem gets a loop device automatically.
  - An existing attachment of the same file and range is reused. An overlapping attachment is refused.
  - A write-protected backing file is attached read-only.
  - If the mount fails, the loop device created for it is detached.
- The `mount` synopsis in the command inventory now reads "List, mount, remount, bind, and move filesystems". ([f9b342d](https://github.com/buglloc/axe/commit/f9b342d1faed4fe31413ee186a70bc6986d9d70e))
- The mount documentation has been rewritten. ([5a9b1b8](https://github.com/buglloc/axe/commit/5a9b1b8c352a39b9947e36d416d269dcdce82cef))

### Fixes

- A lone `--help`, `-h`, `--version` or `--list` is now passed to the applet when AXE is invoked through an applet link or the PATH bridge. Before this fix, `mount --help` through a link printed AXE's own help. AXE answers these flags itself only when `argv[0]` is `axe` or names no applet. ([657b064](https://github.com/buglloc/axe/commit/657b0646892caeed5f5229cbb4c3b4ae2e04a33c))

## [v0.6.1](https://github.com/buglloc/axe/releases/tag/v0.6.1) — 2026-10-23

### Highlights

- AXE now uses Brush upstream revision `b562e0586b36`, up from `08db87a62345`. ([64c6c78](https://github.com/buglloc/axe/commit/64c6c78226231af6c131b8fe48f807c9d356e6a8))
- Updated AXE Store packages: `7zz` 26.04, `caddy` 2.11.7, `docker` 29.9.1, `helm` 4.3.1, `katana` 1.8.0, `kubectl` 1.37.1, `fzf` 0.74.5, `rclone` 1.75.2, `subfinder` 2.17.0, `tcpdump` 4.99.7, `tmux` 3.8, `yq` 4.54.1, `ss` 7.2.0, OpenSSH tools (`ssh`, `scp`, `sftp`, `ssh-add`, `ssh-agent`, `ssh-keygen`, `ssh-keyscan`) 10.6p1, and util-linux tools (`findmnt`, `lsns`, `nsenter`, `unshare`) 2.42.4. ([bbebe2c](https://github.com/buglloc/axe/commit/bbebe2c269e25a766d8c58e1b7e6bd6e2e4798c2))
- The Store `python` package moves to 3.14.9, built from python-build-standalone 20261021, and bundles `certifi` 2026.10.19. ([bbebe2c](https://github.com/buglloc/axe/commit/bbebe2c269e25a766d8c58e1b7e6bd6e2e4798c2))

### Fixes

- In a pipeline, `exit`, failed parameter expansions such as `${VAR?msg}`, failed builtins, and errors inside `eval` no longer terminate the parent shell. The shell sets `$?` and keeps running the script. A new smoke test covers this behavior. ([64c6c78](https://github.com/buglloc/axe/commit/64c6c78226231af6c131b8fe48f807c9d356e6a8))
- Fixed Store builds after the package updates. `age` and `rclone` now build with `GO_EXTLINK_ENABLED=0`, and `katana` now applies its patches after configuration so the upstream vendor hash is preserved. ([276c49b](https://github.com/buglloc/axe/commit/276c49b380afe74ba527c479d7297d8b769b2cc8))

## [v0.6.0](https://github.com/buglloc/axe/releases/tag/v0.6.0) — 2026-10-15

### Highlights

- Added `katana` 1.7.0 to AXE Store for crawling web applications and discovering URLs and endpoints. Available on Linux x86_64, Linux ARM64, and macOS ARM64. ([20f3a0d](https://github.com/buglloc/axe/commit/20f3a0d6fca9ff98554da0f6b7444687cb437573))
- Added `betterleaks` 1.9.0 to AXE Store for scanning files, stdin, and Git history for secrets, with optional validation. Available on Linux x86_64, Linux ARM64, and macOS ARM64. ([20f3a0d](https://github.com/buglloc/axe/commit/20f3a0d6fca9ff98554da0f6b7444687cb437573))
- Added `yara` and `yarac` 4.5.7 to AXE Store on Linux x86_64 and ARM64. `yara` matches user-supplied rules against files and process memory; `yarac` compiles rules for the scanner. ([20f3a0d](https://github.com/buglloc/axe/commit/20f3a0d6fca9ff98554da0f6b7444687cb437573))

### Changes

- The Store build of `katana` disables automatic update checks and browser downloads. Headless and hybrid crawling require an installed Chrome/Chromium, an explicit `-system-chrome-path`, or a browser connection through `-chrome-ws-url`. ([20f3a0d](https://github.com/buglloc/axe/commit/20f3a0d6fca9ff98554da0f6b7444687cb437573))
- `katana` and `betterleaks` include embedded fallback CA roots for TLS connections when system roots are unavailable. ([20f3a0d](https://github.com/buglloc/axe/commit/20f3a0d6fca9ff98554da0f6b7444687cb437573))
- The Store build of YARA enables crypto, Cuckoo, DEX, .NET, Mach-O, and magic modules. Its magic module uses an embedded file-identification database rather than loading one from the filesystem. ([20f3a0d](https://github.com/buglloc/axe/commit/20f3a0d6fca9ff98554da0f6b7444687cb437573))

## [v0.5.2](https://github.com/buglloc/axe/releases/tag/v0.5.2) — 2026-10-12

### Highlights

- Added `zdns` 2.0.5 to AXE Store for high-speed DNS lookups with optional local recursive resolution. ([68fd4e5](https://github.com/buglloc/axe/commit/68fd4e573af4877ac455fd4d963446ba30511ff4))
- Added `zgrab2` 1.0.0 to AXE Store for application-layer protocol scanning and service metadata collection. ([c1a29b3](https://github.com/buglloc/axe/commit/c1a29b335378f3ea5579aadbc834ddd51f1ab154))

### Changes

- `zgrab2 --blocklist-file -` reads `$HOME/.config/zgrab2/blocklist.conf` when present and uses an embedded default blocklist when that file is absent. Existing files, including empty ones, take precedence; other read errors and missing explicitly named files remain errors. ([c1a29b3](https://github.com/buglloc/axe/commit/c1a29b335378f3ea5579aadbc834ddd51f1ab154))

## [v0.5.1](https://github.com/buglloc/axe/releases/tag/v0.5.1) — 2026-10-11

### Highlights

- Unified bundled and AXE Store command categories by purpose. Website filters and command inventory rows now use the same category IDs and labels. ([eeb5208](https://github.com/buglloc/axe/commit/eeb520864bc3eab3abbf99e14c193d086e37b1c7))

### Changes

- Updated category values in `commands` output: for example, `cp` uses `files`, `chmod` uses `security`, `jq` uses `text`, and AXE controls such as `doctor` use `axe`. Aliases retain their canonical command’s category, including `dnsdomainname` → `system` and `gunzip` → `archives`. ([eeb5208](https://github.com/buglloc/axe/commit/eeb520864bc3eab3abbf99e14c193d086e37b1c7))
- Renamed 15 Store package IDs to match their categories:
  - `files/fd`, `files/fzf`, and `files/rg` replace the corresponding `search/` IDs.
  - `text/jq`, `text/sqlite3`, and `text/yq` replace the corresponding `data/` IDs.
  - `storage/findmnt`, `storage/fio`, `storage/rclone`, `storage/restic`, `storage/rsync`, and `storage/s5cmd` replace IDs under `containers/`, `debugging/`, `network/`, or `archives/`.
  - `terminal/tmux` and `terminal/zellij` replace the corresponding `runtime/` IDs.
  - `debugging/binwalk` replaces `security/binwalk`. ([eeb5208](https://github.com/buglloc/axe/commit/eeb520864bc3eab3abbf99e14c193d086e37b1c7))
- Website command search now matches the displayed category labels as well as category IDs, command names, synopses, and sources. ([eeb5208](https://github.com/buglloc/axe/commit/eeb520864bc3eab3abbf99e14c193d086e37b1c7))

## [v0.5.0](https://github.com/buglloc/axe/releases/tag/v0.5.0) — 2026-10-10

### Highlights

- Added bundled `zstd` compression and decompression, with multithreaded compression, stdout and explicit-file output, and compression levels 1–22. Input files are kept by default. ([72a9eeb](https://github.com/buglloc/axe/commit/72a9eebd7a43b82587e30492c154f88a71e48d6c))
- Added passive host overview and targeted process inspection to Vzik. `axe doctor` now reuses passive host observations. ([4f92a25](https://github.com/buglloc/axe/commit/4f92a25e49db379ccad5a963752e2771eff0184b))
- Expanded the signed Store bootstrap snapshot with 19 tools: `7zz`, `age`, `bwrap`, `caddy`, `cek`, `dig`, `ethtool`, `fio`, `helm`, `layerx`, `objdump`, `rclone`, `readelf`, `restic`, `s5cmd`, `stern`, `tmux`, `websocat`, and `zellij`. Existing snapshot entries are unchanged. ([0e86124](https://github.com/buglloc/axe/commit/0e86124ba06f975f6c1bd685ddf8d685a3221df4))

### Changes

- The default shell prompt now shows the current directory. ([340f090](https://github.com/buglloc/axe/commit/340f090767db08ca7ea3e16a085242d51bde3f7d))
- Vzik evidence moves to protocol v4, with explicit observation scope and outcomes, degraded interface-fallback reporting, and clearer bus selection. ([4f92a25](https://github.com/buglloc/axe/commit/4f92a25e49db379ccad5a963752e2771eff0184b))
- Vzik adds version output, pretty-printed metadata documents, and capture into a new private directory. Captures reject destination collisions, preserve JSONL framing, and retain non-UTF-8 artifact paths losslessly. ([4f92a25](https://github.com/buglloc/axe/commit/4f92a25e49db379ccad5a963752e2771eff0184b))
- Updated agent skills for Vzik protocol v4, passive overview, and one-process inspection. The guidance prefers `jq` selection from a saved snapshot while respecting explicit stdout-only constraints. ([aabb3da](https://github.com/buglloc/axe/commit/aabb3da9d7fcb0666b66933786c532de8cd55c25))

### Fixes

- Fixed Darwin Go binary output paths in AXE Store builds. ([82a67df](https://github.com/buglloc/axe/commit/82a67df718be1c5fbf4418635b8bccf9ec8583d6))
- Made relay tests independent of edition credentials. ([353d323](https://github.com/buglloc/axe/commit/353d323381732f5cbe3e0398a36ee73597bd4d4a))

## [v0.4.0](https://github.com/buglloc/axe/releases/tag/v0.4.0) — 2026-10-06

### Highlights

- Added bundled `killall` on Linux ([167cf49](https://github.com/buglloc/axe/commit/167cf49a7116ef915df9c0dc79ab934bb5309fef)).
- Added real thread listings and native typed sorting to `ps` ([108b1a7](https://github.com/buglloc/axe/commit/108b1a754f769329d8c8ce88a34925cb289d175f)).

### Changes

- Release preparation now allows Cargo registry index access when updating workspace dependencies, rather than requiring an offline update ([f9070f5](https://github.com/buglloc/axe/commit/f9070f5e0143cf91f72378a3eda081f3b71605a9)).

### Fixes

- Fixed BSD-style `ps ax` selection to include other users’ processes without a TTY ([33a81cd](https://github.com/buglloc/axe/commit/33a81cdf6a47adacf3b46158c0dcdf6cd4ec5b1a)).
- Improved `ps` numeric fields and output-width compatibility ([7bb8ebc](https://github.com/buglloc/axe/commit/7bb8ebc81a83fb7cc1d1516a424f81da0717c82c)).
- Fixed an executable-copy race in the Store/PATH fallback test ([97eea58](https://github.com/buglloc/axe/commit/97eea583602d62e84075283f33b30190380c621c)).

## [v0.3.0](https://github.com/buglloc/axe/releases/tag/v0.3.0) — 2026-10-04

### Highlights

- Added `gori` 0.7.1 to AXE Store for Linux x86_64 and ARM64. It provides a terminal HTTP intercepting proxy and web application testing tools ([a65eced](https://github.com/buglloc/axe/commit/a65ecedb33206b46c9687380086cb07f9f29b4cc)).
- Added `interactsh-client` 1.3.1 to AXE Store for Linux x86_64, Linux ARM64, and macOS ARM64. It generates out-of-band testing payloads and collects interactions ([1b65c0e](https://github.com/buglloc/axe/commit/1b65c0e8678b8dad1f487cd5647ef6486781110e)).

### Changes

- The Store build of `gori` disables automatic startup update checks by default; users can opt in through its settings ([a65eced](https://github.com/buglloc/axe/commit/a65ecedb33206b46c9687380086cb07f9f29b4cc)).
- The Store build of `interactsh-client` removes the startup version check ([1b65c0e](https://github.com/buglloc/axe/commit/1b65c0e8678b8dad1f487cd5647ef6486781110e)).

## [v0.2.2](https://github.com/buglloc/axe/releases/tag/v0.2.2) — 2026-10-01

### Highlights

SSH PTY sessions keep accepting input after the channel buffer fills ([58fba6b](https://github.com/buglloc/axe/commit/58fba6b0463058f816568559be41152be2a93988)). The release also switches the website download instructions to the S3 binary ([7c2065f](https://github.com/buglloc/axe/commit/7c2065fe9e16bddfb0ae3e82d4dced5b13dd4dbe)) and refreshes release metadata ([34ecc2c](https://github.com/buglloc/axe/commit/34ecc2c831583d1ac0dd277a0c90148b920039f7)).

### Fixes

- Fixed SSH PTY input stalls when the channel buffer fills ([58fba6b](https://github.com/buglloc/axe/commit/58fba6b0463058f816568559be41152be2a93988)).

## [v0.2.1](https://github.com/buglloc/axe/releases/tag/v0.2.1) — 2026-09-30

### Highlights

- Simplified the managed PATH directory for bundled commands ([81d8c80](https://github.com/buglloc/axe/commit/81d8c80e4cc2c1ba599c6628665822585c76c075)).

### Fixes

- Prevented concurrent PATH publishers from bypassing an active lock ([81d8c80](https://github.com/buglloc/axe/commit/81d8c80e4cc2c1ba599c6628665822585c76c075)).
- Updated executable links and removed obsolete command links during PATH publication ([81d8c80](https://github.com/buglloc/axe/commit/81d8c80e4cc2c1ba599c6628665822585c76c075)).

## [v0.2.0](https://github.com/buglloc/axe/releases/tag/v0.2.0) — 2026-09-29

### Highlights

- The SSH server accepts user certificates signed by ECDSA CAs using NIST P-256, P-384, or P-521 keys. Plain public keys remain rejected. ([1342f9b](https://github.com/buglloc/axe/commit/1342f9b194ce0fc7c7b578386f5f16ca79b17a9b))
- `axe-relay` server startup now requires `--config FILE`. Its listener addresses, ports, certificate paths, and token-file path come from that JSON configuration; `--token FILE` can override the configured token file. ([1844207](https://github.com/buglloc/axe/commit/18442077bb9627218ed7a963f6d6721a11d180aa))

### Changes

- New guides cover AXE architecture and custom editions; the relay guide documents file-backed server configuration and service setup. ([52b1fea](https://github.com/buglloc/axe/commit/52b1fea340bb6fb0f9adc8fb119fa7453726c01f))
- The bootstrap guide has been shortened and points to the component guides for build and publication details. ([9f8b3ee](https://github.com/buglloc/axe/commit/9f8b3eebd738530bfdfb77c3cfcd2ffb0052ab85))
- The AXE Store skill documentation distinguishes single-package checks from signed-snapshot verification and publication. ([6fbea0d](https://github.com/buglloc/axe/commit/6fbea0d14f566a946b9afafb40d4a62c1f146110))

## [v0.1.2](https://github.com/buglloc/axe/releases/tag/v0.1.2) — 2026-09-29

### Highlights

- AXE Store now includes Yandex Cloud CLI (`yc`) 1.25.0 for Linux x86_64 and aarch64, and macOS aarch64. ([6530237](https://github.com/buglloc/axe/commit/6530237d0cfddce1ce13d98c5ef5821e2bd60136))

### Changes

- The release process now builds and publishes `axe`, `axe-relay`, and `vzik` for all three supported release targets. Release metadata and download-table generation cover all nine artifacts. ([336a06e](https://github.com/buglloc/axe/commit/336a06e352e557c766b1b478dc4596c4e8db3381))

## [v0.1.1](https://github.com/buglloc/axe/releases/tag/v0.1.1) — 2026-09-27

### Highlights

- Added `dnsdomainname`, `rgrep`, and `gzcat` aliases ([cdccfd7](https://github.com/buglloc/axe/commit/cdccfd7f4f79678bff89c7c73f5ec7ffb4128aec)).
- Consolidated applet dispatch and compression drivers ([f34c26d](https://github.com/buglloc/axe/commit/f34c26d8a7295be0cf70d1141c8ecf1875cb26d8)).

### Changes

- Removed the Cargo applet feature matrix and switched three Brush crates from vendored copies to upstream dependencies. ([3eb50c1](https://github.com/buglloc/axe/commit/3eb50c10435eee4aa0dbe519eb827e03fa8bbe1c), [e0e74cc](https://github.com/buglloc/axe/commit/e0e74cc8270bf2ef37d9f34d89919034dac0757f))

### Fixes

- Consolidated Store metadata and revalidated stale indexes ([e62c318](https://github.com/buglloc/axe/commit/e62c318276bb28ad4012046cd3ccb45530a363d6)).

## [v0.1.0](https://github.com/buglloc/axe/releases/tag/v0.1.0) — 2026-09-26

### Highlights

- Initial AXE release, Store components, relay, and `vzik`.
