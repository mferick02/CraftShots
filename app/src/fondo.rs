//! Proceso de fondo: vive en la bandeja del sistema, mueve el motor y abre
//! la ventana cuando el usuario la pide.

use std::io::{BufRead, BufReader};
use std::path::Path;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use craftshots_core::{Entorno, EstadoUi, FaseTraer, Motor};
use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};

use crate::comun::{abrir_carpeta, capturas, numero, tomar};
use crate::protocolo::{Mensaje, Orden, escribir};
use crate::{autoinicio, unica};

type MotorCompartido = Arc<Mutex<Motor>>;

/// Pausa del hilo del motor cuando no hay trabajo.
const DESCANSO: Duration = Duration::from_millis(250);
/// Separación mínima entre dos envíos de estado a la ventana.
const ENTRE_ENVIOS: Duration = Duration::from_millis(120);

pub fn ejecutar(oculto: bool) {
    let env = Entorno::del_sistema();
    let dir_config = env.dir_config();
    let Some(unica) = unica::Unica::tomar(&dir_config) else {
        // Ya hay una copia en marcha: que muestre su ventana.
        unica::pedir_ventana(&dir_config);
        return;
    };
    if !despedir_anterior(&env) {
        return;
    }
    autoinicio::reparar();

    let motor: MotorCompartido = Arc::new(Mutex::new(Motor::nuevo(env)));
    let ventana = Arc::new(Ventana::default());
    let resumen = Arc::new(Mutex::new(String::from("CraftShots")));

    {
        let (motor, ventana, resumen) = (motor.clone(), ventana.clone(), resumen.clone());
        std::thread::spawn(move || ciclo_motor(&motor, &ventana, &resumen));
    }

    // Al arrancar con Windows no se muestra nada, salvo que falte configurar.
    let configurado = tomar(&motor).estado().configurado;
    if !oculto || !configurado {
        ventana.abrir(&motor);
    }

    bucle_bandeja(&motor, &ventana, &resumen, &unica);

    ventana.cerrar();
    tomar(&motor).guardar_todo();
}

/// La app se llamaba «Capturas MC». Si esa versión sigue abierta, pide
/// cerrarla para que no trabajen dos a la vez, y después hereda su
/// configuración. Devuelve `false` si el usuario prefiere dejarlo.
fn despedir_anterior(env: &Entorno) -> bool {
    let anterior = env.dir_config_anterior();
    while unica::abierta_version_anterior(&anterior) {
        let respuesta = rfd::MessageDialog::new()
            .set_level(rfd::MessageLevel::Info)
            .set_title("CraftShots")
            .set_description(
                "Capturas MC ahora se llama CraftShots, y la versión anterior sigue abierta.\n\n\
                 Ciérrala desde su icono junto al reloj (clic derecho, Salir) y pulsa Aceptar. \
                 Tu carpeta y tus ajustes se conservan.",
            )
            .set_buttons(rfd::MessageButtons::OkCancel)
            .show();
        if respuesta != rfd::MessageDialogResult::Ok {
            return false;
        }
    }
    // Si fallara, la app pide la carpeta como la primera vez; no se pierde ninguna captura.
    let _ = craftshots_core::config::heredar(&anterior, &env.dir_config());
    true
}

/// Da pasos al motor y avisa a la ventana cuando cambia algo.
fn ciclo_motor(motor: &MotorCompartido, ventana: &Ventana, resumen: &Mutex<String>) {
    let mut ultimo_envio: Option<Instant> = None;
    let mut pendiente = true;
    loop {
        let paso = tomar(motor).paso();
        pendiente |= paso.cambio;
        if pendiente && ultimo_envio.is_none_or(|t| t.elapsed() >= ENTRE_ENVIOS) {
            let estado = estado_completo(motor);
            *tomar(resumen) = texto_resumen(&estado);
            ventana.enviar(&Mensaje::Estado(Box::new(estado)));
            ultimo_envio = Some(Instant::now());
            pendiente = false;
        }
        if !paso.ocupado {
            std::thread::sleep(DESCANSO);
        }
    }
}

fn estado_completo(motor: &MotorCompartido) -> EstadoUi {
    let mut estado = tomar(motor).estado();
    estado.autoinicio = autoinicio::activo();
    estado
}

