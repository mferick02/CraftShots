//! Tipografía, colores y piezas que comparten todas las pantallas.

use std::path::PathBuf;
use std::sync::Arc;

use eframe::egui;
use egui::{
    Align, Align2, Color32, CornerRadius, FontFamily, FontId, Layout, Pos2, Rect, Response, RichText, Role, Sense,
    Stroke, StrokeKind, TextStyle, TextWrapMode, Theme, Ui, UiBuilder, Vec2, Visuals, WidgetInfo, WidgetText, vec2,
};

/// Verde de los botones principales y los interruptores.
pub const VERDE: Color32 = Color32::from_rgb(46, 125, 50);
const VERDE_CLARO: Color32 = Color32::from_rgb(102, 187, 106);

const NEGRITA: &str = "negrita";
const ICONOS: &str = "iconos";

/// Separación entre el contenido y los bordes de la ventana.
pub const MARGEN: f32 = 24.0;

/// Iconos de la tipografía que trae Windows (Segoe Fluent Icons o MDL2).
pub mod icono {
    pub const ANTERIOR: &str = "\u{E76B}";
    pub const SIGUIENTE: &str = "\u{E76C}";
    pub const VOLVER: &str = "\u{E72B}";
    pub const CERRAR: &str = "\u{E711}";
    pub const ELIMINAR: &str = "\u{E74D}";
    pub const COPIAR: &str = "\u{E8C8}";
    pub const CARPETA: &str = "\u{E838}";
    pub const PANTALLA_COMPLETA: &str = "\u{E740}";
    pub const SALIR_PANTALLA_COMPLETA: &str = "\u{E73F}";
    pub const ACERCAR: &str = "\u{E8A3}";
    pub const ALEJAR: &str = "\u{E71F}";
    pub const FOTO: &str = "\u{E91B}";
    pub const AVISO: &str = "\u{E783}";
    pub const ANADIR: &str = "\u{E710}";
}

struct Paleta {
    fondo: Color32,
    superficie: Color32,
    borde: Color32,
    campo: Color32,
    boton: Color32,
    boton_encima: Color32,
    boton_pulsado: Color32,
    texto: Color32,
    tenue: Color32,
    error: Color32,
}

const OSCURA: Paleta = Paleta {
    fondo: Color32::from_rgb(19, 20, 22),
    superficie: Color32::from_rgb(27, 28, 31),
    borde: Color32::from_rgb(43, 45, 49),
    campo: Color32::from_rgb(15, 16, 18),
    boton: Color32::from_rgb(38, 40, 44),
    boton_encima: Color32::from_rgb(50, 53, 58),
    boton_pulsado: Color32::from_rgb(60, 63, 69),
    texto: Color32::from_rgb(232, 233, 236),
    tenue: Color32::from_rgb(155, 159, 167),
    error: Color32::from_rgb(242, 125, 115),
};

const CLARA: Paleta = Paleta {
    fondo: Color32::from_rgb(247, 248, 249),
    superficie: Color32::from_rgb(255, 255, 255),
    borde: Color32::from_rgb(226, 228, 232),
    campo: Color32::from_rgb(247, 248, 249),
    boton: Color32::from_rgb(241, 242, 244),
    boton_encima: Color32::from_rgb(230, 232, 236),
    boton_pulsado: Color32::from_rgb(217, 220, 225),
    texto: Color32::from_rgb(28, 30, 33),
    tenue: Color32::from_rgb(98, 103, 112),
    error: Color32::from_rgb(190, 45, 35),
};

/// Prepara la tipografía de Windows y los temas claro y oscuro.
pub fn preparar(ctx: &egui::Context) {
    ctx.set_fonts(tipografia());
    ctx.all_styles_mut(|estilo| {
        estilo.text_styles.insert(TextStyle::Body, FontId::proportional(14.5));
        estilo.text_styles.insert(TextStyle::Button, FontId::proportional(14.5));
        estilo.text_styles.insert(TextStyle::Small, FontId::proportional(12.5));
        estilo.text_styles.insert(TextStyle::Heading, fuente_negrita(22.0));
        estilo.spacing.item_spacing = vec2(8.0, 8.0);
        estilo.spacing.button_padding = vec2(14.0, 7.0);
        estilo.spacing.interact_size.y = 32.0;
        estilo.interaction.selectable_labels = false;
    });
    ctx.set_visuals_of(Theme::Dark, visuales(Visuals::dark(), &OSCURA));
    ctx.set_visuals_of(Theme::Light, visuales(Visuals::light(), &CLARA));
}

