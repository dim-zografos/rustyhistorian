# RC2 · local daily archive validation

## Physical size and integrity

30 December 2026, Windows 11 x64 10.0.26300, Ryzen 5 5500U, 12 logical CPUs, 7,896,100,864 bytes RAM. Rust 1.101.0 MSVC debug. One run in an isolated directory on the development volume. No retention, no live filtering, one text tag, exact timestamps one nanosecond apart. The deterministic generator writes 16 KiB strings from a 64-character alphabet in 255-row batches. Two batches per checkpoint. Stop after the compressed inputs exceed 1 GiB plus 24 MiB. Verify the count, final file length, recovered identity and complete final event after closing and reopening. The temporary store is removed on success.

Set `RUSTYHISTORIAN_LARGE_LAB` to an existing private local directory. Run serially with at least 10.375 GiB free, with an independent 250 ms free-space monitor stopping below 8.18 GiB. Keep builds and other workloads idle.

```sh
cargo test --lib retained_text_file_exceeds_one_gib --offline --locked -j 1 -- --ignored --nocapture --test-threads=1
```

| Measurement | Before raw group selection |
|---|---:|
| Test sources | dbfe6e9 |
| Rows / checkpoint files / final groups | 89,250 / 175 / 175 |
| Compressed inputs, bytes | 1,101,331,411 |
| One retained Parquet file, bytes | 1,101,056,710 |
| Initial / lowest sampled free space, bytes | 11,333,472,256 / 9,123,524,608 |
| Checkpoint phase / consolidation, ms | 141,253 / 299,997 |
| Reopen / exact retransmission / one raw reading, ms | 31,918 / 177 / 16,783 |

Test executable SHA-256 `635311092cce9328eedebfbc76d540eb39b5d4ee2d011328c0c78b8f3505dbc7`. Total test time 490.43 s. A process observation before restart reported a peak working set to that point of 75,866,112 bytes. No final peak was sampled. Both generation and calendar names identify the same bytes. This test exercises actual retained data, not sparse file extension. It does not measure continuous ingestion, numerical compression, recovery from lost power or the release executable.

The original raw query verified the entire generation. A subsequent regression test damages the first group of a two-group file. A late point in the second group still reads correctly, selecting the first group fails and reopening rejects the store. A complete audit remains necessary to detect unrelated damage.
