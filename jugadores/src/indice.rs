//! Todas las skins que Minecraft ha visto en este equipo, listas para comparar.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use crate::cabeza::{Postura, Vista, afinar, mirar, posturas};
use crate::etiqueta::Hallazgo;
use crate::foto::Foto;
use crate::recursos::{archivos_en, carpetas_en};
use crate::skin::{Cara, LADO, PUNTOS};

/// Puntos por lado en la primera comparación, más gruesa.
const GRUESO: usize = 4;
const DATOS: usize = 2 * GRUESO * GRUESO * 3;
/// Skins que pasan a la comparación fina.
const FINALISTAS: usize = 200;
/// Y las que se afinan dos veces.
const REPASO: usize = 20;
/// Dos caras con menos diferencia media de color que esta se ven prácticamente iguales.
pub const CASI_IGUALES: f32 = 12.0;

/// Una cara y el archivo del que salió.
pub struct Conocida {
    pub archivo: PathBuf,
    pub cara: Cara,
}

#[derive(Default)]
pub struct Indice {
    /// Carpetas de donde salieron.
    carpetas: Vec<PathBuf>,
    pub skins: Vec<Conocida>,
    /// La cara de cada skin, reducida y lista para comparar.
    gruesas: Vec<[f32; DATOS]>,
}

/// La skin que mejor encaja con una cabeza.
#[derive(Clone, Copy, Debug)]
pub struct Coincidencia {
    pub skin: usize,
    pub parecido: f32,
    /// Parecido de la mejor skin que se vea distinta: si es casi igual, la respuesta no es segura.
    pub siguiente: f32,
    pub postura: Postura,
}

impl Indice {
    /// Lee las skins que guarda el juego. Apunta en `resumen` las caras ya leídas, para no repetirlo.
    pub fn cargar(carpetas: &[PathBuf], resumen: &Path) -> Indice {
        let mut leidas = leer_resumen(resumen);
        let mut vistas = HashSet::new();
        let archivos: Vec<PathBuf> = carpetas
            .iter()
            .flat_map(|c| carpetas_en(c))
            .flat_map(|d| archivos_en(&d).collect::<Vec<_>>())
            .filter(|a| vistas.insert(nombre(a)))
            .collect();

        let nuevas: Vec<&PathBuf> = archivos.iter().filter(|a| !leidas.contains_key(&nombre(a))).collect();
        if !nuevas.is_empty() {
            let por_hilo = nuevas.len().div_ceil(4);
            let partes: Vec<Vec<(String, Option<Cara>)>> = std::thread::scope(|s| {
                let trabajos: Vec<_> = nuevas
                    .chunks(por_hilo)
                    .map(|parte| s.spawn(move || parte.iter().map(|a| (nombre(a), abrir(a))).collect()))
                    .collect();
                trabajos.into_iter().filter_map(|t| t.join().ok()).collect()
            });
            leidas.extend(partes.into_iter().flatten());
            // Si no se puede guardar, la próxima vez se leen de nuevo.
            let _ = escribir_resumen(resumen, &leidas);
        }

        let mut indice = Indice { carpetas: carpetas.to_vec(), ..Indice::default() };
        for archivo in archivos {
            let cara = leidas.remove(&nombre(&archivo)).flatten();
            if let Some(cara) = cara.filter(Cara::con_detalle) {
                indice.anadir(archivo, cara);
            }
        }
        indice
    }

    pub fn anadir(&mut self, archivo: PathBuf, cara: Cara) {
        self.gruesas.push(reducir(&cara.vista()));
        self.skins.push(Conocida { archivo, cara });
    }

    /// Cuándo vio el juego esa skin por primera vez, en cualquiera de sus carpetas.
    pub fn vista_desde(&self, archivo: &Path) -> Option<SystemTime> {
        let nombre = archivo.file_name()?;
        let grupo = archivo.parent()?.file_name()?;
        let copias = self.carpetas.iter().map(|c| c.join(grupo).join(nombre));
        copias.filter_map(|c| c.metadata().ok()?.modified().ok()).min()
    }

