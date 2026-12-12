//! El motor: mantiene la lista de carpetas de capturas, las vigila y copia
//! cada imagen nueva a la carpeta común.
//!
//! No tiene hilos propios: quien lo usa llama a [`Motor::paso`] varias veces
//! por segundo. Cada paso hace un poco de trabajo y vuelve enseguida.

use std::collections::{HashMap, HashSet, VecDeque};
use std::fs::{self, File, Metadata};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant, SystemTime};

use notify::{EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use serde::{Deserialize, Serialize};

use crate::actividad::Actividad;
use crate::config::{Config, FuenteGuardada};
use crate::fuentes::{self, Entorno, Fuente, Origen};
use crate::imagen;
use crate::procesos::Detector;
use crate::registro::Registro;
use crate::rutas;
use crate::traer::{FaseTraer, TraerUi, Traida};

pub const ARCHIVO_CONFIG: &str = "config.json";
pub const ARCHIVO_REGISTRO: &str = "importadas.json";
pub const ARCHIVO_ACTIVIDAD: &str = "actividad.log";

/// Cada cuánto se miran los procesos y si las carpetas siguen ahí.
const SONDEO: Duration = Duration::from_secs(5);
/// Cada cuánto se vuelven a mirar las carpetas de los launchers.
const REDESCUBRIR: Duration = Duration::from_secs(30);
/// Cada cuánto se repasan todas las carpetas por si se escapó algún aviso.
const REPASO: Duration = Duration::from_secs(300);
/// Tiempo sin cambios para dar un archivo por terminado.
const QUIETO: Duration = Duration::from_millis(600);
/// Trabajo máximo por paso, para no bloquear a quien pregunta el estado.
const TRAMO: Duration = Duration::from_millis(40);
const GUARDAR_CADA: Duration = Duration::from_secs(2);
/// Un archivo así de antiguo ya no se está escribiendo, tenga el final que tenga.
const ANTIGUO: Duration = Duration::from_secs(120);

struct EstadoFuente {
    fuente: Fuente,
    activa: bool,
    vigilando: bool,
    existe: bool,
    capturas: usize,
}

/// Archivo que apareció hace poco y quizá aún se está escribiendo.
struct Pendiente {
    fuente: String,
    tam: u64,
    cambio: Instant,
    visto: Instant,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct FuenteUi {
    pub id: String,
    pub nombre: String,
    pub launcher: String,
    pub carpeta: String,
    pub activa: bool,
    pub existe: bool,
    pub capturas: usize,
    pub origen: Origen,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct Progreso {
    pub hechas: usize,
    pub total: usize,
}

/// Todo lo que la ventana necesita para dibujarse.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct EstadoUi {
    pub configurado: bool,
    pub destino: String,
    pub destino_sugerido: String,
    /// Imágenes que hay ahora en la carpeta común.
    pub en_destino: usize,
    /// Capturas que hay en las carpetas activas de las instancias.
    pub capturas_encontradas: usize,
    pub juntando: Option<Progreso>,
    pub mover: bool,
    pub sufijo_instancia: bool,
    /// Lo rellena la app: el núcleo no sabe de inicio automático.
    pub autoinicio: bool,
    pub error: Option<String>,
    pub fuentes: Vec<FuenteUi>,
    /// Capturas de otra carpeta que se están revisando o trayendo.
    pub traer: Option<TraerUi>,
}

/// Resultado de un [`Motor::paso`].
#[derive(Clone, Copy, Debug, Default)]
pub struct Paso {
    /// Cambió algo que la ventana muestra.
    pub cambio: bool,
    /// Queda trabajo en cola: conviene volver a llamar sin esperar.
    pub ocupado: bool,
}

pub struct Motor {
    dir_config: PathBuf,
    env: Entorno,
    config: Config,
    /// `config.destino` ya normalizado.
    destino: Option<PathBuf>,
    registro: Registro,
    registro_sucio: Option<Instant>,
    fuentes: Vec<EstadoFuente>,
    vigilante: Option<RecommendedWatcher>,
    eventos: Receiver<notify::Result<notify::Event>>,
    pendientes: HashMap<PathBuf, Pendiente>,
    cola: VecDeque<(PathBuf, String)>,
    en_cola: HashSet<PathBuf>,
    lote_total: usize,
    lote_hechas: usize,
    lote_nuevas: usize,
    detectar_procesos: bool,
    detector: Option<Detector>,
    ult_sondeo: Option<Instant>,
    ult_descubrir: Option<Instant>,
    ult_repaso: Option<Instant>,
    en_destino: usize,
    error: Option<String>,
    avisadas: HashSet<String>,
    /// Carpeta suelta cuyas capturas se están revisando o trayendo.
    traida: Option<Traida>,
    actividad: Actividad,
}

impl Motor {
    pub fn nuevo(env: Entorno) -> Motor {
        Motor::con_opciones(env, true)
    }

    /// `detectar_procesos = false` deja fuera la detección del juego en
    /// marcha; lo usan las pruebas para no depender de lo que haya abierto.
    pub fn con_opciones(env: Entorno, detectar_procesos: bool) -> Motor {
        let dir_config = env.dir_config();
        let config = Config::cargar(&dir_config.join(ARCHIVO_CONFIG));
        let actividad = Actividad::nueva(&dir_config.join(ARCHIVO_ACTIVIDAD));
        let destino = config.destino.as_deref().map(rutas::normalizar);

        let mut registro = Registro::cargar(&dir_config.join(ARCHIVO_REGISTRO));
        let clave_destino = destino.as_deref().map(rutas::clave).unwrap_or_default();
        if registro.destino != clave_destino {
            registro = Registro { destino: clave_destino, importadas: HashMap::new() };
        }

        let (tx, eventos) = channel();
        let vigilante = match notify::recommended_watcher(tx) {
            Ok(v) => Some(v),
            Err(e) => {
                actividad.anotar(&format!("No se pudo crear el vigilante de carpetas: {e}"));
                None
            }
        };

        let mut motor = Motor {
            dir_config,
            env,
            config,
            destino,
            registro,
            registro_sucio: None,
            fuentes: Vec::new(),
            vigilante,
            eventos,
            pendientes: HashMap::new(),
            cola: VecDeque::new(),
            en_cola: HashSet::new(),
            lote_total: 0,
            lote_hechas: 0,
            lote_nuevas: 0,
            detectar_procesos,
            detector: None,
            ult_sondeo: None,
            ult_descubrir: None,
            ult_repaso: None,
            en_destino: 0,
            error: None,
            avisadas: HashSet::new(),
            traida: None,
            actividad,
        };
        motor.redescubrir();
        motor.ult_descubrir = Some(Instant::now());
        motor.contar_destino();
        motor.actividad.anotar(&format!("Inicio: {} carpetas de capturas conocidas", motor.fuentes.len()));
        motor
    }

    // ───────────────────────── ciclo ─────────────────────────

    /// Hace un tramo corto de trabajo. Hay que llamarlo varias veces por segundo.
    pub fn paso(&mut self) -> Paso {
        let mut cambio = false;

        while let Ok(resultado) = self.eventos.try_recv() {
            if let Ok(evento) = resultado {
                self.al_evento(evento);
            }
        }

        if toca(&mut self.ult_descubrir, REDESCUBRIR) {
            cambio |= self.redescubrir();
        }
        if toca(&mut self.ult_sondeo, SONDEO) {
            cambio |= self.sondear_procesos();
            cambio |= self.revisar_vigilancia();
        }
        if self.cola.is_empty() && toca(&mut self.ult_repaso, REPASO) {
            self.encolar_todo();
            cambio |= self.contar_destino();
        }

        cambio |= self.revisar_pendientes();

        if !self.cola.is_empty() {
            let limite = Instant::now() + TRAMO;
            while Instant::now() < limite {
                let Some((ruta, id)) = self.cola.pop_front() else { break };
                self.en_cola.remove(&ruta);
                self.lote_hechas += 1;
                self.procesar(&ruta, &id, true);
            }
            cambio = true;
            if self.cola.is_empty() {
                if self.lote_nuevas > 0 {
                    let cuantas = match self.lote_nuevas {
                        1 => "1 captura juntada".to_string(),
                        n => format!("{n} capturas juntadas"),
                    };
                    self.actividad.anotar(&format!("Repaso terminado: {cuantas}"));
                }
                self.lote_total = 0;
                self.lote_hechas = 0;
                self.lote_nuevas = 0;
                self.contar_destino();
                self.guardar_registro();
            }
        }

        cambio |= self.avanzar_traida();

        if self.registro_sucio.is_some_and(|t| t.elapsed() >= GUARDAR_CADA) {
            self.guardar_registro();
        }

        let trayendo = self.traida.as_ref().is_some_and(Traida::trabajando);
        Paso { cambio, ocupado: !self.cola.is_empty() || trayendo }
    }

    /// Da un tramo de trabajo a la carpeta que se está revisando o trayendo.
    fn avanzar_traida(&mut self) -> bool {
        let Some(traida) = self.traida.as_mut() else {
            return false;
        };
        let antes = traida.estado();
        if !traida.avanzar(TRAMO) {
            return false;
        }
        let ahora = traida.estado();
        self.en_destino += ahora.copiadas - antes.copiadas;
        if ahora.fase == FaseTraer::Terminada {
            let carpeta = traida.carpeta().display().to_string();
            let texto = if ahora.nuevas == 0 {
                format!("Revisada {carpeta}: sus {} capturas ya estaban", ahora.total)
            } else {
                format!(
                    "Traídas de {carpeta}: {} copiadas, {} ya estaban, {} con error",
                    ahora.copiadas, ahora.repetidas, ahora.fallidas
                )
            };
            self.actividad.anotar(&texto);
            self.contar_destino();
        }
        true
    }

    /// Guarda lo pendiente; se llama al cerrar la app.
    pub fn guardar_todo(&mut self) {
        self.guardar_registro();
    }

    // ───────────────────────── órdenes del usuario ─────────────────────────

    /// Fija la carpeta donde se juntan las capturas y empieza a juntarlas.
    pub fn fijar_destino(&mut self, ruta: &Path) -> Result<(), String> {
        if ruta.as_os_str().is_empty() {
            return Err("Elige una carpeta.".into());
        }
        if !ruta.is_absolute() {
            return Err("Escribe la ruta completa de la carpeta.".into());
        }
        fs::create_dir_all(ruta).map_err(|e| format!("No pude crear la carpeta: {e}"))?;
        let destino = rutas::normalizar(ruta);
        if let Some(ef) = self.fuentes.iter().find(|ef| rutas::dentro_de(&destino, &ef.fuente.carpeta)) {
            return Err(format!(
                "Esa es la carpeta de capturas de «{}». Elige otra para juntarlas.",
                ef.fuente.nombre
            ));
        }
        let prueba = destino.join(".craftshots.prueba");
        fs::write(&prueba, b"").map_err(|e| format!("No puedo escribir en esa carpeta: {e}"))?;
        let _ = fs::remove_file(&prueba);

        let clave = rutas::clave(&destino);
        if self.registro.destino != clave {
            self.registro = Registro { destino: clave, importadas: HashMap::new() };
            self.guardar_registro();
        }
        self.actividad.anotar(&format!("Carpeta de destino: {}", destino.display()));
        self.config.destino = Some(destino.clone());
        self.destino = Some(destino);
        self.guardar_config();

        self.cola.clear();
        self.en_cola.clear();
        self.pendientes.clear();
        self.traida = None;
        self.lote_total = 0;
        self.lote_hechas = 0;
        self.lote_nuevas = 0;
        self.error = None;
        self.contar_destino();
        self.revisar_vigilancia();
        self.encolar_todo();
        self.ult_repaso = Some(Instant::now());
        Ok(())
    }

    /// Cambia una opción (`mover` o `sufijo_instancia`). Devuelve si existía.
    pub fn fijar_opcion(&mut self, nombre: &str, valor: bool) -> bool {
        match nombre {
            "mover" => self.config.mover = valor,
            "sufijo_instancia" => self.config.sufijo_instancia = valor,
            _ => return false,
        }
        self.guardar_config();
        true
    }

    /// Activa o desactiva una carpeta de capturas.
    pub fn activar_fuente(&mut self, id: &str, activa: bool) {
        let Some(ef) = self.fuentes.iter_mut().find(|ef| ef.fuente.id == id) else {
            return;
        };
        ef.activa = activa;
        self.config.desactivadas.retain(|d| d != id);
        if !activa {
            self.config.desactivadas.push(id.to_string());
        }
        self.guardar_config();
        self.revisar_vigilancia();
    }

    /// Añade una carpeta elegida por el usuario: vale la de la instancia, la
    /// del juego o la propia `screenshots`. Devuelve el nombre que recibió.
    pub fn agregar_manual(&mut self, ruta: &Path) -> Result<String, String> {
        if !ruta.is_dir() {
            return Err("Esa carpeta no existe.".into());
        }
        let ruta = rutas::normalizar(ruta);
        let es_screenshots =
            ruta.file_name().is_some_and(|n| n.to_string_lossy().eq_ignore_ascii_case("screenshots"));
        let (carpeta, nombre) = if es_screenshots {
            let juego = ruta.parent().unwrap_or(&ruta).to_path_buf();
            (ruta.clone(), fuentes::nombre_de_juego(&juego))
        } else if let Some(juego) = fuentes::juego_en(&ruta) {
            (juego.join("screenshots"), fuentes::nombre_de_juego(&juego))
        } else if ruta.join("screenshots").is_dir() {
            (ruta.join("screenshots"), fuentes::nombre_de_juego(&ruta))
        } else if !listar_imagenes(&ruta, false).is_empty() {
            (ruta.clone(), fuentes::nombre_de_juego(&ruta))
        } else {
            return Err("No encontré una instancia de Minecraft ni capturas en esa carpeta.".into());
        };
        let fuente = Fuente::nueva(&nombre, "Añadidas a mano", &carpeta, Origen::Manual, false);
        if let Some(destino) = &self.destino {
            if rutas::dentro_de(&fuente.carpeta, destino) || rutas::dentro_de(destino, &fuente.carpeta) {
                return Err("Esa es la carpeta donde se juntan las capturas.".into());
            }
        }
        if self.fuentes.iter().any(|ef| ef.fuente.id == fuente.id) {
            return Err("Esa carpeta ya está en la lista.".into());
        }
        self.actividad.anotar(&format!("Carpeta añadida a mano: {}", fuente.carpeta.display()));
        self.config.fuentes_extra.push(guardada(&fuente));
        self.config.desactivadas.retain(|d| d != &fuente.id);
        self.guardar_config();
        self.agregar_fuente(fuente);
        self.revisar_vigilancia();
        Ok(nombre)
    }

    /// Quita una carpeta añadida a mano o detectada con el juego en marcha.
    pub fn quitar_fuente(&mut self, id: &str) {
        let Some(i) = self.fuentes.iter().position(|ef| ef.fuente.id == id) else {
            return;
        };
        if self.fuentes[i].fuente.origen == Origen::Launcher {
            return;
        }
        let ef = self.fuentes.remove(i);
        if ef.vigilando {
            if let Some(v) = self.vigilante.as_mut() {
                let _ = v.unwatch(&ef.fuente.carpeta);
            }
        }
        self.config.fuentes_extra.retain(|g| rutas::clave(&rutas::normalizar(&g.carpeta)) != id);
        self.config.desactivadas.retain(|d| d != id);
        self.guardar_config();
    }

    /// Empieza a revisar una carpeta donde el usuario guardaba capturas a
    /// mano. No copia nada: solo cuenta cuáles faltan en la carpeta común.
    /// El resultado se ve en [`EstadoUi::traer`].
    pub fn revisar_carpeta(&mut self, ruta: &Path) -> Result<(), String> {
        let Some(destino) = self.destino.clone() else {
            return Err("Primero elige la carpeta donde juntar las capturas.".into());
        };
        if self.traida.as_ref().is_some_and(|t| t.fase() == FaseTraer::Copiando) {
            return Err("Espera a que termine de traer la carpeta anterior.".into());
        }
        let normal = rutas::normalizar(ruta);
        if let Some(ef) = self.fuentes.iter().find(|ef| ef.activa && rutas::dentro_de(&normal, &ef.fuente.carpeta)) {
            return Err(format!("Esa carpeta es de «{}»: sus capturas ya se juntan solas.", ef.fuente.nombre));
        }
        self.traida = Some(Traida::nueva(&normal, &destino)?);
        Ok(())
    }

    /// El usuario vio la revisión y acepta: se copian las capturas que faltan.
    pub fn confirmar_traer(&mut self) -> bool {
        self.traida.as_mut().is_some_and(Traida::confirmar)
    }

    /// Descarta la revisión, detiene la copia o quita el resumen ya leído.
    /// Lo que ya se copió se queda en la carpeta común.
    pub fn cerrar_traer(&mut self) {
        if self.traida.take().is_some() {
            self.contar_destino();
        }
    }

    /// Repasa ahora todas las carpetas.
    pub fn sincronizar(&mut self) {
        self.redescubrir();
        self.revisar_vigilancia();
        self.encolar_todo();
        self.contar_destino();
    }

    /// Vuelve a contar la carpeta común: la ventana borró o recuperó una captura.
    pub fn recontar(&mut self) {
        self.contar_destino();
    }

    pub fn destino(&self) -> Option<&Path> {
        self.destino.as_deref()
    }

    pub fn dir_config(&self) -> &Path {
        &self.dir_config
    }

    pub fn estado(&self) -> EstadoUi {
        EstadoUi {
            configurado: self.destino.is_some(),
            destino: self.destino.as_ref().map(|d| d.display().to_string()).unwrap_or_default(),
            destino_sugerido: self.env.destino_sugerido().display().to_string(),
            en_destino: self.en_destino,
            capturas_encontradas: self.fuentes.iter().filter(|ef| ef.activa).map(|ef| ef.capturas).sum(),
            juntando: (self.lote_total > 0)
                .then_some(Progreso { hechas: self.lote_hechas.min(self.lote_total), total: self.lote_total }),
            mover: self.config.mover,
            sufijo_instancia: self.config.sufijo_instancia,
            autoinicio: false,
            error: self.error.clone(),
            fuentes: self
                .fuentes
                .iter()
                .map(|ef| FuenteUi {
                    id: ef.fuente.id.clone(),
                    nombre: ef.fuente.nombre.clone(),
                    launcher: ef.fuente.launcher.clone(),
                    carpeta: ef.fuente.carpeta.display().to_string(),
                    activa: ef.activa,
                    existe: ef.existe,
                    capturas: ef.capturas,
                    origen: ef.fuente.origen,
                })
                .collect(),
            traer: self.traida.as_ref().map(Traida::estado),
        }
    }

    // ───────────────────────── carpetas ─────────────────────────

    /// Vuelve a buscar las carpetas de los launchers y actualiza la lista.
    fn redescubrir(&mut self) -> bool {
        let mut cambio = false;
        let mut encontradas = fuentes::descubrir(&self.env);

        // Las carpetas guardadas se mantienen, salvo que un launcher ya las conozca.
        let mut vigentes = Vec::new();
        for g in &self.config.fuentes_extra {
            let f = Fuente::nueva(&g.nombre, &g.launcher, &g.carpeta, g.origen, g.recursiva);
            if encontradas.iter().any(|e| e.id == f.id) {
                continue;
            }
            vigentes.push(g.clone());
            encontradas.push(f);
        }
        if vigentes.len() != self.config.fuentes_extra.len() {
            self.config.fuentes_extra = vigentes;
            self.guardar_config();
        }

        // Fuera las que ya no existen (instancias borradas).
        let mut i = 0;
        while i < self.fuentes.len() {
            if encontradas.iter().any(|e| e.id == self.fuentes[i].fuente.id) {
                i += 1;
                continue;
            }
            let ef = self.fuentes.remove(i);
            if ef.vigilando {
                if let Some(v) = self.vigilante.as_mut() {
                    let _ = v.unwatch(&ef.fuente.carpeta);
                }
            }
            self.actividad.anotar(&format!("Ya no existe: {}", ef.fuente.carpeta.display()));
            cambio = true;
        }

        for f in encontradas {
            match self.fuentes.iter_mut().find(|ef| ef.fuente.id == f.id) {
                Some(ef) => {
                    if ef.fuente != f {
                        ef.fuente = f;
                        cambio = true;
                    }
                }
                None => {
                    self.agregar_fuente(f);
                    cambio = true;
                }
            }
        }
        cambio
    }

    fn agregar_fuente(&mut self, fuente: Fuente) {
        let activa = !self.config.desactivadas.contains(&fuente.id);
        let existe = fuente.carpeta.is_dir();
        let capturas = if existe { listar_imagenes(&fuente.carpeta, fuente.recursiva).len() } else { 0 };
        self.fuentes.push(EstadoFuente { fuente, activa, vigilando: false, existe, capturas });
    }

    /// Mira si hay un Minecraft en marcha en una carpeta que aún no se conoce.
    fn sondear_procesos(&mut self) -> bool {
        if !self.detectar_procesos {
            return false;
        }
        if self.detector.is_none() {
            self.detector = Detector::nuevo();
        }
        let Some(detector) = self.detector.as_mut() else {
            return false;
        };
        let mut cambio = false;
        for juego in detector.sondear() {
            let juego = rutas::normalizar(&juego);
            let fuente =
                Fuente::de_juego(&fuentes::nombre_de_juego(&juego), "Detectadas al jugar", &juego, Origen::EnUso);
            if self.fuentes.iter().any(|ef| ef.fuente.id == fuente.id) {
                continue;
            }
            self.actividad.anotar(&format!("Instancia detectada en marcha: {}", juego.display()));
            self.config.fuentes_extra.push(guardada(&fuente));
            self.guardar_config();
            self.agregar_fuente(fuente);
            cambio = true;
        }
        cambio
    }

    /// Empieza o deja de vigilar cada carpeta según corresponda.
    fn revisar_vigilancia(&mut self) -> bool {
        let mut cambio = false;
        let mut por_encolar = Vec::new();
        for i in 0..self.fuentes.len() {
            let carpeta = self.fuentes[i].fuente.carpeta.clone();
            let existe = carpeta.is_dir();
            if existe != self.fuentes[i].existe {
                self.fuentes[i].existe = existe;
                cambio = true;
            }
            let choca = self
                .destino
                .as_ref()
                .is_some_and(|d| rutas::dentro_de(&carpeta, d) || rutas::dentro_de(d, &carpeta));
            let quiere = self.destino.is_some() && self.fuentes[i].activa && existe && !choca;
            let vigilando = self.fuentes[i].vigilando;
            if quiere && !vigilando {
                let modo =
                    if self.fuentes[i].fuente.recursiva { RecursiveMode::Recursive } else { RecursiveMode::NonRecursive };
                let resultado = match self.vigilante.as_mut() {
                    Some(v) => v.watch(&carpeta, modo),
                    None => Ok(()), // sin vigilante quedan los repasos periódicos
                };
                match resultado {
                    Ok(()) => {
                        self.fuentes[i].vigilando = true;
                        por_encolar.push(i);
                        cambio = true;
                    }
                    Err(e) => {
                        if self.avisadas.insert(self.fuentes[i].fuente.id.clone()) {
                            self.actividad.anotar(&format!("No pude vigilar {}: {e}", carpeta.display()));
                        }
                    }
                }
            } else if !quiere && vigilando {
                if let Some(v) = self.vigilante.as_mut() {
                    let _ = v.unwatch(&carpeta);
                }
                self.fuentes[i].vigilando = false;
                cambio = true;
            }
        }
        for i in por_encolar {
            self.encolar_fuente(i);
        }
        cambio
    }

    fn encolar_todo(&mut self) {
        for i in 0..self.fuentes.len() {
            if self.fuentes[i].vigilando {
                self.encolar_fuente(i);
            }
        }
    }

    /// Pone en cola las imágenes de una carpeta que aún no se han juntado.
    fn encolar_fuente(&mut self, i: usize) {
        let carpeta = self.fuentes[i].fuente.carpeta.clone();
        let recursiva = self.fuentes[i].fuente.recursiva;
        let id = self.fuentes[i].fuente.id.clone();
        let lista = listar_imagenes(&carpeta, recursiva);
        self.fuentes[i].capturas = lista.len();
        for (ruta, meta) in lista {
            if self.registro.importadas.contains_key(&Registro::clave(&ruta, &meta)) {
                continue;
            }
            if self.pendientes.contains_key(&ruta) || !self.en_cola.insert(ruta.clone()) {
                continue;
            }
            self.cola.push_back((ruta, id.clone()));
            self.lote_total += 1;
        }
    }

    fn contar_destino(&mut self) -> bool {
        let n = match &self.destino {
            Some(d) => listar_imagenes(d, false).len(),
            None => 0,
        };
        let cambio = n != self.en_destino;
        self.en_destino = n;
        cambio
    }

    // ───────────────────────── archivos nuevos ─────────────────────────

    fn al_evento(&mut self, evento: notify::Event) {
        if !matches!(evento.kind, EventKind::Create(_) | EventKind::Modify(_) | EventKind::Any) {
            return;
        }
        for ruta in evento.paths {
            if !imagen::es_imagen(&ruta) {
                continue;
            }
            let Some(id) = self.fuente_de(&ruta) else { continue };
            let ahora = Instant::now();
            self.pendientes
                .entry(ruta)
                .and_modify(|p| p.cambio = ahora)
                .or_insert(Pendiente { fuente: id, tam: 0, cambio: ahora, visto: ahora });
        }
    }

    /// Carpeta vigilada a la que pertenece un archivo.
    fn fuente_de(&self, ruta: &Path) -> Option<String> {
        let clave = rutas::clave(ruta);
        let padre = ruta.parent().map(rutas::clave);
        let sep = if cfg!(windows) { '\\' } else { '/' };
        self.fuentes
            .iter()
            .filter(|ef| ef.vigilando)
            .find(|ef| {
                let id = &ef.fuente.id;
                padre.as_ref() == Some(id)
                    || (ef.fuente.recursiva && clave.starts_with(id.as_str()) && clave[id.len()..].starts_with(sep))
            })
            .map(|ef| ef.fuente.id.clone())
    }

    /// Junta los archivos recién aparecidos que ya terminaron de escribirse.
    fn revisar_pendientes(&mut self) -> bool {
        if self.pendientes.is_empty() {
            return false;
        }
        let ahora = Instant::now();
        let mut listos = Vec::new();
        let mut descartar = Vec::new();
        for (ruta, p) in self.pendientes.iter_mut() {
            match fs::metadata(ruta) {
                Ok(meta) if meta.is_file() => {
                    if meta.len() != p.tam {
                        p.tam = meta.len();
                        p.cambio = ahora;
                        continue;
                    }
                    let quieto = ahora.duration_since(p.cambio);
                    if meta.len() > 0 && quieto >= QUIETO && (imagen::completa(ruta) || quieto >= ANTIGUO) {
                        listos.push((ruta.clone(), p.fuente.clone()));
                    } else if ahora.duration_since(p.visto) > ANTIGUO * 2 {
                        descartar.push(ruta.clone());
                    }
                }
                _ => {
                    if ahora.duration_since(p.visto) > Duration::from_secs(10) {
                        descartar.push(ruta.clone());
                    }
                }
            }
        }
        for ruta in descartar {
            self.pendientes.remove(&ruta);
        }
        let mut cambio = false;
        for (ruta, id) in listos {
            self.pendientes.remove(&ruta);
            cambio |= self.procesar(&ruta, &id, false);
        }
        cambio
    }

    /// Junta un archivo si hace falta. `de_cola` indica que viene de un
    /// repaso y no de un aviso en directo.
    fn procesar(&mut self, ruta: &Path, id: &str, de_cola: bool) -> bool {
        let Some(destino) = self.destino.clone() else {
            return false;
        };
        let Some(ef) = self.fuentes.iter_mut().find(|ef| ef.fuente.id == id) else {
            return false;
        };
        if !ef.activa {
            return false;
        }
        let fuente = ef.fuente.clone();
        let Ok(meta) = fs::metadata(ruta) else {
            return false;
        };
        if !meta.is_file() || meta.len() == 0 {
            return false;
        }
        let clave = Registro::clave(ruta, &meta);
        if self.registro.importadas.contains_key(&clave) {
            return false;
        }
        if de_cola {
            // En un repaso el archivo puede estar a medio escribir: que espere.
            let edad = meta.modified().ok().and_then(|t| SystemTime::now().duration_since(t).ok());
            let reciente = edad.is_none_or(|e| e < Duration::from_secs(2));
            let antiguo = edad.is_some_and(|e| e >= ANTIGUO);
            if reciente || !(antiguo || imagen::completa(ruta)) {
                let ahora = Instant::now();
                self.pendientes.entry(ruta.to_path_buf()).or_insert(Pendiente {
                    fuente: id.to_string(),
                    tam: meta.len(),
                    cambio: ahora,
                    visto: ahora,
                });
                return false;
            }
        } else {
            ef.capturas += 1;
        }

        match importar(ruta, &meta, &fuente, &destino, self.config.mover, self.config.sufijo_instancia) {
            Ok(importada) => {
                if importada.nueva {
                    self.en_destino += 1;
                    if de_cola {
                        self.lote_nuevas += 1;
                    } else {
                        self.actividad.anotar(&format!("Captura nueva de «{}»: {}", fuente.nombre, importada.nombre));
                    }
                }
                self.registro.importadas.insert(clave, importada.nombre);
                self.registro_sucio.get_or_insert_with(Instant::now);
                self.error = None;
                true
            }
            Err(Fallo::Origen(_)) => false, // se reintenta en el siguiente repaso
            Err(Fallo::Destino(e)) => {
                let texto = format!("No pude guardar en {}: {e}", destino.display());
                if self.error.as_ref() != Some(&texto) {
                    self.actividad.anotar(&texto);
                }
                self.error = Some(texto);
                // Sin destino no tiene sentido seguir con la cola; el repaso periódico lo reintenta.
                self.cola.clear();
                self.en_cola.clear();
                self.pendientes.clear();
                true
            }
        }
    }

    // ───────────────────────── guardado ─────────────────────────

    fn guardar_config(&mut self) {
        if let Err(e) = self.config.guardar(&self.dir_config.join(ARCHIVO_CONFIG)) {
            self.actividad.anotar(&format!("No pude guardar la configuración: {e}"));
        }
    }

    fn guardar_registro(&mut self) {
        self.registro_sucio = None;
        if let Err(e) = self.registro.guardar(&self.dir_config.join(ARCHIVO_REGISTRO)) {
            self.actividad.anotar(&format!("No pude guardar el registro: {e}"));
        }
    }
}

/// Indica si ya pasó `cada` desde la última vez (y en ese caso reinicia la cuenta).
fn toca(ultimo: &mut Option<Instant>, cada: Duration) -> bool {
    let ahora = Instant::now();
    match ultimo {
        Some(t) if ahora.duration_since(*t) < cada => false,
        _ => {
            *ultimo = Some(ahora);
            true
        }
    }
}

fn guardada(fuente: &Fuente) -> FuenteGuardada {
    FuenteGuardada {
        carpeta: fuente.carpeta.clone(),
        nombre: fuente.nombre.clone(),
        launcher: fuente.launcher.clone(),
        origen: fuente.origen,
        recursiva: fuente.recursiva,
    }
}

/// Imágenes de una carpeta (y de sus subcarpetas si `recursiva`), por orden.
pub fn listar_imagenes(carpeta: &Path, recursiva: bool) -> Vec<(PathBuf, Metadata)> {
    let mut salida = Vec::new();
    let mut pila = vec![(carpeta.to_path_buf(), 0u8)];
    while let Some((dir, nivel)) = pila.pop() {
        let Ok(entradas) = fs::read_dir(&dir) else {
            continue;
        };
        for entrada in entradas.flatten() {
            let Ok(meta) = entrada.metadata() else {
                continue;
            };
            let ruta = entrada.path();
            if meta.is_dir() {
                if recursiva && nivel < 4 {
                    pila.push((ruta, nivel + 1));
                }
            } else if meta.is_file() && meta.len() > 0 && imagen::es_imagen(&ruta) {
                salida.push((ruta, meta));
            }
        }
    }
    salida.sort_by(|a, b| a.0.cmp(&b.0));
    salida
}

// ───────────────────────── copia de un archivo ─────────────────────────

/// Resultado de juntar un archivo.
#[derive(Debug, PartialEq)]
pub struct Importada {
    /// Nombre que tiene en la carpeta común.
    pub nombre: String,
    /// `false` si la carpeta común ya tenía ese mismo archivo.
    pub nueva: bool,
}

#[derive(Debug)]
pub enum Fallo {
    /// El archivo de origen no se pudo leer (por ejemplo, aún está en uso).
    Origen(io::Error),
    /// La carpeta común no admite el archivo.
    Destino(io::Error),
}

/// Lleva un archivo a la carpeta común sin pisar nada.
///
/// Conserva el nombre original. Si ya hay un archivo distinto con ese nombre
/// le añade el nombre de la instancia; si hay uno idéntico, no hace nada.
pub fn importar(
    origen: &Path,
    meta: &Metadata,
    fuente: &Fuente,
    destino: &Path,
    mover: bool,
    sufijo_instancia: bool,
) -> Result<Importada, Fallo> {
    if rutas::dentro_de(origen, destino) {
        return Err(Fallo::Origen(io::Error::other("el archivo ya está en la carpeta común")));
    }
    let nombre = origen
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .ok_or_else(|| Fallo::Origen(io::Error::other("ruta sin nombre de archivo")))?;
    let (base, ext) = match nombre.rsplit_once('.') {
        Some((b, e)) => (b.to_string(), e.to_string()),
        None => (nombre.clone(), String::new()),
    };
    // Bedrock nombra las capturas con un identificador; se les pone la fecha,
    // como hace Java, para que queden en orden junto a las demás.
    let base = if parece_uuid(&base) { fecha_como_minecraft(meta).unwrap_or(base) } else { base };
    let instancia = rutas::nombre_seguro(&fuente.nombre);
    let con_ext = |s: String| if ext.is_empty() { s } else { format!("{s}.{ext}") };

    fs::create_dir_all(destino).map_err(Fallo::Destino)?;
    File::open(origen).map_err(Fallo::Origen)?;
    // En una carpeta que se sincroniza con la nube se copia de verdad: el
    // servicio puede reemplazar o vaciar sus archivos, y con un enlace duro
    // eso alcanzaría también a la captura original de la instancia.
    let enlazar = !rutas::en_nube(destino);

    let mut candidatos = Vec::with_capacity(100);
    if !sufijo_instancia {
        candidatos.push(con_ext(base.clone()));
    }
    candidatos.push(con_ext(format!("{base} ({instancia})")));
    for n in 2..100 {
        candidatos.push(con_ext(format!("{base} ({instancia}) {n}")));
    }

    for candidato in candidatos {
        let ruta = destino.join(&candidato);
        match fs::symlink_metadata(&ruta) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                transferir(origen, meta, &ruta, mover, enlazar).map_err(Fallo::Destino)?;
                return Ok(Importada { nombre: candidato, nueva: true });
            }
            Err(e) => return Err(Fallo::Destino(e)),
            Ok(existente) => {
                let igual = existente.is_file()
                    && existente.len() == meta.len()
                    && mismo_contenido(origen, &ruta).unwrap_or(false);
                if igual {
                    if mover {
                        let _ = fs::remove_file(origen);
                    }
                    return Ok(Importada { nombre: candidato, nueva: false });
                }
            }
        }
    }
    Err(Fallo::Destino(io::Error::other("hay demasiados archivos con el mismo nombre")))
}

