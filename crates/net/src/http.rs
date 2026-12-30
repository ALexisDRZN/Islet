//! Cliente HTTPS mínimo sobre WinHTTP asíncrono: un solo dueño del identificador, plazo total y cancelación.
use crate::{hop::public_ip, NetError};
use std::{
    cell::UnsafeCell,
    ffi::c_void,
    net::IpAddr,
    sync::{
        atomic::{AtomicBool, Ordering::SeqCst},
        mpsc::{channel, Receiver, RecvTimeoutError, Sender},
        Arc,
    },
    time::{Duration, Instant},
};
use windows::{
    core::{w, HSTRING, PCWSTR},
    Win32::{Foundation::ERROR_IO_PENDING, Networking::WinHttp::*},
};

const BUF: usize = 16 * 1024;
/// Cada cuánto se revisa la cancelación mientras hay una petición en curso.
const POLL: Duration = Duration::from_millis(100);

/// Por qué no hubo respuesta. `Cancelled` nunca llega a la interfaz.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fail {
    Cancelled,
    Error(NetError),
}
impl From<NetError> for Fail {
    fn from(e: NetError) -> Self {
        Fail::Error(e)
    }
}

#[derive(Clone, Debug)]
pub struct Limits {
    pub total: Duration,
    pub step_ms: i32,
    pub max_body: usize,
}
impl Default for Limits {
    fn default() -> Self {
        Self { total: Duration::from_secs(20), step_ms: 10_000, max_body: 256 * 1024 }
    }
}

/// Lo que contestó el servidor.
pub(crate) enum Reply {
    Body(Vec<u8>),
    /// Redirección: código y `Location`.
    Moved(u16, String),
}

enum Msg {
    /// El nombre pedido resultó ser de esta PC o de su red.
    Local,
    Sent,
    Headers,
    Read(usize),
    Failed(u32),
    Closed,
}

/// Vive hasta HANDLE_CLOSING, el último aviso de WinHTTP: por eso el búfer nunca queda colgando.
struct Ctx {
    tx: Sender<Msg>,
    buf: UnsafeCell<[u8; BUF]>,
    /// Nombre cuya dirección hay que revisar; vacío = no importa. Con un proxy se resuelve el suyo, que no es el destino.
    guard: String,
    /// La próxima dirección resuelta es la de `guard`.
    ours: AtomicBool,
}
// SAFETY: lo demás ya es Sync, y el búfer tiene un solo dueño a la vez: WinHTTP entre ReadData y READ_COMPLETE, y luego el hilo que pidió.
unsafe impl Sync for Ctx {}

unsafe extern "system" fn on_status(_h: *mut c_void, ctx: usize, status: u32, info: *mut c_void, len: u32) {
    if ctx == 0 {
        return;
    }
    let raw = ctx as *const Ctx;
    if status == WINHTTP_CALLBACK_STATUS_HANDLE_CLOSING {
        // SAFETY: se recupera la referencia cedida con Arc::into_raw; no habrá más avisos.
        let ctx = unsafe { Arc::from_raw(raw) };
        let _ = ctx.tx.send(Msg::Closed);
        return;
    }
    // SAFETY: la referencia cedida sigue viva hasta HANDLE_CLOSING.
    let ctx = unsafe { &*raw };
    let msg = match status {
        // De un nombre con varias direcciones solo anuncia la primera; las demás se ven al ir a conectarse.
        WINHTTP_CALLBACK_STATUS_RESOLVING_NAME | WINHTTP_CALLBACK_STATUS_NAME_RESOLVED | WINHTTP_CALLBACK_STATUS_CONNECTING_TO_SERVER if !ctx.guard.is_empty() && !info.is_null() => {
            // SAFETY: con estos estados, `info` es una cadena UTF-16 terminada en cero.
            let text = unsafe { PCWSTR(info as *const u16).to_string() }.unwrap_or_default();
            if status == WINHTTP_CALLBACK_STATUS_RESOLVING_NAME {
                ctx.ours.store(text.eq_ignore_ascii_case(&ctx.guard), SeqCst);
                return;
            }
            // Las IPv6 llegan entre corchetes y a veces con su interfaz ("%4").
            let ip = text.trim_start_matches('[').split([']', '%']).next().and_then(|a| a.parse::<IpAddr>().ok());
            if !ctx.ours.load(SeqCst) || ip.is_none_or(public_ip) {
                return;
            }
            Msg::Local
        }
        WINHTTP_CALLBACK_STATUS_SENDREQUEST_COMPLETE => Msg::Sent,
        WINHTTP_CALLBACK_STATUS_HEADERS_AVAILABLE => Msg::Headers,
        WINHTTP_CALLBACK_STATUS_READ_COMPLETE => Msg::Read(len as usize),
        WINHTTP_CALLBACK_STATUS_REQUEST_ERROR if !info.is_null() => {
            // SAFETY: con este estado, `info` apunta a WINHTTP_ASYNC_RESULT.
            Msg::Failed(unsafe { (*(info as *const WINHTTP_ASYNC_RESULT)).dwError })
        }
        _ => return,
    };
    let _ = ctx.tx.send(msg);
}

