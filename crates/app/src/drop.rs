//! Soltar archivos en la isla y arrastrarlos hacia afuera (OLE).
use crate::window::{post, Input};
use std::{cell::Cell, sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed}, ffi::OsString, os::windows::ffi::{OsStrExt, OsStringExt}, path::PathBuf};
use windows::core::{implement_decl, Ref, Result, PCWSTR};
use windows::Win32::Foundation::{HWND, POINTL, S_OK};
use windows::Win32::System::{Com::*, Ole::*, SystemServices::MODIFIERKEYS_FLAGS};
use windows::Win32::UI::Shell::{BHID_DataObject, Common::ITEMIDLIST, DragQueryFileW, IShellItemArray, SHCreateShellItemArrayFromIDLists, SHDoDragDrop, SHParseDisplayName, HDROP};

thread_local! {
    /// Lo que sale del estante no debe volver a entrar.
    static OWN: Cell<bool> = const { Cell::new(false) };
}

#[derive(Default)]
struct Target {
    accept: AtomicBool,
    /// Dónde estaba el puntero la última vez: OLE repite el aviso aunque no se mueva.
    at: AtomicU64,
}
implement_decl! { impl Target as Target_Impl: [IDropTarget] }

fn format() -> FORMATETC {
    FORMATETC { cfFormat: CF_HDROP.0, ptd: std::ptr::null_mut(), dwAspect: DVASPECT_CONTENT.0, lindex: -1, tymed: TYMED_HGLOBAL.0 as u32 }
}
impl Target {
    fn answer(&self, effect: *mut DROPEFFECT) {
        if effect.is_null() {
            return;
        }
        // Nunca "mover": el origen borraría el archivo y el estante solo guarda la ruta.
        unsafe {
            let ok = *effect;
            *effect = match self.accept.load(Relaxed) {
                true if ok.contains(DROPEFFECT_COPY) => DROPEFFECT_COPY,
                true if ok.contains(DROPEFFECT_LINK) => DROPEFFECT_LINK,
                _ => DROPEFFECT_NONE,
            };
        }
    }
}
impl IDropTarget_Impl for Target_Impl {
    fn DragEnter(&self, data: Ref<IDataObject>, _: MODIFIERKEYS_FLAGS, _: &POINTL, effect: *mut DROPEFFECT) -> Result<()> {
        let files = data.as_ref().is_some_and(|d| unsafe { d.QueryGetData(&format()) } == S_OK);
        let list = if files && !OWN.get() { data.as_ref().map(self::files).unwrap_or_default() } else { Vec::new() };
        self.accept.store(!list.is_empty(), Relaxed);
        if !list.is_empty() {
            post(Input::DragEnter(list));
        }
        self.answer(effect);
        Ok(())
    }
    fn DragOver(&self, _: MODIFIERKEYS_FLAGS, p: &POINTL, effect: *mut DROPEFFECT) -> Result<()> {
        if self.accept.load(Relaxed) && self.at.swap((p.x as u32 as u64) << 32 | p.y as u32 as u64, Relaxed) != ((p.x as u32 as u64) << 32 | p.y as u32 as u64) {
            post(Input::DragMove(p.x, p.y));
        }
        self.answer(effect);
        Ok(())
    }
    fn DragLeave(&self) -> Result<()> {
        if self.accept.swap(false, Relaxed) {
            post(Input::DragLeave);
        }
        Ok(())
    }
    fn Drop(&self, data: Ref<IDataObject>, _: MODIFIERKEYS_FLAGS, p: &POINTL, effect: *mut DROPEFFECT) -> Result<()> {
        self.answer(effect);
        if self.accept.swap(false, Relaxed) {
            post(Input::Drop(p.x, p.y, data.as_ref().map(files).unwrap_or_default()));
        }
        Ok(())
    }
}

fn files(data: &IDataObject) -> Vec<PathBuf> {
    unsafe {
        let Ok(mut m) = data.GetData(&format()) else { return Vec::new() };
        let h = HDROP(m.u.hGlobal.0);
        let n = DragQueryFileW(h, u32::MAX, None).min(2000);
        let v = (0..n)
            .filter_map(|i| {
                let mut b = vec![0u16; DragQueryFileW(h, i, None) as usize + 1];
                let len = DragQueryFileW(h, i, Some(&mut b)) as usize;
                (len > 0).then(|| PathBuf::from(OsString::from_wide(&b[..len])))
            })
            .collect();
        ReleaseStgMedium(&mut m);
        v
    }
}

pub fn register(h: HWND) -> Result<()> {
    let t: IDropTarget = Target::default().into();
    unsafe { RegisterDragDrop(h, &t) }
}

/// Objeto de datos de la consola para varios archivos, estén o no en la misma carpeta.
fn data_for(paths: &[PathBuf]) -> Result<IDataObject> {
    unsafe {
        let mut ids: Vec<*const ITEMIDLIST> = Vec::with_capacity(paths.len());
        for p in paths {
            let w: Vec<u16> = p.as_os_str().encode_wide().chain([0]).collect();
            let mut id = std::ptr::null_mut();
            // Lo que ya no existe se queda fuera.
            if SHParseDisplayName(PCWSTR(w.as_ptr()), None::<&IBindCtx>, &mut id, 0, None).is_ok() {
                ids.push(id);
            }
        }
        let r = SHCreateShellItemArrayFromIDLists(&ids).and_then(|a: IShellItemArray| a.BindToHandler(None::<&IBindCtx>, &BHID_DataObject));
        for id in ids {
            CoTaskMemFree(Some(id.cast()));
        }
        r
    }
}
/// Bucle modal hasta que se suelta. Solo copia o acceso directo: el original nunca se mueve.
pub fn drag_out(h: HWND, paths: &[PathBuf]) -> Result<()> {
    let data = data_for(paths)?;
    OWN.set(true);
    let r = unsafe { SHDoDragDrop(Some(h), &data, None::<&IDropSource>, DROPEFFECT_COPY | DROPEFFECT_LINK) };
    OWN.set(false);
    r.map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;
    /// Un objeto de datos real de la consola, sobre un archivo temporal: se acepta y se leen sus rutas.
    #[test]
    fn lee_rutas_del_explorador() {
        unsafe { OleInitialize(None).unwrap() };
        let f = ["ñ", "dos"].map(|n| std::env::temp_dir().join(format!("islet-prueba-{n}-{}.txt", std::process::id())));
        f.iter().for_each(|f| std::fs::write(f, "x").unwrap());
        let mut asked = f.to_vec();
        asked.push("C:/no/existe.txt".into());
        let data = data_for(&asked).unwrap();
        let mut got: Vec<_> = files(&data).iter().map(|p| p.file_name().unwrap().to_owned()).collect();
        got.sort();
        assert_eq!(got, [f[1].file_name().unwrap(), f[0].file_name().unwrap()]);
        let t: IDropTarget = Target::default().into();
        let mut e = DROPEFFECT_COPY | DROPEFFECT_MOVE;
        unsafe { t.DragEnter(&data, MODIFIERKEYS_FLAGS(0), POINTL::default(), &mut e).unwrap() };
        assert_eq!(e, DROPEFFECT_COPY);
        let mut e = DROPEFFECT_MOVE;
        unsafe { t.DragOver(MODIFIERKEYS_FLAGS(0), POINTL::default(), &mut e).unwrap() };
        assert_eq!(e, DROPEFFECT_NONE);
        f.iter().for_each(|f| std::fs::remove_file(f).unwrap());
        drop((data, t));
        unsafe { OleUninitialize() };
    }
}
