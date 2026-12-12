//! Los hilos que miran las capturas para saber quién sale en ellas.
//!
//! Solo trabajan con la ventana abierta y con la prioridad más baja, para no
//! quitarle nada al juego. Lo que averiguan se guarda cada pocos segundos: al
//! volver a abrir la ventana siguen por donde iban.

use std::collections::HashSet;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant, SystemTime};

use craftshots_core::{Captura, Entorno};
use craftshots_jugadores::album::{self, Album, Encargo, Resultado};
use craftshots_jugadores::analisis::Analista;
use craftshots_jugadores::recursos::Recursos;
use craftshots_jugadores::registros::Conocidos;
use eframe::egui;

use crate::comun::tomar;

const ENTRE_GUARDADOS: Duration = Duration::from_secs(10);

/// En qué anda el análisis.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Fase {
    /// No hay a quién buscar.
    #[default]
    Parado,
    /// Leyendo la letra y las skins que tiene guardadas el juego.
    Preparando,
    Mirando,
    /// No hay ningún Minecraft del que sacar la letra: solo se puede buscar por la skin.
    SinLetra,
}

#[derive(Default)]
struct Datos {
    album: Album,
    /// Nombre, ruta y momento de cada captura, de la más nueva a la más antigua.
    capturas: Vec<(String, PathBuf, SystemTime)>,
    en_curso: HashSet<String>,
    fase: Fase,
    conocidos: Conocidos,
    /// Cambia cada vez que cambia algo de lo anterior.
    version: u64,
    por_guardar: bool,
    guardado: Option<Instant>,
    en_marcha: bool,
    cerrar: bool,
}

struct Mesa {
    datos: Mutex<Datos>,
    aviso: Condvar,
    dir: PathBuf,
}

/// El álbum de jugadores y los hilos que lo van llenando.
pub struct Analisis {
    mesa: Arc<Mesa>,
    env: Entorno,
    ctx: egui::Context,
}

impl Analisis {
    /// `dir` es la carpeta donde se guardan el álbum y las skins.
    pub fn nuevo(ctx: &egui::Context, env: Entorno, dir: PathBuf) -> Analisis {
        let album = Album::cargar(&dir.join(album::ARCHIVO));
        let datos = Datos { album, version: 1, ..Datos::default() };
        let mesa = Arc::new(Mesa { datos: Mutex::new(datos), aviso: Condvar::new(), dir });
        Analisis { mesa, env, ctx: ctx.clone() }
    }

    pub fn carpeta_skins(&self) -> PathBuf {
        self.mesa.dir.join(album::CARPETA_SKINS)
    }

    pub fn version(&self) -> u64 {
        tomar(&self.mesa.datos).version
    }

    pub fn fase(&self) -> Fase {
        tomar(&self.mesa.datos).fase
    }

    pub fn leer<R>(&self, f: impl FnOnce(&Album, &Conocidos) -> R) -> R {
        let d = tomar(&self.mesa.datos);
        f(&d.album, &d.conocidos)
    }

    /// Cambia el álbum, lo guarda y pone a los hilos con lo que falte.
    pub fn cambiar<R>(&self, f: impl FnOnce(&mut Album) -> R) -> R {
        let mut d = tomar(&self.mesa.datos);
        let r = f(&mut d.album);
        d.version += 1;
        d.por_guardar = true;
        self.mesa.guardar(&mut d);
        self.mesa.aviso.notify_all();
        r
    }

    pub fn poner_capturas(&self, capturas: &[Captura]) {
        let mut d = tomar(&self.mesa.datos);
        d.capturas = capturas.iter().map(|c| (c.nombre.clone(), c.ruta.clone(), c.momento())).collect();
        d.version += 1;
        self.mesa.aviso.notify_all();
    }

    /// Lanza los hilos la primera vez que hacen falta.
    pub fn arrancar(&self) {
        if std::mem::replace(&mut tomar(&self.mesa.datos).en_marcha, true) {
            return;
        }
        let (mesa, env, ctx) = (self.mesa.clone(), self.env.clone(), self.ctx.clone());
        std::thread::spawn(move || trabajar(&mesa, &env, &ctx));
    }
}

impl Drop for Analisis {
    fn drop(&mut self) {
        let mut d = tomar(&self.mesa.datos);
        d.cerrar = true;
        self.mesa.guardar(&mut d);
        self.mesa.aviso.notify_all();
    }
}

impl Mesa {
    fn guardar(&self, d: &mut Datos) {
        if d.por_guardar {
            // Si falla (disco lleno, sin permiso) se vuelve a intentar con el siguiente cambio.
            d.por_guardar = d.album.guardar(&self.dir.join(album::ARCHIVO)).is_err();
            d.guardado = Some(Instant::now());
        }
    }

    /// Espera a que haya algo que hacer. `None` si hay que terminar.
    fn esperar<T>(&self, listo: impl Fn(&mut Datos) -> Option<T>) -> Option<T> {
        let mut d = tomar(&self.datos);
        loop {
            if d.cerrar {
                return None;
            }
            if let Some(t) = listo(&mut d) {
                return Some(t);
            }
            self.guardar(&mut d);
            d = self.aviso.wait(d).unwrap_or_else(|e| e.into_inner());
        }
    }

