//! Brillo de monitores externos por DDC/CI. Cada lectura o escritura tarda decenas de milisegundos: solo bajo demanda.
use crate::util::text;
use windows::core::{Error, Result, BOOL};
use windows::Win32::Devices::Display::*;
use windows::Win32::Foundation::{ERROR_SUCCESS, E_FAIL, LPARAM, RECT};
use windows::Win32::Graphics::Gdi::{EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFOEXW};

pub struct Monitor { pub id: String, pub name: String, pub level: u8, min: u32, max: u32, handle: PHYSICAL_MONITOR }
impl Monitor {
    pub fn set(&self, level: u8) -> Result<()> {
        if unsafe { SetMonitorBrightness(self.handle.hPhysicalMonitor, from_percent(self.min, self.max, level)) } == 0 { return Err(Error::from_thread()); }
        Ok(())
    }
}
impl Drop for Monitor { fn drop(&mut self) { let _ = unsafe { DestroyPhysicalMonitors(&[self.handle]) }; } }

/// Monitores externos que contestan por DDC/CI. La pantalla integrada no lo usa: se maneja por WMI.
pub fn scan() -> Vec<Monitor> {
    let targets = targets().unwrap_or_default();
    let mut list = Vec::new();
    for (monitor, source) in monitors() {
        let here: Vec<&Target> = targets.iter().filter(|t| t.source == source).collect();
        // Ante la duda (duplicada con la integrada) no se le habla a la pantalla equivocada.
        if here.is_empty() || here.iter().any(|t| t.built_in) { continue; }
        for (i, handle) in physical(monitor).unwrap_or_default().into_iter().enumerate() {
            let target = here.get(i).unwrap_or(&here[0]);
            // Se arma antes de preguntar para que el identificador se cierre aunque el monitor no conteste.
            let mut m = Monitor { id: format!("ddc:{}#{i}", target.path), name: target.name.clone(), level: 0, min: 0, max: 0, handle };
            let mut now = 0;
            if unsafe { GetMonitorBrightness(handle.hPhysicalMonitor, &mut m.min, &mut now, &mut m.max) } == 0 { continue; }
            let Some(level) = to_percent(m.min, now, m.max) else { continue };
            m.level = level;
            if m.name.is_empty() { m.name = format!("Monitor {}", list.len() + 1); }
            list.push(m);
        }
    }
    list
}

fn to_percent(min: u32, now: u32, max: u32) -> Option<u8> {
    (max > min).then(|| ((now.clamp(min, max) - min) as f32 / (max - min) as f32 * 100.0).round() as u8)
}
fn from_percent(min: u32, max: u32, level: u8) -> u32 { min + ((max - min) as f32 * level.min(100) as f32 / 100.0).round() as u32 }

fn physical(monitor: HMONITOR) -> Result<Vec<PHYSICAL_MONITOR>> {
    unsafe {
        let mut count = 0;
        GetNumberOfPhysicalMonitorsFromHMONITOR(monitor, &mut count)?;
        let mut list = vec![PHYSICAL_MONITOR::default(); count as usize];
        GetPhysicalMonitorsFromHMONITOR(monitor, &mut list)?;
        Ok(list)
    }
}
/// Cada monitor con su nombre de GDI (`\\.\DISPLAY1`).
fn monitors() -> Vec<(HMONITOR, String)> {
    unsafe extern "system" fn add(monitor: HMONITOR, _: HDC, _: *mut RECT, list: LPARAM) -> BOOL {
        unsafe { (*(list.0 as *mut Vec<HMONITOR>)).push(monitor); }
        true.into()
    }
    let mut list: Vec<HMONITOR> = Vec::new();
    unsafe { let _ = EnumDisplayMonitors(None, None, Some(add), LPARAM(&raw mut list as isize)); }
    list.into_iter().filter_map(|monitor| {
        let mut info = MONITORINFOEXW::default();
        info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
        unsafe { GetMonitorInfoW(monitor, (&raw mut info).cast()) }.as_bool().then(|| (monitor, text(&info.szDevice)))
    }).collect()
}

struct Target { source: String, name: String, path: String, built_in: bool }
fn targets() -> Result<Vec<Target>> {
    unsafe {
        let (mut path_count, mut mode_count) = (0, 0);
        if GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut path_count, &mut mode_count) != ERROR_SUCCESS { return Err(Error::from_hresult(E_FAIL)); }
        let mut paths = vec![DISPLAYCONFIG_PATH_INFO::default(); path_count as usize];
        let mut modes = vec![DISPLAYCONFIG_MODE_INFO::default(); mode_count as usize];
        if QueryDisplayConfig(QDC_ONLY_ACTIVE_PATHS, &mut path_count, paths.as_mut_ptr(), &mut mode_count, modes.as_mut_ptr(), None) != ERROR_SUCCESS { return Err(Error::from_hresult(E_FAIL)); }
        paths.truncate(path_count as usize);
        Ok(paths.iter().filter_map(|p| {
            let header = |kind, size: usize, adapter, id| DISPLAYCONFIG_DEVICE_INFO_HEADER { r#type: kind, size: size as u32, adapterId: adapter, id };
            let mut source = DISPLAYCONFIG_SOURCE_DEVICE_NAME::default();
            source.header = header(DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME, size_of_val(&source), p.sourceInfo.adapterId, p.sourceInfo.id);
            let mut target = DISPLAYCONFIG_TARGET_DEVICE_NAME::default();
            target.header = header(DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME, size_of_val(&target), p.targetInfo.adapterId, p.targetInfo.id);
            if DisplayConfigGetDeviceInfo(&mut source.header) != 0 || DisplayConfigGetDeviceInfo(&mut target.header) != 0 { return None; }
            let built_in = matches!(target.outputTechnology, DISPLAYCONFIG_OUTPUT_TECHNOLOGY_INTERNAL | DISPLAYCONFIG_OUTPUT_TECHNOLOGY_LVDS
                | DISPLAYCONFIG_OUTPUT_TECHNOLOGY_DISPLAYPORT_EMBEDDED | DISPLAYCONFIG_OUTPUT_TECHNOLOGY_UDI_EMBEDDED);
            Some(Target { source: text(&source.viewGdiDeviceName), name: text(&target.monitorFriendlyDeviceName).trim().to_owned(), path: text(&target.monitorDevicePath), built_in })
        }).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn porcentaje_en_ambos_sentidos() {
        assert_eq!(to_percent(0, 40, 80), Some(50));
        assert_eq!(to_percent(20, 10, 120), Some(0));
        assert_eq!(to_percent(5, 5, 5), None, "un monitor que miente sobre su rango no se maneja");
        for level in 0..=100u8 { assert_eq!(to_percent(0, from_percent(0, 100, level), 100), Some(level)); }
        assert_eq!((from_percent(10, 60, 0), from_percent(10, 60, 50), from_percent(10, 60, 255)), (10, 35, 60));
    }
}
