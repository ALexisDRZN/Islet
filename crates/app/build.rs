//! Arma un archivo .res (icono, manifiesto y versión) a mano: así no hace falta otro crate ni rc.exe.
use std::{env, fs, path::Path};

const SIZES: [u32; 8] = [16, 20, 24, 32, 40, 48, 64, 256];

const MANIFEST: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
  <assemblyIdentity type="win32" name="Islet" version="0.1.0.0"/>
  <dependency><dependentAssembly>
    <assemblyIdentity type="win32" name="Microsoft.Windows.Common-Controls" version="6.0.0.0" processorArchitecture="*" publicKeyToken="6595b64144ccf1df" language="*"/>
  </dependentAssembly></dependency>
  <trustInfo xmlns="urn:schemas-microsoft-com:asm.v3"><security><requestedPrivileges>
    <requestedExecutionLevel level="asInvoker" uiAccess="false"/>
  </requestedPrivileges></security></trustInfo>
  <compatibility xmlns="urn:schemas-microsoft-com:compatibility.v1"><application>
    <supportedOS Id="{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}"/>
  </application></compatibility>
  <application xmlns="urn:schemas-microsoft-com:asm.v3"><windowsSettings>
    <dpiAware xmlns="http://schemas.microsoft.com/SMI/2005/WindowsSettings">true/pm</dpiAware>
    <dpiAwareness xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">PerMonitorV2</dpiAwareness>
    <longPathAware xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">true</longPathAware>
  </windowsSettings></application>
</assembly>
"#;

/// Un recurso con tipo y nombre numéricos.
fn entry(out: &mut Vec<u8>, kind: u16, name: u16, lang: u16, data: &[u8]) {
    let w = |o: &mut Vec<u8>, v: u16| o.extend(v.to_le_bytes());
    let d = |o: &mut Vec<u8>, v: u32| o.extend(v.to_le_bytes());
    d(out, data.len() as u32);
    d(out, 32);
    for v in [0xFFFF, kind, 0xFFFF, name] {
        w(out, v);
    }
    d(out, 0);
    w(out, 0x1030);
    w(out, lang);
    d(out, 0);
    d(out, 0);
    out.extend(data);
    out.resize(out.len().next_multiple_of(4), 0);
}

/// Nodo de VERSIONINFO: longitud, largo del valor, tipo, clave UTF-16 y contenido alineado a 4.
fn node(key: &str, text: bool, value: &[u8], value_len: u16, children: &[Vec<u8>]) -> Vec<u8> {
    let mut b = vec![0, 0];
    b.extend(value_len.to_le_bytes());
    b.extend((text as u16).to_le_bytes());
    b.extend(key.encode_utf16().chain([0]).flat_map(u16::to_le_bytes));
    b.resize(b.len().next_multiple_of(4), 0);
    b.extend(value);
    for c in children {
        b.resize(b.len().next_multiple_of(4), 0);
        b.extend(c);
    }
    let n = b.len() as u16;
    b[..2].copy_from_slice(&n.to_le_bytes());
    b
}
fn version() -> Vec<u8> {
    let v: Vec<u16> = env!("CARGO_PKG_VERSION").split('.').map(|n| n.parse().unwrap_or(0)).chain([0, 0, 0, 0]).take(4).collect();
    let (hi, lo) = ((v[0] as u32) << 16 | v[1] as u32, (v[2] as u32) << 16 | v[3] as u32);
    let fixed: Vec<u8> = [0xFEEF04BDu32, 0x10000, hi, lo, hi, lo, 0x3F, 0, 0x40004, 1, 0, 0, 0].iter().flat_map(|n| n.to_le_bytes()).collect();
    let s = |k: &str, v: &str| {
        let u: Vec<u8> = v.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect();
        node(k, true, &u, (u.len() / 2) as u16, &[])
    };
    let full = env!("CARGO_PKG_VERSION");
    let table = node("080A04B0", true, &[], 0, &[s("FileDescription", "Islet"), s("ProductName", "Islet"), s("FileVersion", full), s("ProductVersion", full), s("OriginalFilename", "islet.exe"), s("InternalName", "islet")]);
    let tr = node("Translation", false, &[0x0A, 0x08, 0xB0, 0x04], 4, &[]);
    node("VS_VERSION_INFO", false, &fixed, fixed.len() as u16, &[node("StringFileInfo", true, &[], 0, &[table]), node("VarFileInfo", true, &[], 0, &[tr])])
}

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=assets");
    if env::var("CARGO_CFG_TARGET_ENV").as_deref() != Ok("msvc") {
        return;
    }
    let mut res = Vec::new();
    // Encabezado vacío que distingue a los .res de 32 bits.
    for v in [0u32, 0x20, 0xFFFF, 0xFFFF, 0, 0, 0, 0] {
        res.extend(v.to_le_bytes());
    }
    let mut group: Vec<u8> = [0u16, 1].iter().flat_map(|v| v.to_le_bytes()).collect();
    let mut dir = Vec::new();
    let mut n = 0u16;
    for s in SIZES {
        let Ok(png) = fs::read(format!("assets/icono-{s}.png")) else { continue };
        n += 1;
        entry(&mut res, 3, n, 0, &png);
        dir.extend([s as u8, s as u8, 0, 0, 1, 0, 32, 0]);
        dir.extend((png.len() as u32).to_le_bytes());
        dir.extend(n.to_le_bytes());
    }
    if n > 0 {
        group.extend(n.to_le_bytes());
        group.extend(dir);
        entry(&mut res, 14, 1, 0, &group);
    }
    entry(&mut res, 24, 1, 0, MANIFEST.as_bytes());
    entry(&mut res, 16, 1, 0x080A, &version());
    let out = Path::new(&env::var("OUT_DIR").expect("OUT_DIR")).join("islet.res");
    fs::write(&out, res).expect("islet.res");
    println!("cargo:rustc-link-arg-bins={}", out.display());
}
