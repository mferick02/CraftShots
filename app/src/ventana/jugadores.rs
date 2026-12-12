//! La pestaña «Jugadores»: las capturas agrupadas por quién sale en ellas.
//!
//! Tiene dos pantallas: la lista de jugadores y la página de uno, con sus
//! skins y sus capturas. En las dos salen las preguntas pendientes.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use craftshots_core::{Captura, Entorno};
use craftshots_jugadores::album::{Duda, Persona, Pregunta};
use craftshots_jugadores::analisis::guardar_skin;
use craftshots_jugadores::etiqueta::Hallazgo;
use craftshots_jugadores::registros::es_nombre;
use eframe::egui;
use egui::epaint::RectShape;
use egui::{
    Align, Align2, Color32, ColorImage, CornerRadius, CursorIcon, Key, Layout, Rect, RichText, Role, Sense, Stroke,
    StrokeKind, TextureHandle, TextureOptions, Ui, Vec2, WidgetInfo, pos2, vec2,
};
use image::RgbaImage;

use super::Accion;
use super::analista::{Analisis, Fase};
use super::estilo::{self, MARGEN, columna, icono, negrita, tarjeta, tenue};
use super::galeria::Galeria;
use super::imagenes::{Estado, Imagenes};
use crate::comun::{capturas as cuantas, numero};

const RADIO: CornerRadius = CornerRadius::same(8);
/// Lado de los recortes que acompañan a una pregunta.
const RECORTE: f32 = 116.0;
/// Nombres de los registros que se proponen.
const SUGERENCIAS: usize = 10;

/// La cara y el cuerpo de una skin, listos para dibujarse.
#[derive(Clone)]
struct Retrato {
    cara: TextureHandle,
    cuerpo: TextureHandle,
}

/// Lo que se enseña, calculado de una vez cada vez que cambia el álbum.
#[derive(Default)]
struct Resumen {
    version: u64,
    personas: Vec<Ficha>,
    preguntas: Vec<Pregunta>,
    /// Capturas que aún no se han mirado del todo.
    pendientes: usize,
    sugerencias: Vec<String>,
    /// La cuenta de quien juega aquí, si aún no está en el álbum.
    propia: Option<String>,
}

struct Ficha {
    persona: Persona,
    capturas: usize,
    /// Capturas por skin, en el mismo orden que sus skins.
    por_skin: Vec<usize>,
}

pub struct Jugadores {
    pub analisis: Analisis,
    resumen: Resumen,
    /// El jugador cuya página está abierta.
    pub abierto: Option<String>,
    /// Sus capturas.
    pub capturas: Vec<Captura>,
    pub galeria: Galeria,
    nombre: String,
    /// En la pregunta que se ve, los recortes que el usuario marcó como «no es».
    excepto: HashSet<String>,
    retratos: HashMap<String, Option<Retrato>>,
    confirmar_quitar: bool,
}

/// Lo que pide esta pestaña a la ventana.
pub enum Peticion {
    /// Abrir en el visor la captura con ese número, de las del jugador abierto.
    Ver(usize),
    Anunciar(String, bool),
}

impl Jugadores {
    pub fn nuevo(ctx: &egui::Context, env: Entorno, dir: PathBuf) -> Jugadores {
        Jugadores {
            analisis: Analisis::nuevo(ctx, env, dir),
            resumen: Resumen::default(),
            abierto: None,
            capturas: Vec::new(),
            galeria: Galeria::default(),
            nombre: String::new(),
            excepto: HashSet::new(),
            retratos: HashMap::new(),
            confirmar_quitar: false,
        }
    }

    /// La carpeta de capturas cambió.
    pub fn poner_capturas(&mut self, capturas: &[Captura]) {
        self.analisis.poner_capturas(capturas);
    }

    /// Si hay a quién buscar, se sigue buscando aunque no se abra esta pestaña.
    pub fn arrancar_si_hace_falta(&self) {
        if self.analisis.leer(|album, _| !album.personas.is_empty()) {
            self.analisis.arrancar();
        }
    }

    pub fn arrancar(&self) {
        self.analisis.arrancar();
    }

    pub fn preguntas(&self) -> usize {
        self.resumen.preguntas.len()
    }

    /// No queda nada por mirar ni por preparar.
    pub fn al_dia(&self) -> bool {
        self.analisis.fase() != Fase::Preparando && self.resumen.pendientes == 0
    }

