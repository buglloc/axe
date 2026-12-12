# uu_dmesg patches

Source: `uu_dmesg` 0.0.1 from `https://github.com/uutils/util-linux`,
revision `6e305109ff428fd2906357a402ef5e42c8ec13fd` (source path
`src/uu/dmesg`).

- Build only the library and use AXE's `uucore` 0.13. Keep the upstream help
  text in the command definition and accept non-UTF-8 paths with `-K`.
- Use `parse_datetime` 0.17 and Jiff for time filters and local timestamps.
  Compare filter bounds against elapsed time since boot and use the offset
  in effect at each message, including across daylight saving transitions.
