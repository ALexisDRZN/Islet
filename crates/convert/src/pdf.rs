//! Unir y separar PDF con lopdf, copiando solo los objetos que usa cada página.
use crate::{err::{Ctx, Res}, imgpdf, out::{self, parallel, Work}, targets::{self, Kind}};
use lopdf::{dictionary, Dictionary, Document, Object, ObjectId, Permissions, Writer};
use std::{collections::{HashMap, HashSet}, fs::File, io::{BufWriter, Write}, path::{Path, PathBuf}};

/// Abre un PDF; `need` son los permisos que el autor debe haber concedido si lo protegió.
pub(crate) fn load(path: &Path, need: Permissions) -> Res<Document> {
    let mut doc = Document::load(path)?;
    if let Ok(Object::Dictionary(e)) = doc.trailer.get(b"Encrypt") { if let Some(fixed) = indirect_encrypt(std::fs::read(path)?, &doc, e.clone())? { doc = Document::load_mem(&fixed)?; } }
    if doc.trailer.has(b"Encrypt") && doc.encryption_state.is_none() { return Err(lopdf::Error::InvalidPassword.into()); }
    if let Some(s) = &doc.encryption_state {
        if !s.permissions().intersects(need) { return Err("El autor de este PDF no permite copiar ni reorganizar su contenido.".into()); }
    }
    if doc.get_pages().is_empty() { return Err("El PDF no tiene páginas legibles.".into()); }
    Ok(doc)
}

/// lopdf solo entiende /Encrypt como referencia, pero algunos programas (MuPDF) lo escriben dentro del tráiler.
/// Añade en memoria una revisión que lo convierte en objeto.
fn indirect_encrypt(mut file: Vec<u8>, doc: &Document, encrypt: Dictionary) -> Res<Option<Vec<u8>>> {
    let Some(prev) = file.windows(9).rposition(|w| w == b"startxref").and_then(|i| {
        let digits: String = file[i + 9..].iter().map(|&b| b as char).skip_while(|c| c.is_whitespace()).take_while(char::is_ascii_digit).collect();
        digits.parse::<i64>().ok()
    }) else { return Ok(None) };
    let Some(id) = doc.trailer.get(b"Size").and_then(Object::as_i64).ok().and_then(|n| u32::try_from(n).ok()).map(|n| n.max(doc.max_id.saturating_add(1))) else { return Ok(None) };
    file.push(b'\n');
    let at = file.len();
    writeln!(file, "{id} 0 obj")?;
    Writer::write_object(&mut file, &Object::Dictionary(encrypt))?;
    let xref = file.len() + 8;
    write!(file, "\nendobj\nxref\n{id} 1\n{at:010} 00000 n \ntrailer\n")?;
    let mut t = dictionary! { "Size" => id as i64 + 1, "Prev" => prev, "Encrypt" => Object::Reference((id, 0)) };
    for k in ["Root", "ID", "Info"] { if let Ok(v) = doc.trailer.get(k.as_bytes()) { t.set(k, v.clone()); } }
    Writer::write_object(&mut file, &Object::Dictionary(t))?;
    write!(file, "\nstartxref\n{xref}\n%%EOF\n")?;
    Ok(Some(file))
}

/// Descomprime un flujo zlib suelto, con tope.
pub(crate) fn inflate(z: &[u8], max: usize) -> Option<Vec<u8>> {
    lopdf::Stream::new(dictionary! { "Filter" => "FlateDecode" }, z.to_vec()).decompressed_content_with_limit(max).ok()
}

/// Atributo heredable (MediaBox, Resources…): sube por /Parent sin perderse en ciclos.
pub(crate) fn inherited(doc: &Document, page: ObjectId, key: &[u8]) -> Option<Object> {
    let mut at = page;
    for _ in 0..64 {
        let d = doc.get_dictionary(at).ok()?;
        if let Ok(v) = d.get(key) { if doc.dereference(v).is_ok_and(|(_, o)| !o.is_null()) { return Some(v.clone()); } }
        at = d.get(b"Parent").ok()?.as_reference().ok()?;
    }
    None
}

