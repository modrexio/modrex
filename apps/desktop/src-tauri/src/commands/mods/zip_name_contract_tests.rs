//! The desktop half of the ZIP name contract. The vectors live in apps/indexer/zip-name-contract.json
//! and the indexer decodes the same ones in postgres/zip-names.ts. A name read differently on the
//! two sides hides a marker or changes which file is hashed, so a zip crate upgrade that changes
//! how names decode fails here instead of quietly making mods unidentifiable.

use serde::Deserialize;
use tempfile::TempDir;

#[derive(Deserialize)]
struct Contract {
    cases: Vec<Case>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Case {
    name: String,
    flags: u16,
    raw_hex: String,
    extra_hex: String,
    expected: String,
    is_directory: bool,
}

/// One empty stored entry, written byte for byte because ZipWriter would rewrite the raw name.
/// The extra field sits in the central directory only, where the crate applies it.
fn one_entry_zip(name: &[u8], extra: &[u8], flags: u16) -> Vec<u8> {
    let name_length = u16::try_from(name.len()).unwrap();
    let mut zip = Vec::new();
    zip.extend(0x0403_4b50_u32.to_le_bytes());
    zip.extend(20_u16.to_le_bytes());
    zip.extend(flags.to_le_bytes());
    zip.extend([0; 18]);
    zip.extend(name_length.to_le_bytes());
    zip.extend(0_u16.to_le_bytes());
    zip.extend(name);

    let central_offset = u32::try_from(zip.len()).unwrap();
    zip.extend(0x0201_4b50_u32.to_le_bytes());
    zip.extend(20_u16.to_le_bytes());
    zip.extend(20_u16.to_le_bytes());
    zip.extend(flags.to_le_bytes());
    zip.extend([0; 18]);
    zip.extend(name_length.to_le_bytes());
    zip.extend(u16::try_from(extra.len()).unwrap().to_le_bytes());
    zip.extend([0; 10]);
    zip.extend(0_u32.to_le_bytes());
    zip.extend(name);
    zip.extend(extra);
    let central_size = u32::try_from(zip.len()).unwrap() - central_offset;

    zip.extend(0x0605_4b50_u32.to_le_bytes());
    zip.extend([0; 4]);
    zip.extend(1_u16.to_le_bytes());
    zip.extend(1_u16.to_le_bytes());
    zip.extend(central_size.to_le_bytes());
    zip.extend(central_offset.to_le_bytes());
    zip.extend(0_u16.to_le_bytes());
    zip
}

#[test]
fn zip_entry_names_match_the_shared_contract() {
    let raw = include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../indexer/zip-name-contract.json"
    ));
    let contract: Contract = serde_json::from_str(raw).expect("zip-name-contract.json parses");
    assert!(!contract.cases.is_empty());

    let dir = TempDir::new().unwrap();
    for case in &contract.cases {
        let path = dir.path().join("case.zip");
        let name = hex::decode(&case.raw_hex).unwrap();
        let extra = hex::decode(&case.extra_hex).unwrap();
        std::fs::write(&path, one_entry_zip(&name, &extra, case.flags)).unwrap();

        let entries = super::list_entries_zip(&path).unwrap();
        assert_eq!(entries.len(), 1, "{}", case.name);
        assert_eq!(entries[0].name, case.expected, "{}", case.name);
        assert_eq!(
            entries[0].is_dir, case.is_directory,
            "{} (directory)",
            case.name
        );
    }
}