fn tipografia() -> egui::FontDefinitions {
    let mut fuentes = egui::FontDefinitions::default();
    let dir = std::env::var_os("WINDIR").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("C:\\Windows")).join("Fonts");
    let mut cargar = |nombre: &str, archivos: &[&str]| {
        let bytes = archivos.iter().find_map(|a| std::fs::read(dir.join(a)).ok())?;
        fuentes.font_data.insert(nombre.into(), Arc::new(egui::FontData::from_owned(bytes)));
        Some(nombre.to_string())
    };
    let normal = cargar("segoe", &["segoeui.ttf"]);
    let negrita = cargar("segoe-negrita", &["seguisb.ttf", "segoeuib.ttf"]);
    let iconos = cargar("segoe-iconos", &["SegoeIcons.ttf", "segmdl2.ttf"]);

    let base = fuentes.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    let familia = |primeras: [&Option<String>; 2]| {
        primeras.into_iter().flatten().cloned().chain(base.iter().cloned()).collect::<Vec<_>>()
    };
    let familias = [
        (FontFamily::Proportional, familia([&normal, &None])),
        (FontFamily::Name(NEGRITA.into()), familia([&negrita, &normal])),
        (FontFamily::Name(ICONOS.into()), familia([&iconos, &normal])),
    ];
    fuentes.families.extend(familias);
    fuentes
}

fn visuales(mut v: Visuals, p: &Paleta) -> Visuals {
    let borde = Stroke::new(1.0, p.borde);
    let radio = CornerRadius::same(8);
    v.panel_fill = p.fondo;
    v.window_fill = p.superficie;
    v.window_stroke = borde;
    v.window_corner_radius = CornerRadius::same(12);
    v.menu_corner_radius = radio;
    v.faint_bg_color = p.superficie;
    v.extreme_bg_color = p.campo;
    v.weak_text_color = Some(p.tenue);
    v.error_fg_color = p.error;
    v.selection.bg_fill = VERDE.gamma_multiply(0.45);
    v.selection.stroke = Stroke::new(1.0, p.texto);

    v.widgets.noninteractive.bg_stroke = borde;
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0, p.texto);
    v.widgets.noninteractive.corner_radius = radio;
    for (w, relleno) in [
        (&mut v.widgets.inactive, p.boton),
        (&mut v.widgets.hovered, p.boton_encima),
        (&mut v.widgets.active, p.boton_pulsado),
        (&mut v.widgets.open, p.boton_encima),
    ] {
        w.bg_fill = relleno;
        w.weak_bg_fill = relleno;
        w.bg_stroke = borde;
        w.fg_stroke = Stroke::new(1.0, p.texto);
        w.corner_radius = radio;
        w.expansion = 0.0;
    }
    v
}

pub fn fuente_negrita(tam: f32) -> FontId {
    FontId::new(tam, FontFamily::Name(NEGRITA.into()))
}

pub fn fuente_iconos(tam: f32) -> FontId {
    FontId::new(tam, FontFamily::Name(ICONOS.into()))
}

pub fn negrita(texto: impl Into<String>, tam: f32) -> RichText {
    RichText::new(texto).font(fuente_negrita(tam))
}

pub fn tenue(ui: &Ui, texto: impl Into<String>) -> RichText {
    RichText::new(texto).color(ui.visuals().weak_text_color())
}

/// Verde que se lee bien sobre el fondo del tema actual.
pub fn verde_de_texto(ui: &Ui) -> Color32 {
    if ui.visuals().dark_mode { VERDE_CLARO } else { VERDE }
}

/// Recuadro que agrupa un bloque de texto y controles.
pub fn tarjeta<R>(ui: &mut Ui, contenido: impl FnOnce(&mut Ui) -> R) -> R {
    recuadro(ui, 16, contenido)
}

/// Recuadro para una lista de [`fila`]s, que ya traen su propio aire.
pub fn lista<R>(ui: &mut Ui, contenido: impl FnOnce(&mut Ui) -> R) -> R {
    recuadro(ui, 6, |ui| {
        ui.spacing_mut().item_spacing = vec2(12.0, 2.0);
        contenido(ui)
    })
}

fn recuadro<R>(ui: &mut Ui, margen_vertical: i8, contenido: impl FnOnce(&mut Ui) -> R) -> R {
    let visuales = ui.visuals();
    egui::Frame::new()
        .fill(visuales.faint_bg_color)
        .stroke(visuales.widgets.noninteractive.bg_stroke)
        .corner_radius(CornerRadius::same(12))
        .inner_margin(egui::Margin::symmetric(20, margen_vertical))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            contenido(ui)
        })
        .inner
}

/// Columna centrada de un ancho máximo, para que en pantallas grandes los
/// textos y los controles no queden cada uno en una punta.
pub fn columna<R>(ui: &mut Ui, ancho_maximo: f32, contenido: impl FnOnce(&mut Ui) -> R) -> R {
    let libre = ui.available_rect_before_wrap();
    let ancho = (libre.width() - MARGEN * 2.0).min(ancho_maximo);
    let izquierda = (libre.center().x - ancho / 2.0).round();
    let rect = Rect::from_min_max(egui::pos2(izquierda, libre.top()), egui::pos2(izquierda + ancho, libre.bottom()));
    ui.scope_builder(UiBuilder::new().max_rect(rect).layout(Layout::top_down(Align::Min)), contenido).inner
}