    /// La skin que lleva la cabeza que está debajo de ese nombre.
    pub fn reconocer(&self, foto: &Foto, donde: &Hallazgo) -> Option<Coincidencia> {
        let posturas = posturas();
        let mut mejores = vec![(0.0f32, 0usize); self.skins.len()];
        for (n, postura) in posturas.iter().enumerate() {
            let Some(vista) = mirar(foto, donde, postura, None) else { continue };
            let vista = reducir(&vista);
            for (mejor, skin) in mejores.iter_mut().zip(&self.gruesas) {
                let v = producto(&vista, skin);
                if v > mejor.0 {
                    *mejor = (v, n);
                }
            }
        }
        let mut orden: Vec<usize> = (0..mejores.len()).filter(|i| mejores[*i].0 > 0.0).collect();
        orden.sort_unstable_by(|a, b| mejores[*b].0.total_cmp(&mejores[*a].0));
        let mut finales: Vec<(usize, f32, Postura)> = orden
            .into_iter()
            .take(FINALISTAS)
            .map(|i| {
                let (v, p) = afinar(foto, donde, &self.skins[i].cara, posturas[mejores[i].1]);
                (i, v, p)
            })
            .collect();
        // Las mejores se afinan otra vez: la primera puede haberse quedado en una postura casi buena.
        for _ in 0..2 {
            finales.sort_by(|a, b| b.1.total_cmp(&a.1));
            for (i, v, p) in finales.iter_mut().take(REPASO) {
                (*v, *p) = afinar(foto, donde, &self.skins[*i].cara, *p);
            }
        }
        finales.sort_by(|a, b| b.1.total_cmp(&a.1));
        let &(skin, parecido, postura) = finales.first()?;
        let elegida = self.skins[skin].cara.vista();
        let otra = |i: usize| self.skins[i].cara.diferencia(&elegida) > CASI_IGUALES;
        let siguiente = finales.iter().find(|(i, ..)| otra(*i)).map_or(0.0, |f| f.1);
        Some(Coincidencia { skin, parecido, siguiente, postura })
    }
}

fn producto(a: &[f32; DATOS], b: &[f32; DATOS]) -> f32 {
    // En bloques de ocho para que el compilador use instrucciones vectoriales.
    let mut sumas = [0.0f32; 8];
    for (x, y) in a.chunks_exact(8).zip(b.chunks_exact(8)) {
        for i in 0..8 {
            sumas[i] += x[i] * y[i];
        }
    }
    sumas.iter().sum()
}

/// Reduce la cara y la deja lista para comparar con un simple producto: la
/// primera mitad sin el brillo medio y la segunda sin la media de cada canal
/// (lo mismo que hace `cabeza::parecido`).
fn reducir(cara: &Vista) -> [f32; DATOS] {
    let mut colores = [[0.0f32; 3]; GRUESO * GRUESO];
    let mut medias = [0.0f32; 3];
    for (i, color) in cara.iter().enumerate() {
        let j = (i / LADO / 2) * GRUESO + (i % LADO) / 2;
        for c in 0..3 {
            colores[j][c] += color[c] / 4.0;
            medias[c] += color[c] / PUNTOS as f32;
        }
    }
    let media = medias.iter().sum::<f32>() / 3.0;
    let mut v = [0.0; DATOS];
    for (i, color) in colores.iter().enumerate() {
        for c in 0..3 {
            v[i * 3 + c] = color[c] - media;
            v[DATOS / 2 + i * 3 + c] = color[c] - medias[c];
        }
    }
    for parte in v.chunks_exact_mut(DATOS / 2) {
        let norma = parte.iter().map(|x| x * x).sum::<f32>().sqrt();
        // Casi lisa: no hay nada que comparar.
        let k = if norma > 1.0 { std::f32::consts::FRAC_1_SQRT_2 / norma } else { 0.0 };
        parte.iter_mut().for_each(|x| *x *= k);
    }
    v
}

fn nombre(archivo: &Path) -> String {
    archivo.file_name().unwrap_or_default().to_string_lossy().into_owned()
}

