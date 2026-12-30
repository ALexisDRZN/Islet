//! Quita de la copia temporal de un documento lo que haría que Office se conectara a internet o a un servidor de red al abrirlo:
//! imágenes enlazadas, plantillas remotas, WEBSERVICE… Los hipervínculos normales se conservan. El original no se toca.
use crate::{err::{Fail, Res}, pdf};
use std::{fs, ops::Range, path::Path};

/// Destino que nunca existe: Office muestra el recuadro de «imagen no disponible» sin buscarla fuera.
const NOWHERE: &str = "file:///C:/~islet/no-disponible";
/// Tope por parte ya descomprimida.
const MAX_PART: usize = 256 << 20;

/// Devuelve si cambió algo. Falla si no se puede asegurar que el documento quedó aislado.
pub(crate) fn isolate(copy: &Path) -> Res<bool> {
    let mut b = fs::read(copy)?;
    let changed = if b.starts_with(b"PK") { match rebuild(&b)? { Some(new) => { b = new; true } None => false } }
        else if b.starts_with(b"{\\rt") { patch(&mut b, RTF) }
        else if b.starts_with(&[0xD0, 0xCF, 0x11, 0xE0]) { patch(&mut b, OLE) | unlink(&mut b) }
        // Muchos .xls y .doc «exportados» son en realidad páginas web.
        else { patch(&mut b, HTML) };
    if changed {
        // La copia hereda el atributo de solo lectura del original.
        let mut p = fs::metadata(copy)?.permissions();
        #[allow(clippy::permissions_set_readonly_false)]
        if p.readonly() { p.set_readonly(false); fs::set_permissions(copy, p)?; }
        fs::write(copy, &b)?;
    }
    Ok(changed)
}

// ---------- Cambios de una letra, sin mover nada de sitio ----------

