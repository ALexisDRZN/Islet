//! Tubería de extremo a extremo con dos procesos reales y cuadros inventados. Sin elevar ni usar ETW.
use super::count::{Source, Stream};
use super::*;
use std::os::windows::io::IntoRawHandle;
use std::process::Command;
use std::sync::mpsc::{channel, Receiver};
use std::time::Instant;
use windows::Win32::System::Threading::{OpenProcess, WaitForSingleObject, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE};

const ENV: &str = "ISLET_FPS_TEST";
const WAIT: Duration = Duration::from_secs(15);

struct Fake;
impl helper::Feed for Fake { fn alive(&self) -> bool { true } }

/// No prueba nada por sí sola: es el proceso hijo de las otras.
#[test]
fn hijo() {
    let Ok(line) = std::env::var(ENV) else { return };
    let mut args: Vec<String> = line.split(' ').map(str::to_owned).collect();
    let mode = args.remove(0);
    if mode == "padre" { padre(); }
    if mode == "espera" { let _ = std::io::stdin().read_line(&mut String::new()); std::process::exit(0); }
    assert_eq!(args.remove(0), HELPER_ARG);
    // Con "lento" el ayudante solo puede enterarse por la muerte del padre, no por un envío fallido.
    let every = if mode == "lento" { Duration::from_secs(600) } else { Duration::from_millis(50) };
    let code = match mode.as_str() {
        "real" => helper::main(&args),
        "crash" => helper::run(&args, every, |_| -> std::result::Result<Fake, _> { std::process::exit(77) }),
        _ => helper::run(&args, every, |shared| {
            let (hz, now) = (etw::ticks_per_sec(), etw::now());
            let mut counter = shared.lock().unwrap();
            for i in 0..=240 { counter.push(Stream { pid: std::process::id(), source: Source::Runtime, chain: 1 }, now - i * hz / 120); }
            Ok(Fake)
        }),
    };
    std::process::exit(code);
}

/// Mide, dice el número de su ayudante y muere de golpe, sin soltar nada, cuando se lo piden.
fn padre() -> ! {
    let (cb, rx) = collect();
    let (tx, child) = channel();
    let _fps = start_with(cb, first, WAIT, move |t| {
        let h = spawn("lento")(t)?;
        tx.send(unsafe { GetProcessId(h.0) }).unwrap();
        Ok(h)
    }).unwrap();
    assert_eq!(rx.recv_timeout(WAIT).unwrap(), FpsEvent::Running);
    println!("\nayudante {}", child.recv().unwrap());
    let _ = std::io::stdin().read_line(&mut String::new());
    unsafe { let _ = windows::Win32::System::Threading::TerminateProcess(GetCurrentProcess(), 1); }
    std::process::exit(1)
}

fn spawn(mode: &'static str) -> impl FnOnce(&Target) -> Result<Handle> + Send + 'static {
    move |target| {
        let child = Command::new(std::env::current_exe().unwrap()).args(["--exact", "fps::tests::hijo", "--nocapture"])
            .env(ENV, format!("{mode} {}", target.args())).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).spawn().unwrap();
        Ok(Handle(HANDLE(child.into_raw_handle())))
    }
}
fn open(pid: u32) -> Result<Handle> { Ok(Handle(unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE, false, pid) }?)) }
fn first(rates: &[Rate]) -> Option<FpsSample> { Some(FpsSample { rate: *rates.first()?, app: String::new(), fullscreen: false, game: false }) }
fn collect() -> (FpsCallback, Receiver<FpsEvent>) {
    let (tx, rx) = channel();
    (Arc::new(move |e| { let _ = tx.send(e); }), rx)
}

