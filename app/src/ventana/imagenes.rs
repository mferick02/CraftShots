//! Carga de imágenes en segundo plano: miniaturas para la galería e imágenes
//! enteras para el visor.
//!
//! En cada cuadro la ventana pide lo que está enseñando. Lo que no esté
//! cargado se pone en cola, y la cola se sustituye entera en cada cuadro: al
//! desplazarse deprisa no se pierde tiempo con lo que ya pasó de largo.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Condvar, Mutex};
use std::time::SystemTime;

use craftshots_core::Captura;
use eframe::egui;
use egui::{ColorImage, TextureFilter, TextureHandle, TextureOptions};
use image::{DynamicImage, ImageReader};

use crate::comun::tomar;

/// Tamaño de una miniatura, en píxeles.
const MINIATURA: (u32, u32) = (480, 270);
/// Miniaturas que se conservan aunque ya no se vean (unos 500 KB cada una).
const MINIATURAS_GUARDADAS: usize = 200;
/// Lado máximo de una imagen en la tarjeta gráfica.
const LADO_MAXIMO: u32 = 8192;

/// Identifica una versión concreta de un archivo: si cambia, se vuelve a cargar.
type Clave = (PathBuf, Option<SystemTime>);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Calidad {
    Miniatura,
    Entera,
}

#[derive(Default)]
struct Cola {
    /// Por orden de prioridad.
    pedidos: Vec<(Calidad, Clave)>,
    en_curso: HashSet<(Calidad, Clave)>,
    cerrar: bool,
}

struct Llegada {
    calidad: Calidad,
    clave: Clave,
    imagen: Option<Decodificada>,
}

struct Decodificada {
    pixeles: ColorImage,
    /// Tamaño del archivo original, en píxeles.
    original: [u32; 2],
}

/// Una imagen entera lista para dibujarse.
#[derive(Clone)]
pub struct Entera {
    pub textura: TextureHandle,
    pub pixeles: Arc<ColorImage>,
    pub original: [u32; 2],
}

pub enum Estado<T> {
    Cargando,
    Lista(T),
    /// El archivo no se puede leer o no es una imagen válida.
    Rota,
}

struct Guardada<T> {
    /// `None` si no se pudo cargar.
    imagen: Option<T>,
    uso: u64,
}

pub struct Imagenes {
    cola: Arc<(Mutex<Cola>, Condvar)>,
    llegadas: Receiver<Llegada>,
    miniaturas: HashMap<Clave, Guardada<TextureHandle>>,
    enteras: HashMap<Clave, Guardada<Entera>>,
    /// Lo que se pidió en este cuadro y aún no está.
    pedidos: Vec<(Calidad, Clave)>,
    cuadro: u64,
}

impl Imagenes {
    pub fn nuevo(ctx: &egui::Context) -> Imagenes {
        let cola = Arc::new((Mutex::new(Cola::default()), Condvar::new()));
        let (tx, llegadas) = channel();
        let hilos = std::thread::available_parallelism().map_or(2, |n| n.get() / 2).clamp(2, 4);
        for _ in 0..hilos {
            let (cola, tx, ctx) = (cola.clone(), tx.clone(), ctx.clone());
            std::thread::spawn(move || trabajar(&cola, &tx, &ctx));
        }
        Imagenes {
            cola,
            llegadas,
            miniaturas: HashMap::new(),
            enteras: HashMap::new(),
            pedidos: Vec::new(),
            cuadro: 0,
        }
    }

    /// Sube a la tarjeta gráfica lo que hayan terminado los hilos.
    pub fn empezar_cuadro(&mut self, ctx: &egui::Context) {
        self.cuadro += 1;
        let uso = self.cuadro;
        while let Ok(Llegada { calidad, clave, imagen }) = self.llegadas.try_recv() {
            let nombre = clave.0.to_string_lossy().into_owned();
            // Con niveles reducidos la imagen no titila al verla más pequeña de lo que es.
            let opciones = TextureOptions::LINEAR.with_mipmap_mode(Some(TextureFilter::Linear));
            match calidad {
                Calidad::Miniatura => {
                    let imagen = imagen.map(|d| ctx.load_texture(nombre, d.pixeles, opciones));
                    self.miniaturas.insert(clave, Guardada { imagen, uso });
                }
                Calidad::Entera => {
                    let imagen = imagen.map(|d| {
                        let pixeles = Arc::new(d.pixeles);
                        let textura = ctx.load_texture(nombre, pixeles.clone(), opciones);
                        Entera { textura, pixeles, original: d.original }
                    });
                    self.enteras.insert(clave, Guardada { imagen, uso });
                }
            }
        }
    }

    pub fn miniatura(&mut self, captura: &Captura) -> Estado<TextureHandle> {
        buscar(&mut self.miniaturas, &mut self.pedidos, Calidad::Miniatura, captura, self.cuadro)
    }

    /// Una miniatura solo si ya está cargada.
    pub fn miniatura_lista(&self, captura: &Captura) -> Option<&TextureHandle> {
        self.miniaturas.get(&clave(captura))?.imagen.as_ref()
    }

    pub fn entera(&mut self, captura: &Captura) -> Estado<Entera> {
        buscar(&mut self.enteras, &mut self.pedidos, Calidad::Entera, captura, self.cuadro)
    }