/// Texto que se ve al pasar el ratón por el icono de la bandeja.
fn texto_resumen(estado: &EstadoUi) -> String {
    if !estado.configurado {
        "CraftShots: falta elegir la carpeta".to_string()
    } else if let Some(p) = estado.juntando {
        format!("CraftShots: juntando {} de {}", numero(p.hechas), numero(p.total))
    } else if let Some(t) = estado.traer.as_ref().filter(|t| t.fase == FaseTraer::Copiando) {
        format!("CraftShots: trayendo {} de {}", numero(t.hechas), numero(t.nuevas))
    } else if estado.error.is_some() {
        "CraftShots: no puedo guardar las capturas".to_string()
    } else {
        format!("CraftShots: {} en tu carpeta", capturas(estado.en_destino))
    }
}

/// Ejecuta lo que pide la ventana.
fn aplicar(motor: &MotorCompartido, ventana: &Ventana, orden: Orden) {
    let mut aviso = None;
    {
        let mut motor = tomar(motor);
        match orden {
            Orden::Configurar { destino, autoinicio } => match motor.fijar_destino(Path::new(&destino)) {
                Ok(()) => {
                    if let Err(e) = autoinicio::fijar(autoinicio) {
                        aviso = Some(format!("No pude cambiar el inicio con Windows: {e}"));
                    }
                }
                Err(e) => aviso = Some(e),
            },
            Orden::Destino { destino } => {
                if let Err(e) = motor.fijar_destino(Path::new(&destino)) {
                    aviso = Some(e);
                }
            }
            Orden::Opcion { nombre, valor } => {
                if nombre == "autoinicio" {
                    if let Err(e) = autoinicio::fijar(valor) {
                        aviso = Some(format!("No pude cambiar el inicio con Windows: {e}"));
                    }
                } else {
                    motor.fijar_opcion(&nombre, valor);
                }
            }
            Orden::Fuente { id, activa } => motor.activar_fuente(&id, activa),
            Orden::Quitar { id } => motor.quitar_fuente(&id),
            Orden::Agregar { ruta } => {
                if let Err(e) = motor.agregar_manual(Path::new(&ruta)) {
                    aviso = Some(e);
                }
            }
            Orden::Sincronizar => motor.sincronizar(),
            Orden::Recontar => motor.recontar(),
            Orden::Revisar { ruta } => {
                if let Err(e) = motor.revisar_carpeta(Path::new(&ruta)) {
                    aviso = Some(e);
                }
            }
            Orden::Traer => {
                motor.confirmar_traer();
            }
            Orden::CerrarTraer => motor.cerrar_traer(),
        }
    }
    if let Some(texto) = aviso {
        ventana.enviar(&Mensaje::Aviso(texto));
    }
    ventana.enviar(&Mensaje::Estado(Box::new(estado_completo(motor))));
}

// ───────────────────────── la ventana (proceso hijo) ─────────────────────────

struct Hijo {
    proceso: Child,
    entrada: ChildStdin,
}

/// La ventana es este mismo programa lanzado con `--ventana`. Así el
/// proceso de fondo no carga nada gráfico mientras la ventana está cerrada.
#[derive(Default)]
struct Ventana {
    hijo: Mutex<Option<Hijo>>,
}

impl Ventana {
    /// Abre la ventana, o la trae al frente si ya estaba abierta.
    fn abrir(self: &Arc<Self>, motor: &MotorCompartido) {
        {
            let mut hijo = tomar(&self.hijo);
            if let Some(h) = hijo.as_mut() {
                if matches!(h.proceso.try_wait(), Ok(None)) {
                    unica::ceder_primer_plano(h.proceso.id());
                    if escribir(&mut h.entrada, &Mensaje::Enfocar).is_ok() {
                        return;
                    }
                }
                *hijo = None;
            }
            let Ok(exe) = std::env::current_exe() else { return };
            let lanzado = Command::new(exe)
                .arg("--ventana")
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn();
            let Ok(mut proceso) = lanzado else { return };
            let (Some(entrada), Some(salida)) = (proceso.stdin.take(), proceso.stdout.take()) else {
                let _ = proceso.kill();
                return;
            };
            unica::ceder_primer_plano(proceso.id());
            let pid = proceso.id();
            *hijo = Some(Hijo { proceso, entrada });

            // Un hilo lee lo que pide esta ventana hasta que se cierre.
            let (yo, motor) = (self.clone(), motor.clone());
            std::thread::spawn(move || {
                for linea in BufReader::new(salida).lines() {
                    let Ok(linea) = linea else { break };
                    if let Ok(orden) = serde_json::from_str::<Orden>(&linea) {
                        aplicar(&motor, &yo, orden);
                    }
                }
                yo.olvidar(pid);
            });
        }
        self.enviar(&Mensaje::Estado(Box::new(estado_completo(motor))));
    }

