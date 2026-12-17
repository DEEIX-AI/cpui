//! Embeds a fingerprint of the module boundary sources into the crate.

use std::env;
use std::fs;
use std::path::Path;

/// Files whose contents define the host/module boundary or state format.
const SOURCES: &[&str] = &[
    "src/abi.rs",
    "src/backend.rs",
    "src/bridge.rs",
    "src/lib.rs",
    "src/protocol.rs",
    "src/snapshot.rs",
];

fn main() {
    let manifest = env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR");
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for name in SOURCES {
        println!("cargo:rerun-if-changed={name}");
        let bytes = fs::read(Path::new(&manifest).join(name))
            .unwrap_or_else(|error| panic!("cannot read {name}: {error}"));
        for byte in name.as_bytes().iter().chain(&bytes) {
            hash ^= u64::from(*byte);
            hash = hash.wrapping_mul(0x0100_0000_01b3);
        }
    }
    let out = Path::new(&env::var("OUT_DIR").expect("OUT_DIR")).join("abi_fingerprint.rs");
    let source = format!(
        "/// Fingerprint of the cpui-view ABI, protocol and snapshot sources at build time.\n\
         pub const ABI_FINGERPRINT: u64 = 0x{hash:016x};\n"
    );
    fs::write(out, source).expect("write abi_fingerprint.rs");
}