    /// Vuelve a calcular lo que se enseña si algo cambió.
    pub fn actualizar(&mut self, todas: &[Captura]) {
        let version = self.analisis.version();
        if version == self.resumen.version {
            return;
        }
        let nombres: HashSet<&str> = todas.iter().map(|c| c.nombre.as_str()).collect();
        let anteriores = std::mem::take(&mut self.resumen.preguntas);
        self.resumen = self.analisis.leer(|album, conocidos| {
            let personas = album.personas.iter().map(|p| Ficha {
                persona: p.clone(),
                capturas: album.capturas_de(&p.nombre).intersection(&nombres).count(),
                por_skin: p.skins.iter().map(|s| album.capturas_con_skin(&p.nombre, &s.id)).collect(),
            });
            let mut preguntas = album.preguntas();
            for p in &mut preguntas {
                p.casos.retain(|(captura, _)| nombres.contains(captura.as_str()));
            }
            preguntas.retain(|p| !p.casos.is_empty());
            sin_mover(&mut preguntas, &anteriores);
            let esta = |n: &&String| album.personas.iter().any(|p| p.nombre == **n);
            Resumen {
                version,
                personas: personas.collect(),
                preguntas,
                pendientes: todas.iter().filter(|c| album.pendiente(&c.nombre).is_some()).count(),
                sugerencias: conocidos.jugadores.iter().filter(|n| !esta(n)).take(SUGERENCIAS).cloned().collect(),
                propia: conocidos.cuenta.as_ref().filter(|n| !esta(n)).cloned(),
            }
        });
        if let Some(persona) = &self.abierto {
            self.capturas = self.analisis.leer(|album, _| {
                let suyas = album.capturas_de(persona);
                todas.iter().filter(|c| suyas.contains(c.nombre.as_str())).cloned().collect()
            });
        }
    }

    pub fn abrir(&mut self, persona: Option<String>) {
        self.abierto = persona;
        self.galeria = Galeria::default();
        self.capturas.clear();
        self.excepto.clear();
        self.confirmar_quitar = false;
        self.resumen.version = 0; // para volver a calcular
    }

    pub fn anadir_jugador(&mut self, nombre: &str) -> Result<(), String> {
        let nombre = es_nombre(nombre.trim())
            .ok_or("Los nombres de Minecraft tienen de 3 a 16 letras, números o guiones bajos.")?;
        let (nombre, propia) = self.analisis.leer(|_, conocidos| {
            let escrito = conocidos.como_se_escribe(&nombre).unwrap_or(&nombre).to_string();
            let propia = conocidos.cuenta.as_ref() == Some(&escrito);
            (escrito, propia)
        });
        if !self.analisis.cambiar(|album| album.anadir_persona(&nombre, propia)) {
            return Err(format!("{nombre} ya está en la lista."));
        }
        self.analisis.arrancar();
        Ok(())
    }

    /// Añade a esa persona la skin de un archivo.
    pub fn anadir_skin(&mut self, persona: &str, archivo: &Path) -> Result<(), String> {
        let id = guardar_skin(archivo, &self.analisis.carpeta_skins())
            .map_err(|e| format!("No es una skin de Minecraft: {e}."))?;
        if !self.analisis.cambiar(|album| album.anadir_skin(persona, &id, true)) {
            return Err(format!("{persona} ya tenía esa skin."));
        }
        Ok(())
    }

    /// Esa persona no sale en esa captura.
    pub fn quitar_captura(&mut self, captura: &str) {
        if let Some(persona) = &self.abierto {
            self.analisis.cambiar(|album| album.quitar_captura(persona, captura));
        }
    }

    // ───────────────────────── dibujo ─────────────────────────

    pub fn mostrar(
        &mut self,
        ui: &mut Ui,
        todas: &[Captura],
        imagenes: &mut Imagenes,
        acciones: &mut Vec<Accion>,
    ) -> Option<Peticion> {
        self.actualizar(todas);
        match self.abierto.clone() {
            Some(persona) => self.pagina(ui, &persona, todas, imagenes, acciones),
            None => self.lista(ui, todas, imagenes),
        }
    }

