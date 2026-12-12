//! Pruebas de la ventana sin abrirla: se dibuja en memoria y se le mandan
//! clics y teclas. La papelera no interviene: se mira qué tareas se piden.

use std::sync::mpsc::channel;

use egui::{Event, PointerButton, Pos2, RawInput, pos2};

use craftshots_jugadores::album::{Album, Encargo, Resultado, Sitio, Via};
use craftshots_jugadores::etiqueta::Hallazgo;

use super::*;

const VENTANA: egui::Vec2 = vec2(1280.0, 720.0);

struct Banco {
    ctx: egui::Context,
    app: App,
    pedidas: Receiver<Tarea>,
    contar: Sender<Hecho>,
    hora: f64,
    /// Lo que el último cuadro pidió al sistema (copiar, abrir enlaces…).
    ordenes: Vec<egui::OutputCommand>,
    /// Nombre y sitio de cada control del último cuadro, si se pidieron.
    nodos: Vec<(String, Rect)>,
    tmp: tempfile::TempDir,
}

impl Banco {
    /// Una ventana ya configurada con esas capturas en la carpeta común.
    fn nuevo(nombres: &[&str]) -> Banco {
        let tmp = tempfile::tempdir().unwrap();
        for nombre in nombres {
            image::RgbaImage::from_pixel(64, 36, image::Rgba([60, 120, 60, 255])).save(tmp.path().join(nombre)).unwrap();
        }
        let ctx = egui::Context::default();
        let (tareas, pedidas) = channel();
        let (contar, hechos) = channel();
        let jugadores = Jugadores::nuevo(&ctx, Entorno::default(), tmp.path().join("album"));
        let mut app = App::nueva(&ctx, Arc::default(), tareas, hechos, jugadores);
        app.recibir_estado(EstadoUi {
            configurado: true,
            destino: tmp.path().display().to_string(),
            en_destino: nombres.len(),
            ..EstadoUi::default()
        });
        let mut banco = Banco { ctx, app, pedidas, contar, hora: 0.0, ordenes: vec![], nodos: vec![], tmp };
        banco.cuadro(vec![]);
        banco.atender_lista();
        banco
    }

    /// Dibuja un cuadro con esos eventos.
    fn cuadro(&mut self, events: Vec<Event>) {
        self.hora += 0.1;
        let entrada = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, VENTANA)),
            time: Some(self.hora),
            focused: true,
            events,
            ..RawInput::default()
        };
        let app = &mut self.app;
        app.recibir(&self.ctx);
        // No hay tarjeta gráfica a la que subir las texturas.
        let mut salida = self.ctx.run_ui(entrada, |ui| app.dibujar(ui));
        salida.textures_delta.clear();
        self.ordenes = salida.platform_output.commands;
        let arbol = salida.platform_output.accesskit_update.map(|a| a.nodes).unwrap_or_default();
        let ppp = self.ctx.pixels_per_point();
        self.nodos = arbol
            .iter()
            .filter_map(|(_, nodo)| {
                let caja = nodo.bounds()?;
                let punto = |x: f64, y: f64| pos2(x as f32 / ppp, y as f32 / ppp);
                let nombre = nodo.label().or(nodo.placeholder())?;
                Some((nombre.to_string(), Rect::from_min_max(punto(caja.x0, caja.y0), punto(caja.x1, caja.y1))))
            })
            .collect();
    }

    /// Contesta a la lectura pendiente de la carpeta con lo que hay de verdad en ella.
    fn atender_lista(&mut self) {
        match self.pedidas.try_recv() {
            Ok(Tarea::Listar(carpeta)) => {
                let lista = craftshots_core::biblioteca::listar(&carpeta);
                self.contar.send(Hecho::Lista(carpeta, lista)).unwrap();
            }
            otra => panic!("se esperaba una lectura de la carpeta, no {otra:?}"),
        }
        self.cuadro(vec![]);
        self.cuadro(vec![]);
    }

    fn tecla(&mut self, key: Key) {
        self.cuadro(vec![tecla(key, true)]);
        self.cuadro(vec![tecla(key, false)]);
    }

    fn clic(&mut self, pos: Pos2) {
        let boton = |pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        self.cuadro(vec![Event::PointerMoved(pos)]);
        self.cuadro(vec![boton(true)]);
        self.cuadro(vec![boton(false)]);
        self.cuadro(vec![]);
    }

    fn en_visor(&self) -> Option<&str> {
        self.app.visor.as_ref().map(|v| self.app.capturas[v.indice].nombre.as_str())
    }

    fn tareas(&self) -> Vec<Tarea> {
        self.pedidas.try_iter().collect()
    }

    fn ruta(&self, nombre: &str) -> PathBuf {
        self.tmp.path().join(nombre)
    }
}