fn transferir(origen: &Path, meta: &Metadata, destino: &Path, mover: bool, enlazar: bool) -> io::Result<()> {
    if mover {
        if fs::rename(origen, destino).is_ok() {
            return Ok(());
        }
        // Otro disco: copiar y borrar el original.
        copiar(origen, meta, destino)?;
        let _ = fs::remove_file(origen);
        Ok(())
    } else {
        // En el mismo disco, un enlace duro no ocupa espacio extra.
        if enlazar && fs::hard_link(origen, destino).is_ok() {
            return Ok(());
        }
        copiar(origen, meta, destino)
    }
}

/// Copia con un nombre provisional y lo renombra al terminar, para que en la
/// carpeta común nunca se vea un archivo a medias.
fn copiar(origen: &Path, meta: &Metadata, destino: &Path) -> io::Result<()> {
    let mut parcial = destino.as_os_str().to_os_string();
    parcial.push(".parcial");
    let parcial = PathBuf::from(parcial);
    let resultado = (|| {
        fs::copy(origen, &parcial)?;
        if let Ok(fecha) = meta.modified() {
            if let Ok(archivo) = File::options().write(true).open(&parcial) {
                let _ = archivo.set_modified(fecha);
            }
        }
        fs::rename(&parcial, destino)
    })();
    if resultado.is_err() {
        let _ = fs::remove_file(&parcial);
    }
    resultado
}

