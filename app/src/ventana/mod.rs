//! La ventana de CraftShots.
//!
//! Es un proceso aparte que el de fondo lanza con `--ventana`. Recibe el
//! estado por su entrada estándar y devuelve órdenes por la salida estándar.
//! Al cerrarla, este proceso termina y el de fondo sigue en la bandeja.
//!
//! Las imágenes las lee ella misma de la carpeta común, y también manda a la
//! papelera las que el usuario elimina; después avisa al proceso de fondo
//! para que vuelva a contar.

mod analista;
mod estilo;
mod galeria;
mod imagenes;
mod jugadores;
mod paginas;
#[cfg(test)]
mod pruebas;
mod tareas;
mod visor;

use std::collections::HashSet;
use std::io::BufRead;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use craftshots_core::{Captura, Entorno, EstadoUi, FaseTraer, TraerUi};
use eframe::egui;
use egui::{Align, Align2, Color32, CornerRadius, Key, Layout, Modifiers, Rect, RichText, Role, Sense, Ui, WidgetInfo, vec2};

use crate::comun::{abrir_carpeta, capturas, mostrar_en_carpeta, numero, tomar};
use crate::protocolo::{Mensaje, Orden, escribir};
use estilo::{boton_icono, icono, negrita, tenue};
use galeria::Galeria;
use imagenes::{Estado, Imagenes};
use jugadores::{Jugadores, Peticion};
use paginas::Eleccion;
use tareas::{Hecho, Tarea};
use visor::{Pedido, Visor};

const ALTO_BARRA: f32 = 56.0;
/// Separación mínima entre dos lecturas de la carpeta común.
const ENTRE_LISTAS: Duration = Duration::from_millis(800);
/// Cuánto se queda en pantalla una nota, en segundos.
const DURA_NOTA: f64 = 7.0;

/// Lo que el hilo lector deja para que la ventana lo recoja.
#[derive(Default)]
struct Compartido {
    estado: Option<EstadoUi>,
    aviso: Option<String>,
    enfocar: bool,
    cerrar: bool,
}

/// Opciones de la ventana para pruebas: mostrar un estado guardado en un
/// archivo en vez de hablar con el proceso de fondo, y guardar una imagen.
#[derive(Default)]
pub struct Prueba {
    pub estado: Option<String>,
    pub captura: Option<String>,
    pub tema: Option<String>,
    /// Pestaña que se abre al empezar.
    pub pestana: Option<String>,
    /// Captura que se abre en el visor al empezar (0 es la más nueva).
    pub visor: Option<String>,
    /// Carpeta del álbum de jugadores, en vez de la de siempre.
    pub album: Option<String>,
    /// Jugador cuya página se abre al empezar.
    pub jugador: Option<String>,
}

pub fn ejecutar(prueba: Prueba) {
    let compartido = Arc::new(Mutex::new(Compartido::default()));
    let de_prueba = prueba.estado.is_some();
    if let Some(archivo) = &prueba.estado {
        match std::fs::read_to_string(archivo).ok().and_then(|t| serde_json::from_str::<EstadoUi>(&t).ok()) {
            Some(estado) => tomar(&compartido).estado = Some(estado),
            None => {
                eprintln!("No pude leer el estado de {archivo}");
                return;
            }
        }
    }

    let icono = egui::IconData {
        rgba: include_bytes!("../../iconos/icono_128.rgba").to_vec(),
        width: 128,
        height: 128,
    };
    let opciones = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("CraftShots")
            .with_inner_size([1280.0, 760.0])
            .with_min_inner_size([760.0, 520.0])
            .with_maximized(true)
            .with_icon(icono),
        ..Default::default()
    };
    let resultado = eframe::run_native(
        "craftshots",
        opciones,
        Box::new(move |cc| {
            let ctx = &cc.egui_ctx;
            match prueba.tema.as_deref() {
                Some("oscuro") => ctx.set_theme(egui::Theme::Dark),
                Some("claro") => ctx.set_theme(egui::Theme::Light),
                _ => {}
            }
            if !de_prueba {
                leer_mensajes(compartido.clone(), ctx.clone());
            }
            let (tareas, hechos) = tareas::arrancar(ctx.clone());
            let env = Entorno::del_sistema();
            let dir_album = prueba.album.map_or_else(|| env.dir_config(), PathBuf::from);
            let jugadores = Jugadores::nuevo(ctx, env, dir_album);
            let mut app = App::nueva(ctx, compartido, tareas, hechos, jugadores);
            if let Some(pestana) = prueba.pestana.as_deref().and_then(Pestana::por_nombre) {
                app.pestana = pestana;
            }
            if prueba.jugador.is_some() {
                app.pestana = Pestana::Jugadores;
                app.jugadores.abrir(prueba.jugador);
            }
            app.abrir_al_empezar = prueba.visor.and_then(|n| n.parse().ok());
            // Ganchos para las pruebas de punta a punta; sin esas variables no hacen nada.
            app.foto.archivo =
                prueba.captura.or_else(|| std::env::var("CRAFTSHOTS_CAPTURA").ok()).map(PathBuf::from);
            app.foto.ordenes = std::env::var("CRAFTSHOTS_PRUEBA_ORDENES")
                .ok()
                .and_then(|archivo| std::fs::read_to_string(archivo).ok())
                .map(|texto| texto.lines().filter(|l| !l.trim().is_empty()).map(str::to_string).collect())
                .unwrap_or_default();
            Ok(Box::new(app))
        }),
    );
    if let Err(e) = resultado {
        eprintln!("No pude abrir la ventana: {e}");
    }
}

