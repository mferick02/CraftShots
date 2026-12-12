//! Las pantallas que no son la galería: la bienvenida y las pestañas
//! «Instancias», «Importar» y «Ajustes».

use std::path::Path;

use craftshots_core::{EstadoUi, FaseTraer, FuenteUi, Origen, TraerUi};
use eframe::egui;
use egui::{Align, Layout, RichText, TextWrapMode, Ui, vec2};

use super::Accion;
use super::estilo::{self, columna, negrita, tarjeta, tenue};
use crate::comun::{capturas, numero};
use crate::protocolo::Orden;

// ───────────────────────── bienvenida ─────────────────────────

/// Lo que el usuario elige la primera vez.
pub struct Eleccion {
    pub destino: String,
    pub autoinicio: bool,
}

/// Primera vez: elegir dónde juntar las capturas.
pub fn bienvenida(ui: &mut Ui, estado: &mut EstadoUi, eleccion: &mut Eleccion, acciones: &mut Vec<Accion>) {
    con_desplazamiento(ui, "bienvenida", |ui| {
        columna(ui, 600.0, |ui| {
            ui.add_space((ui.ctx().content_rect().height() * 0.09).max(24.0));
            ui.label(negrita("Junta tus capturas de Minecraft", 28.0));
            let texto = match estado.fuentes.len() {
                0 => "Todavía no encontré instancias. Las detectaré cuando abras el juego; también puedes añadir \
                      una carpeta a mano."
                    .to_string(),
                n => {
                    let instancias = if n == 1 { "1 instancia".to_string() } else { format!("{n} instancias") };
                    let total = capturas(estado.capturas_encontradas);
                    format!("Encontré {instancias} con {total}. Elige dónde quieres verlas todas juntas.")
                }
            };
            ui.label(tenue(ui, texto).size(15.5));
            ui.add_space(16.0);

            tarjeta(ui, |ui| {
                ui.label(negrita("Carpeta donde juntarlas", 14.5));
                ui.horizontal(|ui| {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.button("Cambiar…").clicked() {
                            acciones.push(Accion::ElegirPrimerDestino);
                        }
                        let campo = egui::TextEdit::singleline(&mut eleccion.destino)
                            .desired_width(f32::INFINITY)
                            .margin(vec2(10.0, 7.0));
                        ui.add(campo);
                    });
                });
                aviso_onedrive(ui, &eleccion.destino);
                ui.add_space(6.0);
                estilo::separador(ui);
                let detalle = "Para recoger las capturas nuevas aunque no abras la app.";
                estilo::fila(ui, "Iniciar con Windows", detalle, |ui| {
                    estilo::interruptor(ui, &mut eleccion.autoinicio, "Iniciar con Windows");
                });
            });
            ui.add_space(6.0);
            let medida = vec2(ui.available_width(), 44.0);
            if ui.add_sized(medida, estilo::boton_principal("Juntar capturas")).clicked() {
                acciones.push(Accion::Orden(Orden::Configurar {
                    destino: eleccion.destino.trim().to_string(),
                    autoinicio: eleccion.autoinicio,
                }));
            }

            ui.add_space(26.0);
            titulo_instancias(ui, "Instancias encontradas", 17.0, acciones);
            ui.add_space(4.0);
            lista_fuentes(ui, &mut estado.fuentes, 1, acciones);
            ui.add_space(estilo::MARGEN);
        });
    });
}

// ───────────────────────── instancias ─────────────────────────

pub fn instancias(ui: &mut Ui, estado: &mut EstadoUi, acciones: &mut Vec<Accion>) {
    con_desplazamiento(ui, "instancias", |ui| {
        columna(ui, 1180.0, |ui| {
            ui.add_space(28.0);
            titulo_instancias(ui, "Instancias", 22.0, acciones);
            ui.label(tenue(ui, "Las capturas nuevas de las instancias activas llegan solas a tu galería."));
            ui.add_space(10.0);
            let columnas = if ui.available_width() >= 900.0 { 2 } else { 1 };
            lista_fuentes(ui, &mut estado.fuentes, columnas, acciones);
            ui.add_space(estilo::MARGEN);
        });
    });
}