pub(crate) fn mismo_contenido(a: &Path, b: &Path) -> io::Result<bool> {
    let mut fa = File::open(a)?;
    let mut fb = File::open(b)?;
    let mut ba = vec![0u8; 64 * 1024];
    let mut bb = vec![0u8; 64 * 1024];
    loop {
        let na = leer_lleno(&mut fa, &mut ba)?;
        let nb = leer_lleno(&mut fb, &mut bb)?;
        if na != nb || ba[..na] != bb[..nb] {
            return Ok(false);
        }
        if na == 0 {
            return Ok(true);
        }
    }
}

fn leer_lleno(archivo: &mut File, bufer: &mut [u8]) -> io::Result<usize> {
    let mut total = 0;
    while total < bufer.len() {
        match archivo.read(&mut bufer[total..])? {
            0 => break,
            n => total += n,
        }
    }
    Ok(total)
}

fn parece_uuid(texto: &str) -> bool {
    texto.len() == 36
        && texto.char_indices().all(|(i, c)| match i {
            8 | 13 | 18 | 23 => c == '-',
            _ => c.is_ascii_hexdigit(),
        })
}

/// Fecha de modificación con el formato de las capturas de Java: `2026-12-09_14.32.05`.
fn fecha_como_minecraft(meta: &Metadata) -> Option<String> {
    let fecha: chrono::DateTime<chrono::Local> = meta.modified().ok()?.into();
    Some(fecha.format("%Y-%m-%d_%H.%M.%S").to_string())
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn fuente(nombre: &str, carpeta: &Path) -> Fuente {
        Fuente::nueva(nombre, "Prueba", carpeta, Origen::Manual, false)
    }

    fn escribir(ruta: &Path, contenido: &[u8]) -> Metadata {
        fs::create_dir_all(ruta.parent().unwrap()).unwrap();
        fs::write(ruta, contenido).unwrap();
        fs::metadata(ruta).unwrap()
    }

    #[test]
    fn copia_conservando_el_nombre() {
        let tmp = tempfile::tempdir().unwrap();
        let origen = tmp.path().join("a/screenshots/2026-12-09_14.32.05.png");
        let meta = escribir(&origen, b"uno");
        let destino = tmp.path().join("fotos");
        let f = fuente("A", origen.parent().unwrap());
        let r = importar(&origen, &meta, &f, &destino, false, false).unwrap();
        assert_eq!(r, Importada { nombre: "2026-12-09_14.32.05.png".into(), nueva: true });
        assert_eq!(fs::read(destino.join(&r.nombre)).unwrap(), b"uno");
        assert!(origen.exists(), "copiar no quita el original");
    }

    #[test]
    fn mismo_nombre_y_distinto_contenido_recibe_el_nombre_de_la_instancia() {
        let tmp = tempfile::tempdir().unwrap();
        let destino = tmp.path().join("fotos");
        let nombre = "2026-12-09_14.32.05.png";
        let a = tmp.path().join("a/screenshots").join(nombre);
        let b = tmp.path().join("b/screenshots").join(nombre);
        let c = tmp.path().join("c/screenshots").join(nombre);
        let ma = escribir(&a, b"de a");
        let mb = escribir(&b, b"de b");
        let mc = escribir(&c, b"de c");
        let fa = fuente("Fabric: 26.2", a.parent().unwrap());
        let fb = fuente("Fabric: 26.2", b.parent().unwrap());
        assert!(importar(&a, &ma, &fa, &destino, false, false).unwrap().nueva);
        let rb = importar(&b, &mb, &fb, &destino, false, false).unwrap();
        assert_eq!(rb.nombre, "2026-12-09_14.32.05 (Fabric_ 26.2).png");
        let rc = importar(&c, &mc, &fb, &destino, false, false).unwrap();
        assert_eq!(rc.nombre, "2026-12-09_14.32.05 (Fabric_ 26.2) 2.png");
        assert_eq!(fs::read(destino.join(nombre)).unwrap(), b"de a");
        assert_eq!(fs::read(destino.join(&rb.nombre)).unwrap(), b"de b");
    }

    #[test]
    fn archivo_identico_no_se_duplica() {
        let tmp = tempfile::tempdir().unwrap();
        let destino = tmp.path().join("fotos");
        let a = tmp.path().join("a/screenshots/x.png");
        let b = tmp.path().join("b/screenshots/x.png");
        let ma = escribir(&a, b"igual");
        let mb = escribir(&b, b"igual");
        importar(&a, &ma, &fuente("A", a.parent().unwrap()), &destino, false, false).unwrap();
        let r = importar(&b, &mb, &fuente("B", b.parent().unwrap()), &destino, false, false).unwrap();
        assert_eq!(r, Importada { nombre: "x.png".into(), nueva: false });
        assert_eq!(fs::read_dir(&destino).unwrap().count(), 1);
    }

    #[test]
    fn sin_enlace_la_copia_es_independiente_del_original() {
        let tmp = tempfile::tempdir().unwrap();
        let a = tmp.path().join("a/screenshots/x.png");
        let ma = escribir(&a, b"original");
        let copia = tmp.path().join("nube/x.png");
        fs::create_dir_all(copia.parent().unwrap()).unwrap();
        transferir(&a, &ma, &copia, false, false).unwrap();
        // Escribir encima de la copia (sin reemplazar el archivo) no debe tocar el original.
        let mut abierta = File::options().write(true).open(&copia).unwrap();
        io::Write::write_all(&mut abierta, b"CAMBIADO").unwrap();
        drop(abierta);
        assert_eq!(fs::read(&a).unwrap(), b"original");
        assert_eq!(fs::read(&copia).unwrap(), b"CAMBIADO");
    }

    #[test]
    fn mover_quita_el_original() {
        let tmp = tempfile::tempdir().unwrap();
        let destino = tmp.path().join("fotos");
        let a = tmp.path().join("a/screenshots/x.png");
        let ma = escribir(&a, b"contenido");
        importar(&a, &ma, &fuente("A", a.parent().unwrap()), &destino, true, false).unwrap();
        assert!(!a.exists());
        assert_eq!(fs::read(destino.join("x.png")).unwrap(), b"contenido");
    }

    #[test]
    fn sufijo_de_instancia_opcional() {
        let tmp = tempfile::tempdir().unwrap();
        let destino = tmp.path().join("fotos");
        let a = tmp.path().join("a/screenshots/x.png");
        let ma = escribir(&a, b"contenido");
        let r = importar(&a, &ma, &fuente("Mi mundo", a.parent().unwrap()), &destino, false, true).unwrap();
        assert_eq!(r.nombre, "x (Mi mundo).png");
    }

    #[test]
    fn las_capturas_de_bedrock_reciben_la_fecha() {
        let tmp = tempfile::tempdir().unwrap();
        let destino = tmp.path().join("fotos");
        let a = tmp.path().join("b/Screenshots/1/5ea5248e-c9e9-41a9-bd91-cb62ab0c7deb.jpeg");
        let ma = escribir(&a, b"jpeg");
        let r = importar(&a, &ma, &fuente("Bedrock", &tmp.path().join("b/Screenshots")), &destino, false, false)
            .unwrap();
        let esperado = format!("{}.jpeg", fecha_como_minecraft(&ma).unwrap());
        assert_eq!(r.nombre, esperado);
        assert_eq!(r.nombre.len(), "2026-12-09_14.32.05.jpeg".len());
    }

    #[test]
    fn nunca_toca_un_archivo_que_ya_esta_en_el_destino() {
        let tmp = tempfile::tempdir().unwrap();
        let destino = tmp.path().join("fotos");
        let dentro = destino.join("x.png");
        let m = escribir(&dentro, b"contenido");
        let r = importar(&dentro, &m, &fuente("A", &destino), &destino, true, false);
        assert!(matches!(r, Err(Fallo::Origen(_))));
        assert!(dentro.exists());
    }
}