#[test]
fn dos_procesos_y_cierre() {
    let (cb, rx) = collect();
    let (tx, child) = channel();
    let fps = start_with(cb, first, WAIT, move |t| {
        let h = spawn("fake")(t)?;
        tx.send(unsafe { GetProcessId(h.0) }).unwrap();
        Ok(h)
    }).unwrap();
    assert_eq!(rx.recv_timeout(WAIT).unwrap(), FpsEvent::Running);
    for _ in 0..3 {
        let FpsEvent::Sample(Some(s)) = rx.recv_timeout(WAIT).unwrap() else { panic!() };
        assert!((s.rate.fps - 120.0).abs() < 1.0 && s.rate.low_1.is_some(), "{s:?}");
    }
    assert!(fps.is_active());
    let child = open(child.recv().unwrap()).unwrap();
    let t = Instant::now();
    drop(fps);
    assert!(t.elapsed() < Duration::from_secs(2));
    assert_eq!(unsafe { WaitForSingleObject(child.0, 5000) }, WAIT_OBJECT_0, "el ayudante termina al cerrar la tubería");
    assert!(!rx.try_iter().any(|e| matches!(e, FpsEvent::Failed(_) | FpsEvent::Declined)), "cerrar no es un fallo");
}
#[test]
fn si_muere_islet_termina_el_ayudante() {
    use std::io::{BufRead, BufReader};
    let mut parent = Command::new(std::env::current_exe().unwrap()).args(["--exact", "fps::tests::hijo", "--nocapture"])
        .env(ENV, "padre x").stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped()).spawn().unwrap();
    let pid = BufReader::new(parent.stdout.take().unwrap()).lines().map_while(std::result::Result::ok)
        .find_map(|l| l.strip_prefix("ayudante ")?.parse().ok()).unwrap();
    let child = open(pid).unwrap();
    assert_eq!(unsafe { WaitForSingleObject(child.0, 200) }, WAIT_TIMEOUT, "sigue vivo mientras viva Islet");
    drop(parent.stdin.take());
    parent.wait().unwrap();
    assert_eq!(unsafe { WaitForSingleObject(child.0, 5000) }, WAIT_OBJECT_0);
}
#[test]
fn el_ayudante_real_sin_elevar_lo_dice() {
    if helper::elevated() { return; }
    let (cb, rx) = collect();
    let _fps = start_with(cb, first, WAIT, spawn("real")).unwrap();
    assert_eq!(rx.recv_timeout(WAIT).unwrap(), FpsEvent::Failed(5));
}
#[test]
fn si_el_ayudante_muere_se_avisa() {
    let (cb, rx) = collect();
    let _fps = start_with(cb, first, WAIT, spawn("crash")).unwrap();
    assert!(matches!(rx.recv_timeout(WAIT).unwrap(), FpsEvent::Failed(_)));
}
#[test]
fn rechazar_y_no_conectar() {
    let (cb, rx) = collect();
    let _a = start_with(cb, first, WAIT, |_| Err(ERROR_CANCELLED.into())).unwrap();
    assert_eq!(rx.recv_timeout(WAIT).unwrap(), FpsEvent::Declined);
    let (cb, rx) = collect();
    let _b = start_with(cb, first, Duration::from_millis(50), |_| open(std::process::id())).unwrap();
    assert_eq!(rx.recv_timeout(WAIT).unwrap(), FpsEvent::Failed(ERROR_TIMEOUT.0));
}
#[test]
fn otro_proceso_no_se_cuela() {
    // El que conecta es el hijo, pero se espera a este mismo proceso.
    let (cb, rx) = collect();
    let _fps = start_with(cb, first, WAIT, |t| { spawn("fake")(t)?; open(std::process::id()) }).unwrap();
    assert_eq!(rx.recv_timeout(WAIT).unwrap(), FpsEvent::Failed(ERROR_ACCESS_DENIED.0));
}
#[test]
fn el_ayudante_rechaza_a_un_servidor_ajeno() {
    let token = format!("{:032x}", GUID::new().unwrap().to_u128());
    let target = Target { token: token.clone(), parent: 4 };
    let _pipe = create_pipe(&target.pipe()).unwrap();
    let run = |args: &[String]| helper::run(args, Duration::from_millis(1), |_| Ok(Fake));
    assert_eq!(run(&[token.clone(), "4".into()]), helper::BAD_PEER);
    assert_eq!(run(&["f".repeat(32), "4".into()]), helper::NO_PIPE);
    assert_eq!(run(&[]), helper::BAD_ARGS);
}
#[test]
fn la_tuberia_no_se_duplica_y_solo_es_del_usuario() {
    use windows::Win32::Security::Authorization::{ConvertSecurityDescriptorToStringSecurityDescriptorW, GetSecurityInfo, SE_KERNEL_OBJECT};
    use windows::Win32::Security::DACL_SECURITY_INFORMATION;
    let name = format!(r"\\.\pipe\islet-fps-test-{:x}", GUID::new().unwrap().to_u128());
    let pipe = create_pipe(&name).unwrap();
    assert!(create_pipe(&name).is_err());
    unsafe {
        let mut descriptor = PSECURITY_DESCRIPTOR::default();
        assert_eq!(GetSecurityInfo(pipe.0, SE_KERNEL_OBJECT, DACL_SECURITY_INFORMATION, None, None, None, None, Some(&mut descriptor)), ERROR_SUCCESS);
        let mut text = PWSTR::null();
        ConvertSecurityDescriptorToStringSecurityDescriptorW(descriptor, SDDL_REVISION_1, DACL_SECURITY_INFORMATION, &mut text, None).unwrap();
        let sddl = text.to_string().unwrap();
        assert!(sddl.starts_with("D:P(") && sddl.matches('(').count() == 1 && sddl.contains(&user_sid().unwrap()));
        LocalFree(Some(HLOCAL(text.0.cast())));
        LocalFree(Some(HLOCAL(descriptor.0)));
    }
}
#[test]
fn soltar_con_el_aviso_abierto_no_bloquea() {
    let (cb, rx) = collect();
    let (tx, answer) = channel::<()>();
    let fps = start_with(cb, first, WAIT, move |_| { let _ = answer.recv(); Err(ERROR_CANCELLED.into()) }).unwrap();
    let t = Instant::now();
    drop(fps);
    assert!(t.elapsed() < Duration::from_secs(1));
    tx.send(()).unwrap();
    assert!(rx.recv_timeout(WAIT).is_err(), "nadie avisa después de soltar");
}
#[test]
fn el_error_llega_aunque_el_ayudante_ya_haya_terminado() {
    // ShellExecuteEx puede volver después de que el ayudante conectara, fallara y saliera.
    if helper::elevated() { return; }
    let (cb, rx) = collect();
    let _fps = start_with(cb, first, WAIT, |t| {
        let h = spawn("real")(t)?;
        assert_eq!(unsafe { WaitForSingleObject(h.0, 10_000) }, WAIT_OBJECT_0);
        Ok(h)
    }).unwrap();
    assert_eq!(rx.recv_timeout(WAIT).unwrap(), FpsEvent::Failed(5));
}
#[test]
fn ruta_muy_larga() {
    let root = std::env::temp_dir().join(format!("islet-ruta-{}", std::process::id()));
    let mut dir = std::path::PathBuf::from(format!(r"\\?\{}", root.display()));
    for _ in 0..12 { dir.push("ñ".repeat(100)); }
    std::fs::create_dir_all(&dir).unwrap();
    let exe = dir.join("prueba.exe");
    std::fs::copy(std::env::current_exe().unwrap(), &exe).unwrap();
    let child = Command::new(&exe).args(["--exact", "fps::tests::hijo"]).env(ENV, "espera x")
        .stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).spawn();
    let path = child.map(|mut c| { let p = crate::util::exe_path(c.id()); drop(c.stdin.take()); let _ = c.wait(); p });
    std::fs::remove_dir_all(format!(r"\\?\{}", root.display())).unwrap();
    assert!(path.unwrap().is_some_and(|p| p.len() > 1200 && p.ends_with("prueba.exe")));
}
#[test]
fn soltar_con_el_aviso_abierto_y_aceptarlo_despues() {
    let (cb, rx) = collect();
    let (tx, answer) = channel::<()>();
    let (pid_tx, pid) = channel();
    let (open_tx, prompt) = channel();
    let fps = start_with(cb, first, WAIT, move |t| {
        open_tx.send(()).unwrap();
        let _ = answer.recv();
        let h = spawn("fake")(t)?;
        // Tiempo de sobra para que ya haya datos esperando en la tubería.
        thread::sleep(Duration::from_millis(500));
        pid_tx.send(open(unsafe { GetProcessId(h.0) })).unwrap();
        Ok(h)
    }).unwrap();
    prompt.recv_timeout(WAIT).unwrap();
    drop(fps);
    tx.send(()).unwrap();
    let child = pid.recv_timeout(WAIT).unwrap().unwrap();
    assert_eq!(unsafe { WaitForSingleObject(child.0, 5000) }, WAIT_OBJECT_0, "el ayudante no se queda solo");
    assert!(rx.recv_timeout(WAIT).is_err(), "nadie avisa después de soltar");
}
