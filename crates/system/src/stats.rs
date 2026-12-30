//! CPU, memoria, GPU y red. Los cálculos son puros; las lecturas del sistema están al final.
use islet_core::SystemStats;
use std::{collections::HashMap, time::Instant};
use windows::{
    core::w,
    Win32::{
        Foundation::{FILETIME, NO_ERROR},
        NetworkManagement::{
            IpHelper::{FreeMibTable, GetIfEntry2, GetIfTable2Ex, MibIfTableNormalWithoutStatistics, IF_TYPE_SOFTWARE_LOOPBACK, IF_TYPE_TUNNEL, MIB_IF_ROW2, MIB_IF_TABLE2},
            Ndis::{IfOperStatusUp, NET_LUID_LH},
        },
        System::{
            Performance::*,
            SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX},
            Threading::GetSystemTimes,
        },
    },
};

#[derive(Clone, Copy, Default, Debug, PartialEq)]
struct CpuTimes {
    idle: u64,
    /// Kernel + usuario; el tiempo de kernel ya incluye el inactivo.
    total: u64,
}
fn cpu_usage(a: CpuTimes, b: CpuTimes) -> f32 {
    let total = b.total.saturating_sub(a.total);
    if total == 0 {
        return 0.0;
    }
    (1.0 - b.idle.saturating_sub(a.idle) as f64 / total as f64).clamp(0.0, 1.0) as f32
}

/// Suma los procesos de cada motor físico y devuelve el motor más ocupado, como el Administrador de tareas.
/// Instancia: `pid_N_luid_0xA_0xB_phys_P_eng_E_engtype_3D`.
fn gpu_usage<'a>(samples: impl IntoIterator<Item = (&'a str, f64)>) -> Option<f32> {
    let mut engines: HashMap<&str, f64> = HashMap::new();
    for (name, value) in samples {
        let Some(start) = name.find("luid_") else { continue };
        let engine = &name[start..];
        let engine = &engine[..engine.find("_engtype").unwrap_or(engine.len())];
        *engines.entry(engine).or_default() += if value.is_finite() { value.max(0.0) } else { 0.0 };
    }
    engines.into_values().reduce(f64::max).map(|v| (v / 100.0).clamp(0.0, 1.0) as f32)
}

/// Bytes acumulados de una interfaz de red.
#[derive(Clone, Copy, Debug, PartialEq)]
struct NetCounter {
    luid: u64,
    rx: u64,
    tx: u64,
}
/// Bytes/s entre dos lecturas. Una interfaz nueva o reiniciada no cuenta hasta la siguiente.
fn net_rate(before: &[NetCounter], after: &[NetCounter], secs: f64) -> (f64, f64) {
    if secs <= 0.0 {
        return (0.0, 0.0);
    }
    let (mut rx, mut tx) = (0u64, 0u64);
    for a in after {
        if let Some(b) = before.iter().find(|b| b.luid == a.luid) {
            rx += a.rx.saturating_sub(b.rx);
            tx += a.tx.saturating_sub(b.tx);
        }
    }
    (rx as f64 / secs, tx as f64 / secs)
}

#[derive(Clone, Copy, Debug)]
struct NetRow {
    luid: u64,
    kind: u32,
    up: bool,
    hardware: bool,
    filter: bool,
}
/// Solo tarjetas físicas: una VPN o un conmutador virtual repite los bytes que ya pasan por ellas.
/// Si no hay ninguna (máquina virtual rara), se aceptan las demás salvo bucle local, túneles y filtros.
fn pick_interfaces(rows: &[NetRow]) -> Vec<u64> {
    let usable = |r: &&NetRow| r.up && !r.filter && r.kind != IF_TYPE_SOFTWARE_LOOPBACK && r.kind != IF_TYPE_TUNNEL;
    let physical: Vec<_> = rows.iter().filter(usable).filter(|r| r.hardware).map(|r| r.luid).collect();
    if physical.is_empty() {
        rows.iter().filter(usable).map(|r| r.luid).collect()
    } else {
        physical
    }
}