pub fn boton_principal(texto: impl Into<String>) -> egui::Button<'static> {
    egui::Button::new(RichText::new(texto).color(Color32::WHITE)).fill(VERDE).stroke(Stroke::new(1.0, VERDE))
}

/// Barra fina de avance.
pub fn avance(hechas: usize, total: usize) -> egui::ProgressBar {
    egui::ProgressBar::new(hechas as f32 / total.max(1) as f32).desired_height(6.0).fill(VERDE)
}

/// Botón cuadrado con un icono. `pista` lo explica al pasar el ratón.
pub fn boton_icono(ui: &mut Ui, icono: &str, pista: &str) -> Response {
    let (rect, respuesta) = ui.allocate_exact_size(Vec2::splat(36.0), Sense::click());
    respuesta.widget_info(|| WidgetInfo::labeled(Role::Button, ui.is_enabled(), pista));
    if ui.is_rect_visible(rect) {
        let v = ui.visuals();
        if respuesta.hovered() || respuesta.has_focus() {
            ui.painter().rect_filled(rect, CornerRadius::same(8), v.widgets.hovered.bg_fill);
        }
        let color = if respuesta.hovered() { v.text_color() } else { v.text_color().gamma_multiply(0.85) };
        ui.painter().text(rect.center(), Align2::CENTER_CENTER, icono, fuente_iconos(16.0), color);
    }
    respuesta.on_hover_text(pista)
}

/// Interruptor de encendido y apagado. Cambia `valor` al pulsarlo.
pub fn interruptor(ui: &mut Ui, valor: &mut bool, etiqueta: &str) -> Response {
    let (rect, mut respuesta) = ui.allocate_exact_size(vec2(40.0, 22.0), Sense::click());
    if respuesta.clicked() {
        *valor = !*valor;
        respuesta.mark_changed();
    }
    respuesta.widget_info(|| WidgetInfo::selected(Role::CheckBox, ui.is_enabled(), *valor, etiqueta));
    if ui.is_rect_visible(rect) {
        let t = ui.ctx().animate_bool(respuesta.id, *valor);
        let v = ui.visuals();
        let apagado = if v.dark_mode { Color32::from_gray(78) } else { Color32::from_gray(186) };
        let fondo = apagado.lerp_to_gamma(VERDE, t);
        ui.painter().rect_filled(rect, CornerRadius::same(11), fondo);
        if respuesta.has_focus() {
            let borde = Stroke::new(1.5, v.text_color());
            ui.painter().rect_stroke(rect.expand(2.0), CornerRadius::same(13), borde, StrokeKind::Middle);
        }
        let x = egui::lerp(rect.left() + 11.0..=rect.right() - 11.0, t);
        ui.painter().circle_filled(Pos2::new(x, rect.center().y), 8.0, Color32::WHITE);
    }
    respuesta.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Fila con un título y un detalle a la izquierda y controles a la derecha.
pub fn fila<R>(
    ui: &mut Ui,
    titulo: impl Into<WidgetText>,
    detalle: impl Into<String>,
    controles: impl FnOnce(&mut Ui) -> R,
) -> R {
    const ALTO: f32 = 54.0;
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), ALTO), Sense::hover());
    let mut derecha = ui.new_child(
        UiBuilder::new().id_salt(rect.top() as i32).max_rect(rect).layout(Layout::right_to_left(Align::Center)),
    );
    let resultado = controles(&mut derecha);
    let ancho = (rect.width() - derecha.min_rect().width() - 20.0).max(40.0);

    let color = ui.visuals().text_color();
    let titulo = titulo.into().into_galley(ui, Some(TextWrapMode::Truncate), ancho, TextStyle::Body);
    let detalle = WidgetText::from(tenue(ui, detalle).small()).into_galley(
        ui,
        Some(TextWrapMode::Truncate),
        ancho,
        TextStyle::Small,
    );
    let alto = titulo.size().y + detalle.size().y;
    let arriba = egui::pos2(rect.left(), rect.center().y - alto / 2.0);
    let abajo = arriba + vec2(0.0, titulo.size().y);
    ui.painter().galley(arriba, titulo, color);
    ui.painter().galley(abajo, detalle, color);
    resultado
}

/// Línea fina entre dos filas de una tarjeta.
pub fn separador(ui: &mut Ui) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
    ui.painter().hline(rect.x_range(), rect.center().y, ui.visuals().widgets.noninteractive.bg_stroke);
}
