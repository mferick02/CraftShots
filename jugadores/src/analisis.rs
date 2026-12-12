//! Mira las capturas y apunta quién sale. Se puede usar desde varios hilos.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use image::RgbaImage;

use crate::album::{CARPETA_SKINS, Encargo, MEJORA, Resultado, Sitio, Via, se_ve_la_cara};
use crate::cabeza::{Vista, mirar};
use crate::etiqueta::{Buscador, Hallazgo};
use crate::foto::Foto;
use crate::indice::{Coincidencia, Indice, abrir};
use crate::letra::Letra;
use crate::recursos::Recursos;
use crate::rostro::Aparicion;
use crate::skin::{Cara, es_skin};

/// Parecido mínimo con una skin que ya se sabe que es de esa persona.
const PARECIDO_CONOCIDA: f32 = 0.85;
/// Con este parecido ya no hace falta buscar otra skin que encaje mejor.
const PARECIDO_PLENO: f32 = 0.985;
/// Para proponer una skin desconocida: muy parecida, o bastante y muy por delante de las demás.
const PARECIDO_SEGURO: f32 = 0.93;
const PARECIDO_BUENO: f32 = 0.88;
const VENTAJA: f32 = 0.08;
/// A oscuras (con menos brillo que este, de 0 a 255) se parece cualquier skin negra.
const BRILLO_MINIMO: f32 = 33.0;
/// Si el juego vio esa skin por primera vez después de la captura, casi seguro que no es.
const PARECIDO_TARDIO: f32 = 0.97;
/// Para preguntar por una cara en una captura sin nombre.
const PARECIDO_SIN_NOMBRE: f32 = 0.78;
/// Si los colores cambian menos que esto, no es un jugador sino su icono en la lista o en el mapa.
const SIN_LUZ: f32 = 0.105;

const ARCHIVO_RESUMEN: &str = "skins-vistas.bin";

/// Todo lo que hace falta para reconocer jugadores.
pub struct Analista {
    letra: Option<Letra>,
    indice: Indice,
    skins: PathBuf,
}

impl Analista {
    /// Lee lo que Minecraft tiene guardado. La primera vez puede tardar unos minutos.
    pub fn preparar(recursos: &Recursos, dir_config: &Path) -> Analista {
        Analista {
            letra: Letra::del_juego(&recursos.jars),
            indice: Indice::cargar(&recursos.skins, &dir_config.join(ARCHIVO_RESUMEN)),
            skins: dir_config.join(CARPETA_SKINS),
        }
    }

    /// Sin la letra del juego no se pueden leer los nombres.
    pub fn sabe_leer(&self) -> bool {
        self.letra.is_some()
    }

    /// Cumple un encargo con la captura de ese archivo, sacada en ese momento.
    pub fn mirar(&self, ruta: &Path, momento: SystemTime, encargo: Encargo) -> Resultado {
        let sitios = Foto::abrir(ruta).map(|foto| self.sitios(&foto, momento, &encargo)).unwrap_or_default();
        Resultado { encargo, sitios }
    }