fn titulo_instancias(ui: &mut Ui, titulo: &str, tam: f32, acciones: &mut Vec<Accion>) {
    ui.horizontal(|ui| {
        ui.label(negrita(titulo, tam));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let pista = "Para una instancia que no aparezca en la lista: elige su carpeta o la de sus capturas.";
            if ui.button("Añadir a mano…").on_hover_text(pista).clicked() {
                acciones.push(Accion::ElegirInstancia);
            }
        });
    });
}

/// Una tarjeta por launcher con sus instancias, repartidas en columnas.
fn lista_fuentes(ui: &mut Ui, fuentes: &mut [FuenteUi], columnas: usize, acciones: &mut Vec<Accion>) {
    let mut grupos: Vec<(String, Vec<usize>)> = Vec::new();
    for (i, f) in fuentes.iter().enumerate() {
        match grupos.iter_mut().find(|(launcher, _)| *launcher == f.launcher) {
            Some((_, indices)) => indices.push(i),
            None => grupos.push((f.launcher.clone(), vec![i])),
        }
    }
    let reparto = repartir(&grupos.iter().map(|(_, indices)| indices.len()).collect::<Vec<_>>(), columnas);
    ui.spacing_mut().item_spacing.x = 20.0;
    ui.columns(columnas, |columnas| {
        for (ui, grupos_de_columna) in columnas.iter_mut().zip(reparto) {
            for g in grupos_de_columna {
                let (launcher, indices) = &grupos[g];
                ui.add_space(8.0);
                ui.label(tenue(ui, launcher.as_str()).small());
                estilo::lista(ui, |ui| {
                    for (n, i) in indices.iter().enumerate() {
                        if n > 0 {
                            estilo::separador(ui);
                        }
                        fila_fuente(ui, &mut fuentes[*i], acciones);
                    }
                });
            }
        }
    });
}

fn fila_fuente(ui: &mut Ui, f: &mut FuenteUi, acciones: &mut Vec<Accion>) {
    let nombre = RichText::new(&f.nombre);
    let nombre = if f.activa { nombre } else { nombre.color(ui.visuals().weak_text_color()) };
    let (id, carpeta, cuantas, manual) = (f.id.clone(), f.carpeta.clone(), f.capturas, f.origen == Origen::Manual);
    estilo::fila(ui, nombre, carpeta, |ui| {
        if estilo::interruptor(ui, &mut f.activa, &f.nombre).changed() {
            acciones.push(Accion::Orden(Orden::Fuente { id: id.clone(), activa: f.activa }));
        }
        let texto = if cuantas == 0 { "sin capturas".to_string() } else { numero(cuantas) };
        ui.label(tenue(ui, texto));
        if manual && ui.button("Quitar").clicked() {
            acciones.push(Accion::Orden(Orden::Quitar { id }));
        }
    });
}

/// Reparte grupos de distinto tamaño en columnas de alto parecido, sin cambiar su orden.
fn repartir(tamanos: &[usize], columnas: usize) -> Vec<Vec<usize>> {
    let mut reparto = vec![Vec::new(); columnas];
    let mut altos = vec![0; columnas];
    for (i, tam) in tamanos.iter().enumerate() {
        let menor = (0..columnas).min_by_key(|c| altos[*c]).unwrap_or(0);
        reparto[menor].push(i);
        altos[menor] += tam + 1; // la cabecera ocupa como una fila
    }
    reparto
}

// ───────────────────────── importar ─────────────────────────