pub struct Sampler {
    cpu: CpuTimes,
    net: Vec<NetCounter>,
    at: Instant,
    gpu: Option<GpuQuery>,
    gpu_retry: u32,
    /// Abrir la consulta de la GPU carga todos los contadores de Windows: de 0.5 a 0.9 s de CPU. Espera a que se vean.
    watched: bool,
}
impl Sampler {
    pub fn new() -> Self {
        Self { cpu: read_cpu().unwrap_or_default(), net: read_net(), at: Instant::now(), gpu: None, gpu_retry: 0, watched: false }
    }
    /// Las gráficas están a la vista: la primera vez se abre la consulta de la GPU, que ya no se cierra.
    pub fn watch(&mut self) {
        if !self.watched {
            (self.watched, self.gpu) = (true, GpuQuery::open());
        }
    }
    /// Todo es relativo a la llamada anterior.
    pub fn sample(&mut self) -> SystemStats {
        let secs = self.at.elapsed().as_secs_f64();
        self.at = Instant::now();
        let cpu = read_cpu().unwrap_or(self.cpu);
        let net = read_net();
        let (net_down, net_up) = net_rate(&self.net, &net, secs);
        let (used, total) = read_memory().unwrap_or((0, 0));
        const GB: f64 = (1u64 << 30) as f64;
        let stats = SystemStats {
            cpu: cpu_usage(self.cpu, cpu),
            gpu: self.sample_gpu(),
            gpu_waits: !self.watched,
            memory: if total > 0 { (used as f64 / total as f64) as f32 } else { 0.0 },
            memory_used_gb: (used as f64 / GB) as f32,
            memory_total_gb: (total as f64 / GB) as f32,
            net_down,
            net_up,
        };
        self.cpu = cpu;
        self.net = net;
        stats
    }
    fn sample_gpu(&mut self) -> Option<f32> {
        if !self.watched {
            return None;
        }
        if self.gpu.is_none() {
            // El controlador puede reiniciarse o tardar en registrar sus contadores.
            self.gpu_retry += 1;
            if self.gpu_retry >= 60 {
                self.gpu_retry = 0;
                self.gpu = GpuQuery::open();
            }
            return None;
        }
        let r = self.gpu.as_mut().map(GpuQuery::read);
        match r {
            Some(Ok(v)) => v,
            _ => {
                self.gpu = None;
                None
            }
        }
    }
}

fn read_cpu() -> Option<CpuTimes> {
    let (mut idle, mut kernel, mut user) = (FILETIME::default(), FILETIME::default(), FILETIME::default());
    unsafe { GetSystemTimes(Some(&mut idle), Some(&mut kernel), Some(&mut user)) }.ok()?;
    let n = |t: FILETIME| (t.dwHighDateTime as u64) << 32 | t.dwLowDateTime as u64;
    Some(CpuTimes { idle: n(idle), total: n(kernel) + n(user) })
}