/// Lee la cara de un archivo de skin. `None` si no lo es.
pub fn abrir(archivo: &Path) -> Option<Cara> {
    let datos = std::fs::read(archivo).ok()?;
    Cara::de_skin(&image::load_from_memory(&datos).ok()?.into_rgba8())
}

// ───────────────────────── resumen en disco ─────────────────────────

const MARCA: &[u8; 8] = b"CSkins02";
const MEDIDA: usize = PUNTOS * 3 + 8;

/// Por cada archivo: largo del nombre, si es una skin, el nombre y, si lo es, los colores y la capa.
fn leer_resumen(archivo: &Path) -> HashMap<String, Option<Cara>> {
    let mut leidas = HashMap::new();
    let datos = std::fs::read(archivo).unwrap_or_default();
    let mut resto = datos.strip_prefix(MARCA).unwrap_or_default();
    while let [largo, es_skin, r @ ..] = resto {
        let largo = *largo as usize;
        let medida = if *es_skin == 1 { MEDIDA } else { 0 };
        let Some((este, despues)) = r.split_at_checked(largo + medida) else { break };
        let (nombre, datos) = este.split_at(largo);
        let cara = datos.split_at_checked(PUNTOS * 3).map(|(colores, capa)| Cara {
            colores: std::array::from_fn(|i| std::array::from_fn(|c| colores[i * 3 + c])),
            sobresale: u64::from_le_bytes(std::array::from_fn(|i| capa[i])),
        });
        leidas.insert(String::from_utf8_lossy(nombre).into_owned(), cara);
        resto = despues;
    }
    leidas
}

fn escribir_resumen(archivo: &Path, leidas: &HashMap<String, Option<Cara>>) -> std::io::Result<()> {
    let mut datos = MARCA.to_vec();
    for (nombre, cara) in leidas.iter().filter(|(n, _)| n.len() < 256) {
        datos.extend([nombre.len() as u8, cara.is_some() as u8]);
        datos.extend(nombre.as_bytes());
        if let Some(c) = cara {
            datos.extend(c.colores.as_flattened());
            datos.extend(c.sobresale.to_le_bytes());
        }
    }
    craftshots_core::config::escribir_entero(archivo, &datos)
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use crate::cabeza::pruebas::pintar;
    use crate::skin::pruebas::inventada;

    #[test]
    fn elige_la_skin_correcta_entre_muchas() {
        let mut indice = Indice::default();
        for n in 1..60 {
            indice.anadir(PathBuf::from(format!("{n}")), Cara::de_skin(&inventada(n)).unwrap());
        }
        let mut foto = Foto::nueva(image::RgbImage::from_pixel(1280, 720, image::Rgb([90; 3])));
        let nombre = Hallazgo { parecido: 1.0, x: 560.0, y: 200.0, escala: 5.0, ancho: 36.0 };
        let postura = Postura { camara: 5.0, giro: -33.0, inclinacion: 8.0, cuello: 1.03, lado: 0.0, tamano: 1.0, campo: 78.0 };
        pintar(&mut foto, &nombre, &indice.skins[40].cara, &postura);
        let r = indice.reconocer(&foto, &nombre).unwrap();
        assert_eq!(r.skin, 40);
        assert!(r.parecido > 0.9 && r.siguiente < 0.6, "{r:?}");
    }

    #[test]
    fn el_resumen_se_lee_como_se_escribio() {
        let carpeta = tempfile::tempdir().unwrap();
        let skins = carpeta.path().join("skins/ab");
        std::fs::create_dir_all(&skins).unwrap();
        inventada(5).save_with_format(skins.join("una"), image::ImageFormat::Png).unwrap();
        std::fs::write(skins.join("rota"), b"nada").unwrap();
        let (raiz, resumen) = ([carpeta.path().join("skins")], carpeta.path().join("resumen.bin"));
        let primera = Indice::cargar(&raiz, &resumen);
        assert_eq!(leer_resumen(&resumen).len(), 2);
        let segunda = Indice::cargar(&raiz, &resumen);
        assert_eq!((primera.skins.len(), segunda.skins.len()), (1, 1));
        assert_eq!(primera.skins[0].cara, segunda.skins[0].cara);
    }
}