fn tecla(key: Key, pressed: bool) -> Event {
    Event::Key { key, physical_key: None, pressed, repeat: false, modifiers: Modifiers::NONE }
}

const C: &str = "2026-12-03_10.00.00.png";
const B: &str = "2026-12-02_10.00.00.png";
const A: &str = "2026-12-01_10.00.00.png";

/// Centro de la primera miniatura: bajo la barra y el título del mes.
const PRIMERA: Pos2 = pos2(120.0, 180.0);

#[test]
fn un_clic_en_la_galeria_abre_el_visor_y_las_flechas_lo_recorren() {
    let mut b = Banco::nuevo(&[A, B, C]);
    assert_eq!(b.en_visor(), None);
    b.clic(PRIMERA);
    assert_eq!(b.en_visor(), Some(C), "la más nueva va primero");
    b.tecla(Key::ArrowRight);
    assert_eq!(b.en_visor(), Some(B));
    b.tecla(Key::ArrowRight);
    b.tecla(Key::ArrowRight);
    assert_eq!(b.en_visor(), Some(A), "no se sale por el final");
    b.tecla(Key::ArrowLeft);
    assert_eq!(b.en_visor(), Some(B));
    b.tecla(Key::Escape);
    assert_eq!(b.en_visor(), None);
}

#[test]
fn supr_elimina_la_captura_del_visor_y_pasa_a_la_siguiente() {
    let mut b = Banco::nuevo(&[A, B, C]);
    b.app.abrir_visor(1);
    b.cuadro(vec![tecla(Key::Delete, true)]);
    assert_eq!(b.en_visor(), Some(A), "ocupa el sitio de la eliminada");
    assert_eq!(b.tareas(), [Tarea::Eliminar(b.ruta(B))]);

    // Con la tecla apretada, Windows la vuelve a mandar sin soltarla.
    b.cuadro(vec![tecla(Key::Delete, true)]);
    b.cuadro(vec![tecla(Key::Delete, true)]);
    assert_eq!(b.tareas(), [], "dejar la tecla apretada no borra más");
    b.cuadro(vec![tecla(Key::Delete, false)]);
    b.tecla(Key::Delete);
    assert_eq!(b.tareas(), [Tarea::Eliminar(b.ruta(A))], "volver a pulsarla sí");
}

#[test]
fn al_eliminar_la_ultima_que_queda_se_cierra_el_visor() {
    let mut b = Banco::nuevo(&[A]);
    b.app.abrir_visor(0);
    b.tecla(Key::Delete);
    assert!(b.app.visor.is_none());
    assert!(b.app.capturas.is_empty());
}

#[test]
fn el_boton_eliminar_del_visor_funciona() {
    let mut b = Banco::nuevo(&[A, B]);
    b.app.abrir_visor(0);
    b.cuadro(vec![]);
    b.clic(pos2(VENTANA.x - 50.0, 28.0));
    assert_eq!(b.tareas(), [Tarea::Eliminar(b.ruta(B))]);
    assert_eq!(b.en_visor(), Some(A));
}

#[test]
fn una_lectura_antigua_no_trae_de_vuelta_la_eliminada() {
    let mut b = Banco::nuevo(&[A, B, C]);
    b.app.abrir_visor(0);
    b.tecla(Key::Delete);
    b.tareas();
    // Esta lectura se hizo antes de que el archivo llegara a la papelera.
    let lista = craftshots_core::biblioteca::listar(b.tmp.path());
    assert_eq!(lista.len(), 3);
    b.contar.send(Hecho::Lista(b.tmp.path().to_path_buf(), lista)).unwrap();
    b.cuadro(vec![]);
    assert_eq!(b.app.capturas.len(), 2);
    assert_eq!(b.en_visor(), Some(B));
}

#[test]
fn deshacer_recupera_la_ultima_eliminada_y_vuelve_a_ella() {
    let mut b = Banco::nuevo(&[A, B, C]);
    b.app.abrir_visor(1);
    b.tecla(Key::Delete);
    assert_eq!(b.tareas(), [Tarea::Eliminar(b.ruta(B))]);
    std::fs::rename(b.ruta(B), b.ruta("papelera")).unwrap();
    b.contar.send(Hecho::Eliminada(b.ruta(B), Ok(()))).unwrap();
    b.cuadro(vec![]);
    assert!(b.app.acciones.contains(&Accion::Orden(Orden::Recontar)), "avisa al proceso de fondo");
    assert!(b.app.nota.as_ref().is_some_and(|n| n.deshacer));
    b.atender_lista();
    assert_eq!(b.en_visor(), Some(A));

    let ctrl_z = Event::Key {
        key: Key::Z,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::CTRL | Modifiers::COMMAND,
    };
    b.cuadro(vec![ctrl_z]);
    assert_eq!(b.tareas(), [Tarea::Restaurar(b.ruta(B))]);
    std::fs::rename(b.ruta("papelera"), b.ruta(B)).unwrap();
    b.contar.send(Hecho::Restaurada(b.ruta(B), Ok(()))).unwrap();
    b.cuadro(vec![]);
    b.atender_lista();
    assert_eq!(b.en_visor(), Some(B));
}