enum When { Always, /** Le sigue una dirección remota. */ Value, /** Hay una dirección remota en los siguientes caracteres. */ Near, /** Atributo de un enlace que no es `<text:a`. */ Object }
/// (texto en minúsculas, letra que se cambia por una `x`, condición)
type Rule = (&'static str, usize, When);
const FIELD: Rule = ("includepicture", 0, When::Near);
const FIELD_TEXT: Rule = ("includetext", 0, When::Near);
const RTF: &[Rule] = &[FIELD, FIELD_TEXT, ("\\*\\template", 3, When::Near), ("\\objautlink", 1, When::Always), ("\\objupdate", 1, When::Always), ("ddeauto", 0, When::Always)];
const OLE: &[Rule] = &[FIELD, FIELD_TEXT, ("ddeauto", 0, When::Always)];
const HTML: &[Rule] = &[FIELD, FIELD_TEXT, ("src=", 0, When::Value), ("background=", 0, When::Value), ("data=", 0, When::Value), ("url(", 0, When::Value), ("@import", 1, When::Near), ("<link", 1, When::Near), ("<base", 1, When::Near)];
const XML: &[Rule] = &[FIELD, FIELD_TEXT, ("src=", 0, When::Value), ("xlink:href=", 7, When::Object), ("webservice(", 0, When::Always), ("_xlfn.image(", 6, When::Always), ("refreshonload=\"1\"", 15, When::Always)];
fn patch(b: &mut [u8], rules: &[Rule]) -> bool {
    let mut hits = Vec::new();
    for step in [1, 2] {
        // `step` 2 = el mismo texto en UTF-16.
        let at = |i: usize| b.get(i).copied().filter(|_| step == 1 || b.get(i + 1) == Some(&0)).unwrap_or(0).to_ascii_lowercase();
        let after = |i: usize, n: usize| -> Vec<u8> { (0..n).map_while(|k| b.get(i + k * step).map(|_| at(i + k * step))).collect() };
        for i in 0..b.len() {
            if step == 2 && b.get(i + 1) != Some(&0) { continue; }
            let c = b[i].to_ascii_lowercase();
            for (word, letter, when) in rules {
                if c != word.as_bytes()[0] || !word.bytes().enumerate().all(|(k, w)| at(i + k * step) == w) { continue; }
                let end = i + word.len() * step;
                let hit = match when {
                    When::Always => true,
                    When::Value => remote(&after(end, 80)),
                    When::Near => { let t = after(end, 200); (0..t.len()).any(|k| (k == 0 || !t[k - 1].is_ascii_alphanumeric()) && remote(&t[k..])) }
                    When::Object => remote(&after(end, 80)) && b[..i].iter().rposition(|&c| c == b'<').is_some_and(|k| !after(k, 7).starts_with(b"<text:a")),
                };
                if hit { hits.push((i + letter * step, if word.as_bytes()[*letter].is_ascii_digit() { b'0' } else { b'x' })); }
            }
        }
    }
    for (i, c) in &hits { b[*i] = *c; }
    !hits.is_empty()
}
/// Imágenes enlazadas de los formatos antiguos: propiedad «nombre de la imagen» (0x0105, compleja) seguida de sus opciones (0x0106),
/// donde el bit 3 pide cargarla del enlace. La ruta va poco después, en UTF-16.
fn unlink(b: &mut [u8]) -> bool {
    let has = |t: &[u8], s: &[u8]| t.windows(s.len()).any(|w| w == s);
    let hits: Vec<usize> = (0..b.len().saturating_sub(12)).filter(|&i| {
        b[i..i + 2] == [5, 0xC1] && b[i + 6..i + 8] == [6, 1] && b[i + 8] & 8 != 0 && b[i + 9..i + 12] == [0; 3] && {
            let t = &b[i + 12..b.len().min(i + 2048)];
            has(t, b":\0/\0/\0") || has(t, b"\\\0\\\0")
        }
    }).map(|i| i + 8).collect();
    for i in &hits { b[*i] = 0; }
    !hits.is_empty()
}
/// ¿Empieza aquí (tras comillas y espacios) una dirección que no es de este disco?
fn remote(t: &[u8]) -> bool {
    let t = t.strip_prefix(b"3d").unwrap_or(t);
    let quoted = t.iter().take_while(|c| matches!(c, b'"' | b'\'' | b' ')).count();
    let t = &t[quoted..];
    if let Some(r) = t.strip_prefix(b"file:") {
        let r = &r[r.iter().take_while(|c| matches!(c, b'/' | b'\\')).count()..];
        return !(r.len() > 1 && r[0].is_ascii_alphabetic() && matches!(r[1], b':' | b'|'));
    }
    [&b"http:"[..], b"https:", b"ftp:", b"&#"].iter().any(|p| t.starts_with(p)) || (quoted > 0 && (t.starts_with(b"//") || t.starts_with(b"\\\\")))
}

// ---------- Paquetes ZIP (docx, xlsx, pptx, odt) ----------

fn n16(b: &[u8], at: usize) -> Option<usize> { Some(u16::from_le_bytes(b.get(at..at + 2)?.try_into().ok()?) as usize) }
fn n32(b: &[u8], at: usize) -> Option<usize> { Some(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?) as usize) }
struct Entry<'a> { /** Ficha en el directorio central. */ head: &'a [u8], name: &'a [u8], method: usize, crc: u32, size: usize, data: &'a [u8] }
fn entries(b: &[u8]) -> Option<Vec<Entry<'_>>> {
    let end = b.windows(4).skip(b.len().saturating_sub(66_000)).rposition(|w| w == b"PK\x05\x06")? + b.len().saturating_sub(66_000);
    let (count, mut at) = (n16(b, end + 10)?, n32(b, end + 16)?);
    let mut all = Vec::new();
    for _ in 0..count {
        let h = b.get(at..)?;
        if !h.starts_with(b"PK\x01\x02") { return None; }
        let (packed, size, name, local) = (n32(h, 20)?, n32(h, 24)?, n16(h, 28)?, n32(h, 42)?);
        // Sin ZIP64 ni entradas cifradas: Office no los usa en documentos normales.
        if [packed, size, local].contains(&(u32::MAX as usize)) || n16(h, 8)? & 1 != 0 || !b.get(local..)?.starts_with(b"PK\x03\x04") { return None; }
        let data = local + 30 + n16(b, local + 26)? + n16(b, local + 28)?;
        all.push(Entry { head: h.get(..46)?, name: h.get(46..46 + name)?, method: n16(h, 10)?, crc: n32(h, 16)? as u32, size, data: b.get(data..data + packed)? });
        at += 46 + name + n16(h, 30)? + n16(h, 32)?;
    }
    Some(all)
}
fn crc(b: &[u8]) -> u32 {
    let table: [u32; 256] = std::array::from_fn(|i| (0..8).fold(i as u32, |c, _| if c & 1 == 1 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 }));
    !b.iter().fold(!0, |c, &x| table[((c ^ x as u32) & 255) as usize] ^ (c >> 8))
}
/// El paquete sin enlaces automáticos, o `None` si ya no tenía.
fn rebuild(b: &[u8]) -> Res<Option<Vec<u8>>> {
    let bad = || Fail::from("El documento está dañado o no es del tipo que indica su nombre.");
    let list = entries(b).ok_or_else(bad)?;
    let mut changed = false;
    let mut new = Vec::with_capacity(list.len());
    for e in &list {
        let name = e.name.to_ascii_lowercase();
        let rels = name.ends_with(b".rels");
        if !rels && ![&b".xml"[..], b".vml", b".htm", b".html"].iter().any(|x| name.ends_with(x)) { new.push(None); continue; }
        if e.size > MAX_PART { return Err("El documento es demasiado grande para convertirlo.".into()); }
        let mut part = match e.method { 0 => e.data.to_vec(), 8 => pdf::inflate(&[&[0x78, 0x01], e.data].concat(), MAX_PART).ok_or_else(bad)?, _ => return Err(bad()) };
        if part.len() != e.size || crc(&part) != e.crc { return Err(bad()); }
        let hit = if rels {
            // Office siempre los escribe en UTF-8.
            let text = String::from_utf8(part).map_err(|_| bad())?;
            if text.contains('\0') { return Err(bad()); }
            let new = relations(&text);
            part = new.as_ref().unwrap_or(&text).as_bytes().to_vec();
            new.is_some()
        } else { patch(&mut part, XML) };
        changed |= hit;
        new.push(hit.then_some(part));
    }
    if !changed { return Ok(None); }
    let (mut out, mut dir) = (Vec::with_capacity(b.len()), Vec::new());
    for (e, part) in list.iter().zip(&new) {
        // Versión, método, fecha, CRC y tamaños; sin los campos extra, que son opcionales.
        let mut h = e.head.to_vec();
        let mut put = |at: usize, v: &[u8]| h[at..at + v.len()].copy_from_slice(v);
        let flags = (n16(e.head, 8).unwrap_or(0) as u16 & !8).to_le_bytes();
        put(8, &flags);
        put(30, &[0; 4]);
        put(42, &(out.len() as u32).to_le_bytes());
        let data = part.as_deref().unwrap_or(e.data);
        if part.is_some() { put(10, &[0, 0]); put(16, &crc(data).to_le_bytes()); put(20, &(data.len() as u32).to_le_bytes()); put(24, &(data.len() as u32).to_le_bytes()); }
        out.extend(b"PK\x03\x04");
        out.extend(&h[6..32]);
        out.extend(e.name);
        out.extend(data);
        dir.extend(h);
        dir.extend(e.name);
    }
    let (at, n) = (out.len() as u32, (list.len() as u16).to_le_bytes());
    out.extend(&dir);
    out.extend(b"PK\x05\x06\0\0\0\0");
    out.extend([n, n].concat());
    out.extend((dir.len() as u32).to_le_bytes());
    out.extend(at.to_le_bytes());
    out.extend([0, 0]);
    Ok(Some(out))
}