/// Sesión o conexión: no tienen avisos, basta con cerrarlas.
struct Handle(*mut c_void);
impl Handle {
    fn new(h: *mut c_void) -> Result<Self, NetError> {
        if h.is_null() {
            Err(NetError::NoConnection)
        } else {
            Ok(Self(h))
        }
    }
    fn set(&self, option: u32, value: u32) -> windows::core::Result<()> {
        unsafe { WinHttpSetOption(Some(self.0), option, Some(&value.to_ne_bytes())) }
    }
}
impl Drop for Handle {
    fn drop(&mut self) {
        let _ = unsafe { WinHttpCloseHandle(self.0) };
    }
}

struct Request<'a> {
    handle: Option<Handle>,
    ctx: Arc<Ctx>,
    rx: Receiver<Msg>,
    deadline: Instant,
    cancelled: &'a dyn Fn() -> bool,
}
impl Request<'_> {
    fn raw(&self) -> *mut c_void {
        self.handle.as_ref().map_or(std::ptr::null_mut(), |h| h.0)
    }
    fn wait(&self) -> Result<Msg, Fail> {
        loop {
            if (self.cancelled)() {
                return Err(Fail::Cancelled);
            }
            let left = self.deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(NetError::Timeout.into());
            }
            match self.rx.recv_timeout(left.min(POLL)) {
                Ok(Msg::Failed(code)) => return Err(from_code(code).into()),
                Ok(Msg::Local) => return Err(NetError::NotSecure.into()),
                Ok(Msg::Closed) => return Err(NetError::NoConnection.into()),
                Ok(m) => return Ok(m),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return Err(NetError::NoConnection.into()),
            }
        }
    }
}
impl Drop for Request<'_> {
    fn drop(&mut self) {
        // Cerrar cancela lo pendiente; se espera el último aviso antes de soltar conexión y sesión.
        self.handle = None;
        let end = Instant::now() + Duration::from_secs(2);
        while let Ok(m) = self.rx.recv_timeout(end.saturating_duration_since(Instant::now())) {
            if matches!(m, Msg::Closed) {
                break;
            }
        }
    }
}

fn from_code(code: u32) -> NetError {
    match code {
        ERROR_WINHTTP_TIMEOUT => NetError::Timeout,
        ERROR_WINHTTP_SECURE_FAILURE
        | ERROR_WINHTTP_SECURE_CHANNEL_ERROR
        | ERROR_WINHTTP_SECURE_CERT_CN_INVALID
        | ERROR_WINHTTP_SECURE_CERT_DATE_INVALID
        | ERROR_WINHTTP_SECURE_CERT_REVOKED
        | ERROR_WINHTTP_SECURE_INVALID_CA
        | ERROR_WINHTTP_SECURE_INVALID_CERT
        | ERROR_WINHTTP_CLIENT_AUTH_CERT_NEEDED => NetError::NotSecure,
        ERROR_WINHTTP_INVALID_SERVER_RESPONSE | ERROR_WINHTTP_HEADER_SIZE_OVERFLOW | ERROR_WINHTTP_HEADER_COUNT_EXCEEDED => {
            NetError::BadResponse
        }
        _ => NetError::NoConnection,
    }
}
/// Una llamada asíncrona puede responder "pendiente"; eso no es un fallo.
fn started(r: windows::core::Result<()>) -> Result<(), Fail> {
    match r {
        Err(e) if e.code() != ERROR_IO_PENDING.to_hresult() => Err(from_code((e.code().0 & 0xFFFF) as u32).into()),
        _ => Ok(()),
    }
}