    /// Manda un mensaje a la ventana si está abierta.
    fn enviar(&self, mensaje: &Mensaje) {
        let mut hijo = tomar(&self.hijo);
        if let Some(h) = hijo.as_mut() {
            if escribir(&mut h.entrada, mensaje).is_err() {
                *hijo = None;
            }
        }
    }

    /// La ventana con ese identificador se cerró.
    fn olvidar(&self, pid: u32) {
        let mut hijo = tomar(&self.hijo);
        if let Some(h) = hijo.as_mut() {
            if h.proceso.id() == pid {
                let _ = h.proceso.wait();
                *hijo = None;
            }
        }
    }

    fn cerrar(&self) {
        if let Some(mut h) = tomar(&self.hijo).take() {
            let _ = h.proceso.kill();
            let _ = h.proceso.wait();
        }
    }
}

// ───────────────────────── bandeja del sistema ─────────────────────────

fn icono_bandeja() -> Option<Icon> {
    #[cfg(windows)]
    {
        use windows_sys::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CXSMICON, SM_CYSMICON};
        // El icono incrustado en el `.exe` trae el tamaño exacto para cada escala de pantalla.
        let (ancho, alto) = unsafe { (GetSystemMetrics(SM_CXSMICON), GetSystemMetrics(SM_CYSMICON)) };
        if ancho > 0 && alto > 0 {
            if let Ok(icono) = Icon::from_resource(1, Some((ancho as u32, alto as u32))) {
                return Some(icono);
            }
        }
    }
    Icon::from_rgba(include_bytes!("../iconos/icono_32.rgba").to_vec(), 32, 32).ok()
}

/// Crea el icono de la bandeja y atiende sus clics hasta que el usuario elige «Salir».
#[cfg(windows)]
fn bucle_bandeja(motor: &MotorCompartido, ventana: &Arc<Ventana>, resumen: &Mutex<String>, unica: &unica::Unica) {
    use std::ptr::null_mut;

    use windows_sys::Win32::UI::WindowsAndMessaging::{
        DispatchMessageW, GetMessageW, MSG, SetTimer, TranslateMessage, WM_TIMER,
    };

    let menu = Menu::new();
    let _ = menu.append_items(&[
        &MenuItem::with_id("ventana", "Abrir CraftShots", true, None),
        &MenuItem::with_id("carpeta", "Abrir carpeta de capturas", true, None),
        &PredefinedMenuItem::separator(),
        &MenuItem::with_id("salir", "Salir", true, None),
    ]);
    let mut constructor =
        TrayIconBuilder::new().with_menu(Box::new(menu)).with_tooltip("CraftShots").with_menu_on_left_click(false);
    if let Some(icono) = icono_bandeja() {
        constructor = constructor.with_icon(icono);
    }
    let bandeja = constructor.build().ok();
    if bandeja.is_none() {
        // Sin icono en la bandeja, la ventana es la única forma de ver la app.
        ventana.abrir(motor);
    }

    let mut texto_actual = String::new();
    let mut mensaje: MSG = unsafe { std::mem::zeroed() };
    unsafe { SetTimer(null_mut(), 0, 400, None) };
    loop {
        if unsafe { GetMessageW(&mut mensaje, null_mut(), 0, 0) } <= 0 {
            break;
        }
        if mensaje.message == WM_TIMER && mensaje.hwnd.is_null() {
            if unica.piden_ventana() {
                ventana.abrir(motor);
            }
            let texto = tomar(resumen).clone();
            if texto != texto_actual {
                if let Some(b) = &bandeja {
                    let _ = b.set_tooltip(Some(&texto));
                }
                texto_actual = texto;
            }
        } else {
            unsafe {
                TranslateMessage(&mensaje);
                DispatchMessageW(&mensaje);
            }
        }

        let mut salir = false;
        while let Ok(evento) = MenuEvent::receiver().try_recv() {
            match evento.id.0.as_str() {
                "ventana" => ventana.abrir(motor),
                "carpeta" => {
                    let destino = tomar(motor).destino().map(Path::to_path_buf);
                    match destino {
                        Some(d) => abrir_carpeta(&d),
                        None => ventana.abrir(motor),
                    }
                }
                "salir" => salir = true,
                _ => {}
            }
        }
        while let Ok(evento) = TrayIconEvent::receiver().try_recv() {
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = evento {
                ventana.abrir(motor);
            }
        }
        if salir {
            break;
        }
    }
}

#[cfg(not(windows))]
fn bucle_bandeja(_: &MotorCompartido, _: &Arc<Ventana>, _: &Mutex<String>, _: &unica::Unica) {
    compile_error!("La bandeja del sistema de CraftShots solo está hecha para Windows.");
}
