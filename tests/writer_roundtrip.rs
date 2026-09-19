//! Round-trip conformance for the write module.
//!
//! Every combination of encoding, compression, and block sizing is written
//! with the public builders, reopened through the public readers, and
//! compared against an expectation order computed by a test-local mirror of
//! the documented collation rule. The expectation mirror is deliberately
//! independent of the writer's implementation.

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use mdictlib::{
    KeyOrdinal, MddBuilder, MddFile, MdxBuilder, MdxFile, WriteCompression, WriteEncoding,
    WriteOptions,
};

static NEXT_TEMP: AtomicU64 = AtomicU64::new(0);

struct TempFile(PathBuf);

impl TempFile {
    fn create(extension: &str, bytes: &[u8]) -> Self {
        let path = std::env::temp_dir().join(format!(
            "mdictlib-writer-roundtrip-{}-{}-{extension}",
            std::process::id(),
            NEXT_TEMP.fetch_add(1, Ordering::SeqCst),
        ));
        fs::write(&path, bytes).unwrap();
        Self(path)
    }

    fn path(&self) -> &PathBuf {
        &self.0
    }
}

impl Drop for TempFile {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

/// Test-local mirror of the documented fold: scalar lowercase, ASCII
/// punctuation and space removal for MDX keys only.
fn fold(key: &str, strip: bool) -> String {
    let mut folded = String::with_capacity(key.len());
    for ch in key.chars().flat_map(char::to_lowercase) {
        if strip && (ch.is_ascii_punctuation() || ch == ' ') {
            continue;
        }
        folded.push(ch);
    }
    folded
}

/// Stable-sort permutation of `keys` under the mirrored rule.
fn expected_order(strip: bool, keys: &[String]) -> Vec<usize> {
    let mut order: Vec<usize> = (0..keys.len()).collect();
    order.sort_by(|&left, &right| fold(&keys[left], strip).cmp(&fold(&keys[right], strip)));
    order
}

fn build_mdx_bytes(
    encoding: WriteEncoding,
    compression: WriteCompression,
    key_target: u32,
    record_target: u32,
    entries: &[(&str, &str)],
) -> Vec<u8> {
    let options = WriteOptions::new()
        .with_encoding(encoding)
        .with_compression(compression)
        .with_key_block_target_bytes(key_target)
        .with_record_block_target_bytes(record_target);
    let mut builder = MdxBuilder::with_options(options);
    builder.header_attribute("Title", "roundtrip").unwrap();
    for (key, body) in entries {
        builder.add_entry(key, body).unwrap();
    }
    let mut bytes = Vec::new();
    builder.finish(&mut bytes).unwrap();
    bytes
}

fn assert_mdx_roundtrip(
    encoding: WriteEncoding,
    compression: WriteCompression,
    key_target: u32,
    record_target: u32,
    entries: &[(&str, &str)],
) {
    let bytes = build_mdx_bytes(encoding, compression, key_target, record_target, entries);
    let file = TempFile::create("mdx", &bytes);
    let dict = MdxFile::open(file.path()).unwrap();

    assert_eq!(dict.len(), entries.len() as u64, "entry count");
    assert_eq!(dict.header().title(), Some("roundtrip"));

    let keys: Vec<String> = entries.iter().map(|(key, _)| (*key).to_owned()).collect();
    let order = expected_order(true, &keys);

    let read_keys: Vec<String> = dict.keys().map(|row| row.unwrap().into_key()).collect();
    let expected_keys: Vec<&str> = order.iter().map(|&index| entries[index].0).collect();
    assert_eq!(read_keys, expected_keys, "physical key order");

    let read_entries: Vec<(String, String)> = dict
        .entries()
        .map(|entry| {
            let entry = entry.unwrap();
            (entry.key().to_owned(), entry.text().to_owned())
        })
        .collect();
    let expected_entries: Vec<(String, String)> = order
        .iter()
        .map(|&index| (entries[index].0.to_owned(), entries[index].1.to_owned()))
        .collect();
    assert_eq!(read_entries, expected_entries, "key and payload stream");

    for (position, &index) in order.iter().enumerate() {
        let row = dict
            .key_at(KeyOrdinal::new(position as u64))
            .unwrap()
            .expect("ordinal resolves");
        assert_eq!(row.key(), entries[index].0, "key_at agreement");
    }

    let mut seen = std::collections::HashSet::new();
    for &index in &order {
        if seen.insert(entries[index].0) {
            let entry = dict
                .lookup(entries[index].0)
                .unwrap()
                .expect("distinct key locatable");
            assert_eq!(entry.text(), entries[index].1, "lookup body");
        }
    }
}

fn unicode_entries() -> Vec<(&'static str, &'static str)> {
    vec![
        ("hello", "<p>an English greeting</p>"),
        ("world", "<p>the earth</p>"),
        ("Apple", "<p>a fruit, spelled with a capital</p>"),
        ("apple", "<p>the same fruit, lowercase spelling</p>"),
        ("你好", "<div>中文问候</div>"),
        ("世界", "<div>中文词条</div>"),
        ("a-b", "<i>punctuation in the key</i>"),
        ("zzz", "last"),
    ]
}

#[test]
fn mdx_roundtrips_across_every_encoding_and_compression() {
    for encoding in [
        WriteEncoding::Utf8,
        WriteEncoding::Utf16Le,
        WriteEncoding::Gb18030,
    ] {
        for compression in [WriteCompression::None, WriteCompression::Zlib] {
            assert_mdx_roundtrip(
                encoding,
                compression,
                32 * 1024,
                64 * 1024,
                &unicode_entries(),
            );
        }
    }
}

#[test]
fn mdx_roundtrips_gbk_and_big5_samples() {
    let gbk_entries = [
        ("你好", "<p>问候</p>"),
        ("世界", "<p>词条</p>"),
        ("apple", "<p>苹果</p>"),
        ("zebra", "<p>斑马</p>"),
    ];
    assert_mdx_roundtrip(
        WriteEncoding::Gbk,
        WriteCompression::Zlib,
        32 * 1024,
        64 * 1024,
        &gbk_entries,
    );
    let big5_entries = [
        ("你好", "<p>問候</p>"),
        ("蘋果", "<p>水果</p>"),
        ("繁體", "<p>中文</p>"),
        ("apple", "<p>蘋果的英文</p>"),
    ];
    assert_mdx_roundtrip(
        WriteEncoding::Big5,
        WriteCompression::Zlib,
        32 * 1024,
        64 * 1024,
        &big5_entries,
    );
}

#[test]
fn tiny_block_targets_force_many_blocks() {
    assert_mdx_roundtrip(
        WriteEncoding::Utf8,
        WriteCompression::Zlib,
        24,
        32,
        &unicode_entries(),
    );
}

#[test]
fn duplicate_keys_keep_insertion_order() {
    let entries = [
        ("dup", "first body"),
        ("dup", "second body"),
        ("dup", "third body"),
        ("unique", "other body"),
    ];
    let bytes = build_mdx_bytes(
        WriteEncoding::Utf8,
        WriteCompression::Zlib,
        32 * 1024,
        64 * 1024,
        &entries,
    );
    let file = TempFile::create("mdx", &bytes);
    let dict = MdxFile::open(file.path()).unwrap();

    let keys: Vec<String> = dict.keys().map(|row| row.unwrap().into_key()).collect();
    assert_eq!(keys, ["dup", "dup", "dup", "unique"]);

    let bodies: Vec<String> = (0..4)
        .map(|ordinal| {
            dict.entry_at(KeyOrdinal::new(ordinal))
                .unwrap()
                .expect("duplicate ordinal resolves")
                .text()
                .to_owned()
        })
        .collect();
    assert_eq!(
        bodies,
        ["first body", "second body", "third body", "other body"]
    );
    assert_eq!(dict.lookup("dup").unwrap().unwrap().text(), "first body");
}

#[test]
fn empty_dictionaries_roundtrip() {
    for compression in [WriteCompression::None, WriteCompression::Zlib] {
        let bytes = build_mdx_bytes(WriteEncoding::Utf8, compression, 32 * 1024, 64 * 1024, &[]);
        let file = TempFile::create("mdx", &bytes);
        let dict = MdxFile::open(file.path()).unwrap();
        assert!(dict.is_empty());
        assert_eq!(dict.keys().count(), 0);
        assert!(dict.lookup("anything").unwrap().is_none());
    }
}

#[test]
fn unencodable_text_is_refused_at_add_time() {
    let mut builder =
        MdxBuilder::with_options(WriteOptions::new().with_encoding(WriteEncoding::Gbk));
    assert!(builder.add_entry("🙂", "body").is_err());
    let mut builder =
        MdxBuilder::with_options(WriteOptions::new().with_encoding(WriteEncoding::Gbk));
    assert!(builder.add_entry("key", "🙂").is_err());
}

fn assert_mdd_roundtrip(compression: WriteCompression, key_target: u32, record_target: u32) {
    let options = WriteOptions::new()
        .with_compression(compression)
        .with_key_block_target_bytes(key_target)
        .with_record_block_target_bytes(record_target);
    let mut builder = MddBuilder::with_options(options);
    let resources: [(&str, &[u8]); 4] = [
        ("/style.css", b"body { color: red; }".as_slice()),
        (
            "/logo.png",
            &[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a],
        ),
        ("/data/bin", &[0u8, 255, 1, 254, 2, 253]),
        ("/zz/音标.wav", &[1, 2, 3, 4, 5, 6, 7, 8, 9, 10]),
    ];
    for (name, bytes) in resources {
        builder.add_resource(name, bytes).unwrap();
    }
    let mut bytes = Vec::new();
    let summary = builder.finish(&mut bytes).unwrap();
    let file = TempFile::create("mdd", &bytes);
    let resources_file = MddFile::open(file.path()).unwrap();

    assert_eq!(resources_file.len(), resources.len() as u64);
    assert_eq!(summary.entries, resources.len() as u64);

    let keys: Vec<String> = resources
        .iter()
        .map(|(name, _)| (*name).to_owned())
        .collect();
    let order = expected_order(false, &keys);
    let read_keys: Vec<String> = resources_file
        .keys()
        .map(|row| row.unwrap().into_key())
        .collect();
    let expected_keys: Vec<&str> = order.iter().map(|&index| resources[index].0).collect();
    assert_eq!(read_keys, expected_keys, "physical resource order");

    for (name, bytes) in resources {
        let resource = resources_file
            .lookup(name)
            .unwrap()
            .expect("resource locatable");
        assert_eq!(resource.bytes(), bytes, "resource bytes for {name}");
    }
}

#[test]
fn mdd_roundtrips_across_compression_and_block_targets() {
    for compression in [WriteCompression::None, WriteCompression::Zlib] {
        assert_mdd_roundtrip(compression, 32 * 1024, 64 * 1024);
        assert_mdd_roundtrip(compression, 16, 16);
    }
}

#[test]
fn empty_mdd_roundtrips() {
    let mut bytes = Vec::new();
    MddBuilder::new().finish(&mut bytes).unwrap();
    let file = TempFile::create("mdd", &bytes);
    let resources = MddFile::open(file.path()).unwrap();
    assert!(resources.is_empty());
    assert!(resources.lookup("/missing.css").unwrap().is_none());
}