/// Traer de una vez las capturas que el usuario guardaba a mano en otra carpeta.
pub fn importar(ui: &mut Ui, estado: &EstadoUi, acciones: &mut Vec<Accion>) {
    con_desplazamiento(ui, "importar", |ui| {
        columna(ui, 640.0, |ui| {
            ui.add_space(28.0);
            ui.heading("Importar");
            ui.label(tenue(ui, "Para capturas que guardabas a mano en otra carpeta."));
            ui.add_space(14.0);
            tarjeta(ui, |ui| match &estado.traer {
                None => {
                    ui.add_space(4.0);
                    ui.label("Elige la carpeta y te diré cuántas capturas son nuevas antes de copiar nada.");
                    let detalle = "Se comparan las imágenes, no los nombres: las que ya tienes no se repiten. \
                                   Tu carpeta original no se toca.";
                    ui.add(egui::Label::new(tenue(ui, detalle)).wrap_mode(TextWrapMode::Wrap));
                    ui.add_space(8.0);
                    if ui.add(estilo::boton_principal("Elegir carpeta…")).clicked() {
                        acciones.push(Accion::ElegirParaImportar);
                    }
                    ui.add_space(4.0);
                }
                Some(t) => traida(ui, t, acciones),
            });
        });
    });
}

fn traida(ui: &mut Ui, t: &TraerUi, acciones: &mut Vec<Accion>) {
    let carpeta = format!("«{}»", t.nombre);
    let titulo = |ui: &mut Ui, texto: String| {
        ui.add(egui::Label::new(negrita(texto, 16.0)).wrap_mode(TextWrapMode::Wrap)).on_hover_text(&t.carpeta);
    };
    match t.fase {
        FaseTraer::Revisando => {
            titulo(ui, format!("Revisando {carpeta}…"));
            ui.add(estilo::avance(t.hechas, t.total));
            let detalle = format!("{} de {}. Todavía no se copia nada.", numero(t.hechas), numero(t.total));
            ui.label(tenue(ui, detalle));
            ui.add_space(6.0);
            if ui.button("Cancelar").clicked() {
                acciones.push(Accion::Orden(Orden::CerrarTraer));
            }
        }
        FaseTraer::Lista => {
            let nuevas = match t.nuevas {
                1 => "1 captura nueva".to_string(),
                n => format!("{} capturas nuevas", numero(n)),
            };
            titulo(ui, format!("{nuevas} en {carpeta}"));
            let detalle = match t.repetidas {
                0 => "Ninguna está todavía en tu galería.".to_string(),
                1 => "La otra ya la tienes: esa no se copia.".to_string(),
                n => format!("Las otras {} ya las tienes: esas no se copian.", numero(n)),
            };
            ui.label(tenue(ui, detalle));
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if ui.add(estilo::boton_principal(format!("Traer {}", capturas(t.nuevas)))).clicked() {
                    acciones.push(Accion::Orden(Orden::Traer));
                }
                if ui.button("Cancelar").clicked() {
                    acciones.push(Accion::Orden(Orden::CerrarTraer));
                }
            });
        }
        FaseTraer::Copiando => {
            titulo(ui, format!("Trayendo capturas de {carpeta}…"));
            ui.add(estilo::avance(t.hechas, t.nuevas));
            ui.label(tenue(ui, format!("{} de {}", numero(t.hechas), numero(t.nuevas))));
        }
        FaseTraer::Terminada => {
            titulo(
                ui,
                match (t.nuevas, t.copiadas) {
                    (0, _) => format!("Ya tenías todas las capturas de {carpeta}"),
                    (_, n) => format!("Traje {} de {carpeta}", capturas(n)),
                },
            );
            let detalle = match (t.nuevas, t.repetidas) {
                (0, 1) => "Su única captura ya estaba aquí, así que no copié nada.".to_string(),
                (0, n) => format!("Sus {} capturas ya estaban aquí, así que no copié nada.", numero(n)),
                (_, 0) => String::new(),
                (_, 1) => "La otra ya la tenías.".to_string(),
                (_, n) => format!("Las otras {} ya las tenías.", numero(n)),
            };
            if !detalle.is_empty() {
                ui.label(tenue(ui, detalle));
            }
            if t.fallidas > 0 {
                let fallo =
                    format!("No pude copiar {}. Prueba a importar la carpeta otra vez.", capturas(t.fallidas));
                ui.label(RichText::new(fallo).color(ui.visuals().error_fg_color));
            } else {
                let detalle = "Todo lo de esa carpeta está ahora en tu galería: puedes borrarla si quieres.";
                ui.add(egui::Label::new(tenue(ui, detalle)).wrap_mode(TextWrapMode::Wrap));
            }
            ui.add_space(6.0);
            if ui.button("Entendido").clicked() {
                acciones.push(Accion::Orden(Orden::CerrarTraer));
            }
        }
    }
}