/// GET por HTTPS. Sin cookies, credenciales ni redirecciones; el certificado siempre se valida.
pub fn get(host: &str, path: &str, cancelled: &dyn Fn() -> bool) -> Result<Vec<u8>, Fail> {
    get_with(host, path, &Limits::default(), cancelled)
}
pub fn get_with(host: &str, path: &str, limits: &Limits, cancelled: &dyn Fn() -> bool) -> Result<Vec<u8>, Fail> {
    if crate::offline() {
        return Err(NetError::Offline.into());
    }
    // "Sin internet" a media petición también la corta.
    match get_from(host, 443, true, path, limits, &|| crate::offline() || cancelled()) {
        Err(Fail::Cancelled) if !cancelled() && crate::offline() => Err(NetError::Offline.into()),
        r => r,
    }
}

/// `tls: false` solo existe para las pruebas contra un servidor local.
fn get_from(host: &str, port: u16, tls: bool, path: &str, limits: &Limits, cancelled: &dyn Fn() -> bool) -> Result<Vec<u8>, Fail> {
    match fetch(host, port, tls, path, limits, false, cancelled)? {
        Reply::Body(b) => Ok(b),
        // Quien no pidió seguirlas la ve como cualquier otra respuesta que no es 200.
        Reply::Moved(status, _) => Err(NetError::Server(status).into()),
    }
}
/// Una sola petición. `guard`: cortar si el nombre resuelve a esta PC o a la red de casa.
pub(crate) fn fetch(host: &str, port: u16, tls: bool, path: &str, limits: &Limits, guard: bool, cancelled: &dyn Fn() -> bool) -> Result<Reply, Fail> {
    if cancelled() {
        return Err(Fail::Cancelled);
    }
    let deadline = Instant::now() + limits.total;
    let guard = if guard { host.to_owned() } else { String::new() };
    let (host, path) = (HSTRING::from(host), HSTRING::from(path));
    // SAFETY: cadenas y búferes viven durante cada llamada; el contexto, hasta HANDLE_CLOSING.
    unsafe {
        let session = Handle::new(WinHttpOpen(w!("Islet/0.1"), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, PCWSTR::null(), PCWSTR::null(), WINHTTP_FLAG_ASYNC))?;
        if session.set(WINHTTP_OPTION_SECURE_PROTOCOLS, WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_2 | WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_3).is_err() {
            // Windows 10 antiguo no conoce TLS 1.3.
            session.set(WINHTTP_OPTION_SECURE_PROTOCOLS, WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_2).map_err(|_| NetError::NotSecure)?;
        }
        let t = limits.step_ms;
        WinHttpSetTimeouts(session.0, t, t, t, t).map_err(|_| NetError::NoConnection)?;
        let connection = Handle::new(WinHttpConnect(session.0, &host, port, 0))?;
        let flags = if tls { WINHTTP_FLAG_SECURE } else { WINHTTP_OPEN_REQUEST_FLAGS(0) };
        let handle = Handle::new(WinHttpOpenRequest(connection.0, w!("GET"), &path, PCWSTR::null(), PCWSTR::null(), std::ptr::null(), flags))?;
        // Si no se pudiera desactivar algo de esto, mejor no enviar nada. Sin KEEP_ALIVE la conexión se
        // cierra al terminar; si no, WinHTTP la guarda un rato para todo el proceso, aun cerrando la sesión.
        let off = WINHTTP_DISABLE_COOKIES | WINHTTP_DISABLE_REDIRECTS | WINHTTP_DISABLE_AUTHENTICATION | WINHTTP_DISABLE_KEEP_ALIVE;
        handle.set(WINHTTP_OPTION_DISABLE_FEATURE, off).map_err(|_| NetError::NoConnection)?;

        let (tx, rx) = channel();
        let ctx = Arc::new(Ctx { tx, buf: UnsafeCell::new([0; BUF]), guard, ours: AtomicBool::new(false) });
        // El contexto se asigna antes que la función: así todo aviso posterior ya lo trae.
        let raw = Arc::into_raw(ctx.clone()) as usize;
        if WinHttpSetOption(Some(handle.0), WINHTTP_OPTION_CONTEXT_VALUE, Some(&raw.to_ne_bytes())).is_err() {
            drop(Arc::from_raw(raw as *const Ctx));
            return Err(NetError::NoConnection.into());
        }
        let wanted = WINHTTP_CALLBACK_STATUS_HANDLE_CLOSING
            | WINHTTP_CALLBACK_STATUS_RESOLVING_NAME
            | WINHTTP_CALLBACK_STATUS_NAME_RESOLVED
            | WINHTTP_CALLBACK_STATUS_CONNECTING_TO_SERVER
            | WINHTTP_CALLBACK_STATUS_SENDREQUEST_COMPLETE
            | WINHTTP_CALLBACK_STATUS_HEADERS_AVAILABLE
            | WINHTTP_CALLBACK_STATUS_READ_COMPLETE
            | WINHTTP_CALLBACK_STATUS_REQUEST_ERROR;
        let previous = WinHttpSetStatusCallback(handle.0, Some(on_status), wanted, 0);
        if previous.is_some_and(|p| p as usize == usize::MAX) {
            // WINHTTP_INVALID_STATUS_CALLBACK: no quedó instalada, así que nadie devolverá la referencia.
            drop(Arc::from_raw(raw as *const Ctx));
            return Err(NetError::NoConnection.into());
        }
        // Se destruye antes que `connection` y `session` (orden inverso de declaración).
        let request = Request { handle: Some(handle), ctx, rx, deadline, cancelled };

        started(WinHttpSendRequest(request.raw(), None, None, 0, 0, raw))?;
        while !matches!(request.wait()?, Msg::Sent) {}
        started(WinHttpReceiveResponse(request.raw(), std::ptr::null_mut()))?;
        while !matches!(request.wait()?, Msg::Headers) {}

        let (mut status, mut size) = (0u32, 4u32);
        WinHttpQueryHeaders(
            request.raw(),
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            PCWSTR::null(),
            Some(&mut status as *mut u32 as *mut c_void),
            &mut size,
            std::ptr::null_mut(),
        )
        .map_err(|_| NetError::BadResponse)?;
        match status {
            200 => {}
            301 | 302 | 303 | 307 | 308 => return moved(&request, status as u16),
            429 => return Err(NetError::RateLimited.into()),
            s => return Err(NetError::Server(s as u16).into()),
        }

        let mut body = Vec::new();
        loop {
            started(WinHttpReadData(request.raw(), request.ctx.buf.get() as *mut c_void, BUF as u32, std::ptr::null_mut()))?;
            let n = loop {
                if let Msg::Read(n) = request.wait()? {
                    break n.min(BUF);
                }
            };
            if n == 0 {
                return Ok(Reply::Body(body));
            }
            if body.len() + n > limits.max_body {
                return Err(NetError::BadResponse.into());
            }
            // La lectura terminó: WinHTTP ya no escribe en el búfer.
            body.extend_from_slice(&(&*request.ctx.buf.get())[..n]);
        }
    }
}