    /// Pasa a los hilos lo que falta y suelta lo que ya no se usa.
    pub fn terminar_cuadro(&mut self) {
        let (cola, aviso) = &*self.cola;
        tomar(cola).pedidos = std::mem::take(&mut self.pedidos);
        aviso.notify_all();

        // Las enteras pesan mucho: solo se quedan las pedidas en este cuadro (la que se ve y sus vecinas).
        let cuadro = self.cuadro;
        self.enteras.retain(|_, g| g.uso == cuadro);
        if self.miniaturas.len() > MINIATURAS_GUARDADAS {
            let mut usos: Vec<u64> = self.miniaturas.values().map(|g| g.uso).collect();
            usos.sort_unstable_by(|a, b| b.cmp(a));
            let corte = usos[MINIATURAS_GUARDADAS];
            self.miniaturas.retain(|_, g| g.uso > corte || g.uso == cuadro);
        }
    }

    /// No queda nada por cargar de lo último que se pidió.
    pub fn al_dia(&self) -> bool {
        let cola = tomar(&self.cola.0);
        self.pedidos.is_empty() && cola.pedidos.is_empty() && cola.en_curso.is_empty()
    }
}

impl Drop for Imagenes {
    fn drop(&mut self) {
        tomar(&self.cola.0).cerrar = true;
        self.cola.1.notify_all();
    }
}

fn clave(captura: &Captura) -> Clave {
    (captura.ruta.clone(), captura.modificada)
}

fn buscar<T: Clone>(
    guardadas: &mut HashMap<Clave, Guardada<T>>,
    pedidos: &mut Vec<(Calidad, Clave)>,
    calidad: Calidad,
    captura: &Captura,
    cuadro: u64,
) -> Estado<T> {
    let clave = clave(captura);
    match guardadas.get_mut(&clave) {
        Some(g) => {
            g.uso = cuadro;
            g.imagen.clone().map_or(Estado::Rota, Estado::Lista)
        }
        None => {
            pedidos.push((calidad, clave));
            Estado::Cargando
        }
    }
}

// ───────────────────────── hilos ─────────────────────────

fn trabajar(cola: &(Mutex<Cola>, Condvar), tx: &Sender<Llegada>, ctx: &egui::Context) {
    let (candado, aviso) = cola;
    loop {
        let pedido = {
            let mut cola = tomar(candado);
            loop {
                if cola.cerrar {
                    return;
                }
                // Mientras una imagen llega a la ventana, esta la sigue pidiendo: que no se cargue dos veces.
                let libre = cola.pedidos.iter().position(|p| !cola.en_curso.contains(p));
                if let Some(i) = libre {
                    let pedido = cola.pedidos.remove(i);
                    cola.en_curso.insert(pedido.clone());
                    break pedido;
                }
                cola = aviso.wait(cola).unwrap_or_else(|e| e.into_inner());
            }
        };
        let (calidad, clave) = pedido.clone();
        let imagen = cargar(&clave.0, calidad);
        let enviada = tx.send(Llegada { calidad, clave, imagen }).is_ok();
        tomar(candado).en_curso.remove(&pedido);
        if !enviada {
            return;
        }
        ctx.request_repaint();
    }
}

fn cargar(ruta: &Path, calidad: Calidad) -> Option<Decodificada> {
    let imagen = ImageReader::open(ruta).ok()?.with_guessed_format().ok()?.decode().ok()?;
    let original = [imagen.width(), imagen.height()];
    let imagen = match calidad {
        Calidad::Miniatura => miniatura(&imagen),
        Calidad::Entera if original[0].max(original[1]) > LADO_MAXIMO => imagen.thumbnail(LADO_MAXIMO, LADO_MAXIMO),
        Calidad::Entera => imagen,
    };
    let rgba = imagen.into_rgba8();
    let medidas = [rgba.width() as usize, rgba.height() as usize];
    Some(Decodificada { pixeles: ColorImage::from_rgba_unmultiplied(medidas, rgba.as_raw()), original })
}

/// Recorta el centro en 16:9 y lo reduce al tamaño de la miniatura.
fn miniatura(imagen: &DynamicImage) -> DynamicImage {
    let (ancho, alto) = (imagen.width(), imagen.height());
    let recorte_ancho = ancho.min((alto as u64 * 16 / 9) as u32).max(1);
    let recorte_alto = alto.min((ancho as u64 * 9 / 16) as u32).max(1);
    let recorte =
        imagen.crop_imm((ancho - recorte_ancho) / 2, (alto - recorte_alto) / 2, recorte_ancho, recorte_alto);
    if recorte_ancho <= MINIATURA.0 { recorte } else { recorte.thumbnail_exact(MINIATURA.0, MINIATURA.1) }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn las_miniaturas_salen_en_16_9_sin_agrandar() {
        let medidas = |ancho, alto| {
            let m = miniatura(&DynamicImage::new_rgb8(ancho, alto));
            (m.width(), m.height())
        };
        assert_eq!(medidas(1920, 1080), MINIATURA);
        assert_eq!(medidas(2560, 1080), MINIATURA);
        assert_eq!(medidas(1000, 4000), MINIATURA);
        assert_eq!(medidas(320, 180), (320, 180));
        assert_eq!(medidas(1, 1), (1, 1));
    }

    #[test]
    fn un_archivo_roto_no_se_carga() {
        let tmp = tempfile::tempdir().unwrap();
        let ruta = tmp.path().join("a.png");
        std::fs::write(&ruta, b"esto no es un png").unwrap();
        assert!(cargar(&ruta, Calidad::Miniatura).is_none());
        assert!(cargar(&tmp.path().join("no existe.png"), Calidad::Entera).is_none());
    }
}