/// Copia páginas de `src` a `dst` con todo lo que alcanzan. `take` entrega cada objeto una sola vez.
fn copy_pages(pages: &[ObjectId], attrs: Vec<Dictionary>, dst: &mut Document, parent: ObjectId, map: &mut HashMap<ObjectId, ObjectId>, take: &mut dyn FnMut(ObjectId) -> Option<Object>) -> Res<Vec<ObjectId>> {
    let mut ids = Vec::with_capacity(pages.len());
    for p in pages { let id = dst.try_new_object_id()?; map.insert(*p, id); ids.push(id); }
    let mut queue: Vec<(ObjectId, Object)> = Vec::new();
    for (id, mut page) in ids.iter().zip(attrs) {
        // Un /Parent, un hilo de lectura o la estructura de etiquetas arrastrarían el documento entero.
        for k in ["Parent", "StructParents", "B"] { page.remove(k.as_bytes()); }
        let mut o = Object::Dictionary(page);
        remap(&mut o, dst, map, take, &mut queue)?;
        if let Object::Dictionary(d) = &mut o { d.set("Parent", parent); }
        dst.objects.insert(*id, o);
    }
    while let Some((id, mut o)) = queue.pop() {
        remap(&mut o, dst, map, take, &mut queue)?;
        dst.objects.insert(id, o);
    }
    Ok(ids)
}
fn remap(o: &mut Object, dst: &mut Document, map: &mut HashMap<ObjectId, ObjectId>, take: &mut dyn FnMut(ObjectId) -> Option<Object>, queue: &mut Vec<(ObjectId, Object)>) -> Res<()> {
    match o {
        Object::Reference(old) => {
            if let Some(new) = map.get(old) { *o = Object::Reference(*new); return Ok(()); }
            // Enlaces a páginas que no van en el resultado: se anulan.
            match take(*old).filter(|t| !matches!(t.type_name(), Ok(b"Page" | b"Pages" | b"Catalog" | b"StructElem" | b"StructTreeRoot"))) {
                Some(target) => {
                    let id = dst.try_new_object_id()?;
                    map.insert(*old, id);
                    queue.push((id, target));
                    *o = Object::Reference(id);
                }
                None => *o = Object::Null,
            }
        }
        Object::Array(a) => for x in a { remap(x, dst, map, take, queue)?; },
        Object::Dictionary(d) => for (_, x) in d.iter_mut() { remap(x, dst, map, take, queue)?; },
        Object::Stream(s) => for (_, x) in s.dict.iter_mut() { remap(x, dst, map, take, queue)?; },
        _ => {}
    }
    Ok(())
}
fn page_attrs(doc: &Document, id: ObjectId) -> Res<Dictionary> {
    let mut d = doc.get_dictionary(id)?.clone();
    for k in ["MediaBox", "CropBox", "Resources", "Rotate"] { if let Some(v) = inherited(doc, id, k.as_bytes()) { d.set(k, v); } }
    if !d.has(b"MediaBox") { d.set("MediaBox", vec![0.into(), 0.into(), 612.into(), 792.into()]); }
    if !d.has(b"Resources") { d.set("Resources", Dictionary::new()); }
    Ok(d)
}
/// Capas del documento: (todas, apagadas). Sin esto, las capas ocultas aparecerían en el resultado.
fn layers(doc: &Document) -> (Vec<ObjectId>, Vec<ObjectId>) {
    let refs = |d: &Dictionary, k: &[u8]| -> Vec<ObjectId> {
        d.get_deref(k, doc).and_then(Object::as_array).map(|a| a.iter().filter_map(|o| o.as_reference().ok()).collect()).unwrap_or_default()
    };
    let Ok(props) = doc.catalog().and_then(|c| c.get_deref(b"OCProperties", doc)).and_then(Object::as_dict) else { return Default::default() };
    let all = refs(props, b"OCGs");
    let off = props.get_deref(b"D", doc).and_then(Object::as_dict).map(|d| {
        if d.get(b"BaseState").and_then(Object::as_name).is_ok_and(|n| n == b"OFF") {
            let on = refs(d, b"ON");
            all.iter().copied().filter(|o| !on.contains(o)).collect()
        } else { refs(d, b"OFF") }
    }).unwrap_or_default();
    (all, off)
}

