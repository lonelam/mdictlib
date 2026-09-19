# mdictlib Write Design (Implementation Version)

Status: **Implemented in the working tree, unreleased.** This iteration
delivers plaintext MDict version 2 writing, MDX read-modify-rebuild
editing, and decode-and-re-encode rewriting with verification demos, per
the maintainer's 2026-09-19 direction that this iteration set licensing
posture and multi-release verification programs aside and land the
capability. Scope boundaries and deferred work are recorded below so a
later iteration can pick them up deliberately.

## 1. What Shipped

- `src/write/`: `MdxBuilder`, `MddBuilder`, `WriteOptions`, `WriteEncoding`,
  `WriteCompression`, `WriteSummary`.
- `src/edit.rs`: `EditSet` and `rebuild_mdx`.
- `src/reencode.rs`: `reencode_mdx` and `reencode_mdd` (section 7).
- `tests/writer_roundtrip.rs` and `tests/reencode.rs`: round-trip and
  byte-identity conformance.
- `examples/reencode_demo.rs`: unpack → re-encode → byte-verify demo over
  arbitrary caller-supplied `.mdx`/`.mdd` files, with synthetic
  self-tests when no arguments are given.

## 2. Emitted Grammar

The writer mirrors exactly what the v2 fixture encoder emits and the
repository's own parser accepts; the parser remains the normative
reference.

- Header: UTF-16LE XML between a big-endian `u32` length and a
  little-endian ADLER32; element `Dictionary` (MDX) or `Library_Data`
  (MDD); fixed `GeneratedByEngineVersion="2.0"`,
  `RequiredEngineVersion="2.0"`, `Encoding` (MDX only),
  `KeyCaseSensitive="No"`, `StripKey="No"`, then caller attributes.
- Keyword section: five `u64` big-endian summary fields (40 bytes),
  big-endian ADLER32 of them, one key-index block, then key blocks.
- Key index rows: entry count, first/last summaries (`u16` unit count +
  encoded text + one NUL per encoding unit), compressed and decompressed
  block sizes.
- Key rows: `u64` record offset, encoded key, one NUL per encoding unit.
- Record section: four `u64` header fields, 16-byte index rows, then
  record blocks. Entries concatenate without separators; the reader's
  documented trailing-NUL trim is unaffected.
- Blocks use the shared envelope with a **little-endian compression tag**
  (`[2,0,0,0]` for zlib) and a big-endian ADLER32 of the decompressed
  payload.
- Assembly is sequential; no back-patching is needed because record blocks
  are complete before the final write.

## 3. Fixed Collation

One deterministic order, module-private, no public knob:

scalar Unicode lowercase fold; ASCII punctuation and space removal for MDX
keys only (MDD resource names keep punctuation); folded codepoint order;
collation-equal keys keep insertion order (stable sort). The classic
locale-transform tie-breaks (length, trailing punctuation) are unreachable
under this fold because equal folded text is identical text, and are
deliberately absent.

Open item: this order has **not** been audited against the authorized
corpus's physical key order. Files written today are self-consistent and
readable by this parser; claims that conventional binary-search readers
accept the ordering need the corpus audit and external-reader sampling
before they are made.

## 4. Block Packing

Key and record blocks pack to decompressed byte targets (defaults 32 KiB /
64 KiB) without splitting an entry across a block boundary; an entry larger
than the target occupies its own block. Every key block carries first/last
summaries for binary search.

## 5. Validation And Limits

Fail-fast at `add` time: strict text encoding (`encoding_rs`, no lossy
fallback), NUL-free keys, `u16` key encoding units, per-entry body cap,
entry-count cap. Header attributes reject builder-owned names, duplicates,
and count/size ceilings. Zero block targets are refused at finish. All
failures are structured `Error` values; the existing `non_exhaustive`
variants (`InvalidData`, `LimitExceeded`, `Io`) cover the write side
without new variants.

## 6. Editing Model

MDX admits no in-place mutation (compressed blocks, fixed indexes,
absolute offsets). `rebuild_mdx` streams one source dictionary through
`MdxBuilder`, applies `EditSet` (delete / replace-body by physical
ordinal, insert), and emits a replacement file; publishing over the source
is a host rename. Editing an MDD is a rebuild with `MddBuilder` fed from
the source's resources and is left to hosts for now. Editing an
**encrypted** source works whenever the source opens (bodies are
plaintext after decryption in this parser's model), while the output is
always plaintext version 2.

## 7. Decode-And-Re-Encode

`reencode_mdx`/`reencode_mdd` answer the lossless-cycle requirement:
unpack a real file and write it back so the result equals the original.
Entry-level decode loses information by documented policy (trailing-NUL
trim, regenerated headers, re-sorted order, repacked blocks), and zlib
output is compressor-specific, so the cycle is implemented at the block
level while still decoding everything:

1. The header framing is re-encoded from the parsed raw XML (UTF-16LE
   decode/encode is lossless, BOM included).
2. Every key block, the keyword index, and every record block are read and
   decompressed through the normal `format::common` decode path.
3. Keyword-index rows are re-parsed and re-emitted: count and summary
   bytes are copied verbatim (preserving creator-normalized summaries and
   the legacy no-terminator shape); only each block's compressed-size
   field is rewritten to the new envelope length.
4. Decompressed payloads are re-wrapped with their original compression
   tag; the keyword header's five fields, the record header, and record
   index rows are re-derived from the new sizes; the keyword-header
   checksum keeps the source's byte order (canonical big-endian or legacy
   little-endian, detected exactly the way the parser disambiguates).

Consequences: **uncompressed sources re-encode byte-identically**; zlib
sources may differ inside compressed streams only (accepted); re-encoding
is idempotent because the crate's zlib output is deterministic. Version 1
sources, encrypted keyword sections, and LZO blocks are refused — no
encoder exists for them in this iteration.

`examples/reencode_demo.rs` drives the cycle over caller-supplied files:
full unpack with per-entry hashing, re-encode, byte comparison, and a
logical-equivalence fallback (same keys, payloads, and order) when bytes
differ, attributing the difference to zlib re-compression.

## 8. Memory Model (Honest Limit)

Builders hold encoded entries in memory and assemble the file into one
buffer before writing: memory grows with the dictionary. This is the
documented iteration boundary, not a claim of bounded construction. A
spill-based bounded writer in the persistent-index pattern (external
merge, streaming record blocks, sequential final write) is the follow-up
design if dictionary-scale authoring becomes real.

## 9. Deferred

- Encryption writing (algorithms already live in
  `src/format/common/crypto.rs`).
- LZO writing (`lzokay` is decompress-only; literal-only LZO is possible
  but barely compresses).
- Version 1 writing.
- MDD editing helper.
- Corpus-order collation audit and external-reader differential
  validation.
- Spill-based bounded writer.

## 10. Verification Snapshot (2026-09-19, Windows)

- `cargo fmt --all -- --check`: passed.
- `cargo test --locked --all-targets` and `--all-features`: 26 test
  binaries, all passed; only the three explicit private-corpus suites are
  ignored. New: 12 writer unit tests, 8 round-trip tests, 3 edit unit
  tests, 13 re-encode tests, 3 doctests.
- `cargo clippy --locked --all-targets --all-features -- -D warnings` and
  the no-default-features run: passed.
- Strict rustdoc (`-D warnings -D missing_docs`) and doctests: passed.
- `cargo run --example reencode_demo`: verified three synthetic samples
  (uncompressed multi-block MDX, zlib MDX, uncompressed MDD) end to end —
  unpack with hashing, re-encode, byte-identical comparison.