#[test]
fn si_no_se_puede_eliminar_la_captura_reaparece_con_un_aviso() {
    let mut b = Banco::nuevo(&[A, B]);
    b.app.abrir_visor(0);
    b.tecla(Key::Delete);
    b.tareas();
    b.contar.send(Hecho::Eliminada(b.ruta(B), Err("en uso".into()))).unwrap();
    b.cuadro(vec![]);
    b.atender_lista();
    assert_eq!(b.app.capturas.len(), 2);
    assert!(b.app.nota.as_ref().is_some_and(|n| n.error && n.texto.contains("en uso")));
}

#[test]
fn copiar_entrega_la_imagen_entera() {
    let mut banco = Banco::nuevo(&["2026-12-03_10.00.00.png"]);
    banco.app.abrir_visor(0);
    // Se lee en otro hilo; hasta que está lista no hay nada que copiar.
    let copiada = (0..200).find_map(|_| {
        std::thread::sleep(std::time::Duration::from_millis(10));
        banco.cuadro(vec![Event::Copy]);
        banco.ordenes.iter().find_map(|o| match o {
            egui::OutputCommand::CopyImage(imagen) => Some(imagen.clone()),
            _ => None,
        })
    });
    let copiada = copiada.expect("no se copió ninguna imagen");
    assert_eq!(copiada.resolution(), [64, 36]);
    assert_eq!(copiada.pixels()[0], Color32::from_rgb(60, 120, 60));
}

#[test]
fn todas_las_pantallas_se_dibujan() {
    let mut b = Banco::nuevo(&[A]);
    for (pestana, _) in Pestana::TODAS {
        b.app.pestana = pestana;
        b.cuadro(vec![]);
    }
    b.app.estado.configurado = false;
    b.cuadro(vec![]);
    b.app.hay_estado = false;
    b.cuadro(vec![]);
}

// ───────────────────────── jugadores ─────────────────────────

/// Una skin válida de un solo color, con algo de dibujo en la cara.
fn skin_de_prueba(carpeta: &Path, nombre: &str, tono: u8) -> PathBuf {
    let ruta = carpeta.join(nombre);
    image::RgbaImage::from_fn(64, 64, |x, y| image::Rgba([tono, (x * 4) as u8, (y * 4) as u8, 255])).save(&ruta).unwrap();
    ruta
}

impl Banco {
    /// Pulsa el botón que tenga ese texto o esa etiqueta.
    fn pulsar(&mut self, texto: &str) {
        self.ctx.enable_accesskit();
        self.cuadro(vec![]);
        let nodos = std::mem::take(&mut self.nodos);
        let caja = nodos.iter().find(|(nombre, _)| nombre == texto).map(|(_, caja)| *caja);
        let nombres: Vec<&String> = nodos.iter().map(|(n, _)| n).collect();
        self.clic(caja.unwrap_or_else(|| panic!("no hay «{texto}» entre {nombres:?}")).center());
    }

    fn escribe(&mut self, texto: &str) {
        self.cuadro(vec![Event::Text(texto.into())]);
    }

    fn jugadores(&mut self) -> &mut Jugadores {
        &mut self.app.jugadores
    }

    /// Lo que habría encontrado el análisis en una captura.
    fn hallar(&mut self, captura: &str, persona: &str, via: Via, skin: Option<&str>) {
        let donde = Hallazgo { parecido: 0.9, x: 10.0, y: 5.0, escala: 1.5, ancho: 10.0 };
        let sitio = Sitio {
            persona: persona.into(),
            via,
            donde,
            skin: skin.map(str::to_string),
            parecido: 0.95,
            comparadas: 0,
            respuesta: None,
        };
        let encargo = Encargo { captura: captura.into(), ..Encargo::default() };
        self.jugadores().analisis.cambiar(|album| album.apuntar(Resultado { encargo, sitios: vec![sitio] }));
    }

    /// Las skins que tiene una persona en el álbum.
    fn skins_de(&mut self, persona: &str) -> Vec<String> {
        let leer = |album: &Album| album.persona(persona).map(|p| p.skins.iter().map(|s| s.id.clone()).collect());
        self.jugadores().analisis.leer(|album, _| leer(album)).unwrap_or_default()
    }
}