// ───────────────────────── ajustes ─────────────────────────

pub fn ajustes(ui: &mut Ui, estado: &mut EstadoUi, acciones: &mut Vec<Accion>) {
    con_desplazamiento(ui, "ajustes", |ui| {
        columna(ui, 760.0, |ui| {
            ui.add_space(28.0);
            ui.heading("Ajustes");
            ui.add_space(10.0);

            estilo::lista(ui, |ui| {
                estilo::fila(ui, "Carpeta de capturas", &estado.destino, |ui| {
                    if ui.button("Cambiar…").clicked() {
                        acciones.push(Accion::ElegirDestino);
                    }
                    if ui.button("Abrir").clicked() {
                        acciones.push(Accion::AbrirDestino);
                    }
                });
                if aviso_onedrive(ui, &estado.destino) {
                    ui.add_space(10.0);
                }
            });
            ui.add_space(6.0);

            estilo::lista(ui, |ui| {
                let opciones = [
                    (
                        "autoinicio",
                        &mut estado.autoinicio,
                        "Iniciar con Windows",
                        "Arranca oculta en la bandeja y recoge las capturas nuevas.",
                    ),
                    (
                        "mover",
                        &mut estado.mover,
                        "Mover en vez de copiar",
                        "Las capturas nuevas dejan de estar en la carpeta de su instancia.",
                    ),
                    (
                        "sufijo_instancia",
                        &mut estado.sufijo_instancia,
                        "Añadir la instancia al nombre",
                        "Por ejemplo: 2026-12-09_14.32.05 (Fabric 26.2).png. Vale para las nuevas.",
                    ),
                ];
                for (n, (nombre, valor, titulo, detalle)) in opciones.into_iter().enumerate() {
                    if n > 0 {
                        estilo::separador(ui);
                    }
                    estilo::fila(ui, titulo, detalle, |ui| {
                        if estilo::interruptor(ui, valor, titulo).changed() {
                            acciones.push(Accion::Orden(Orden::Opcion { nombre: nombre.into(), valor: *valor }));
                        }
                    });
                }
            });
            ui.add_space(12.0);
            let nota = format!(
                "Puedes cerrar la ventana: CraftShots sigue en la bandeja, junto al reloj.  ·  Versión {}",
                env!("CARGO_PKG_VERSION")
            );
            ui.label(tenue(ui, nota).small());
            ui.add_space(estilo::MARGEN);
        });
    });
}

// ───────────────────────── piezas ─────────────────────────

fn con_desplazamiento(ui: &mut Ui, nombre: &str, contenido: impl FnOnce(&mut Ui)) {
    egui::ScrollArea::vertical().id_salt(nombre).auto_shrink([false, false]).show(ui, contenido);
}

/// Avisa de que una carpeta dentro de OneDrive también se sube a la nube.
/// Devuelve si hizo falta.
fn aviso_onedrive(ui: &mut Ui, carpeta: &str) -> bool {
    let carpeta = carpeta.trim();
    let avisar = !carpeta.is_empty() && craftshots_core::rutas::en_nube(Path::new(carpeta));
    if avisar {
        ui.label(tenue(ui, "Está en OneDrive: las capturas también se subirán a tu nube.").small());
    }
    avisar
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn las_columnas_quedan_parecidas() {
        assert_eq!(repartir(&[5, 1, 1, 2], 2), vec![vec![0], vec![1, 2, 3]]);
        assert_eq!(repartir(&[1, 1, 1], 1), vec![vec![0, 1, 2]]);
        assert_eq!(repartir(&[], 2), vec![Vec::<usize>::new(); 2]);
    }
}