/// Cambia el destino de las relaciones externas que Office abre por su cuenta.
fn relations(xml: &str) -> Option<String> {
    let mut out = String::new();
    let mut done = 0;
    let mut at = 0;
    while let Some(i) = xml[at..].find('<').map(|i| i + at) {
        // El final de la etiqueta, sin contar los `>` entre comillas.
        let mut quote = None;
        let end = xml[i..].char_indices().find(|&(_, c)| match quote { Some(q) => { if c == q { quote = None; } false } None => { if matches!(c, '"' | '\'') { quote = Some(c); } c == '>' } }).map_or(xml.len(), |(k, _)| i + k);
        let tag = &xml[i..end];
        at = end;
        let get = |name| attribute(tag, name).map(|r| &tag[r]);
        if !get("TargetMode").is_some_and(|m| m.eq_ignore_ascii_case("External")) || get("Type").is_some_and(|t| t.ends_with("/hyperlink")) { continue; }
        let Some(r) = attribute(tag, "Target") else { continue };
        if local(&tag[r.clone()]) { continue; }
        out.push_str(&xml[done..i + r.start]);
        out.push_str(NOWHERE);
        done = i + r.end;
    }
    (done > 0).then(|| out + &xml[done..])
}
fn attribute(tag: &str, name: &str) -> Option<Range<usize>> {
    tag.match_indices(name).find_map(|(i, _)| {
        if !tag[..i].ends_with(|c: char| c.is_whitespace()) { return None; }
        let rest = tag[i + name.len()..].trim_start().strip_prefix('=')?.trim_start();
        let quote = rest.chars().next().filter(|c| matches!(c, '"' | '\''))?;
        let from = tag.len() - rest.len() + 1;
        Some(from..from + tag[from..].find(quote)?)
    })
}
/// Ruta de este disco o relativa al documento. Ante la duda, no.
fn local(target: &str) -> bool {
    if target.contains("&#") { return false; }
    let t = target.trim().to_lowercase();
    let t = t.strip_prefix("file:///").unwrap_or(&t);
    let b = t.as_bytes();
    let drive = b.len() > 2 && b[0].is_ascii_alphabetic() && b[1] == b':' && matches!(b[2], b'/' | b'\\');
    drive || !(t.contains(':') || t.starts_with(['/', '\\']))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn patched(s: &str, rules: &[Rule]) -> String { let mut b = s.as_bytes().to_vec(); patch(&mut b, rules); String::from_utf8(b).unwrap() }
    #[test]
    fn relaciones() {
        let r = |ty: &str, target: &str, mode: &str| format!(r#"<Relationship Id="r1" Type="http://x/relationships/{ty}" Target="{target}"{mode}/>"#);
        let ext = r#" TargetMode="External""#;
        for t in ["http://a.b/i.png", "https://a.b/i.png", r"\\equipo\c\i.png", "//equipo/i.png", "file://equipo/i.png", "file:////equipo/i.png", "&#104;ttp://a/i.png", "mhtml:http://a!x", r"file:///\\equipo\i.png"] {
            let new = relations(&r("image", t, ext)).unwrap_or_else(|| panic!("{t}"));
            assert_eq!(new, r("image", NOWHERE, ext));
        }
        for t in ["file:///C:/fotos/i.png", r"C:\fotos\i.png", "../i.png", "i.png"] { assert_eq!(relations(&r("image", t, ext)), None, "{t}"); }
        assert_eq!(relations(&r("hyperlink", "https://a.b/", ext)), None);
        assert_eq!(relations(&r("image", "media/image1.png", "")), None);
        // Comillas simples, espacios y otro orden.
        assert!(relations("<x:Relationship TargetMode = 'External'\n Target = 'http://a/>b' Type='t'/>").unwrap().contains(NOWHERE));
        assert_eq!(relations("<a Target=\"x"), None);
    }
    #[test]
    fn marcado_y_campos() {
        assert_eq!(patched(r#"<img SRC="http://a/b"> <img src='c.png'> <a href="http://a">"#, HTML), r#"<img xRC="http://a/b"> <img src='c.png'> <a href="http://a">"#);
        assert_eq!(patched("src=3D\"//eq/b\" src=\"file:///C:/x.png\" src=\"file://eq/x.png\"", HTML), "xrc=3D\"//eq/b\" src=\"file:///C:/x.png\" xrc=\"file://eq/x.png\"");
        assert_eq!(patched(r#"<draw:image xlink:href="http://a/b"/><text:a xlink:href="http://a/b">"#, XML), r#"<draw:image xlink:hxef="http://a/b"/><text:a xlink:href="http://a/b">"#);
        assert_eq!(patched("<f>_xlfn.WEBSERVICE(A1)</f> refreshOnLoad=\"1\"", XML), "<f>_xlfn.xEBSERVICE(A1)</f> refreshOnLoad=\"0\"");
        assert_eq!(patched(r#"{\*\template http://a/b.dot}{INCLUDEPICTURE "https://a/b" \d}"#, RTF), r#"{\*\xemplate http://a/b.dot}{xNCLUDEPICTURE "https://a/b" \d}"#);
        assert_eq!(patched(r#"{\*\template C:\\a.dot} INCLUDEPICTURE "C:\\b.png""#, RTF), r#"{\*\template C:\\a.dot} INCLUDEPICTURE "C:\\b.png""#);
        let wide = |s: &str| s.encode_utf16().flat_map(u16::to_le_bytes).collect::<Vec<_>>();
        let mut b = [vec![7], wide("INCLUDEPICTURE \"http://a\"")].concat();
        assert!(patch(&mut b, OLE));
        assert_eq!(b, [vec![7], wide("xNCLUDEPICTURE \"http://a\"")].concat());
    }
    #[test]
    fn imagen_enlazada_antigua() {
        let art = |flags: u8, path: &str| [&[5, 0xC1, 8, 0, 0, 0, 6, 1, flags, 0, 0, 0, 0xBF, 1, 0, 0, 2, 0][..], &path.encode_utf16().flat_map(u16::to_le_bytes).collect::<Vec<_>>()].concat();
        for (flags, path, want) in [(14, "http://a/b.png", 0), (9, r"\\eq\b.png", 0), (9, r"C:\b.png", 9), (2, "http://a/b.png", 2)] {
            let mut b = art(flags, path);
            assert_eq!(unlink(&mut b), want == 0, "{path}");
            assert_eq!(b, art(want, path));
        }
    }
    #[test]
    fn paquete() {
        // ZIP mínimo con dos entradas sin comprimir.
        let zip = |parts: &[(&str, &str)]| {
            let (mut out, mut dir) = (Vec::new(), Vec::new());
            for (n, d) in parts {
                let at = out.len() as u32;
                let mut common = vec![20, 0, 0, 0, 0, 0, 0, 0, 0, 0];
                common.extend(crc(d.as_bytes()).to_le_bytes());
                for x in [d.len(), d.len()] { common.extend((x as u32).to_le_bytes()); }
                common.extend((n.len() as u32).to_le_bytes());
                out.extend(b"PK\x03\x04"); out.extend(&common); out.extend(n.as_bytes()); out.extend(d.as_bytes());
                dir.extend(b"PK\x01\x02\x14\0"); dir.extend(&common); dir.extend([0; 10]); dir.extend(at.to_le_bytes()); dir.extend(n.as_bytes());
            }
            let at = out.len() as u32;
            out.extend(&dir); out.extend(b"PK\x05\x06\0\0\0\0"); out.extend([parts.len() as u8, 0, parts.len() as u8, 0]);
            out.extend((dir.len() as u32).to_le_bytes()); out.extend(at.to_le_bytes()); out.extend([0, 0]);
            out
        };
        assert_eq!(crc(b"123456789"), 0xCBF4_3926);
        let rel = r#"<Relationship Type="x/image" Target="http://a/b" TargetMode="External"/>"#;
        let b = zip(&[("word/document.xml", "<w/>"), ("word/_rels/document.xml.rels", rel), ("media/a.png", "PNG")]);
        let new = rebuild(&b).unwrap().unwrap();
        let list = entries(&new).unwrap();
        assert_eq!(list.len(), 3);
        assert!(list[1].data == rel.replace("http://a/b", NOWHERE).as_bytes() && list[1].crc == crc(list[1].data) && list[2].data == b"PNG");
        assert_eq!(rebuild(&new).unwrap(), None);
        for n in 0..b.len() { let _ = rebuild(&b[..n]); }
        for i in 0..b.len() { let mut m = b.clone(); m[i] ^= 0xFF; let _ = rebuild(&m); }
    }
}
