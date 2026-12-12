# uu_dmesg patches

Source: `uu_dmesg` 0.0.1 from `https://github.com/uutils/util-linux`,
revision `6e305109ff428fd2906357a402ef5e42c8ec13fd` (source path
`src/uu/dmesg`).

- Build only the library and use AXE's `uucore` 0.13. Keep the upstream help
  text in the command definition and accept non-UTF-8 paths with `-K`.
- Use `parse_datetime` 0.17 and Jiff for time filters and local timestamps.
  Compare exclusive bounds at kernel microsecond precision, with zero
  disabling a bound. Resolve calendar days at midnight and accept compact
  intervals such as `-5m`. Account for suspend time and historical offsets.
- Preserve the preceding record for delta output even when filters hide it.
  Read KMSG headers with optional fields, including `caller=`, and skip
  malformed records without recursion.
