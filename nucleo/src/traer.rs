//! Traer de una vez las capturas que el usuario guardaba a mano en otra carpeta.
//!
//! Va en dos tiempos. Primero se revisa la carpeta sin copiar nada: cada
//! imagen se compara por contenido con lo que ya hay en la carpeta común,
//! así que da igual que tenga otro nombre. Cuando el usuario ve el resultado
//! y lo confirma, se copian solo las que faltan. La carpeta de origen no se
//! toca en ningún momento.

use std::collections::{HashMap, VecDeque};
use std::fs::Metadata;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::fuentes::{Fuente, Origen};
use crate::motor::{importar, listar_imagenes, mismo_contenido};
use crate::rutas;

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum FaseTraer {
    /// Comparando la carpeta con lo que ya hay; todavía no se copia nada.
    Revisando,
    /// Revisión terminada: espera a que el usuario la confirme.
    Lista,
    Copiando,
    Terminada,
}

/// Lo que la ventana muestra de una traída.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct TraerUi {
    pub carpeta: String,
    /// Nombre de la carpeta, sin la ruta.
    pub nombre: String,
    pub fase: FaseTraer,
    /// Imágenes que hay en la carpeta.
    pub total: usize,
    /// Avance de la fase en curso: revisadas de `total` o copiadas de `nuevas`.
    pub hechas: usize,
    /// Las que no están en la carpeta común.
    pub nuevas: usize,
    /// Las que ya estaban, o que están repetidas dentro de la propia carpeta.
    pub repetidas: usize,
    pub copiadas: usize,
    pub fallidas: usize,
}

pub struct Traida {
    /// La carpeta de origen; su nombre distingue los archivos si chocan dos nombres.
    fuente: Fuente,
    destino: PathBuf,
    fase: FaseTraer,
    por_revisar: VecDeque<(PathBuf, Metadata)>,
    por_copiar: VecDeque<(PathBuf, Metadata)>,
    /// Archivos ya vistos, por tamaño: los de la carpeta común y los nuevos
    /// de esta carpeta. Solo se compara el contenido si coincide el tamaño.
    conocidos: HashMap<u64, Vec<PathBuf>>,
    total: usize,
    nuevas: usize,
    repetidas: usize,
    copiadas: usize,
    fallidas: usize,
}