/// (en uso, total) en bytes.
fn read_memory() -> Option<(u64, u64)> {
    let mut m = MEMORYSTATUSEX { dwLength: size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
    unsafe { GlobalMemoryStatusEx(&mut m) }.ok()?;
    Some((m.ullTotalPhys.saturating_sub(m.ullAvailPhys), m.ullTotalPhys))
}

fn read_net() -> Vec<NetCounter> {
    let mut table: *mut MIB_IF_TABLE2 = std::ptr::null_mut();
    // Sin contadores: pedirlos para las ~50 interfaces de Windows cuesta más de 100 ms; así, menos de 1 ms.
    if unsafe { GetIfTable2Ex(MibIfTableNormalWithoutStatistics, &mut table) } != NO_ERROR || table.is_null() {
        return Vec::new();
    }
    // La tabla es de largo variable: se recorre desde su primer elemento.
    let rows: Vec<NetRow> = unsafe {
        let first = &raw const (*table).Table as *const MIB_IF_ROW2;
        let rows = std::slice::from_raw_parts(first, (*table).NumEntries as usize)
            .iter()
            .map(|r| {
                let flags = r.InterfaceAndOperStatusFlags._bitfield;
                NetRow {
                    luid: r.InterfaceLuid.Value,
                    kind: r.Type,
                    up: r.OperStatus == IfOperStatusUp,
                    hardware: flags & 1 != 0,
                    filter: flags & 2 != 0,
                }
            })
            .collect();
        FreeMibTable(table as _);
        rows
    };
    pick_interfaces(&rows)
        .into_iter()
        .filter_map(|luid| {
            let mut r = MIB_IF_ROW2 { InterfaceLuid: NET_LUID_LH { Value: luid }, ..Default::default() };
            (unsafe { GetIfEntry2(&mut r) } == NO_ERROR).then_some(NetCounter { luid, rx: r.InOctets, tx: r.OutOctets })
        })
        .collect()
}

struct GpuQuery {
    query: PDH_HQUERY,
    counter: PDH_HCOUNTER,
    /// u64 para que quede alineado como las estructuras de PDH.
    buffer: Vec<u64>,
}
impl GpuQuery {
    fn open() -> Option<Self> {
        let mut query = PDH_HQUERY::default();
        if unsafe { PdhOpenQueryW(None, 0, &mut query) } != 0 {
            return None;
        }
        let mut q = Self { query, counter: PDH_HCOUNTER::default(), buffer: Vec::new() };
        // La versión "English" funciona en cualquier idioma de Windows.
        let path = w!("\\GPU Engine(*)\\Utilization Percentage");
        if unsafe { PdhAddEnglishCounterW(q.query, path, 0, &mut q.counter) } != 0 {
            return None;
        }
        // Primera lectura: es un contador de razón y necesita dos.
        unsafe { PdhCollectQueryData(q.query) };
        Some(q)
    }
    /// Err: hay que reabrir la consulta. Ok(None): sin datos todavía.
    fn read(&mut self) -> Result<Option<f32>, ()> {
        unsafe {
            match PdhCollectQueryData(self.query) {
                0 => {}
                PDH_NO_DATA => return Ok(None),
                _ => return Err(()),
            }
            for _ in 0..4 {
                let mut bytes = (self.buffer.len() * 8) as u32;
                let mut count = 0u32;
                let ptr = self.buffer.as_mut_ptr() as *mut PDH_FMT_COUNTERVALUE_ITEM_W;
                let r = PdhGetFormattedCounterArrayW(self.counter, PDH_FMT_DOUBLE, &mut bytes, &mut count, (bytes > 0).then_some(ptr));
                match r {
                    PDH_MORE_DATA => {
                        // Con margen: entre llamadas pueden aparecer procesos.
                        self.buffer.resize(bytes as usize / 8 + 512, 0);
                        continue;
                    }
                    0 if bytes as usize <= self.buffer.len() * 8 && count > 0 => {}
                    _ => return Ok(None),
                }
                let items: Vec<(String, f64)> = std::slice::from_raw_parts(ptr as *const PDH_FMT_COUNTERVALUE_ITEM_W, count as usize)
                    .iter()
                    .filter(|i| matches!(i.FmtValue.CStatus, PDH_CSTATUS_VALID_DATA | PDH_CSTATUS_NEW_DATA) && !i.szName.is_null())
                    .map(|i| (i.szName.to_string().unwrap_or_default(), i.FmtValue.Anonymous.doubleValue))
                    .collect();
                return Ok(gpu_usage(items.iter().map(|(n, v)| (n.as_str(), *v))));
            }
        }
        Ok(None)
    }
}
impl Drop for GpuQuery {
    fn drop(&mut self) {
        unsafe { PdhCloseQuery(self.query) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cpu() {
        let a = CpuTimes { idle: 100, total: 200 };
        assert_eq!(cpu_usage(a, CpuTimes { idle: 175, total: 300 }), 0.25);
        assert_eq!(cpu_usage(a, a), 0.0);
        assert_eq!(cpu_usage(a, CpuTimes { idle: 300, total: 300 }), 0.0);
    }
    #[test]
    fn gpu_suma_procesos_y_toma_el_motor_mayor() {
        let s = [
            ("pid_1_luid_0x0_0xA_phys_0_eng_0_engtype_3D", 20.0),
            ("pid_2_luid_0x0_0xA_phys_0_eng_0_engtype_3D", 30.0),
            ("pid_1_luid_0x0_0xA_phys_0_eng_1_engtype_Copy", 40.0),
            // Otra tarjeta: no se suma con la primera.
            ("pid_1_luid_0x0_0xB_phys_0_eng_0_engtype_3D", 45.0),
        ];
        assert_eq!(gpu_usage(s), Some(0.5));
        assert_eq!(gpu_usage([]), None);
        assert_eq!(gpu_usage([("luid_1_eng_0", 80.0), ("luid_1_eng_0", 80.0)]), Some(1.0));
        assert_eq!(gpu_usage([("luid_1_eng_0", f64::NAN)]), Some(0.0));
    }
    #[test]
    fn red_ignora_nuevas_y_reinicios() {
        let c = |luid, rx, tx| NetCounter { luid, rx, tx };
        let before = [c(1, 1000, 100), c(2, 9000, 9000)];
        let after = [c(1, 3000, 300), c(2, 10, 10), c(3, 500, 500)];
        assert_eq!(net_rate(&before, &after, 2.0), (1000.0, 100.0));
        assert_eq!(net_rate(&before, &after, 0.0), (0.0, 0.0));
    }
    #[test]
    fn red_elige_fisicas() {
        let row = |luid, kind, up, hardware, filter| NetRow { luid, kind, up, hardware, filter };
        let rows = [row(1, 24, true, false, false), row(2, 71, true, true, false), row(3, 71, true, true, true), row(4, 53, true, false, false), row(5, 6, false, true, false)];
        assert_eq!(pick_interfaces(&rows), [2]);
        let rows = [row(1, 24, true, false, false), row(4, 53, true, false, false), row(6, 131, true, false, false)];
        assert_eq!(pick_interfaces(&rows), [4]);
    }
    #[test]
    fn lecturas_reales_con_sentido() {
        let mut s = Sampler::new();
        assert!(s.gpu.is_none() && s.sample().gpu_waits, "sin mirarlas no se abre");
        s.watch();
        std::thread::sleep(std::time::Duration::from_millis(300));
        let v = s.sample();
        assert!((0.0..=1.0).contains(&v.cpu) && v.memory > 0.0 && v.memory < 1.0 && v.memory_total_gb > 1.0);
        assert!(v.gpu.is_none_or(|g| (0.0..=1.0).contains(&g)));
        assert!(v.net_down >= 0.0 && v.net_up >= 0.0);
    }
    /// Medición manual: `cargo test --release -- --ignored costo --nocapture`.
    #[test]
    #[ignore]
    fn costo_por_lectura() {
        let at = Instant::now();
        let mut g = GpuQuery::open().expect("sin contadores de GPU");
        println!("abrir la consulta: {:.0} ms", at.elapsed().as_secs_f64() * 1000.0);
        let time = |name: &str, f: &mut dyn FnMut()| {
            let at = Instant::now();
            (0..20).for_each(|_| f());
            println!("{name}: {:.2} ms", at.elapsed().as_secs_f64() * 50.0);
        };
        time("red", &mut || drop(read_net()));
        time("cpu", &mut || _ = read_cpu());
        time("gpu", &mut || _ = g.read());
        time("gpu, solo PdhCollect", &mut || _ = unsafe { PdhCollectQueryData(g.query) });
        println!("búfer de PDH: {} KB", g.buffer.len() / 128);
    }
}
