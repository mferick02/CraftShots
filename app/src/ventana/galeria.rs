//! La pestaña «Galería»: todas las capturas en una cuadrícula, por meses.

use std::ops::Range;

use craftshots_core::Captura;
use eframe::egui;
use egui::epaint::RectShape;
use egui::{
    Align2, Color32, CornerRadius, CursorIcon, FontId, Rect, Role, Sense, Stroke, StrokeKind, Ui, Vec2, WidgetInfo,
    pos2, vec2,
};

use super::estilo::{self, MARGEN, icono};
use super::imagenes::{Estado, Imagenes};
use crate::comun::{capturas as cuantas, numero};

const ANCHO_MINIMO: f32 = 230.0;
const HUECO: f32 = 10.0;
const ALTO_TITULO: f32 = 56.0;
const RADIO: CornerRadius = CornerRadius::same(8);

#[derive(Default)]
pub struct Galeria {
    /// Captura que debe quedar a la vista: la última que enseñó el visor.
    pub mostrar: Option<usize>,
    desplazamiento: f32,
}

#[derive(Debug, PartialEq)]
enum Contenido {
    /// Título de un mes y cuántas capturas tiene.
    Mes(usize, usize),
    Fotos(Range<usize>),
}

#[derive(Debug, PartialEq)]
struct Fila {
    y: f32,
    alto: f32,
    contenido: Contenido,
}

impl Galeria {
    /// Dibuja la cuadrícula. Devuelve la captura que se pulsó.
    pub fn mostrar(&mut self, ui: &mut Ui, capturas: &[Captura], imagenes: &mut Imagenes) -> Option<usize> {
        let ancho = ui.available_width() - MARGEN * 2.0;
        let columnas = (((ancho + HUECO) / (ANCHO_MINIMO + HUECO)) as usize).max(1);
        let lado = ((ancho - HUECO * (columnas - 1) as f32) / columnas as f32).floor();
        let medida = vec2(lado, (lado * 9.0 / 16.0).round());
        let (filas, alto_total) = filas(capturas, columnas, medida.y);

        let mut area = egui::ScrollArea::vertical().auto_shrink([false, false]);
        if let Some(i) = self.mostrar.take() {
            let alto_visible = ui.available_height();
            if let Some(y) = desplazar_hasta(&filas, i, self.desplazamiento, alto_visible) {
                area = area.vertical_scroll_offset(y);
            }
        }
        let mut pulsada = None;
        let salida = area.show_viewport(ui, |ui, vista| {
            ui.set_height(alto_total);
            let origen = ui.max_rect().min + vec2(MARGEN, 0.0);
            let visibles = filas.iter().filter(|f| f.y < vista.max.y && f.y + f.alto > vista.min.y);
            for fila in visibles {
                let esquina = origen + vec2(0.0, fila.y);
                match &fila.contenido {
                    Contenido::Mes(primera, total) => {
                        titulo(ui, esquina, fila.alto, &capturas[*primera].titulo_mes(), *total);
                    }
                    Contenido::Fotos(rango) => {
                        for (columna, i) in rango.clone().enumerate() {
                            let x = columna as f32 * (medida.x + HUECO);
                            let rect = Rect::from_min_size(esquina + vec2(x, 0.0), medida);
                            if foto(ui, rect, &capturas[i], imagenes) {
                                pulsada = Some(i);
                            }
                        }
                    }
                }
            }
        });
        self.desplazamiento = salida.state.clamped_offset().y;
        pulsada
    }
}

/// Reparte las capturas en filas, con un título al empezar cada mes.
fn filas(capturas: &[Captura], columnas: usize, alto_foto: f32) -> (Vec<Fila>, f32) {
    let mut filas = Vec::new();
    let mut y = 0.0;
    let mut inicio = 0;
    for grupo in capturas.chunk_by(|a, b| a.mes() == b.mes()) {
        filas.push(Fila { y, alto: ALTO_TITULO, contenido: Contenido::Mes(inicio, grupo.len()) });
        y += ALTO_TITULO;
        let fin = inicio + grupo.len();
        while inicio < fin {
            let hasta = (inicio + columnas).min(fin);
            filas.push(Fila { y, alto: alto_foto, contenido: Contenido::Fotos(inicio..hasta) });
            y += alto_foto + HUECO;
            inicio = hasta;
        }
    }
    (filas, y + MARGEN)
}

/// Adónde desplazarse para que se vea la captura `i`, o `None` si ya se ve entera.
fn desplazar_hasta(filas: &[Fila], i: usize, actual: f32, alto_visible: f32) -> Option<f32> {
    let fila = filas.iter().find(|f| matches!(&f.contenido, Contenido::Fotos(r) if r.contains(&i)))?;
    let se_ve = fila.y >= actual && fila.y + fila.alto <= actual + alto_visible;
    (!se_ve).then(|| (fila.y - (alto_visible - fila.alto) / 2.0).max(0.0))
}

fn titulo(ui: &Ui, esquina: egui::Pos2, alto: f32, mes: &str, total: usize) {
    let base = esquina + vec2(0.0, alto - 14.0);
    let escrito = ui.painter().text(
        base,
        Align2::LEFT_BOTTOM,
        mes,
        estilo::fuente_negrita(17.0),
        ui.visuals().text_color(),
    );
    ui.painter().text(
        pos2(escrito.right() + 10.0, base.y - 1.0),
        Align2::LEFT_BOTTOM,
        numero(total),
        FontId::proportional(13.5),
        ui.visuals().weak_text_color(),
    );
}

