//! El visor: una captura a toda la ventana, con acercar, copiar, abrir su
//! carpeta y eliminar. Siempre oscuro, para que destaque la imagen.

use std::path::PathBuf;

use craftshots_core::Captura;
use eframe::egui;
use egui::{
    Align, Align2, Color32, CornerRadius, CursorIcon, Event, FontId, Key, Layout, Modifiers, Rect, RichText, Role,
    Sense, Stroke, TextWrapMode, Theme, Ui, UiBuilder, Vec2, ViewportCommand, WidgetInfo, pos2, vec2,
};

use super::estilo::{self, icono};
use super::imagenes::{Entera, Estado, Imagenes};
use crate::comun::{numero, tamano};

const ALTO_BARRA: f32 = 56.0;
/// Tope al acercar: 8 píxeles de pantalla por píxel de la imagen.
const ESCALA_MAXIMA: f32 = 8.0;
/// A pantalla completa, los controles se esconden tras este tiempo sin mover el ratón.
const OCULTAR_TRAS: f32 = 2.5;

pub struct Visor {
    pub indice: usize,
    /// Si se están viendo las capturas de un jugador, su nombre.
    pub jugador: Option<String>,
    ruta: PathBuf,
    /// 1 = la imagen entera cabe en la ventana.
    zoom: f32,
    /// Centro de la imagen respecto al centro de la ventana.
    desplazamiento: Vec2,
}

/// Lo que el usuario pide desde el visor.
#[derive(Debug, PartialEq)]
pub enum Pedido {
    Cerrar,
    Eliminar,
    Copiar,
    MostrarEnCarpeta,
    /// El jugador cuyas capturas se están viendo no sale en esta.
    NoSale,
}

impl Visor {
    pub fn nuevo(indice: usize, captura: &Captura, jugador: Option<String>) -> Visor {
        Visor { indice, jugador, ruta: captura.ruta.clone(), zoom: 1.0, desplazamiento: Vec2::ZERO }
    }

    /// Pasa a otra captura, sin salirse de la lista.
    pub fn ir_a(&mut self, indice: usize, capturas: &[Captura]) {
        if let Some(captura) = capturas.get(indice) {
            if captura.ruta != self.ruta {
                *self = Visor::nuevo(indice, captura, self.jugador.take());
            }
            self.indice = indice;
        }
    }

    /// La lista cambió: sigue en la misma captura o, si ya no está, en la que
    /// ocupa su lugar. Devuelve `false` si no queda ninguna.
    pub fn reajustar(&mut self, capturas: &[Captura]) -> bool {
        if capturas.is_empty() {
            return false;
        }
        let misma = capturas.iter().position(|c| c.ruta == self.ruta);
        self.ir_a(misma.unwrap_or(self.indice.min(capturas.len() - 1)), capturas);
        true
    }

    pub fn mostrar(&mut self, ui: &mut Ui, capturas: &[Captura], imagenes: &mut Imagenes) -> Option<Pedido> {
        ui.set_style(ui.ctx().style_of(Theme::Dark));
        let completa = en_pantalla_completa(ui.ctx());
        let mut pedido = self.teclado(ui, capturas);

        let captura = &capturas[self.indice];
        let total = ui.max_rect();
        ui.painter().rect_filled(total, CornerRadius::ZERO, Color32::from_rgb(12, 13, 14));
        let barra = Rect::from_min_size(total.min, vec2(total.width(), ALTO_BARRA));
        let area = if completa { total } else { Rect::from_min_max(barra.left_bottom(), total.max) };

        let entera = imagenes.entera(captura);
        // Las vecinas se van cargando para que pasar de una a otra sea inmediato.
        for vecina in [Some(self.indice + 1), self.indice.checked_sub(1)].into_iter().flatten() {
            if let Some(c) = capturas.get(vecina) {
                imagenes.entera(c);
            }
        }
        let mut lista = None;
        match entera {
            Estado::Lista(imagen) => {
                self.lienzo(ui, area, &imagen);
                lista = Some(imagen);
            }
            Estado::Cargando => match imagenes.miniatura_lista(captura) {
                Some(previa) => {
                    let medida = previa.resolution_vec2();
                    let escala = (area.width() / medida.x).min(area.height() / medida.y);
                    let rect = Rect::from_center_size(area.center(), medida * escala);
                    ui.painter().image(previa.id(), rect, UV, Color32::WHITE);
                }
                None => {
                    ui.put(Rect::from_center_size(area.center(), Vec2::splat(32.0)), egui::Spinner::new().size(32.0));
                }
            },
            Estado::Rota => {
                let texto = "No se puede abrir esta imagen";
                let color = ui.visuals().weak_text_color();
                ui.painter().text(area.center(), Align2::CENTER_CENTER, texto, FontId::proportional(16.0), color);
            }
        }

        let quieto = ui.input(|i| i.pointer.time_since_last_movement());
        let sobre_barra = ui.rect_contains_pointer(barra);
        if completa && !sobre_barra && quieto > OCULTAR_TRAS {
            ui.ctx().set_cursor_icon(CursorIcon::None);
            return pedido;
        }
        if completa {
            ui.ctx().request_repaint_after_secs((OCULTAR_TRAS - quieto).max(0.05));
        }
        if self.indice > 0 && flecha(ui, area, Align::Min) {
            self.ir_a(self.indice - 1, capturas);
        }
        if self.indice + 1 < capturas.len() && flecha(ui, area, Align::Max) {
            self.ir_a(self.indice + 1, capturas);
        }
        pedido = self.barra(ui, barra, area, captura, capturas.len(), lista.as_ref()).or(pedido);
        pedido
    }