    fn lista(&mut self, ui: &mut Ui, todas: &[Captura], imagenes: &mut Imagenes) -> Option<Peticion> {
        let mut peticion = None;
        egui::ScrollArea::vertical().id_salt("jugadores").auto_shrink([false, false]).show(ui, |ui| {
            columna(ui, 1180.0, |ui| {
                ui.add_space(28.0);
                ui.horizontal(|ui| {
                    ui.label(negrita("Jugadores", 22.0));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| self.avance(ui, todas.len()));
                });
                let explicacion = "Encuentra en qué capturas sale cada persona, por el nombre sobre su cabeza y por \
                                   sus skins. Todo se hace en tu equipo.";
                ui.label(tenue(ui, explicacion));
                ui.add_space(10.0);
                peticion = self.formulario(ui);
                if let Some(i) = (!self.resumen.preguntas.is_empty()).then_some(0) {
                    ui.add_space(8.0);
                    self.pregunta(ui, i, todas, imagenes);
                }
                ui.add_space(14.0);
                self.fichas(ui);
                ui.add_space(MARGEN);
            });
        });
        peticion
    }

    /// Cuánto falta por mirar.
    fn avance(&self, ui: &mut Ui, total: usize) {
        let pendientes = self.resumen.pendientes;
        let texto = match self.analisis.fase() {
            _ if self.resumen.personas.is_empty() => return,
            Fase::Preparando => "Leyendo las skins que guarda Minecraft…".to_string(),
            Fase::SinLetra => "No encontré Minecraft instalado: solo puedo buscar por la skin".to_string(),
            _ if pendientes == 0 => "Todas las capturas están miradas".to_string(),
            _ => {
                ui.add(estilo::avance(total - pendientes.min(total), total).desired_width(140.0));
                ui.add_space(6.0);
                format!("Faltan {}", cuantas(pendientes))
            }
        };
        ui.label(tenue(ui, texto).small());
    }

    fn formulario(&mut self, ui: &mut Ui) -> Option<Peticion> {
        let mut elegido = None;
        tarjeta(ui, |ui| {
            ui.horizontal(|ui| {
                let campo = egui::TextEdit::singleline(&mut self.nombre)
                    .hint_text("Nombre en Minecraft")
                    .desired_width(260.0)
                    .margin(vec2(10.0, 7.0));
                let respuesta = ui.add(campo);
                let intro = respuesta.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                if (ui.add(estilo::boton_principal("Añadir jugador")).clicked() || intro) && !self.nombre.is_empty() {
                    elegido = Some(std::mem::take(&mut self.nombre));
                }
            });
            if self.resumen.sugerencias.is_empty() && self.resumen.propia.is_none() {
                return;
            }
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                ui.label(tenue(ui, "Con quien más juegas:").small());
                let propia = self.resumen.propia.iter().map(|n| (n, format!("{n} (tú)")));
                let otros = self.resumen.sugerencias.iter().map(|n| (n, n.clone()));
                for (nombre, texto) in propia.chain(otros) {
                    let boton = egui::Button::new(RichText::new(texto).size(13.0)).corner_radius(CornerRadius::same(14));
                    if ui.add(boton).on_hover_text("Añadir").clicked() {
                        elegido = Some(nombre.clone());
                    }
                }
            });
        });
        let error = self.anadir_jugador(&elegido?).err()?;
        Some(Peticion::Anunciar(error, true))
    }

    /// Una tarjeta por jugador, en varias columnas.
    fn fichas(&mut self, ui: &mut Ui) {
        const HUECO: f32 = 12.0;
        const ALTO: f32 = 92.0;
        let ancho = ui.available_width();
        let columnas = ((ancho + HUECO) / (280.0 + HUECO)).floor().max(1.0);
        let medida = vec2((ancho - HUECO * (columnas - 1.0)) / columnas, ALTO);
        let filas = (self.resumen.personas.len() as f32 / columnas).ceil();
        let (zona, _) = ui.allocate_exact_size(vec2(ancho, filas * (ALTO + HUECO)), Sense::hover());
        let mut abrir = None;
        for i in 0..self.resumen.personas.len() {
            let (fila, columna) = ((i as f32 / columnas).floor(), i as f32 % columnas);
            let esquina = zona.min + vec2(columna * (medida.x + HUECO), fila * (ALTO + HUECO));
            let rect = Rect::from_min_size(esquina, medida);
            let ficha = &self.resumen.personas[i];
            let (nombre, total) = (ficha.persona.nombre.clone(), ficha.capturas);
            let skins: Vec<String> = ficha.persona.skins.iter().map(|s| s.id.clone()).collect();
            let preguntas = self.resumen.preguntas.iter().filter(|p| p.persona == nombre).count();

            let respuesta = ui.interact(rect, ui.scope_id().with(&nombre), Sense::click());
            respuesta.widget_info(|| WidgetInfo::labeled(Role::Button, true, &nombre));
            let v = ui.visuals().clone();
            let encima = respuesta.hovered() || respuesta.has_focus();
            let borde = if encima { Stroke::new(1.5, estilo::verde_de_texto(ui)) } else { v.widgets.noninteractive.bg_stroke };
            ui.painter().rect(rect, CornerRadius::same(12), v.faint_bg_color, borde, StrokeKind::Inside);

            let cara = Rect::from_min_size(rect.min + vec2(16.0, 16.0), Vec2::splat(60.0));
            let principal = ficha.principal();
            self.cara(ui, cara, principal.as_deref(), &nombre);
            let x = cara.right() + 14.0;
            let pintor = ui.painter();
            let recortado = pintor.with_clip_rect(rect.shrink(12.0));
            recortado.text(pos2(x, rect.top() + 17.0), Align2::LEFT_TOP, &nombre, estilo::fuente_negrita(15.5), v.text_color());
            let detalle = egui::FontId::proportional(13.0);
            recortado.text(pos2(x, rect.top() + 39.0), Align2::LEFT_TOP, cuantas(total), detalle.clone(), v.weak_text_color());
            if skins.is_empty() {
                let texto = "Sin skins todavía";
                recortado.text(pos2(x, rect.top() + 58.0), Align2::LEFT_TOP, texto, detalle, v.weak_text_color());
            }
            for (n, id) in skins.iter().take(8).enumerate() {
                let mini = Rect::from_min_size(pos2(x + n as f32 * 23.0, rect.top() + 59.0), Vec2::splat(19.0));
                self.cara(ui, mini, Some(id), "");
            }
            if preguntas > 0 {
                ui.painter().circle_filled(rect.right_top() + vec2(-16.0, 16.0), 4.0, estilo::verde_de_texto(ui));
            }
            if respuesta.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                abrir = Some(nombre);
            }
        }
        if abrir.is_some() {
            self.abrir(abrir);
        }
    }

    fn pagina(
        &mut self,
        ui: &mut Ui,
        persona: &str,
        todas: &[Captura],
        imagenes: &mut Imagenes,
        acciones: &mut Vec<Accion>,
    ) -> Option<Peticion> {
        let Some(ficha) = self.resumen.personas.iter().find(|f| f.persona.nombre == persona) else {
            self.abrir(None);
            return None;
        };
        let (skins, por_skin, principal) = (ficha.persona.skins.clone(), ficha.por_skin.clone(), ficha.principal());
        let (mut cerrar, mut quitar_skin, mut quitar) = (false, None, false);
        egui::Frame::new().inner_margin(egui::Margin::symmetric(MARGEN as i8, 14)).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.set_min_height(44.0); // para que todo quede centrado con la cara
                cerrar = estilo::boton_icono(ui, icono::VOLVER, "Volver a los jugadores").clicked();
                let (cara, _) = ui.allocate_exact_size(Vec2::splat(44.0), Sense::hover());
                self.cara(ui, cara, principal.as_deref(), persona);
                ui.add_space(4.0);
                ui.label(negrita(persona, 22.0));
                ui.label(tenue(ui, cuantas(self.capturas.len())));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if self.confirmar_quitar {
                        let rojo = ui.visuals().error_fg_color;
                        quitar = ui.button(RichText::new("Quitar").color(rojo)).clicked();
                        if ui.button("Cancelar").clicked() {
                            self.confirmar_quitar = false;
                        }
                        ui.label(tenue(ui, "Se olvidan sus skins; las capturas no se borran.").small());
                    } else {
                        if ui.button("Quitar jugador").clicked() {
                            self.confirmar_quitar = true;
                        }
                        self.avance(ui, todas.len());
                    }
                });
            });
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::splat(10.0);
                for (skin, veces) in skins.iter().zip(&por_skin) {
                    let pista = match (skin.a_mano, veces) {
                        (true, 0) => "Añadida desde su archivo".to_string(),
                        (true, n) => format!("Añadida desde su archivo. Reconocida en {}.", cuantas(*n)),
                        (false, n) => format!("Encontrada en tus capturas. Reconocida en {}.", cuantas(*n)),
                    };
                    if self.skin(ui, &skin.id, *veces, &pista) {
                        quitar_skin = Some(skin.id.clone());
                    }
                }
                if anadir_skin(ui) {
                    acciones.push(Accion::ElegirSkin(persona.to_string()));
                }
                if skins.is_empty() {
                    let texto = "Añade el PNG de su skin para encontrarla también donde no se lee su nombre.";
                    ui.label(tenue(ui, texto).small());
                }
            });
            if let Some(i) = self.resumen.preguntas.iter().position(|p| p.persona == persona) {
                ui.add_space(6.0);
                self.pregunta(ui, i, todas, imagenes);
            }
        });
        if let Some(id) = quitar_skin {
            self.analisis.cambiar(|album| album.quitar_skin(persona, &id));
        }
        if quitar {
            self.analisis.cambiar(|album| album.quitar_persona(persona));
        }
        if cerrar || quitar {
            self.abrir(None);
            return None;
        }
        if self.capturas.is_empty() {
            let texto = if self.resumen.pendientes > 0 { "Buscando en tus capturas…" } else { "No sale en ninguna captura" };
            ui.centered_and_justified(|ui| ui.label(tenue(ui, texto)));
            return None;
        }
        self.galeria.mostrar(ui, &self.capturas, imagenes).map(Peticion::Ver)
    }

    /// Una pregunta con su skin, los recortes donde pasa y los botones para contestar.
    fn pregunta(&mut self, ui: &mut Ui, i: usize, todas: &[Captura], imagenes: &mut Imagenes) {
        let mut pregunta = self.resumen.preguntas[i].clone();
        let (total, sin_nombre) = (pregunta.casos.len(), pregunta.duda == Duda::SinNombre);
        let mut respuesta = None;
        tarjeta(ui, |ui| {
            ui.horizontal(|ui| {
                let (cuerpo, _) = ui.allocate_exact_size(vec2(84.0, 168.0), Sense::hover());
                if let Some(r) = self.retrato(ui.ctx(), &pregunta.skin) {
                    ui.painter().image(r.cuerpo.id(), cuerpo, TODO, Color32::WHITE);
                }
                ui.add_space(12.0);
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 5.0;
                    let caben = ((ui.available_width() + 8.0) / (RECORTE + 8.0)).floor().max(1.0) as usize;
                    let persona = &pregunta.persona;
                    // Si hay que elegir, solo se contesta por los recortes que se ven.
                    let vistos = total.min(caben);
                    let (titulo, detalle) = if !sin_nombre {
                        let donde = if total == 1 { "una captura".into() } else { cuantas(total) };
                        let detalle = format!("La lleva alguien con su nombre encima en {donde}.");
                        (format!("¿Esta skin también es de {persona}?"), detalle)
                    } else if vistos == 1 {
                        let detalle = "Lleva una de sus skins, pero la app no pudo leerle el nombre.";
                        (format!("¿Es {persona}?"), detalle.into())
                    } else {
                        pregunta.casos.truncate(vistos);
                        let detalle = "Llevan una de sus skins, pero la app no pudo leerles el nombre. Pulsa en las que no sean.";
                        (format!("¿Es {persona} en estas {vistos} capturas?"), detalle.into())
                    };
                    ui.horizontal(|ui| {
                        ui.label(negrita(titulo, 16.5));
                        let quedan = self.resumen.preguntas.len();
                        if quedan > 1 && self.abierto.is_none() {
                            ui.label(tenue(ui, format!("1 de {} preguntas", numero(quedan))).small());
                        }
                    });
                    ui.label(tenue(ui, detalle));
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        for (captura, donde) in pregunta.casos.iter().take(vistos) {
                            let Some(c) = todas.iter().find(|c| c.nombre == *captura) else { continue };
                            let fuera = self.excepto.contains(captura);
                            if recorte(ui, c, donde, imagenes, sin_nombre && vistos > 1, fuera) && !self.excepto.remove(captura) {
                                self.excepto.insert(captura.clone());
                            }
                        }
                    });
                    ui.horizontal(|ui| {
                        let (si, no) = match (sin_nombre, vistos > 1) {
                            (false, _) => ("Sí, es suya", "No"),
                            (true, false) => ("Sí", "No"),
                            (true, true) if self.excepto.is_empty() => ("Sí, en todas", "En ninguna"),
                            (true, true) => ("Sí, menos las marcadas", "En ninguna"),
                        };
                        if ui.add(estilo::boton_principal(si)).clicked() {
                            respuesta = Some(true);
                        }
                        if ui.button(no).clicked() {
                            respuesta = Some(false);
                        }
                    });
                });
            });
        });
        if let Some(si) = respuesta {
            let excepto = std::mem::take(&mut self.excepto);
            let excepto = if si { excepto } else { HashSet::new() };
            self.analisis.cambiar(|album| album.responder(&pregunta, si, &excepto));
        }
    }

    /// Una skin de cuerpo entero con un botón para quitarla. Devuelve si se pulsó.
    fn skin(&mut self, ui: &mut Ui, id: &str, veces: usize, pista: &str) -> bool {
        let (rect, respuesta) = ui.allocate_exact_size(vec2(72.0, 116.0), Sense::hover());
        let v = ui.visuals();
        ui.painter().rect(rect, RADIO, v.faint_bg_color, v.widgets.noninteractive.bg_stroke, StrokeKind::Inside);
        let (color, encima) = (v.weak_text_color(), respuesta.contains_pointer());
        if let Some(r) = self.retrato(ui.ctx(), id) {
            let cuerpo = Rect::from_min_size(pos2(rect.center().x - 22.0, rect.top() + 7.0), vec2(44.0, 88.0));
            ui.painter().image(r.cuerpo.id(), cuerpo, TODO, Color32::WHITE);
        }
        let pie = pos2(rect.center().x, rect.bottom() - 4.0);
        ui.painter().text(pie, Align2::CENTER_BOTTOM, numero(veces), egui::FontId::proportional(11.5), color);
        respuesta.on_hover_text(pista);
        if !encima {
            return false;
        }
        let boton = Rect::from_min_size(rect.right_top() + vec2(-24.0, 4.0), Vec2::splat(20.0));
        let quitar = ui.interact(boton, ui.scope_id().with(("quitar", id)), Sense::click());
        quitar.widget_info(|| WidgetInfo::labeled(Role::Button, true, "Quitar esta skin"));
        ui.painter().circle_filled(boton.center(), 10.0, Color32::from_black_alpha(190));
        ui.painter().text(boton.center(), Align2::CENTER_CENTER, icono::CERRAR, estilo::fuente_iconos(9.0), Color32::WHITE);
        quitar.on_hover_text("No es suya").clicked()
    }

    /// La cara de una skin o, si no hay ninguna, la inicial del nombre.
    fn cara(&mut self, ui: &Ui, rect: Rect, id: Option<&str>, nombre: &str) {
        let radio = CornerRadius::same((rect.width() / 8.0) as u8);
        if let Some(r) = id.and_then(|id| self.retrato(ui.ctx(), id)) {
            ui.painter().add(RectShape::filled(rect, radio, Color32::WHITE).with_texture(r.cara.id(), TODO));
            return;
        }
        let v = ui.visuals();
        ui.painter().rect_filled(rect, radio, v.widgets.inactive.bg_fill);
        let inicial: String = nombre.chars().take(1).flat_map(char::to_uppercase).collect();
        let fuente = estilo::fuente_negrita(rect.height() * 0.45);
        ui.painter().text(rect.center(), Align2::CENTER_CENTER, inicial, fuente, v.weak_text_color());
    }

    /// Son archivos diminutos: se leen en el momento y se guardan.
    fn retrato(&mut self, ctx: &egui::Context, id: &str) -> Option<Retrato> {
        if let Some(r) = self.retratos.get(id) {
            return r.clone();
        }
        let archivo = self.analisis.carpeta_skins().join(format!("{id}.png"));
        let retrato = image::open(archivo).ok().map(|imagen| {
            let (cara, cuerpo) = dibujar_skin(&imagen.into_rgba8());
            let textura = |nombre: &str, imagen| ctx.load_texture(format!("{nombre}-{id}"), imagen, TextureOptions::NEAREST);
            Retrato { cara: textura("cara", cara), cuerpo: textura("cuerpo", cuerpo) }
        });
        self.retratos.insert(id.into(), retrato.clone());
        retrato
    }
}