/// Lee en un hilo los mensajes del proceso de fondo. Si la tubería se
/// cierra es que el proceso de fondo terminó, y la ventana se cierra con él.
fn leer_mensajes(compartido: Arc<Mutex<Compartido>>, ctx: egui::Context) {
    std::thread::spawn(move || {
        for linea in std::io::stdin().lock().lines() {
            let Ok(linea) = linea else { break };
            match serde_json::from_str::<Mensaje>(&linea) {
                Ok(Mensaje::Estado(estado)) => tomar(&compartido).estado = Some(*estado),
                Ok(Mensaje::Aviso(texto)) => tomar(&compartido).aviso = Some(texto),
                Ok(Mensaje::Enfocar) => tomar(&compartido).enfocar = true,
                Err(_) => continue,
            }
            ctx.request_repaint();
        }
        tomar(&compartido).cerrar = true;
        ctx.request_repaint();
    });
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Pestana {
    Galeria,
    Jugadores,
    Instancias,
    Importar,
    Ajustes,
}

impl Pestana {
    const TODAS: [(Pestana, &str); 5] = [
        (Pestana::Galeria, "Galería"),
        (Pestana::Jugadores, "Jugadores"),
        (Pestana::Instancias, "Instancias"),
        (Pestana::Importar, "Importar"),
        (Pestana::Ajustes, "Ajustes"),
    ];

    fn por_nombre(nombre: &str) -> Option<Pestana> {
        Pestana::TODAS.iter().find(|(_, n)| n.eq_ignore_ascii_case(nombre)).map(|(p, _)| *p)
    }
}

/// Lo que piden las pantallas y necesita algo de fuera: el proceso de fondo,
/// el explorador o el selector de carpetas.
#[derive(Debug, PartialEq)]
enum Accion {
    Orden(Orden),
    AbrirDestino,
    MostrarEnCarpeta(PathBuf),
    ElegirPrimerDestino,
    ElegirDestino,
    ElegirInstancia,
    ElegirParaImportar,
    /// Elegir el archivo de una skin de ese jugador.
    ElegirSkin(String),
}

/// Mensaje breve en la parte de abajo.
struct Nota {
    texto: String,
    error: bool,
    /// Ofrece recuperar la última captura eliminada.
    deshacer: bool,
    /// Hora de la ventana a la que desaparece.
    hasta: f64,
}

struct App {
    compartido: Arc<Mutex<Compartido>>,
    estado: EstadoUi,
    hay_estado: bool,
    eleccion: Eleccion,
    pestana: Pestana,
    acciones: Vec<Accion>,
    nota: Option<Nota>,
    logo: egui::TextureHandle,

    /// Lo que hay en la carpeta común, de lo más nuevo a lo más antiguo.
    capturas: Vec<Captura>,
    /// Ya se leyó la carpeta al menos una vez.
    hay_lista: bool,
    /// Hace falta volver a leer la carpeta.
    listar: bool,
    listando: bool,
    ultima_lista: Option<Instant>,
    galeria: Galeria,
    jugadores: Jugadores,
    visor: Option<Visor>,
    imagenes: Imagenes,
    tareas: Sender<Tarea>,
    hechos: Receiver<Hecho>,
    /// Camino de la papelera: ya no se enseñan aunque una lectura anterior las traiga.
    eliminando: HashSet<PathBuf>,
    /// Eliminadas desde que se abrió la ventana; la última es la primera en recuperarse.
    eliminadas: Vec<PathBuf>,
    /// Captura recién recuperada, para volver a enseñarla en el visor.
    volver_a: Option<PathBuf>,

    abrir_al_empezar: Option<usize>,
    foto: FotoDePrueba,
}

impl eframe::App for App {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.recibir(ctx);
        self.foto_si_toca(ctx);
    }

    fn ui(&mut self, ui: &mut Ui, frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.dibujar(ui);
        for accion in std::mem::take(&mut self.acciones) {
            self.ejecutar(accion, &ctx, frame);
        }
    }
}