#[test]
fn se_anade_un_jugador_y_se_abren_sus_capturas_en_el_visor() {
    let mut b = Banco::nuevo(&[A, B, C]);
    b.app.pestana = Pestana::Jugadores;
    b.pulsar("Nombre en Minecraft");
    b.escribe("Ana_1");
    b.pulsar("Añadir jugador");
    b.hallar(B, "Ana_1", Via::Nombre, None);
    b.hallar(A, "Ana_1", Via::Nombre, None);
    b.pulsar("Ana_1");
    assert_eq!(b.app.jugadores.abierto.as_deref(), Some("Ana_1"));
    b.cuadro(vec![]);
    assert_eq!(b.app.jugadores.capturas.len(), 2, "solo las suyas");

    b.app.abrir_visor_de_jugador(0);
    b.cuadro(vec![]);
    assert_eq!(b.app.lista_del_visor()[0].nombre, B);
    b.tecla(Key::ArrowRight);
    b.tecla(Key::ArrowRight);
    assert_eq!(b.app.visor.as_ref().unwrap().indice, 1, "las flechas no salen de sus capturas");
    b.pulsar("No sale Ana_1");
    assert_eq!(b.app.jugadores.capturas.len(), 1);
    b.tecla(Key::Delete);
    assert_eq!(b.tareas(), [Tarea::Eliminar(b.ruta(B))]);
    assert_eq!(b.app.capturas.len(), 2, "también desaparece de la galería");
    assert!(b.app.visor.is_none());
}

#[test]
fn un_nombre_con_una_skin_desconocida_pregunta_y_al_decir_si_se_junta() {
    let mut b = Banco::nuevo(&[A, B]);
    b.jugadores().anadir_jugador("Ana").unwrap();
    let archivo = skin_de_prueba(b.tmp.path(), "una.png", 40);
    b.jugadores().anadir_skin("Ana", &archivo).unwrap();
    assert!(b.jugadores().anadir_skin("Ana", &archivo).unwrap_err().contains("ya tenía"));
    let carpeta = b.jugadores().analisis.carpeta_skins();
    let otra = skin_de_prueba(b.tmp.path(), "otra.png", 200);
    let otra = craftshots_jugadores::analisis::guardar_skin(&otra, &carpeta).unwrap();
    b.hallar(A, "Ana", Via::Nombre, Some(&otra));
    b.cuadro(vec![]);
    b.app.pestana = Pestana::Jugadores;
    b.pulsar("Sí, es suya");
    assert_eq!(b.skins_de("Ana").len(), 2, "una persona con dos skins");
    assert!(b.skins_de("Ana").contains(&otra));
    b.cuadro(vec![]);
    assert_eq!(b.app.jugadores.preguntas(), 0);

    // Lo contestado sobrevive a cerrar la ventana.
    let dir = b.tmp.path().join("album");
    let nuevo = Jugadores::nuevo(&b.ctx, Entorno::default(), dir);
    assert_eq!(nuevo.analisis.leer(|album, _| album.personas[0].skins.len()), 2);
}

#[test]
fn una_cara_sin_nombre_se_confirma_dejando_fuera_las_marcadas() {
    let mut b = Banco::nuevo(&[A, B, C]);
    b.jugadores().anadir_jugador("Ana").unwrap();
    let archivo = skin_de_prueba(b.tmp.path(), "una.png", 40);
    b.jugadores().anadir_skin("Ana", &archivo).unwrap();
    let skin = b.skins_de("Ana").remove(0);
    for captura in [A, B, C] {
        b.hallar(captura, "Ana", Via::Cara, Some(&skin));
    }
    b.app.pestana = Pestana::Jugadores;
    b.cuadro(vec![]);
    b.pulsar(B);
    b.pulsar("Sí, menos las marcadas");
    b.jugadores().abrir(Some("Ana".into()));
    b.cuadro(vec![]);
    let suyas: Vec<&str> = b.app.jugadores.capturas.iter().map(|c| c.nombre.as_str()).collect();
    assert_eq!(suyas, [C, A]);
    assert_eq!(b.app.jugadores.preguntas(), 0);
}

#[test]
fn un_archivo_que_no_es_una_skin_se_explica() {
    let mut b = Banco::nuevo(&[A]);
    b.jugadores().anadir_jugador("Ana").unwrap();
    let captura = b.ruta(A);
    let error = b.jugadores().anadir_skin("Ana", &captura).unwrap_err();
    assert!(error.contains("64×36") && error.contains("64×64"), "{error}");
    assert!(b.jugadores().anadir_jugador("con espacios").is_err());
    assert!(b.jugadores().anadir_jugador("ANA").unwrap_err().contains("ya está"));
}