    fn sitios(&self, foto: &Foto, momento: SystemTime, encargo: &Encargo) -> Vec<Sitio> {
        let por_nombre = |persona: &String, donde: Hallazgo, proponer: bool| {
            let conocidas = encargo.skins.get(persona).map(Vec::as_slice).unwrap_or_default();
            let skin = se_ve_la_cara(&donde)
                .then(|| {
                    let conocida = self.skin_conocida(foto, &donde, conocidas);
                    let parecido = conocida.as_ref().map_or(0.0, |s| s.1);
                    // Mucha gente retoca su skin: otra muy parecida puede encajar aún mejor.
                    let nueva = (proponer && parecido < PARECIDO_PLENO)
                        .then(|| self.skin_nueva(foto, &donde, momento))
                        .flatten()
                        .filter(|s| s.1 > parecido + MEJORA);
                    nueva.or(conocida)
                })
                .flatten();
            Sitio {
                persona: persona.clone(),
                via: Via::Nombre,
                donde,
                parecido: skin.as_ref().map_or(0.0, |s| s.1),
                skin: skin.map(|s| s.0),
                comparadas: conocidas.len(),
                respuesta: None,
            }
        };
        let mut sitios: Vec<Sitio> = encargo.repasar.iter().map(|(p, donde)| por_nombre(p, *donde, false)).collect();
        if encargo.nombres.is_empty() && encargo.caras.is_empty() {
            return sitios;
        }
        let mut buscador = Buscador::nuevo(foto);
        if let Some(letra) = &self.letra {
            for persona in &encargo.nombres {
                let hallazgos = buscador.sobre_cabezas(letra, persona);
                sitios.extend(hallazgos.into_iter().map(|donde| por_nombre(persona, donde, true)));
            }
        }
        for (persona, id) in &encargo.caras {
            let Some(cara) = self.cara(id).filter(Cara::con_detalle) else { continue };
            let buena = |a: &Aparicion| a.parecido >= PARECIDO_SIN_NOMBRE && a.diferencia >= SIN_LUZ;
            let Some(a) = buscador.cara(foto, &cara).filter(buena) else { continue };
            sitios.push(Sitio {
                persona: persona.clone(),
                via: Via::Cara,
                donde: Hallazgo { parecido: a.parecido, ..a.donde },
                skin: Some(id.clone()),
                parecido: a.parecido,
                comparadas: 0,
                respuesta: None,
            });
        }
        sitios
    }

    /// Cuál de las skins que ya se le conocen lleva quien tiene ese nombre encima.
    fn skin_conocida(&self, foto: &Foto, donde: &Hallazgo, conocidas: &[String]) -> Option<(String, f32)> {
        let mut suyas = Indice::default();
        for id in conocidas {
            if let Some(cara) = self.cara(id) {
                suyas.anadir(id.into(), cara);
            }
        }
        let c = suyas.reconocer(foto, donde).filter(|c| c.parecido >= PARECIDO_CONOCIDA)?;
        Some((suyas.skins[c.skin].archivo.to_string_lossy().into_owned(), c.parecido))
    }

    /// La skin que lleva, entre todas las que ha visto el juego en este equipo.
    fn skin_nueva(&self, foto: &Foto, donde: &Hallazgo, momento: SystemTime) -> Option<(String, f32)> {
        let c = self.indice.reconocer(foto, donde)?;
        let archivo = &self.indice.skins[c.skin].archivo;
        let ya_vista = self.indice.vista_desde(archivo).is_none_or(|t| t <= momento + Duration::from_secs(3600));
        let a_oscuras = mirar(foto, donde, &c.postura, None).is_none_or(|v| brillo(&v) < BRILLO_MINIMO);
        if a_oscuras || !es_segura(&c, ya_vista) {
            return None;
        }
        let id = guardar_skin(archivo, &self.skins).ok()?;
        Some((id, c.parecido))
    }

    fn cara(&self, id: &str) -> Option<Cara> {
        abrir(&self.skins.join(format!("{id}.png")))
    }
}

/// El brillo de las partes claras de una cara, sin contar lo más claro: la
/// mira del centro de la pantalla es blanca aunque sea de noche.
fn brillo(cara: &Vista) -> f32 {
    let mut brillos = cara.map(|p| p.iter().sum::<f32>() / 3.0);
    brillos.sort_by(f32::total_cmp);
    brillos[brillos.len() * 4 / 5]
}

/// Si merece la pena proponer esa skin.
fn es_segura(c: &Coincidencia, ya_vista: bool) -> bool {
    let destaca = c.parecido >= PARECIDO_BUENO && c.parecido - c.siguiente >= VENTAJA;
    c.parecido >= PARECIDO_TARDIO || ya_vista && (c.parecido >= PARECIDO_SEGURO || destaca)
}