struct Builder { doc: Document, pages: ObjectId, kids: Vec<Object>, layers: Vec<Object>, off: Vec<Object> }
impl Builder {
    fn new() -> Self {
        let mut doc = Document::with_version("1.7");
        let pages = doc.new_object_id();
        Self { doc, pages, kids: Vec::new(), layers: Vec::new(), off: Vec::new() }
    }
    fn add(&mut self, pages: &[ObjectId], attrs: Vec<Dictionary>, (all, off): (Vec<ObjectId>, Vec<ObjectId>), take: &mut dyn FnMut(ObjectId) -> Option<Object>) -> Res<()> {
        let mut map = HashMap::new();
        self.kids.extend(copy_pages(pages, attrs, &mut self.doc, self.pages, &mut map, take)?.into_iter().map(Object::Reference));
        let mapped = |v: Vec<ObjectId>| v.into_iter().filter_map(|o| map.get(&o).map(|n| Object::Reference(*n))).collect::<Vec<_>>();
        self.layers.extend(mapped(all));
        self.off.extend(mapped(off));
        Ok(())
    }
    fn save(mut self, to: &Path) -> Res<()> {
        let n = self.kids.len() as i64;
        self.doc.objects.insert(self.pages, dictionary! { "Type" => "Pages", "Kids" => self.kids, "Count" => n }.into());
        let mut catalog = dictionary! { "Type" => "Catalog", "Pages" => self.pages };
        if !self.layers.is_empty() { catalog.set("OCProperties", dictionary! { "OCGs" => self.layers.clone(), "D" => dictionary! { "Order" => self.layers, "OFF" => self.off } }); }
        let root = self.doc.add_object(catalog);
        self.doc.trailer.set("Root", root);
        let mut w = BufWriter::with_capacity(1 << 20, File::create(to)?);
        self.doc.save_to(&mut w)?;
        w.flush()?;
        Ok(())
    }
}

/// Une imágenes y PDF en el orden dado.
pub(crate) fn merge(files: &[PathBuf], to: &Path, tmp: &Path, ctx: &Ctx) -> Res<()> {
    let is_pdf = |f: &PathBuf| targets::kind(f) == Some(Kind::Pdf);
    if !files.iter().any(is_pdf) { return imgpdf::create(files, to, tmp, ctx); }
    let mut b = Builder::new();
    let total = files.len() as f32;
    let mut done = 0;
    // Las imágenes seguidas se preparan juntas.
    for run in files.chunk_by(|a, b| !is_pdf(a) && !is_pdf(b)) {
        let (from, upto) = (0.9 * done as f32 / total, 0.9 * (done + run.len()) as f32 / total);
        let path = if is_pdf(&run[0]) { run[0].clone() } else {
            let p = tmp.join(format!("imagenes-{done}.pdf"));
            let sub = tmp.join(format!("partes-{done}"));
            std::fs::create_dir(&sub)?;
            ctx.part(from, upto, |c| imgpdf::create(run, &p, &sub, c))?;
            p
        };
        let mut doc = load(&path, Permissions::MODIFIABLE | Permissions::ASSEMBLABLE).map_err(|e| e.of(&path))?;
        let pages: Vec<ObjectId> = doc.get_pages().into_values().collect();
        let attrs = pages.iter().map(|p| page_attrs(&doc, *p)).collect::<Res<Vec<_>>>()?;
        let l = layers(&doc);
        b.add(&pages, attrs, l, &mut |id| doc.objects.remove(&id))?;
        done += run.len();
        ctx.progress(upto)?;
    }
    b.save(to)?;
    ctx.progress(1.0)
}

/// Copia sin cifrar de un PDF que se abre sin contraseña, solo para dibujarlo: Windows no entiende algunos cifrados.
pub(crate) fn plain(file: &Path, to: &Path) -> Res<()> {
    let mut doc = load(file, Permissions::all())?;
    let pages: Vec<ObjectId> = doc.get_pages().into_values().collect();
    let attrs = pages.iter().map(|p| page_attrs(&doc, *p)).collect::<Res<Vec<_>>>()?;
    let mut b = Builder::new();
    let l = layers(&doc);
    b.add(&pages, attrs, l, &mut |id| doc.objects.remove(&id))?;
    b.save(to)
}

