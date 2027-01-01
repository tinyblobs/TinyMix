// Packs the icon and manifest from res/ and the name and version from Cargo.toml into a Windows
// resource file (.res).
// The linker (lld) takes that as it is, so no resource compiler is needed.
use std::{env, fs, path::Path};

fn add(out: &mut Vec<u8>, kind: u16, id: u16, data: &[u8]) {
    out.extend((data.len() as u32).to_le_bytes());
    out.extend(32u32.to_le_bytes()); // size of this header
    for n in [0xffff, kind, 0xffff, id, 0, 0, 0x1030, 0x409, 0, 0, 0, 0] {
        out.extend(u16::to_le_bytes(n));
    }
    out.extend(data);
    out.resize(out.len().next_multiple_of(4), 0);
}

/// One entry of the version info: its size, a name, a value and the entries inside it.
fn node(key: &str, value: &[u8], text: bool, inside: &[Vec<u8>]) -> Vec<u8> {
    let count = if text { value.len() / 2 } else { value.len() };
    let mut out = vec![0, 0];
    out.extend((count as u16).to_le_bytes());
    out.extend((text as u16).to_le_bytes());
    out.extend(wide(key));
    out.resize(out.len().next_multiple_of(4), 0);
    out.extend(value);
    for entry in inside {
        out.resize(out.len().next_multiple_of(4), 0);
        out.extend(entry);
    }
    let size = out.len() as u16;
    out[..2].copy_from_slice(&size.to_le_bytes());
    out
}
fn wide(s: &str) -> Vec<u8> {
    s.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect()
}

/// What Windows shows when you hover over the exe or open its Properties.
fn version(name: &str, number: &str) -> Vec<u8> {
    let n: Vec<u32> = number.split('.').map(|x| x.parse().unwrap()).collect();
    let (high, low) = (n[0] << 16 | n[1], n[2] << 16);
    let fixed = [0xfeef04bd, 0x10000, high, low, high, low, 0x3f, 0, 0x40004, 1, 0, 0, 0];
    let line = |key, value| node(key, &wide(value), true, &[]);
    let lines = [
        line("FileDescription", name),
        line("FileVersion", number),
        line("ProductName", name),
        line("ProductVersion", number),
    ];
    let strings = node("StringFileInfo", &[], true, &[node("040904b0", &[], true, &lines)]);
    let language = node("VarFileInfo", &[], true, &[node("Translation", &[9, 4, 0xb0, 4], false, &[])]);
    node("VS_VERSION_INFO", &fixed.map(u32::to_le_bytes).concat(), false, &[strings, language])
}

fn main() {
    println!("cargo:rerun-if-changed=res");
    println!("cargo:rerun-if-changed=Cargo.toml");
    let mut out = Vec::new();
    add(&mut out, 0, 0, &[]); // every .res file starts with an empty entry

    // Each picture of the icon is an entry of its own, and one more lists them.
    let icon = fs::read("res/app.ico").unwrap();
    let mut list = icon[..6].to_vec();
    for id in 1..=icon[4] as u16 {
        let about = &icon[16 * id as usize - 10..][..16];
        let number = |at: usize| u32::from_le_bytes(about[at..at + 4].try_into().unwrap()) as usize;
        add(&mut out, 3, id, &icon[number(12)..][..number(8)]);
        list.extend(&about[..12]);
        list.extend(id.to_le_bytes());
    }
    add(&mut out, 14, 1, &list);
    if let Ok(manifest) = fs::read("res/app.manifest") {
        add(&mut out, 24, 1, &manifest);
    }

    let about = version(&env::var("CARGO_PKG_DESCRIPTION").unwrap(), &env::var("CARGO_PKG_VERSION").unwrap());
    add(&mut out, 16, 1, &about);

    let file = Path::new(&env::var("OUT_DIR").unwrap()).join("app.res");
    fs::write(&file, out).unwrap();
    println!("cargo:rustc-link-arg-bins={}", file.display());
}