    fn teclado(&mut self, ui: &Ui, capturas: &[Captura]) -> Option<Pedido> {
        let (anterior, siguiente, eliminar, copiar, cerrar) = ui.input(|i| {
            (
                i.key_pressed(Key::ArrowLeft),
                i.key_pressed(Key::ArrowRight),
                pulsacion_nueva(i, Key::Delete),
                i.events.iter().any(|e| matches!(e, Event::Copy)),
                pulsacion_nueva(i, Key::Escape),
            )
        });
        if anterior {
            self.ir_a(self.indice.saturating_sub(1), capturas);
        }
        if siguiente {
            self.ir_a(self.indice + 1, capturas);
        }
        if cerrar && en_pantalla_completa(ui.ctx()) {
            alternar_pantalla_completa(ui.ctx());
            return None;
        }
        if eliminar {
            Some(Pedido::Eliminar)
        } else if copiar {
            Some(Pedido::Copiar)
        } else if cerrar {
            Some(Pedido::Cerrar)
        } else {
            None
        }
    }

    /// La imagen, con la rueda para acercar y el ratón para moverla.
    fn lienzo(&mut self, ui: &mut Ui, area: Rect, imagen: &Entera) {
        let respuesta = ui.interact(area, ui.scope_id().with("lienzo"), Sense::click_and_drag());
        let puntero = respuesta.hover_pos().map_or(Vec2::ZERO, |p| p - area.center());
        if respuesta.hovered() {
            let rueda = ui.input(|i| i.smooth_scroll_delta().y / 240.0 + i.zoom_delta().ln());
            if rueda != 0.0 {
                self.acercar(rueda.exp(), puntero, area, imagen, ui.pixels_per_point());
            }
        }
        if respuesta.double_clicked() {
            let factor = if self.zoom > 1.0 {
                1.0 / self.zoom
            } else {
                // Al tamaño real; si ya se ve así o más grande, al doble.
                (1.0 / self.escala(area, imagen, ui.pixels_per_point())).max(2.0)
            };
            self.acercar(factor, puntero, area, imagen, ui.pixels_per_point());
        }
        if self.zoom > 1.0 {
            let mano = if respuesta.dragged() { CursorIcon::Grabbing } else { CursorIcon::Grab };
            ui.ctx().set_cursor_icon(if respuesta.hovered() || respuesta.dragged() { mano } else { CursorIcon::Default });
            self.desplazamiento += respuesta.drag_delta();
        }
        let medida = ajustada(area, imagen) * self.zoom;
        self.desplazamiento = limitar(self.desplazamiento, medida, area.size());
        let rect = Rect::from_center_size(area.center() + self.desplazamiento, medida);
        ui.painter_at(area).image(imagen.textura.id(), rect, UV, Color32::WHITE);
    }