impl App {
    fn nueva(
        ctx: &egui::Context,
        compartido: Arc<Mutex<Compartido>>,
        tareas: Sender<Tarea>,
        hechos: Receiver<Hecho>,
        jugadores: Jugadores,
    ) -> App {
        estilo::preparar(ctx);
        let logo = egui::ColorImage::from_rgba_unmultiplied([128, 128], include_bytes!("../../iconos/icono_128.rgba"));
        let suave = egui::TextureOptions::LINEAR.with_mipmap_mode(Some(egui::TextureFilter::Linear));
        App {
            compartido,
            estado: EstadoUi::default(),
            hay_estado: false,
            eleccion: Eleccion { destino: String::new(), autoinicio: true },
            pestana: Pestana::Galeria,
            acciones: Vec::new(),
            nota: None,
            logo: ctx.load_texture("logo", logo, suave),
            capturas: Vec::new(),
            hay_lista: false,
            listar: false,
            listando: false,
            ultima_lista: None,
            galeria: Galeria::default(),
            jugadores,
            visor: None,
            imagenes: Imagenes::nuevo(ctx),
            tareas,
            hechos,
            eliminando: HashSet::new(),
            eliminadas: Vec::new(),
            volver_a: None,
            abrir_al_empezar: None,
            foto: FotoDePrueba::default(),
        }
    }

    // ───────────────────────── lo que llega ─────────────────────────