/// Copia una skin a la carpeta del álbum y devuelve su identificador.
///
/// El identificador sale de los píxeles: la misma skin, añadida desde otro
/// archivo o encontrada por el juego, tiene siempre el mismo.
pub fn guardar_skin(archivo: &Path, carpeta: &Path) -> Result<String, String> {
    let datos = std::fs::read(archivo).map_err(|e| e.to_string())?;
    let imagen = image::load_from_memory(&datos).map_err(|_| "no es una imagen PNG")?.into_rgba8();
    if !es_skin(&imagen) {
        let (w, h) = imagen.dimensions();
        return Err(if (w, h) == (64, 64) || (w, h) == (64, 32) {
            "mide lo que una skin, pero la cara o el cuerpo están vacíos".into()
        } else {
            format!("mide {w}×{h}, y una skin de Minecraft mide 64×64")
        });
    }
    let id = identificador(&imagen);
    let destino = carpeta.join(format!("{id}.png"));
    if !destino.exists() {
        let mut png = std::io::Cursor::new(Vec::new());
        imagen.write_to(&mut png, image::ImageFormat::Png).map_err(|e| e.to_string())?;
        craftshots_core::config::escribir_entero(&destino, png.get_ref()).map_err(|e| e.to_string())?;
    }
    Ok(id)
}

/// FNV-1a de 64 bits, dos veces con distinto comienzo.
fn identificador(imagen: &RgbaImage) -> String {
    let resumen = |inicio: u64| {
        // Lo transparente puede tener cualquier color debajo: no cuenta.
        let pixeles = imagen.pixels().flat_map(|p| if p[3] == 0 { [0; 4] } else { p.0 });
        pixeles.fold(inicio, |h, b| (h ^ b as u64).wrapping_mul(0x100_0000_01b3))
    };
    format!("{:016x}{:016x}", resumen(0xcbf2_9ce4_8422_2325), resumen(0x9e37_79b9_7f4a_7c15))
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use crate::skin::pruebas::inventada;

    #[test]
    fn la_misma_skin_desde_dos_archivos_es_una_sola() {
        let tmp = tempfile::tempdir().unwrap();
        let (a, b) = (tmp.path().join("a.png"), tmp.path().join("b.png"));
        inventada(3).save(&a).unwrap();
        let mut otra = inventada(3);
        otra.put_pixel(60, 60, image::Rgba([200, 0, 0, 0])); // transparente: se ve igual
        otra.save(&b).unwrap();
        let carpeta = tmp.path().join("skins");
        let id = guardar_skin(&a, &carpeta).unwrap();
        assert_eq!(guardar_skin(&b, &carpeta).unwrap(), id);
        assert_eq!(std::fs::read_dir(&carpeta).unwrap().count(), 1);
        assert_eq!(abrir(&carpeta.join(format!("{id}.png"))), Cara::de_skin(&inventada(3)));
    }

    #[test]
    fn solo_propone_skins_que_encajan_de_verdad() {
        let postura = crate::cabeza::posturas()[0];
        let segura = |parecido, siguiente, ya_vista| {
            es_segura(&Coincidencia { skin: 0, parecido, siguiente, postura }, ya_vista)
        };
        assert!(segura(0.95, 0.94, true), "muy parecida");
        assert!(segura(0.896, 0.70, true), "bastante, y muy por delante");
        assert!(!segura(0.90, 0.88, true), "hay otras casi iguales de parecidas");
        assert!(!segura(0.864, 0.60, true));
        assert!(!segura(0.95, 0.60, false), "el juego la vio por primera vez después");
        assert!(segura(0.99, 0.60, false));
    }

    #[test]
    fn la_mira_no_ilumina_una_cara_a_oscuras() {
        let mut cara = std::array::from_fn(|i| [if i % 2 == 0 { 25.0 } else { 5.0 }; 3]);
        cara[27..35].fill([255.0; 3]);
        assert!(brillo(&cara) < BRILLO_MINIMO);
        assert!(brillo(&cara.map(|p| p.map(|v| v * 2.0))) > BRILLO_MINIMO);
    }

    #[test]
    fn solo_acepta_archivos_de_skin() {
        let tmp = tempfile::tempdir().unwrap();
        let archivo = tmp.path().join("x.png");
        std::fs::write(&archivo, "hola").unwrap();
        assert!(guardar_skin(&archivo, tmp.path()).unwrap_err().contains("PNG"));
        RgbaImage::new(200, 100).save(&archivo).unwrap();
        assert!(guardar_skin(&archivo, tmp.path()).unwrap_err().contains("200×100"));
        RgbaImage::new(64, 64).save(&archivo).unwrap();
        assert!(guardar_skin(&archivo, tmp.path()).unwrap_err().contains("vacíos"));
    }
}