    /// Multiplica el zoom dejando quieto el punto de la imagen bajo `ancla`
    /// (medido desde el centro del área).
    fn acercar(&mut self, factor: f32, ancla: Vec2, area: Rect, imagen: &Entera, ppp: f32) {
        let maximo = (self.zoom * ESCALA_MAXIMA / self.escala(area, imagen, ppp)).max(1.0);
        let nuevo = (self.zoom * factor).clamp(1.0, maximo);
        self.desplazamiento = ancla - (ancla - self.desplazamiento) * (nuevo / self.zoom);
        self.zoom = nuevo;
    }

    /// Píxeles de pantalla por cada píxel de la imagen.
    fn escala(&self, area: Rect, imagen: &Entera, ppp: f32) -> f32 {
        ajustada(area, imagen).x * self.zoom * ppp / imagen.original[0].max(1) as f32
    }

    fn barra(
        &mut self,
        ui: &mut Ui,
        barra: Rect,
        area: Rect,
        captura: &Captura,
        total: usize,
        imagen: Option<&Entera>,
    ) -> Option<Pedido> {
        let mut pedido = None;
        let completa = en_pantalla_completa(ui.ctx());
        // Encima de la imagen, para que los clics en la barra no la muevan.
        ui.interact(barra, ui.scope_id().with("barra"), Sense::click_and_drag());
        let fondo = if completa { Color32::from_black_alpha(190) } else { ui.visuals().panel_fill };
        ui.painter().rect_filled(barra, CornerRadius::ZERO, fondo);

        let dentro = barra.shrink2(vec2(12.0, 0.0));
        let mut derecha =
            ui.new_child(UiBuilder::new().max_rect(dentro).layout(Layout::right_to_left(Align::Center)));
        {
            let ui = &mut derecha;
            ui.spacing_mut().item_spacing.x = 4.0;
            let rojo = ui.visuals().error_fg_color;
            let eliminar = egui::Button::new((
                RichText::new(icono::ELIMINAR).font(estilo::fuente_iconos(15.0)).color(rojo),
                RichText::new("Eliminar").color(rojo),
            ))
            .fill(rojo.gamma_multiply(0.14))
            .stroke(Stroke::NONE);
            if ui.add(eliminar).on_hover_text("Enviar a la papelera (Supr)").clicked() {
                pedido = Some(Pedido::Eliminar);
            }
            if let Some(jugador) = &self.jugador {
                let pista = format!("Deja de contar esta captura como una de {jugador}; el archivo no se toca.");
                if ui.button(format!("No sale {jugador}")).on_hover_text(pista).clicked() {
                    pedido = Some(Pedido::NoSale);
                }
            }
            ui.add_space(8.0);
            let (dibujo, pista) = if completa {
                (icono::SALIR_PANTALLA_COMPLETA, "Salir de pantalla completa (F11)")
            } else {
                (icono::PANTALLA_COMPLETA, "Pantalla completa (F11)")
            };
            if estilo::boton_icono(ui, dibujo, pista).clicked() {
                alternar_pantalla_completa(ui.ctx());
            }
            if estilo::boton_icono(ui, icono::CARPETA, "Mostrar en la carpeta").clicked() {
                pedido = Some(Pedido::MostrarEnCarpeta);
            }
            if let Some(imagen) = imagen {
                if estilo::boton_icono(ui, icono::COPIAR, "Copiar imagen (Ctrl+C)").clicked() {
                    pedido = Some(Pedido::Copiar);
                }
                ui.add_space(8.0);
                let ppp = ui.pixels_per_point();
                if estilo::boton_icono(ui, icono::ACERCAR, "Acercar (rueda del ratón)").clicked() {
                    self.acercar(1.5, Vec2::ZERO, area, imagen, ppp);
                }
                let porcentaje = format!("{:.0} %", self.escala(area, imagen, ppp) * 100.0);
                ui.add_sized(vec2(48.0, 20.0), egui::Label::new(estilo::tenue(ui, porcentaje).small()));
                if estilo::boton_icono(ui, icono::ALEJAR, "Alejar (rueda del ratón)").clicked() {
                    self.acercar(1.0 / 1.5, Vec2::ZERO, area, imagen, ppp);
                }
            }
        }

        let limite = derecha.min_rect().left() - 16.0;
        let hueco = Rect::from_min_max(dentro.min, pos2(limite.max(dentro.left() + 60.0), dentro.bottom()));
        let mut izquierda = ui.new_child(UiBuilder::new().max_rect(hueco).layout(Layout::left_to_right(Align::Center)));
        if estilo::boton_icono(&mut izquierda, icono::VOLVER, "Volver a la galería (Esc)").clicked() {
            pedido = Some(Pedido::Cerrar);
        }
        let mut datos = vec![format!("{} de {}", numero(self.indice + 1), numero(total)), tamano(captura.tam)];
        if let Some(imagen) = imagen {
            datos.insert(1, format!("{} × {}", imagen.original[0], imagen.original[1]));
        }
        let x = izquierda.min_rect().right() + 10.0;
        let ancho = (hueco.right() - x).max(0.0);
        let linea = |texto: RichText, y: f32| {
            let galera = egui::WidgetText::from(texto).into_galley(
                &izquierda,
                Some(TextWrapMode::Truncate),
                ancho,
                egui::TextStyle::Body,
            );
            let arriba = pos2(x, barra.center().y + y - galera.size().y / 2.0);
            izquierda.painter().galley(arriba, galera, izquierda.visuals().text_color());
        };
        linea(estilo::negrita(captura.fecha_larga(), 14.5), -9.0);
        linea(estilo::tenue(&izquierda, format!("{}  ·  {}", datos.join("  ·  "), captura.nombre)).small(), 10.0);
        pedido
    }
}