/// Un PDF por página dentro de `dir`.
pub(crate) fn split(file: &Path, work: &Work, dir: &str, ctx: &Ctx) -> Res<()> {
    let doc = load(file, Permissions::MODIFIABLE | Permissions::ASSEMBLABLE)?;
    let pages: Vec<ObjectId> = doc.get_pages().into_values().collect();
    if pages.len() < 2 { return Err("El PDF tiene una sola página: no hay nada que separar.".into()); }
    let unique: HashSet<_> = pages.iter().collect();
    if unique.len() != pages.len() { return Err("El PDF está dañado o no se puede leer.".into()); }
    std::fs::create_dir(work.path(dir))?;
    let (l, stem, done) = (layers(&doc), out::stem(file), std::sync::atomic::AtomicUsize::new(0));
    parallel(pages.len(), 4, || Ok(()), |_, i| {
        let mut b = Builder::new();
        b.add(&pages[i..=i], vec![page_attrs(&doc, pages[i])?], l.clone(), &mut |id| doc.objects.get(&id).cloned())?;
        b.save(&work.path(dir).join(page_name(&stem, "pdf", i, pages.len())))?;
        ctx.progress((done.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1) as f32 / pages.len() as f32)
    })?;
    Ok(())
}
pub(crate) fn page_name(stem: &str, ext: &str, i: usize, n: usize) -> String {
    out::numbered(&format!("{} - {:0w$}", stem.chars().take(150).collect::<String>(), i + 1, w = n.to_string().len().max(2)), ext, 1)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::err::test_ctx;
    use lopdf::{encryption::crypt_filters::Aes128CryptFilter, EncryptionState, EncryptionVersion, Stream};
    use std::{collections::BTreeMap, sync::Arc};

    /// PDF de prueba con MediaBox y fuentes heredados y texto por página.
    pub(crate) fn sample(texts: &[&str]) -> Document {
        let mut d = Document::with_version("1.5");
        let pages = d.new_object_id();
        let font = d.add_object(dictionary! { "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica", "Encoding" => "WinAnsiEncoding" });
        let kids: Vec<Object> = texts.iter().map(|t| {
            let c = d.add_object(Stream::new(Dictionary::new(), t.as_bytes().to_vec()));
            d.add_object(dictionary! { "Type" => "Page", "Parent" => pages, "Contents" => c }).into()
        }).collect();
        d.objects.insert(pages, dictionary! { "Type" => "Pages", "Count" => kids.len() as i64, "Kids" => kids, "MediaBox" => vec![0.into(), 0.into(), 300.into(), 200.into()], "Resources" => dictionary! { "Font" => dictionary! { "F1" => font } } }.into());
        let root = d.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages });
        d.trailer.set("Root", root);
        d.trailer.set("ID", vec![Object::string_literal("0123456789abcdef"), Object::string_literal("0123456789abcdef")]);
        d
    }
    fn folder(name: &str) -> PathBuf { let d = std::env::temp_dir().join(format!("islet-{name}-{}", std::process::id())); std::fs::create_dir_all(&d).unwrap(); d }
    pub(crate) fn text(s: &str) -> String { format!("BT /F1 24 Tf 20 100 Td ({s}) Tj ET") }

    #[test]
    fn une_y_separa() {
        let dir = folder("pdf");
        let (a, b, out) = (dir.join("a.pdf"), dir.join("b.pdf"), dir.join("ab.pdf"));
        sample(&[&text("Uno"), &text("Dos")]).save(&a).unwrap();
        sample(&[&text("Tres")]).save(&b).unwrap();
        test_ctx(&Default::default(), |c| {
            merge(&[a.clone(), b, a.clone()], &out, &dir, c).unwrap();
            let d = Document::load(&out).unwrap();
            assert_eq!(d.get_pages().len(), 5);
            for p in d.get_pages().into_values() { assert!(d.get_dictionary(p).unwrap().has(b"MediaBox")); }
            let w = Work::new(&dir).unwrap();
            split(&out, &w, "p", c).unwrap();
            let third = Document::load(w.path("p").join("ab - 03.pdf")).unwrap();
            assert_eq!(third.get_pages().len(), 1);
            assert_eq!(third.extract_text(&[1]).unwrap().trim(), "Tres");
            // No arrastra las otras páginas.
            assert!(third.objects.len() <= 6, "{}", third.objects.len());
        });
        std::fs::remove_dir_all(dir).unwrap();
    }
    /// Archivos estropeados al azar (semilla fija) no deben provocar un pánico: con `panic = "abort"` cerraría la isla.
    /// `ISLET_BASURA=<carpeta con PDF>` y `ISLET_VUELTAS=<n>` permiten una pasada larga.
    #[test]
    fn basura_no_rompe() {
        let dir = folder("basura");
        let mut seeds = vec![{ let mut b = Vec::new(); sample(&[&text("Uno"), &text("Dos")]).save_to(&mut b).unwrap(); b }];
        if let Some(d) = std::env::var_os("ISLET_BASURA") { seeds.extend(std::fs::read_dir(d).unwrap().flatten().filter(|e| e.path().extension().is_some_and(|x| x == "pdf")).map(|e| std::fs::read(e.path()).unwrap())); }
        let rounds: u64 = std::env::var("ISLET_VUELTAS").ok().and_then(|v| v.parse().ok()).unwrap_or(150);
        let mut x = 0x9E37_79B9_7F4A_7C15u64;
        let mut rnd = move |n: usize| { x ^= x << 13; x ^= x >> 7; x ^= x << 17; (x % n.max(1) as u64) as usize };
        let (p, out) = (dir.join("x.pdf"), dir.join("y"));
        test_ctx(&Default::default(), |c| for i in 0..rounds {
            let mut b = seeds[i as usize % seeds.len()].clone();
            for _ in 0..1 + rnd(6) {
                let at = rnd(b.len());
                match rnd(5) {
                    0 => b[at] = rnd(256) as u8,
                    1 => b[at] = b"0123456789<>[]()/ -"[rnd(19)],
                    2 => { let n = rnd(40).min(b.len() - at); b.drain(at..at + n); }
                    3 => { let from = rnd(b.len()); let s = b[from..(from + rnd(60)).min(b.len())].to_vec(); b.splice(at..at, s); }
                    _ => { let n = b.len() - rnd(b.len() / 8 + 1); b.truncate(n.max(20)); }
                }
            }
            std::fs::write(&p, &b).unwrap();
            let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let _ = crate::pdftext::extract(&p, &out, c);
                let _ = merge(&[p.clone(), p.clone()], &out, &dir, c);
                let w = Work::new(&dir).unwrap();
                let _ = split(&p, &w, "p", c);
            }));
            if r.is_err() { let keep = std::env::temp_dir().join(format!("islet-basura-{i}.pdf")); std::fs::write(&keep, &b).unwrap(); panic!("pánico con {}", keep.display()); }
        });
        std::fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn respeta_contrasena_y_permisos() {
        let dir = folder("cif");
        let locked = |user: &str, permissions, name: &str| {
            let mut d = sample(&[&text("Secreto")]);
            let filter: Arc<dyn lopdf::encryption::crypt_filters::CryptFilter> = Arc::new(Aes128CryptFilter);
            let state = EncryptionState::try_from(EncryptionVersion::V4 { document: &d, encrypt_metadata: true, crypt_filters: BTreeMap::from([(b"StdCF".to_vec(), filter)]), stream_filter: b"StdCF".to_vec(), string_filter: b"StdCF".to_vec(), owner_password: "dueño", user_password: user, permissions }).unwrap();
            d.encrypt(&state).unwrap();
            let p = dir.join(name);
            d.save(&p).unwrap();
            p
        };
        let need = Permissions::ASSEMBLABLE;
        let msg = |r: Res<Document>| match r { Err(crate::err::Fail::Msg(m)) => m, _ => panic!("debía fallar") };
        assert!(msg(load(&locked("clave", Permissions::all(), "1.pdf"), need)).contains("contraseña"));
        assert!(msg(load(&locked("", Permissions::PRINTABLE, "2.pdf"), need)).contains("no permite"));
        let open = locked("", Permissions::all(), "3.pdf");
        assert!(load(&open, need).is_ok());
        // La misma protección con /Encrypt escrito dentro del tráiler.
        let mut raw = std::fs::read(&open).unwrap();
        let d = Document::load(&open).unwrap();
        let state = d.encryption_state.as_ref().unwrap();
        let mut dict = Vec::new();
        Writer::write_object(&mut dict, &Object::Dictionary(state.encode().unwrap())).unwrap();
        let text = String::from_utf8_lossy(&raw).into_owned();
        let from = raw.windows(8).rposition(|w| w == b"/Encrypt").unwrap() + 8;
        let len = text[text.rfind("/Encrypt").unwrap() + 8..].find('R').unwrap() + 1;
        raw.splice(from..from + len, dict);
        let direct = dir.join("4.pdf");
        std::fs::write(&direct, raw).unwrap();
        assert!(matches!(Document::load(&direct).unwrap().trailer.get(b"Encrypt"), Ok(Object::Dictionary(_))));
        assert_eq!(load(&direct, need).unwrap().extract_text(&[1]).unwrap().trim(), "Secreto");
        std::fs::remove_dir_all(dir).unwrap();
    }
}
