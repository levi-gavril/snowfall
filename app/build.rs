//! Embeds the Windows resources (icon, manifest, version info) without
//! needing rc.exe: the .res file is written directly and handed to the
//! MSVC linker, which accepts .res inputs natively.

use std::path::PathBuf;

fn main() {
    println!("cargo:rerun-if-changed=../assets/icon/snowfall.ico");
    println!("cargo:rerun-if-changed=build.rs");
    let os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let env = std::env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();
    if os != "windows" || env != "msvc" {
        return;
    }
    let out = PathBuf::from(std::env::var("OUT_DIR").unwrap()).join("snowfall.res");
    let ico = std::fs::read("../assets/icon/snowfall.ico").expect("assets/icon/snowfall.ico");
    let version = std::env::var("CARGO_PKG_VERSION").unwrap();
    std::fs::write(&out, build_res(&ico, &version)).unwrap();
    println!("cargo:rustc-link-arg-bins={}", out.display());
    // We embed our own manifest.
    println!("cargo:rustc-link-arg-bins=/MANIFEST:NO");
}

fn pad4(v: &mut Vec<u8>) {
    while !v.len().is_multiple_of(4) {
        v.push(0);
    }
}

fn u16le(v: &mut Vec<u8>, x: u16) {
    v.extend_from_slice(&x.to_le_bytes());
}
fn u32le(v: &mut Vec<u8>, x: u32) {
    v.extend_from_slice(&x.to_le_bytes());
}

/// One resource entry with ordinal type and name.
fn entry(out: &mut Vec<u8>, ty: u16, id: u16, flags: u16, data: &[u8]) {
    u32le(out, data.len() as u32);
    u32le(out, 32);
    u16le(out, 0xFFFF);
    u16le(out, ty);
    u16le(out, 0xFFFF);
    u16le(out, id);
    u32le(out, 0);
    u16le(out, flags);
    u16le(out, 0x0409);
    u32le(out, 0);
    u32le(out, 0);
    out.extend_from_slice(data);
    pad4(out);
}

fn build_res(ico: &[u8], version: &str) -> Vec<u8> {
    let mut out = Vec::new();
    // Leading empty resource required by the .res format.
    entry(&mut out, 0, 0, 0, &[]);

    // Split the .ico into RT_ICON images plus an RT_GROUP_ICON directory.
    let count = u16::from_le_bytes([ico[4], ico[5]]) as usize;
    let mut group = Vec::new();
    u16le(&mut group, 0);
    u16le(&mut group, 1);
    u16le(&mut group, count as u16);
    for i in 0..count {
        let e = &ico[6 + i * 16..6 + (i + 1) * 16];
        let size = u32::from_le_bytes([e[8], e[9], e[10], e[11]]) as usize;
        let offset = u32::from_le_bytes([e[12], e[13], e[14], e[15]]) as usize;
        let id = (i + 1) as u16;
        entry(&mut out, 3, id, 0x1010, &ico[offset..offset + size]);
        group.extend_from_slice(&e[0..12]);
        u16le(&mut group, id);
    }
    entry(&mut out, 14, 1, 0x1030, &group);

    let manifest = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
  <assemblyIdentity type="win32" name="Snowfall.App" version="{v}.0" processorArchitecture="*"/>
  <description>Snowfall</description>
  <dependency><dependentAssembly><assemblyIdentity type="win32" name="Microsoft.Windows.Common-Controls" version="6.0.0.0" processorArchitecture="*" publicKeyToken="6595b64144ccf1df" language="*"/></dependentAssembly></dependency>
  <trustInfo xmlns="urn:schemas-microsoft-com:asm.v3"><security><requestedPrivileges><requestedExecutionLevel level="asInvoker" uiAccess="false"/></requestedPrivileges></security></trustInfo>
  <compatibility xmlns="urn:schemas-microsoft-com:compatibility.v1"><application><supportedOS Id="{{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}}"/></application></compatibility>
  <application xmlns="urn:schemas-microsoft-com:asm.v3"><windowsSettings>
    <dpiAware xmlns="http://schemas.microsoft.com/SMI/2005/WindowsSettings">true/pm</dpiAware>
    <dpiAwareness xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">PerMonitorV2</dpiAwareness>
    <activeCodePage xmlns="http://schemas.microsoft.com/SMI/2019/WindowsSettings">UTF-8</activeCodePage>
  </windowsSettings></application>
</assembly>
"#,
        v = version
    );
    entry(&mut out, 24, 1, 0x1030, manifest.as_bytes());
    entry(&mut out, 16, 1, 0x0030, &version_info(version));
    out
}

fn wstr(v: &mut Vec<u8>, s: &str) {
    for c in s.encode_utf16() {
        u16le(v, c);
    }
    u16le(v, 0);
}

/// A VS_VERSIONINFO-style block: header, key, padding, value, children.
fn block(key: &str, value: &[u8], value_len: u16, ty: u16, children: &[Vec<u8>]) -> Vec<u8> {
    let mut b = Vec::new();
    u16le(&mut b, 0); // length placeholder
    u16le(&mut b, value_len);
    u16le(&mut b, ty);
    wstr(&mut b, key);
    pad4(&mut b);
    b.extend_from_slice(value);
    pad4(&mut b);
    for c in children {
        b.extend_from_slice(c);
        pad4(&mut b);
    }
    let len = b.len() as u16;
    b[0..2].copy_from_slice(&len.to_le_bytes());
    b
}

fn string(key: &str, val: &str) -> Vec<u8> {
    let mut v = Vec::new();
    wstr(&mut v, val);
    let chars = val.encode_utf16().count() as u16 + 1;
    let mut b = block(key, &v, chars, 1, &[]);
    // Trailing padding is not part of the declared length for the last item.
    while !b.len().is_multiple_of(4) {
        b.push(0);
    }
    b
}

fn version_info(version: &str) -> Vec<u8> {
    let parts: Vec<u32> = version.split('.').map(|p| p.parse().unwrap_or(0)).collect();
    let (ma, mi, pa) = (parts.first().copied().unwrap_or(1), parts.get(1).copied().unwrap_or(0), parts.get(2).copied().unwrap_or(0));
    let ms = (ma << 16) | mi;
    let ls = pa << 16;
    let mut fixed = Vec::new();
    for x in [0xFEEF04BDu32, 0x00010000, ms, ls, ms, ls, 0x3F, 0, 0x40004, 1, 0, 0, 0] {
        u32le(&mut fixed, x);
    }
    let strings = [
        ("CompanyName", "Levi Gavril"),
        ("FileDescription", "Snowfall - interactive winter desktop"),
        ("FileVersion", version),
        ("InternalName", "Snowfall"),
        ("LegalCopyright", "Copyright (c) 2026 Levi Gavril. MIT License"),
        ("OriginalFilename", "Snowfall.exe"),
        ("ProductName", "Snowfall"),
        ("ProductVersion", version),
    ];
    let items: Vec<Vec<u8>> = strings.iter().map(|(k, v)| string(k, v)).collect();
    let table = block("040904B0", &[], 0, 1, &items);
    let sfi = block("StringFileInfo", &[], 0, 1, &[table]);
    let mut tr = Vec::new();
    u32le(&mut tr, 0x04B0_0409);
    let var = block("Translation", &tr, 4, 0, &[]);
    let vfi = block("VarFileInfo", &[], 0, 1, &[var]);
    block("VS_VERSION_INFO", &fixed, 52, 0, &[sfi, vfi])
}