const UV: Rect = Rect { min: pos2(0.0, 0.0), max: pos2(1.0, 1.0) };

/// Tamaño con el que la imagen entera cabe justa en el área.
fn ajustada(area: Rect, imagen: &Entera) -> Vec2 {
    let medida = vec2(imagen.original[0].max(1) as f32, imagen.original[1].max(1) as f32);
    medida * (area.width() / medida.x).min(area.height() / medida.y)
}

/// Impide separar la imagen de los bordes: solo se mueve por el lado en el que no cabe.
fn limitar(desplazamiento: Vec2, imagen: Vec2, area: Vec2) -> Vec2 {
    let sobra = ((imagen - area) / 2.0).max(Vec2::ZERO);
    desplazamiento.clamp(-sobra, sobra)
}

/// Botón redondo para pasar de captura, en el borde izquierdo o derecho.
fn flecha(ui: &mut Ui, area: Rect, lado: Align) -> bool {
    let (x, dibujo, pista) = match lado {
        Align::Min => (area.left() + 36.0, icono::ANTERIOR, "Anterior (←)"),
        _ => (area.right() - 36.0, icono::SIGUIENTE, "Siguiente (→)"),
    };
    let rect = Rect::from_center_size(pos2(x, area.center().y), Vec2::splat(44.0));
    let respuesta = ui.interact(rect, ui.scope_id().with(pista), Sense::click());
    respuesta.widget_info(|| WidgetInfo::labeled(Role::Button, true, pista));
    let encima = respuesta.hovered() || respuesta.has_focus();
    ui.painter().circle_filled(rect.center(), 22.0, Color32::from_black_alpha(if encima { 200 } else { 110 }));
    let color = if encima { Color32::WHITE } else { Color32::from_white_alpha(200) };
    ui.painter().text(rect.center(), Align2::CENTER_CENTER, dibujo, estilo::fuente_iconos(16.0), color);
    respuesta.on_hover_text(pista).clicked()
}

/// La tecla se acaba de pulsar: no cuenta dejarla apretada, para que borrar
/// o cerrar no se repitan solos.
pub fn pulsacion_nueva(entrada: &egui::InputState, tecla: Key) -> bool {
    entrada.events.iter().any(|e| {
        matches!(e, Event::Key { key, pressed: true, repeat: false, modifiers, .. }
            if *key == tecla && *modifiers == Modifiers::NONE)
    })
}

pub fn en_pantalla_completa(ctx: &egui::Context) -> bool {
    ctx.input(|i| i.viewport().fullscreen.unwrap_or(false))
}

pub fn alternar_pantalla_completa(ctx: &egui::Context) {
    ctx.send_viewport_cmd(ViewportCommand::Fullscreen(!en_pantalla_completa(ctx)));
}