impl Traida {
    /// Prepara la revisión de `carpeta` (con sus subcarpetas) contra `destino`.
    pub fn nueva(carpeta: &Path, destino: &Path) -> Result<Traida, String> {
        if !carpeta.is_dir() {
            return Err("Esa carpeta no existe.".into());
        }
        let carpeta = rutas::normalizar(carpeta);
        let destino = rutas::normalizar(destino);
        if rutas::dentro_de(&carpeta, &destino) {
            return Err("Esa ya es la carpeta donde se juntan las capturas.".into());
        }
        // Si la carpeta elegida contiene a la común, lo de la común no cuenta.
        let por_revisar: VecDeque<(PathBuf, Metadata)> = listar_imagenes(&carpeta, true)
            .into_iter()
            .filter(|(ruta, _)| !rutas::dentro_de(ruta, &destino))
            .collect();
        if por_revisar.is_empty() {
            return Err("No encontré capturas en esa carpeta.".into());
        }
        let mut conocidos: HashMap<u64, Vec<PathBuf>> = HashMap::new();
        for (ruta, meta) in listar_imagenes(&destino, true) {
            conocidos.entry(meta.len()).or_default().push(ruta);
        }
        let nombre = carpeta
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| carpeta.display().to_string());
        Ok(Traida {
            fuente: Fuente::nueva(&nombre, "Traídas a mano", &carpeta, Origen::Manual, true),
            destino,
            fase: FaseTraer::Revisando,
            total: por_revisar.len(),
            por_revisar,
            por_copiar: VecDeque::new(),
            conocidos,
            nuevas: 0,
            repetidas: 0,
            copiadas: 0,
            fallidas: 0,
        })
    }

    pub fn fase(&self) -> FaseTraer {
        self.fase
    }

    pub fn carpeta(&self) -> &Path {
        &self.fuente.carpeta
    }

    /// Hay trabajo pendiente que no depende del usuario.
    pub fn trabajando(&self) -> bool {
        matches!(self.fase, FaseTraer::Revisando | FaseTraer::Copiando)
    }

    /// El usuario acepta: se copian las capturas nuevas. Solo vale con la revisión terminada.
    pub fn confirmar(&mut self) -> bool {
        if self.fase != FaseTraer::Lista {
            return false;
        }
        self.fase = FaseTraer::Copiando;
        true
    }

    /// Trabaja como mucho durante `tramo`. Devuelve `false` si no había nada que hacer.
    pub fn avanzar(&mut self, tramo: Duration) -> bool {
        if !self.trabajando() {
            return false;
        }
        let limite = Instant::now() + tramo;
        loop {
            match self.fase {
                FaseTraer::Revisando => match self.por_revisar.pop_front() {
                    Some((ruta, meta)) => self.revisar(ruta, meta),
                    None => {
                        self.fase = if self.nuevas == 0 { FaseTraer::Terminada } else { FaseTraer::Lista };
                    }
                },
                FaseTraer::Copiando => match self.por_copiar.pop_front() {
                    Some((ruta, meta)) => self.copiar(&ruta, &meta),
                    None => self.fase = FaseTraer::Terminada,
                },
                FaseTraer::Lista | FaseTraer::Terminada => break,
            }
            if Instant::now() >= limite {
                break;
            }
        }
        true
    }

    fn revisar(&mut self, ruta: PathBuf, meta: Metadata) {
        let repetida = self
            .conocidos
            .get(&meta.len())
            .is_some_and(|iguales| iguales.iter().any(|otra| mismo_contenido(&ruta, otra).unwrap_or(false)));
        if repetida {
            self.repetidas += 1;
        } else {
            // Se apunta para que otra copia idéntica en la misma carpeta no cuente dos veces.
            self.conocidos.entry(meta.len()).or_default().push(ruta.clone());
            self.nuevas += 1;
            self.por_copiar.push_back((ruta, meta));
        }
    }

    fn copiar(&mut self, ruta: &Path, meta: &Metadata) {
        match importar(ruta, meta, &self.fuente, &self.destino, false, false) {
            Ok(importada) if importada.nueva => self.copiadas += 1,
            Ok(_) => {
                // Llegó a la carpeta común por otro lado mientras se esperaba la confirmación.
                self.nuevas -= 1;
                self.repetidas += 1;
            }
            Err(_) => self.fallidas += 1,
        }
    }

    pub fn estado(&self) -> TraerUi {
        let hechas = match self.fase {
            FaseTraer::Revisando => self.total - self.por_revisar.len(),
            FaseTraer::Lista => self.total,
            FaseTraer::Copiando | FaseTraer::Terminada => self.copiadas + self.fallidas,
        };
        TraerUi {
            carpeta: self.fuente.carpeta.display().to_string(),
            nombre: self.fuente.nombre.clone(),
            fase: self.fase,
            total: self.total,
            hechas,
            nuevas: self.nuevas,
            repetidas: self.repetidas,
            copiadas: self.copiadas,
            fallidas: self.fallidas,
        }
    }
}

#[cfg(test)]
mod pruebas {
    use std::fs;

    use super::*;

    fn escribir(ruta: &Path, contenido: &[u8]) {
        fs::create_dir_all(ruta.parent().unwrap()).unwrap();
        fs::write(ruta, contenido).unwrap();
    }

    fn nombres(carpeta: &Path) -> Vec<String> {
        let mut v: Vec<String> =
            fs::read_dir(carpeta).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        v.sort();
        v
    }

    /// Avanza hasta que la traída deje de tener trabajo propio.
    fn completar(t: &mut Traida) {
        while t.avanzar(Duration::from_millis(50)) {}
    }

    #[test]
    fn revisa_sin_copiar_y_copia_solo_lo_que_falta() {
        let tmp = tempfile::tempdir().unwrap();
        let destino = tmp.path().join("fotos");
        let mano = tmp.path().join("copias a mano");
        escribir(&destino.join("2026-01-01_10.00.00.png"), b"uno");
        escribir(&destino.join("2026-01-02_10.00.00.png"), b"dos");
        escribir(&mano.join("2026-01-01_10.00.00.png"), b"uno"); // misma captura, mismo nombre
        escribir(&mano.join("la del castillo.png"), b"dos"); // misma captura con otro nombre
        escribir(&mano.join("2026-01-03_10.00.00.png"), b"tres"); // nueva
        escribir(&mano.join("2026-01-02_10.00.00.png"), b"otra"); // mismo nombre, otra imagen

        let mut t = Traida::nueva(&mano, &destino).unwrap();
        assert_eq!(t.fase(), FaseTraer::Revisando);
        completar(&mut t);
        let e = t.estado();
        assert_eq!((e.fase, e.total, e.nuevas, e.repetidas), (FaseTraer::Lista, 4, 2, 2));
        assert_eq!(nombres(&destino).len(), 2, "revisar no copia nada");

        assert!(t.confirmar());
        completar(&mut t);
        let e = t.estado();
        assert_eq!((e.fase, e.copiadas, e.fallidas), (FaseTraer::Terminada, 2, 0));
        assert_eq!(
            nombres(&destino),
            vec![
                "2026-01-01_10.00.00.png",
                "2026-01-02_10.00.00 (copias a mano).png",
                "2026-01-02_10.00.00.png",
                "2026-01-03_10.00.00.png",
            ]
        );
        assert_eq!(fs::read(destino.join("2026-01-02_10.00.00.png")).unwrap(), b"dos", "no pisa lo que ya había");
        assert_eq!(fs::read(destino.join("2026-01-02_10.00.00 (copias a mano).png")).unwrap(), b"otra");
        assert_eq!(nombres(&mano).len(), 4, "la carpeta de origen queda como estaba");
    }