const TODO: Rect = Rect { min: pos2(0.0, 0.0), max: pos2(1.0, 1.0) };

impl Ficha {
    /// La skin que más se le ha visto.
    fn principal(&self) -> Option<String> {
        let mejor = self.persona.skins.iter().zip(&self.por_skin).max_by_key(|(_, veces)| **veces)?;
        Some(mejor.0.id.clone())
    }
}

/// El trozo de la captura donde está la cabeza. Devuelve si se pulsó.
fn recorte(ui: &mut Ui, captura: &Captura, donde: &Hallazgo, imagenes: &mut Imagenes, marcable: bool, fuera: bool) -> bool {
    let sentido = if marcable { Sense::click() } else { Sense::hover() };
    let (rect, respuesta) = ui.allocate_exact_size(Vec2::splat(RECORTE), sentido);
    respuesta.widget_info(|| WidgetInfo::selected(Role::CheckBox, true, !fuera, &captura.nombre));
    match imagenes.recorte(captura, alrededor(donde)) {
        Estado::Lista(textura) => {
            let tinte = if fuera { Color32::from_gray(70) } else { Color32::WHITE };
            ui.painter().add(RectShape::filled(rect, RADIO, tinte).with_texture(textura.id(), TODO));
        }
        _ => {
            ui.painter().rect_filled(rect, RADIO, ui.visuals().widgets.inactive.bg_fill);
        }
    }
    if fuera {
        ui.painter().text(rect.center(), Align2::CENTER_CENTER, "No es", estilo::fuente_negrita(14.0), Color32::WHITE);
    }
    if marcable && respuesta.hovered() {
        ui.painter().rect_stroke(rect, RADIO, Stroke::new(2.0, estilo::verde_de_texto(ui)), StrokeKind::Inside);
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    respuesta.on_hover_text(captura.fecha_larga()).clicked()
}

/// Deja primero, y en el mismo orden, lo que ya se estaba preguntando: llegan
/// resultados a cada momento y nada debe cambiar de sitio bajo el ratón.
fn sin_mover(preguntas: &mut [Pregunta], anteriores: &[Pregunta]) {
    let antes = |p: &Pregunta| {
        anteriores.iter().position(|a| (a.duda, &a.persona, &a.skin) == (p.duda, &p.persona, &p.skin))
    };
    for p in preguntas.iter_mut() {
        let Some(anterior) = antes(p).map(|i| &anteriores[i]) else { continue };
        let orden: HashMap<&str, usize> = anterior.casos.iter().enumerate().map(|(i, (c, _))| (c.as_str(), i)).collect();
        p.casos.sort_by_key(|(captura, _)| orden.get(captura.as_str()).copied().unwrap_or(usize::MAX));
    }
    preguntas.sort_by_key(|p| antes(p).unwrap_or(usize::MAX));
}

/// El cuadrado que abarca el nombre, la cabeza y los hombros: izquierda, arriba y lado, en píxeles.
fn alrededor(donde: &Hallazgo) -> [i32; 3] {
    let centro = donde.x + donde.ancho * donde.escala / 2.0;
    // De cerca, el cuadrado entero se saldría de la captura; de lejos, sería un sello.
    let lado = (donde.escala * 56.0).clamp(64.0, 900.0);
    [centro - lado / 2.0, donde.y - lado * 0.06, lado].map(|v| v.round() as i32)
}

/// Botón con la forma de una skin para añadir otra.
fn anadir_skin(ui: &mut Ui) -> bool {
    let (rect, respuesta) = ui.allocate_exact_size(vec2(72.0, 116.0), Sense::click());
    respuesta.widget_info(|| WidgetInfo::labeled(Role::Button, true, "Añadir skin"));
    let v = ui.visuals();
    let encima = respuesta.hovered() || respuesta.has_focus();
    let color = if encima { v.text_color() } else { v.weak_text_color() };
    let borde = if encima { Stroke::new(1.5, estilo::verde_de_texto(ui)) } else { v.widgets.noninteractive.bg_stroke };
    ui.painter().rect_stroke(rect, RADIO, borde, StrokeKind::Inside);
    ui.painter().text(rect.center() - vec2(0.0, 12.0), Align2::CENTER_CENTER, icono::ANADIR, estilo::fuente_iconos(18.0), color);
    let texto = rect.center() + vec2(0.0, 14.0);
    ui.painter().text(texto, Align2::CENTER_CENTER, "Añadir", egui::FontId::proportional(12.5), color);
    ui.painter().text(texto + vec2(0.0, 15.0), Align2::CENTER_CENTER, "skin…", egui::FontId::proportional(12.5), color);
    let pista = "Elige el archivo PNG de la skin, el mismo que se sube a Minecraft.";
    respuesta.on_hover_cursor(CursorIcon::PointingHand).on_hover_text(pista).clicked()
}

/// La cara (8×8) y el cuerpo de frente (16×32) de una skin.
fn dibujar_skin(skin: &RgbaImage) -> (ColorImage, ColorImage) {
    let mut cuerpo = ColorImage::filled([16, 32], Color32::TRANSPARENT);
    let moderna = skin.height() >= 64;
    // Los brazos finos tienen 3 puntos de ancho: en el archivo, la columna que sobra está vacía.
    let brazo = if moderna && skin.width() >= 64 && skin.get_pixel(54, 20)[3] == 0 { 3 } else { 4 };
    let mut poner = |(x0, y0): (u32, u32), (dx, dy): (u32, u32), ancho: u32, alto: u32, espejo: bool| {
        for (x, y) in (0..alto).flat_map(|y| (0..ancho).map(move |x| (x, y))) {
            let origen = if espejo { ancho - 1 - x } else { x };
            if x0 + origen < skin.width() && y0 + y < skin.height() {
                let [r, g, b, a] = skin.get_pixel(x0 + origen, y0 + y).0;
                if a > 127 {
                    cuerpo[((dx + x) as usize, (dy + y) as usize)] = Color32::from_rgb(r, g, b);
                }
            }
        }
    };
    poner((20, 20), (4, 8), 8, 12, false);
    poner((44, 20), (4 - brazo, 8), brazo, 12, false);
    poner((4, 20), (4, 20), 4, 12, false);
    if moderna {
        poner((36, 52), (12, 8), brazo, 12, false);
        poner((20, 52), (8, 20), 4, 12, false);
        // La capa exterior: chaqueta, mangas y pantalón.
        poner((20, 36), (4, 8), 8, 12, false);
        poner((44, 36), (4 - brazo, 8), brazo, 12, false);
        poner((52, 52), (12, 8), brazo, 12, false);
        poner((4, 36), (4, 20), 4, 12, false);
        poner((4, 52), (8, 20), 4, 12, false);
    } else {
        // Las antiguas solo traen un brazo y una pierna.
        poner((44, 20), (12, 8), brazo, 12, true);
        poner((4, 20), (8, 20), 4, 12, true);
    }
    poner((8, 8), (4, 0), 8, 8, false);
    poner((40, 8), (4, 0), 8, 8, false);
    let cara = cuerpo.region_by_pixels([4, 0], [8, 8]);
    (cara, cuerpo)
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn el_retrato_lleva_la_capa_exterior_puesta() {
        let mut skin = RgbaImage::from_pixel(64, 64, image::Rgba([10, 20, 30, 255]));
        for (x, y) in (0..32).flat_map(|x| (0..16).map(move |y| (32 + x, y))) {
            skin.put_pixel(x, y, image::Rgba([0; 4]));
        }
        skin.put_pixel(41, 9, image::Rgba([200, 100, 50, 255]));
        let (cara, cuerpo) = dibujar_skin(&skin);
        assert_eq!((cara.resolution(), cuerpo.resolution()), ([8, 8], [16, 32]));
        assert_eq!(cara[(0, 0)], Color32::from_rgb(10, 20, 30));
        assert_eq!(cara[(1, 1)], Color32::from_rgb(200, 100, 50));
        assert_eq!(cuerpo[(0, 0)], Color32::TRANSPARENT, "al lado de la cabeza no hay nada");
        assert_eq!(cuerpo[(0, 10)], Color32::from_rgb(10, 20, 30), "brazo de 4 puntos");
    }

    #[test]
    fn lo_que_se_esta_preguntando_no_cambia_de_sitio() {
        let donde = Hallazgo { parecido: 0.9, x: 0.0, y: 0.0, escala: 2.0, ancho: 10.0 };
        let pregunta = |skin: &str, casos: &[&str]| Pregunta {
            duda: Duda::SinNombre,
            persona: "Ana".into(),
            skin: skin.into(),
            casos: casos.iter().map(|c| (c.to_string(), donde)).collect(),
        };
        let antes = [pregunta("a", &["1", "2"])];
        let mut ahora = [pregunta("b", &["7", "8", "9"]), pregunta("a", &["3", "2", "1"])];
        sin_mover(&mut ahora, &antes);
        assert_eq!(ahora, [pregunta("a", &["1", "2", "3"]), pregunta("b", &["7", "8", "9"])]);
    }

    #[test]
    fn el_recorte_abarca_el_nombre_y_la_cabeza() {
        let donde = Hallazgo { parecido: 1.0, x: 500.0, y: 300.0, escala: 4.0, ancho: 50.0 };
        let [x, y, lado] = alrededor(&donde);
        assert!(x <= 500 && x + lado >= 700, "cabe el nombre");
        assert!(y < 300 && y + lado > 300 + 36 * 4, "cabe la cabeza");
    }
}