    fn cambiar_fase(&self, fase: Fase, ctx: &egui::Context) {
        let mut d = tomar(&self.datos);
        d.fase = fase;
        d.version += 1;
        ctx.request_repaint();
    }
}

impl Datos {
    /// La próxima captura que mirar. Primero los nombres de todas, que es lo
    /// que más dice; después, las caras.
    fn siguiente(&mut self) -> Option<(Encargo, PathBuf, SystemTime)> {
        let mut despues = None;
        for (nombre, ruta, momento) in &self.capturas {
            if self.en_curso.contains(nombre) {
                continue;
            }
            let Some(encargo) = self.album.pendiente(nombre) else { continue };
            let urgente = !encargo.nombres.is_empty();
            if urgente || despues.is_none() {
                despues = Some((encargo, ruta.clone(), *momento));
            }
            if urgente {
                break;
            }
        }
        let elegida = despues?;
        self.en_curso.insert(elegida.0.captura.clone());
        Some(elegida)
    }
}

fn trabajar(mesa: &Mesa, env: &Entorno, ctx: &egui::Context) {
    prioridad_baja();
    let recursos = Recursos::buscar(env);
    std::thread::scope(|s| {
        s.spawn(|| {
            prioridad_baja();
            let conocidos = Conocidos::leer(&recursos.registros);
            let mut d = tomar(&mesa.datos);
            // Por si se añadió a sí mismo antes de saber cuál es su cuenta.
            for persona in &mut d.album.personas {
                persona.propia |= conocidos.cuenta.as_ref() == Some(&persona.nombre);
            }
            d.conocidos = conocidos;
            d.version += 1;
            ctx.request_repaint();
        });
        analizar(mesa, &recursos, ctx);
    });
}

fn analizar(mesa: &Mesa, recursos: &Recursos, ctx: &egui::Context) {
    // Preparar el análisis cuesta: solo cuando ya hay a quién buscar.
    if mesa.esperar(|d| (!d.album.personas.is_empty()).then_some(())).is_none() {
        return;
    }
    mesa.cambiar_fase(Fase::Preparando, ctx);
    let analista = Analista::preparar(recursos, &mesa.dir);
    mesa.cambiar_fase(if analista.sabe_leer() { Fase::Mirando } else { Fase::SinLetra }, ctx);

    let hilos = std::thread::available_parallelism().map_or(1, |n| n.get() / 3).clamp(1, 4);
    std::thread::scope(|s| {
        for _ in 0..hilos {
            s.spawn(|| {
                prioridad_baja();
                while let Some((encargo, ruta, momento)) = mesa.esperar(Datos::siguiente) {
                    let captura = encargo.captura.clone();
                    let copia = encargo.clone();
                    // Una captura rara no debe parar el análisis de las demás.
                    let resultado = catch_unwind(AssertUnwindSafe(|| analista.mirar(&ruta, momento, encargo)))
                        .unwrap_or_else(|_| Resultado { encargo: copia, sitios: Vec::new() });
                    let mut d = tomar(&mesa.datos);
                    d.album.apuntar(resultado);
                    d.en_curso.remove(&captura);
                    d.version += 1;
                    d.por_guardar = true;
                    if d.guardado.is_none_or(|t| t.elapsed() > ENTRE_GUARDADOS) {
                        mesa.guardar(&mut d);
                    }
                    drop(d);
                    ctx.request_repaint();
                }
            });
        }
    });
}

/// Este hilo solo trabaja cuando nadie más necesita el procesador ni el disco.
fn prioridad_baja() {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::System::Threading::{
            GetCurrentThread, SetThreadPriority, THREAD_MODE_BACKGROUND_BEGIN,
        };
        SetThreadPriority(GetCurrentThread(), THREAD_MODE_BACKGROUND_BEGIN);
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn primero_se_buscan_los_nombres_y_despues_las_caras() {
        let mut d = Datos::default();
        d.capturas = ["c", "b", "a"].map(|n| (n.to_string(), PathBuf::from(n), SystemTime::UNIX_EPOCH)).into();
        assert!(d.siguiente().is_none(), "sin personas no hay nada que mirar");
        d.album.anadir_persona("Ana", false);
        d.album.anadir_skin("Ana", "x", true);
        let mut orden = Vec::new();
        while let Some((encargo, ..)) = d.siguiente() {
            orden.push((encargo.captura.clone(), encargo.caras.len()));
            d.en_curso.remove(&encargo.captura);
            d.album.apuntar(Resultado { encargo, sitios: vec![] });
        }
        let esperado = [("c", 0), ("b", 0), ("a", 0), ("c", 1), ("b", 1), ("a", 1)];
        assert_eq!(orden, esperado.map(|(n, caras)| (n.to_string(), caras)));
    }

    #[test]
    fn dos_hilos_no_cogen_la_misma_captura() {
        let mut d = Datos::default();
        d.capturas = ["b", "a"].map(|n| (n.to_string(), PathBuf::from(n), SystemTime::UNIX_EPOCH)).into();
        d.album.anadir_persona("Ana", false);
        assert_eq!(d.siguiente().unwrap().0.captura, "b");
        assert_eq!(d.siguiente().unwrap().0.captura, "a");
        assert!(d.siguiente().is_none());
    }
}