    fn recibir(&mut self, ctx: &egui::Context) {
        let (estado, aviso, enfocar, cerrar) = {
            let mut c = tomar(&self.compartido);
            (c.estado.take(), c.aviso.take(), std::mem::take(&mut c.enfocar), c.cerrar)
        };
        if let Some(estado) = estado {
            self.recibir_estado(estado);
        }
        if let Some(texto) = aviso {
            self.anunciar(ctx, texto, true, false);
        }
        if enfocar {
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        }
        if cerrar {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        while let Ok(hecho) = self.hechos.try_recv() {
            self.recibir_hecho(ctx, hecho);
        }
        // Al volver a la ventana, por si se borró o añadió algo desde el explorador.
        if ctx.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::WindowFocused(true)))) {
            self.listar = true;
        }
        self.listar_si_toca(ctx);
    }

    fn recibir_estado(&mut self, estado: EstadoUi) {
        if !self.hay_estado {
            self.eleccion.destino = estado.destino_sugerido.clone();
            self.hay_estado = true;
        }
        if estado.destino != self.estado.destino {
            self.capturas.clear();
            self.hay_lista = false;
            self.visor = None;
            self.eliminadas.clear();
            self.ultima_lista = None;
            self.listar = true;
        }
        self.listar |= estado.en_destino != self.estado.en_destino;
        self.estado = estado;
    }

    fn listar_si_toca(&mut self, ctx: &egui::Context) {
        if !self.listar || self.listando || !self.estado.configurado {
            return;
        }
        // Mientras se juntan muchas, la cuenta cambia varias veces por segundo.
        if let Some(falta) = self.ultima_lista.and_then(|t| ENTRE_LISTAS.checked_sub(t.elapsed())) {
            ctx.request_repaint_after(falta);
            return;
        }
        self.listar = false;
        self.listando = true;
        let _ = self.tareas.send(Tarea::Listar(PathBuf::from(&self.estado.destino)));
    }

    fn recibir_hecho(&mut self, ctx: &egui::Context, hecho: Hecho) {
        match hecho {
            Hecho::Lista(carpeta, lista) => {
                self.listando = false;
                self.ultima_lista = Some(Instant::now());
                if carpeta != Path::new(&self.estado.destino) {
                    self.listar = true; // se cambió de carpeta mientras se leía
                    return;
                }
                self.hay_lista = true;
                self.capturas = lista;
                self.capturas.retain(|c| !self.eliminando.contains(&c.ruta));
                self.jugadores.poner_capturas(&self.capturas);
                if !cfg!(test) {
                    self.jugadores.arrancar_si_hace_falta();
                }
                self.jugadores.actualizar(&self.capturas);
                self.reajustar_visor();
                if let Some(ruta) = self.volver_a.take() {
                    let lista = self.lista_del_visor().to_vec();
                    let indice = lista.iter().position(|c| c.ruta == ruta);
                    if let (Some(visor), Some(i)) = (self.visor.as_mut(), indice) {
                        visor.ir_a(i, &lista);
                    }
                }
                if let Some(i) = self.abrir_al_empezar.take() {
                    self.abrir_visor(i);
                }
            }
            Hecho::Eliminada(ruta, resultado) => {
                self.eliminando.remove(&ruta);
                match resultado {
                    Ok(()) => {
                        self.eliminadas.push(ruta);
                        self.anunciar(ctx, "Captura enviada a la papelera".into(), false, true);
                    }
                    Err(e) => self.anunciar(ctx, format!("No pude eliminar la captura: {e}"), true, false),
                }
                self.carpeta_cambiada();
            }
            Hecho::Restaurada(ruta, resultado) => {
                match resultado {
                    Ok(()) => {
                        self.anunciar(ctx, "Captura recuperada".into(), false, false);
                        self.volver_a = Some(ruta);
                    }
                    Err(e) => self.anunciar(ctx, format!("No pude recuperar la captura: {e}"), true, false),
                }
                self.carpeta_cambiada();
            }
        }
    }

    /// La ventana cambió algo en la carpeta común.
    fn carpeta_cambiada(&mut self) {
        self.listar = true;
        self.ultima_lista = None;
        self.acciones.push(Accion::Orden(Orden::Recontar));
    }

    fn anunciar(&mut self, ctx: &egui::Context, texto: String, error: bool, deshacer: bool) {
        let hasta = ctx.input(|i| i.time) + DURA_NOTA;
        self.nota = Some(Nota { texto, error, deshacer, hasta });
        ctx.request_repaint();
    }

    // ───────────────────────── lo que se pide ─────────────────────────

    fn ejecutar(&mut self, accion: Accion, ctx: &egui::Context, frame: &eframe::Frame) {
        let destino = self.estado.destino.clone();
        let orden = match accion {
            Accion::Orden(orden) => Some(orden),
            Accion::AbrirDestino => {
                abrir_carpeta(Path::new(&destino));
                None
            }
            Accion::MostrarEnCarpeta(ruta) => {
                mostrar_en_carpeta(&ruta);
                None
            }
            Accion::ElegirPrimerDestino => {
                let titulo = "Elige dónde juntar las capturas";
                if let Some(carpeta) = elegir_carpeta(frame, titulo, &self.eleccion.destino) {
                    self.eleccion.destino = carpeta;
                }
                None
            }
            Accion::ElegirDestino => elegir_carpeta(frame, "Elige dónde juntar las capturas", &destino)
                .map(|destino| Orden::Destino { destino }),
            Accion::ElegirInstancia => {
                elegir_carpeta(frame, "Elige la carpeta de la instancia", "").map(|ruta| Orden::Agregar { ruta })
            }
            Accion::ElegirSkin(jugador) => {
                let dialogo = rfd::FileDialog::new()
                    .set_title(format!("Elige la skin de {jugador}"))
                    .add_filter("Skin de Minecraft (PNG)", &["png"])
                    .set_parent(frame);
                if let Some(archivo) = dialogo.pick_file() {
                    let (texto, error) = match self.jugadores.anadir_skin(&jugador, &archivo) {
                        Ok(()) => (format!("Skin añadida a {jugador}"), false),
                        Err(e) => (e, true),
                    };
                    self.anunciar(ctx, texto, error, false);
                }
                None
            }
            Accion::ElegirParaImportar => {
                elegir_carpeta(frame, "Elige la carpeta con tus capturas", "").map(|ruta| Orden::Revisar { ruta })
            }
        };
        if let Some(orden) = orden {
            let _ = escribir(&mut std::io::stdout().lock(), &orden);
        }
    }

    fn abrir_visor(&mut self, indice: usize) {
        self.visor = self.capturas.get(indice).map(|c| Visor::nuevo(indice, c, None));
    }

    /// Abre en el visor una de las capturas del jugador cuya página se ve.
    fn abrir_visor_de_jugador(&mut self, indice: usize) {
        let jugador = self.jugadores.abierto.clone();
        self.visor = self.jugadores.capturas.get(indice).map(|c| Visor::nuevo(indice, c, jugador));
    }

    /// Las capturas que recorre el visor: todas o las de un jugador.
    fn lista_del_visor(&self) -> &[Captura] {
        match &self.visor {
            Some(v) if v.jugador.is_some() => &self.jugadores.capturas,
            _ => &self.capturas,
        }
    }

    fn cerrar_visor(&mut self) {
        let Some(visor) = self.visor.take() else { return };
        let galeria = if visor.jugador.is_some() { &mut self.jugadores.galeria } else { &mut self.galeria };
        galeria.mostrar = Some(visor.indice);
    }

    fn reajustar_visor(&mut self) {
        let Some(mut visor) = self.visor.take() else { return };
        let lista = if visor.jugador.is_some() { &self.jugadores.capturas } else { &self.capturas };
        self.visor = visor.reajustar(lista).then_some(visor);
    }

    /// Manda a la papelera la captura del visor y pasa a la siguiente.
    fn eliminar(&mut self, indice: usize) {
        let Some(ruta) = self.lista_del_visor().get(indice).map(|c| c.ruta.clone()) else { return };
        self.capturas.retain(|c| c.ruta != ruta);
        self.jugadores.capturas.retain(|c| c.ruta != ruta);
        self.eliminando.insert(ruta.clone());
        let _ = self.tareas.send(Tarea::Eliminar(ruta));
        self.reajustar_visor();
    }

    /// Recupera la última captura eliminada.
    fn deshacer(&mut self) {
        if let Some(ruta) = self.eliminadas.pop() {
            self.nota = None;
            let _ = self.tareas.send(Tarea::Restaurar(ruta));
        }
    }

    fn atajos(&mut self, ctx: &egui::Context) {
        // En la bienvenida hay un campo de texto, que tiene sus propios atajos.
        if !self.estado.configurado {
            return;
        }
        let (f11, f5, deshacer, escape) = ctx.input_mut(|i| {
            (
                visor::pulsacion_nueva(i, Key::F11),
                visor::pulsacion_nueva(i, Key::F5),
                i.consume_key(Modifiers::CTRL, Key::Z),
                visor::pulsacion_nueva(i, Key::Escape),
            )
        });
        if f11 || (escape && self.visor.is_none() && visor::en_pantalla_completa(ctx)) {
            visor::alternar_pantalla_completa(ctx);
        }
        if f5 {
            self.listar = true;
            self.ultima_lista = None;
            self.acciones.push(Accion::Orden(Orden::Sincronizar));
        }
        if deshacer {
            self.deshacer();
        }
    }

    // ───────────────────────── dibujo ─────────────────────────

    fn dibujar(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        self.imagenes.empezar_cuadro(&ctx);
        self.atajos(&ctx);
        if self.visor.is_some() {
            self.dibujar_visor(ui);
        } else {
            let fondo = egui::Frame::new().fill(ui.visuals().panel_fill);
            if !self.hay_estado {
                egui::CentralPanel::default().frame(fondo).show(ui, |ui| {
                    ui.centered_and_justified(|ui| ui.label(tenue(ui, "Cargando…")));
                });
            } else if !self.estado.configurado {
                egui::CentralPanel::default().frame(fondo).show(ui, |ui| {
                    paginas::bienvenida(ui, &mut self.estado, &mut self.eleccion, &mut self.acciones);
                });
            } else {
                self.barra(ui);
                self.error_persistente(ui);
                egui::CentralPanel::default().frame(fondo).show(ui, |ui| self.pagina(ui));
            }
        }
        self.imagenes.terminar_cuadro();
        self.mostrar_nota(&ctx);
    }

    fn pagina(&mut self, ui: &mut Ui) {
        match self.pestana {
            Pestana::Galeria if !self.hay_lista => {}
            Pestana::Galeria if self.capturas.is_empty() => galeria::vacia(ui, self.estado.capturas_encontradas),
            Pestana::Galeria => {
                if let Some(i) = self.galeria.mostrar(ui, &self.capturas, &mut self.imagenes) {
                    self.abrir_visor(i);
                }
            }
            Pestana::Jugadores => {
                if !cfg!(test) {
                    self.jugadores.arrancar();
                }
                match self.jugadores.mostrar(ui, &self.capturas, &mut self.imagenes, &mut self.acciones) {
                    Some(Peticion::Ver(i)) => self.abrir_visor_de_jugador(i),
                    Some(Peticion::Anunciar(texto, error)) => self.anunciar(ui.ctx(), texto, error, false),
                    None => {}
                }
            }
            Pestana::Instancias => paginas::instancias(ui, &mut self.estado, &mut self.acciones),
            Pestana::Importar => paginas::importar(ui, &self.estado, &mut self.acciones),
            Pestana::Ajustes => paginas::ajustes(ui, &mut self.estado, &mut self.acciones),
        }
    }

    fn dibujar_visor(&mut self, ui: &mut Ui) {
        let Some(visor) = self.visor.as_mut() else { return };
        let lista = if visor.jugador.is_some() { &self.jugadores.capturas } else { &self.capturas };
        let pedido = visor.mostrar(ui, lista, &mut self.imagenes);
        let indice = visor.indice;
        let captura = lista[indice].clone();
        match pedido {
            Some(Pedido::Cerrar) => self.cerrar_visor(),
            Some(Pedido::Eliminar) => self.eliminar(indice),
            Some(Pedido::Copiar) => {
                if let Estado::Lista(imagen) = self.imagenes.entera(&captura) {
                    ui.ctx().copy_image((*imagen.pixeles).clone());
                    self.anunciar(ui.ctx(), "Imagen copiada".into(), false, false);
                }
            }
            Some(Pedido::MostrarEnCarpeta) => {
                self.acciones.push(Accion::MostrarEnCarpeta(captura.ruta));
            }
            Some(Pedido::NoSale) => {
                self.jugadores.quitar_captura(&captura.nombre);
                self.jugadores.actualizar(&self.capturas);
                self.reajustar_visor();
            }
            None => {}
        }
    }

    /// Barra de arriba: nombre, pestañas y, a la derecha, cómo va todo.
    fn barra(&mut self, ui: &mut Ui) {
        let marco = egui::Frame::new()
            .fill(ui.visuals().faint_bg_color)
            .inner_margin(egui::Margin { left: 20, right: 14, top: 0, bottom: 0 });
        let panel = egui::Panel::top("barra").exact_size(ALTO_BARRA).resizable(false).frame(marco);
        panel.show(ui, |ui| {
            ui.horizontal_centered(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                ui.add(egui::Image::new(&self.logo).fit_to_exact_size(vec2(24.0, 24.0)));
                ui.add_space(10.0);
                ui.label(negrita("CraftShots", 16.0));
                ui.add_space(22.0);
                // Avisa desde las demás pestañas de que hay algo que contestar.
                let espera = |t: &TraerUi| matches!(t.fase, FaseTraer::Lista | FaseTraer::Terminada);
                for (pestana, nombre) in Pestana::TODAS {
                    let activa = self.pestana == pestana;
                    let marca = !activa
                        && match pestana {
                            Pestana::Importar => self.estado.traer.as_ref().is_some_and(espera),
                            Pestana::Jugadores => self.jugadores.preguntas() > 0,
                            _ => false,
                        };
                    if boton_pestana(ui, nombre, activa, marca) {
                        self.pestana = pestana;
                    }
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if boton_icono(ui, icono::CARPETA, "Abrir la carpeta de capturas").clicked() {
                        self.acciones.push(Accion::AbrirDestino);
                    }
                    ui.add_space(10.0);
                    self.resumen(ui);
                });
            });
        });
    }

    fn resumen(&self, ui: &mut Ui) {
        if let Some(p) = self.estado.juntando {
            ui.add(estilo::avance(p.hechas, p.total).desired_width(120.0));
            ui.add_space(10.0);
            ui.label(tenue(ui, format!("Juntando {} de {}", numero(p.hechas), numero(p.total))).small());
            return;
        }
        let activas = match self.estado.fuentes.iter().filter(|f| f.activa).count() {
            1 => "1 instancia activa".to_string(),
            n => format!("{n} instancias activas"),
        };
        let texto = format!("{}  ·  {activas}", capturas(self.estado.en_destino));
        ui.label(tenue(ui, texto).small());
    }

    /// Un problema que sigue ahí, como que no se puede escribir en la carpeta.
    fn error_persistente(&self, ui: &mut Ui) {
        let Some(error) = &self.estado.error else { return };
        let rojo = ui.visuals().error_fg_color;
        let marco = egui::Frame::new()
            .fill(ui.visuals().panel_fill.lerp_to_gamma(rojo, 0.12))
            .inner_margin(egui::Margin::symmetric(20, 10));
        egui::Panel::top("error").resizable(false).show_separator_line(false).frame(marco).show(ui, |ui| {
            ui.label(RichText::new(error).color(rojo));
        });
    }

    fn mostrar_nota(&mut self, ctx: &egui::Context) {
        let Some(nota) = &self.nota else { return };
        let quedan = nota.hasta - ctx.input(|i| i.time);
        if quedan <= 0.0 {
            self.nota = None;
            return;
        }
        ctx.request_repaint_after_secs(quedan as f32);
        let (mut deshacer, mut cerrar) = (false, false);
        let oscuro = ctx.style_of(egui::Theme::Dark);
        egui::Area::new(egui::Id::unique("nota"))
            .order(egui::Order::Foreground)
            .anchor(Align2::CENTER_BOTTOM, vec2(0.0, -28.0))
            .show(ctx, |ui| {
                ui.set_style(oscuro);
                egui::Frame::new()
                    .fill(Color32::from_rgb(44, 46, 50))
                    .stroke(ui.visuals().widgets.noninteractive.bg_stroke)
                    .corner_radius(CornerRadius::same(10))
                    .inner_margin(egui::Margin { left: 18, right: 8, top: 6, bottom: 6 })
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            let texto = RichText::new(&nota.texto);
                            let rojo = ui.visuals().error_fg_color;
                            let texto = if nota.error { texto.color(rojo) } else { texto };
                            ui.add(egui::Label::new(texto).extend());
                            ui.add_space(6.0);
                            if nota.deshacer {
                                let verde = estilo::verde_de_texto(ui);
                                let boton = egui::Button::new(negrita("Deshacer", 14.0).color(verde)).frame(false);
                                deshacer = ui.add(boton).on_hover_text("Ctrl+Z").clicked();
                            }
                            cerrar = boton_icono(ui, icono::CERRAR, "Cerrar").clicked();
                        });
                    });
            });
        if deshacer {
            self.deshacer();
        } else if cerrar {
            self.nota = None;
        }
    }

    // ───────────────────────── pruebas ─────────────────────────

    /// En modo de prueba, guarda una imagen de la ventana y la cierra.
    fn foto_si_toca(&mut self, ctx: &egui::Context) {
        if self.hay_estado && !self.foto.ordenes.is_empty() {
            use std::io::Write;
            let mut salida = std::io::stdout().lock();
            for linea in self.foto.ordenes.drain(..) {
                let _ = writeln!(salida, "{linea}");
            }
            let _ = salida.flush();
            self.foto.desde = Some(Instant::now());
        }
        let Some(ruta) = self.foto.archivo.clone() else { return };
        ctx.request_repaint();
        if self.foto.hecha.load(Ordering::SeqCst) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }
        if !self.hay_estado || self.foto.pedida {
            return;
        }
        self.foto.cuadros += 1;
        // Mirar todas las capturas lleva un buen rato: la foto sale con lo que haya.
        let empezada = *self.foto.empezada.get_or_insert_with(Instant::now);
        let mirado = self.pestana != Pestana::Jugadores
            || self.jugadores.al_dia()
            || empezada.elapsed() > Duration::from_secs(15);
        let cargado = !self.estado.configurado || (self.hay_lista && self.imagenes.al_dia() && mirado);
        let toca = match self.foto.desde {
            Some(desde) => desde.elapsed() >= Duration::from_secs(3),
            None => self.foto.cuadros >= 20 && cargado,
        };
        if !toca {
            return;
        }
        self.foto.pedida = true;
        let (hecha, avisar) = (self.foto.hecha.clone(), ctx.clone());
        ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::ScreenshotCallback::new(move |imagen| {
            let _ = image::save_buffer(
                &ruta,
                imagen.as_raw(),
                imagen.width() as u32,
                imagen.height() as u32,
                image::ColorType::Rgba8,
            );
            hecha.store(true, Ordering::SeqCst);
            avisar.request_repaint();
        })));
    }
}

