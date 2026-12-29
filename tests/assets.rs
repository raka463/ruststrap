use serde::Serialize;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT: AtomicU64 = AtomicU64::new(0);

fn temp_dir(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "ruststrap_assets_{name}_{}_{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn icon_ico_has_expected_sizes() {
    let bytes = std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/icon.ico")).unwrap();
    assert!(bytes.len() > 6);
    let reserved = u16::from_le_bytes([bytes[0], bytes[1]]);
    let kind = u16::from_le_bytes([bytes[2], bytes[3]]);
    let count = u16::from_le_bytes([bytes[4], bytes[5]]);
    assert_eq!(reserved, 0);
    assert_eq!(kind, 1);
    assert_eq!(count, 7);
    let mut sizes: Vec<(u32, u32)> = (0..usize::from(count))
        .map(|i| {
            let off = 6 + i * 16;
            let w = if bytes[off] == 0 { 256 } else { u32::from(bytes[off]) };
            let h = if bytes[off + 1] == 0 { 256 } else { u32::from(bytes[off + 1]) };
            (w, h)
        })
        .collect();
    sizes.sort_unstable();
    assert_eq!(
        sizes,
        vec![(16, 16), (24, 24), (32, 32), (48, 48), (64, 64), (128, 128), (256, 256)]
    );
}

#[test]
fn atomic_json_roundtrips_for_assets() {
    #[derive(Serialize, serde::Deserialize, Debug, PartialEq)]
    struct Sample {
        value: u32,
    }
    let dir = temp_dir("json");
    let path = dir.join("sample.json");
    let sample = Sample { value: 7 };
    ruststrap::persist::atomic_write_json(&path, &sample).unwrap();
    let parsed: Sample = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(parsed, sample);
    let _ = std::fs::remove_dir_all(dir);
}