/// Una miniatura. Devuelve si se pulsó.
fn foto(ui: &mut Ui, rect: Rect, captura: &Captura, imagenes: &mut Imagenes) -> bool {
    let respuesta = ui.interact(rect, ui.scope_id().with(&captura.ruta), Sense::click());
    respuesta.widget_info(|| WidgetInfo::labeled(Role::Button, true, &captura.nombre));
    let fondo = ui.visuals().widgets.inactive.bg_fill;
    let tenue = ui.visuals().weak_text_color();
    match imagenes.miniatura(captura) {
        Estado::Lista(textura) => {
            let todo = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
            ui.painter().add(RectShape::filled(rect, RADIO, Color32::WHITE).with_texture(textura.id(), todo));
        }
        Estado::Cargando => {
            ui.painter().rect_filled(rect, RADIO, fondo);
        }
        Estado::Rota => {
            ui.painter().rect_filled(rect, RADIO, fondo);
            let centro = rect.center();
            ui.painter().text(centro, Align2::CENTER_CENTER, icono::AVISO, estilo::fuente_iconos(22.0), tenue);
        }
    }
    if respuesta.hovered() || respuesta.has_focus() {
        let pie = Rect::from_min_max(pos2(rect.left(), rect.bottom() - 30.0), rect.max);
        let esquinas = CornerRadius { nw: 0, ne: 0, sw: RADIO.sw, se: RADIO.se };
        ui.painter().rect_filled(pie, esquinas, Color32::from_black_alpha(165));
        ui.painter().text(
            pie.left_center() + vec2(10.0, 0.0),
            Align2::LEFT_CENTER,
            captura.fecha_corta(),
            FontId::proportional(12.5),
            Color32::WHITE,
        );
        let borde = Stroke::new(2.0, estilo::verde_de_texto(ui));
        ui.painter().rect_stroke(rect, RADIO, borde, StrokeKind::Inside);
    }
    respuesta.on_hover_cursor(CursorIcon::PointingHand).clicked()
}

/// Lo que se ve cuando todavía no hay ninguna captura.
pub fn vacia(ui: &mut Ui, encontradas: usize) {
    let centro = ui.max_rect().center() - Vec2::new(0.0, 40.0);
    let (texto, tenue) = (ui.visuals().text_color(), ui.visuals().weak_text_color());
    let pintor = ui.painter();
    pintor.text(centro, Align2::CENTER_CENTER, icono::FOTO, estilo::fuente_iconos(44.0), tenue);
    let abajo = centro + vec2(0.0, 50.0);
    pintor.text(abajo, Align2::CENTER_CENTER, "Todavía no hay capturas", estilo::fuente_negrita(18.0), texto);
    let detalle = if encontradas == 0 {
        "Pulsa F2 en Minecraft y la captura aparecerá aquí sola.".to_string()
    } else {
        format!("Tus instancias tienen {}; aparecerán aquí al juntarlas.", cuantas(encontradas))
    };
    pintor.text(abajo + vec2(0.0, 28.0), Align2::CENTER_CENTER, detalle, FontId::proportional(14.5), tenue);
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn lista(nombres: &[&str]) -> (tempfile::TempDir, Vec<Captura>) {
        let tmp = tempfile::tempdir().unwrap();
        for n in nombres {
            std::fs::write(tmp.path().join(n), b"x").unwrap();
        }
        let capturas = craftshots_core::biblioteca::listar(tmp.path());
        (tmp, capturas)
    }

    #[test]
    fn cada_mes_empieza_con_su_titulo_en_fila_nueva() {
        let (_tmp, capturas) = lista(&[
            "2026-12-03_10.00.00.png",
            "2026-12-02_10.00.00.png",
            "2026-12-01_10.00.00.png",
            "2026-11-30_10.00.00.png",
        ]);
        let (filas, alto) = filas(&capturas, 2, 100.0);
        let contenidos: Vec<&Contenido> = filas.iter().map(|f| &f.contenido).collect();
        assert_eq!(
            contenidos,
            [
                &Contenido::Mes(0, 3),
                &Contenido::Fotos(0..2),
                &Contenido::Fotos(2..3),
                &Contenido::Mes(3, 1),
                &Contenido::Fotos(3..4),
            ]
        );
        assert!(filas.windows(2).all(|f| f[0].y + f[0].alto <= f[1].y));
        assert!(alto > filas[4].y + filas[4].alto);
    }

    #[test]
    fn solo_se_desplaza_si_la_captura_no_se_ve() {
        let nombres: Vec<String> = (1..=28).map(|d| format!("2026-02-{d:02}_10.00.00.png")).collect();
        let (_tmp, capturas) = lista(&nombres.iter().map(String::as_str).collect::<Vec<_>>());
        let (filas, _) = filas(&capturas, 2, 100.0);
        assert_eq!(desplazar_hasta(&filas, 0, 0.0, 500.0), None);
        let y = desplazar_hasta(&filas, 27, 0.0, 500.0).unwrap();
        assert_eq!(desplazar_hasta(&filas, 27, y, 500.0), None, "después de desplazarse ya se ve");
        assert_eq!(desplazar_hasta(&filas, 0, y, 500.0), Some(0.0));
    }
}