/// Solo en pruebas: una imagen de la ventana y las órdenes que se envían solas.
#[derive(Default)]
struct FotoDePrueba {
    archivo: Option<PathBuf>,
    ordenes: Vec<String>,
    /// Cuándo se enviaron las órdenes; se espera un poco a ver su efecto.
    desde: Option<Instant>,
    cuadros: u32,
    empezada: Option<Instant>,
    pedida: bool,
    hecha: Arc<AtomicBool>,
}

/// Una pestaña de la barra. Devuelve si se pulsó.
fn boton_pestana(ui: &mut Ui, nombre: &str, activa: bool, marca: bool) -> bool {
    let (texto, tenue) = (ui.visuals().text_color(), ui.visuals().weak_text_color());
    // Siempre se mide en negrita, para que las pestañas no se muevan al cambiar de una a otra.
    let ancho = ui.painter().layout_no_wrap(nombre.into(), estilo::fuente_negrita(14.5), texto).size().x;
    let (rect, respuesta) = ui.allocate_exact_size(vec2(ancho + 28.0, ALTO_BARRA), Sense::click());
    respuesta.widget_info(|| WidgetInfo::selected(Role::Tab, true, activa, nombre));
    let encima = respuesta.hovered() || respuesta.has_focus();
    let (fuente, color) = match (activa, encima) {
        (true, _) => (estilo::fuente_negrita(14.5), texto),
        (false, true) => (egui::FontId::proportional(14.5), texto),
        (false, false) => (egui::FontId::proportional(14.5), tenue),
    };
    ui.painter().text(rect.center(), Align2::CENTER_CENTER, nombre, fuente, color);
    let verde = estilo::verde_de_texto(ui);
    if activa {
        let linea = Rect::from_min_max(rect.left_bottom() + vec2(14.0, -3.0), rect.right_bottom() - vec2(14.0, 0.0));
        ui.painter().rect_filled(linea, CornerRadius::same(1), verde);
    }
    if marca {
        ui.painter().circle_filled(rect.center() + vec2(ancho / 2.0 + 7.0, -6.0), 3.5, verde);
    }
    respuesta.clicked()
}

/// Abre el selector de carpetas del sistema, empezando cerca de `inicial`.
fn elegir_carpeta(frame: &eframe::Frame, titulo: &str, inicial: &str) -> Option<String> {
    let mut dialogo = rfd::FileDialog::new().set_title(titulo).set_parent(frame);
    let mut dir = Some(Path::new(inicial)).filter(|p| !p.as_os_str().is_empty());
    while let Some(d) = dir {
        if d.is_dir() {
            dialogo = dialogo.set_directory(d);
            break;
        }
        dir = d.parent();
    }
    dialogo.pick_folder().map(|p| p.display().to_string())
}