    #[test]
    fn si_no_hay_nada_nuevo_termina_sin_pedir_confirmacion() {
        let tmp = tempfile::tempdir().unwrap();
        let destino = tmp.path().join("fotos");
        let mano = tmp.path().join("mano");
        escribir(&destino.join("a.png"), b"uno");
        escribir(&mano.join("copia de a.png"), b"uno");
        let mut t = Traida::nueva(&mano, &destino).unwrap();
        completar(&mut t);
        let e = t.estado();
        assert_eq!((e.fase, e.nuevas, e.repetidas, e.copiadas), (FaseTraer::Terminada, 0, 1, 0));
        assert!(!t.confirmar());
        assert_eq!(nombres(&destino), vec!["a.png"]);
    }

    #[test]
    fn incluye_subcarpetas_y_no_repite_copias_identicas() {
        let tmp = tempfile::tempdir().unwrap();
        let destino = tmp.path().join("fotos");
        let mano = tmp.path().join("mano");
        fs::create_dir_all(&destino).unwrap();
        escribir(&mano.join("a.png"), b"uno");
        escribir(&mano.join("mundo viejo/a (2).png"), b"uno"); // la misma, guardada dos veces
        escribir(&mano.join("mundo viejo/b.jpg"), b"dos");
        escribir(&mano.join("notas.txt"), b"no es una imagen");
        let mut t = Traida::nueva(&mano, &destino).unwrap();
        completar(&mut t);
        assert_eq!((t.estado().total, t.estado().nuevas, t.estado().repetidas), (3, 2, 1));
        t.confirmar();
        completar(&mut t);
        assert_eq!(nombres(&destino), vec!["a.png", "b.jpg"]);
    }

    #[test]
    fn mismo_tamano_y_distinto_contenido_no_es_repetida() {
        let tmp = tempfile::tempdir().unwrap();
        let destino = tmp.path().join("fotos");
        let mano = tmp.path().join("mano");
        escribir(&destino.join("a.png"), b"AAAA");
        escribir(&mano.join("b.png"), b"BBBB");
        let mut t = Traida::nueva(&mano, &destino).unwrap();
        completar(&mut t);
        assert_eq!((t.estado().nuevas, t.estado().repetidas), (1, 0));
    }

    #[test]
    fn rechaza_carpetas_que_no_sirven() {
        let tmp = tempfile::tempdir().unwrap();
        let destino = tmp.path().join("fotos");
        escribir(&destino.join("a.png"), b"uno");
        escribir(&destino.join("album/b.png"), b"dos");
        fs::create_dir_all(tmp.path().join("vacia")).unwrap();
        assert!(Traida::nueva(&tmp.path().join("no existe"), &destino).is_err());
        assert!(Traida::nueva(&tmp.path().join("vacia"), &destino).is_err());
        assert!(Traida::nueva(&destino, &destino).is_err());
        assert!(Traida::nueva(&destino.join("album"), &destino).is_err());
    }

    #[test]
    fn una_carpeta_que_contiene_a_la_comun_no_se_trae_a_si_misma() {
        let tmp = tempfile::tempdir().unwrap();
        let imagenes = tmp.path().join("Imagenes");
        let destino = imagenes.join("Minecraft");
        escribir(&destino.join("a.png"), b"uno");
        escribir(&imagenes.join("suelta.png"), b"dos");
        let mut t = Traida::nueva(&imagenes, &destino).unwrap();
        completar(&mut t);
        assert_eq!((t.estado().total, t.estado().nuevas), (1, 1));
        t.confirmar();
        completar(&mut t);
        assert_eq!(nombres(&destino), vec!["a.png", "suelta.png"]);
    }
}