fn moved(r: &Request, status: u16) -> Result<Reply, Fail> {
    let mut to = vec![0u16; 4200];
    let mut size = (to.len() * 2) as u32;
    // SAFETY: `size` es el tamaño en bytes del búfer; al volver, lo escrito sin contar el cero final.
    let ok = unsafe { WinHttpQueryHeaders(r.raw(), WINHTTP_QUERY_LOCATION, PCWSTR::null(), Some(to.as_mut_ptr().cast()), &mut size, std::ptr::null_mut()) };
    match ok {
        Ok(()) => Ok(Reply::Moved(status, String::from_utf16_lossy(&to[..(size as usize / 2).min(to.len())]))),
        Err(_) => Err(NetError::Server(status).into()),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::{
        io::{Read, Write},
        net::TcpListener,
        sync::atomic::{AtomicUsize, Ordering},
        thread,
    };

    /// Servidor local de una sola ruta: devuelve lo que `reply` escriba y guarda lo recibido.
    pub(crate) fn serve(reply: impl Fn(&mut std::net::TcpStream, &str) + Send + 'static) -> (u16, Arc<AtomicUsize>, Receiver<String>) {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        let hits = Arc::new(AtomicUsize::new(0));
        let (tx, rx) = channel();
        let h = hits.clone();
        thread::spawn(move || {
            for s in l.incoming() {
                let Ok(mut s) = s else { return };
                h.fetch_add(1, Ordering::SeqCst);
                let mut b = [0u8; 4096];
                let n = s.read(&mut b).unwrap_or(0);
                let head = String::from_utf8_lossy(&b[..n]).into_owned();
                let _ = tx.send(head.clone());
                reply(&mut s, &head);
            }
        });
        (port, hits, rx)
    }
    fn local(port: u16, limits: &Limits) -> Result<Vec<u8>, Fail> {
        get_from("127.0.0.1", port, false, "/v1/x?a=1", limits, &|| false)
    }

    #[test]
    fn respuesta_y_cabeceras_sin_identificadores() {
        let (port, _, rx) = serve(|s, _| {
            let _ = s.write_all(b"HTTP/1.1 200 OK\r\nSet-Cookie: id=1\r\nContent-Length: 5\r\nConnection: close\r\n\r\nhello");
        });
        for _ in 0..2 {
            assert_eq!(local(port, &Limits::default()), Ok(b"hello".to_vec()));
            let head = rx.recv().unwrap();
            let names: Vec<_> = head.lines().skip(1).filter_map(|l| l.split_once(':')).map(|(k, _)| k.to_ascii_lowercase()).collect();
            assert!(head.starts_with("GET /v1/x?a=1 HTTP/1.1\r\n"), "{head}");
            assert!(head.contains("User-Agent: Islet/0.1\r\n"), "{head}");
            assert!(names.iter().all(|n| ["connection", "user-agent", "host"].contains(&n.as_str())), "{names:?}");
        }
    }
    #[test]
    fn no_sigue_redirecciones() {
        let (other, hits, _rx) = serve(|_, _| {});
        let (port, _, _rx2) = serve(move |s, _| {
            let _ = write!(s, "HTTP/1.1 302 Found\r\nLocation: http://127.0.0.1:{other}/\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
        });
        assert_eq!(local(port, &Limits::default()), Err(NetError::Server(302).into()));
        assert_eq!(hits.load(Ordering::SeqCst), 0);
    }
    #[test]
    fn corta_respuestas_enormes() {
        let (port, _, _rx) = serve(|s, _| {
            let _ = s.write_all(b"HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n");
            while s.write_all(&[b' '; 8192]).is_ok() {}
        });
        assert_eq!(local(port, &Limits { max_body: 100_000, ..Default::default() }), Err(NetError::BadResponse.into()));
    }
    #[test]
    fn plazo_total_aunque_gotee() {
        let (port, _, _rx) = serve(|s, _| {
            let _ = s.write_all(b"HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n");
            while s.write_all(b" ").is_ok() {
                thread::sleep(Duration::from_millis(50));
            }
        });
        let t = Instant::now();
        assert_eq!(local(port, &Limits { total: Duration::from_millis(700), ..Default::default() }), Err(NetError::Timeout.into()));
        assert!(t.elapsed() < Duration::from_secs(3));
    }
    #[test]
    fn se_cancela_a_media_peticion() {
        let (port, _, _rx) = serve(|_, _| thread::sleep(Duration::from_secs(4)));
        let stop = Arc::new(AtomicBool::new(false));
        let s = stop.clone();
        thread::spawn(move || {
            thread::sleep(Duration::from_millis(300));
            s.store(true, Ordering::SeqCst);
        });
        let t = Instant::now();
        let r = get_from("127.0.0.1", port, false, "/", &Limits::default(), &|| stop.load(Ordering::SeqCst));
        assert_eq!(r, Err(Fail::Cancelled));
        assert!(t.elapsed() < Duration::from_secs(2));
    }
    #[test]
    fn sin_internet_no_abre_nada() {
        crate::set_offline(true);
        assert_eq!(get("127.0.0.1", "/", &|| false), Err(NetError::Offline.into()));
        crate::set_offline(false);
    }
    /// Cancelar en momentos arbitrarios no debe fallar ni colgarse.
    #[test]
    fn cancelaciones_repetidas() {
        let (port, _, _rx) = serve(|s, _| {
            let _ = s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\nConnection: close\r\n\r\nhello");
        });
        let (mut ok, mut stopped) = (0, 0);
        for i in 0..400u32 {
            let calls = std::cell::Cell::new(0);
            let r = get_from("127.0.0.1", port, false, "/", &Limits::default(), &|| {
                calls.set(calls.get() + 1);
                calls.get() > i % 7
            });
            match r {
                Ok(b) => {
                    assert_eq!(b, b"hello");
                    ok += 1;
                }
                Err(Fail::Cancelled) => stopped += 1,
                e => panic!("{e:?}"),
            }
        }
        assert!(ok > 0 && stopped > 0, "{ok} {stopped}");
    }
    /// WinHTTP guarda conexiones aunque se cierre la sesión; con "Sin internet" no debe quedar ninguna.
    #[test]
    fn no_deja_la_conexion_abierta() {
        let (tx, closed) = channel();
        let (port, _, _rx) = serve(move |s, _| {
            let _ = s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\n\r\nhello");
            let _ = s.set_read_timeout(Some(Duration::from_secs(3)));
            let _ = tx.send(!matches!(s.read(&mut [0; 16]), Err(e) if matches!(e.kind(), std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock)));
        });
        assert_eq!(local(port, &Limits::default()), Ok(b"hello".to_vec()));
        assert_eq!(closed.recv_timeout(Duration::from_secs(5)), Ok(true));
    }
    #[test]
    fn codigos_de_error() {
        for (line, want) in [("429 Too Many", NetError::RateLimited), ("503 X", NetError::Server(503)), ("400 X", NetError::Server(400))] {
            let (port, _, _rx) = serve(move |s, _| {
                let _ = write!(s, "HTTP/1.1 {line}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
            });
            assert_eq!(local(port, &Limits::default()), Err(want.into()));
        }
    }
    #[test]
    fn exige_tls_y_puerto_cerrado() {
        let (port, _, _rx) = serve(|s, _| {
            let _ = s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n");
        });
        let r = get_from("127.0.0.1", port, true, "/", &Limits::default(), &|| false);
        assert!(matches!(r, Err(Fail::Error(_))), "{r:?}");
        let free = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        assert_eq!(local(free, &Limits::default()), Err(NetError::NoConnection.into()));
    }
    /// Red real: `cargo test -- --ignored`. El certificado no vale para la IP, así que debe rechazarse.
    #[test]
    #[ignore]
    fn rechaza_certificado_de_otro_nombre() {
        use std::net::ToSocketAddrs;
        let ip = ("api.open-meteo.com", 443).to_socket_addrs().unwrap().find(|a| a.is_ipv4()).unwrap().ip().to_string();
        crate::set_offline(false);
        assert_eq!(get(&ip, "/", &|| false), Err(NetError::NotSecure.into()));
    }
}
