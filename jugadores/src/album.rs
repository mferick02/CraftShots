//! El álbum de jugadores: las personas, sus skins y en qué capturas sale cada
//! una. Una persona puede tener todas las skins que haga falta.
//!
//! Aquí no se mira ninguna imagen: solo se guarda lo encontrado, se decide
//! qué queda por mirar y qué hay que preguntar.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::etiqueta::Hallazgo;

pub const ARCHIVO: &str = "jugadores.json";
/// Carpeta de las skins de cada persona, junto al álbum.
pub const CARPETA_SKINS: &str = "skins";
/// Cuánto más se tiene que parecer una skin para preferirla a otra que ya se
/// sabe que es de esa persona.
pub const MEJORA: f32 = 0.02;
/// Tamaño mínimo del nombre para que debajo se distinga una cara (unos 24 píxeles).
const ESCALA_CON_CARA: f32 = 1.3;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Album {
    pub personas: Vec<Persona>,
    /// Lo que se sabe de cada captura, por el nombre de su archivo.
    pub capturas: BTreeMap<String, Mirada>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Persona {
    /// Tal como se lee sobre su cabeza.
    pub nombre: String,
    /// Es quien saca las capturas: el juego nunca le dibuja el nombre.
    pub propia: bool,
    pub skins: Vec<Skin>,
    /// Skins que se preguntaron y no eran suyas.
    pub ajenas: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Skin {
    /// Nombre del archivo en la carpeta de skins, sin `.png`.
    pub id: String,
    /// Añadida desde su archivo, sin deducirla de ninguna captura.
    pub a_mano: bool,
}

/// Lo que se ha buscado y encontrado en una captura.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Mirada {
    /// Nombres que ya se buscaron.
    pub nombres: BTreeSet<String>,
    /// Skins cuya cara ya se buscó.
    pub caras: BTreeSet<String>,
    pub sitios: Vec<Sitio>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Via {
    /// Se lee su nombre sobre la cabeza.
    Nombre,
    /// Se parece a una de sus skins, pero no se lee el nombre.
    Cara,
}

/// Un sitio de una captura donde sale, o parece que sale, una persona.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Sitio {
    pub persona: String,
    pub via: Via,
    pub donde: Hallazgo,
    /// La skin que lleva, si se reconoció.
    pub skin: Option<String>,
    /// Cuánto se parece a esa skin, de 0 a 1.
    pub parecido: f32,
    /// Cuántas skins tenía la persona la última vez que se compararon.
    pub comparadas: usize,
    /// Lo que contestó el usuario: si es esa persona o no.
    pub respuesta: Option<bool>,
}

impl Sitio {
    /// Si la captura cuenta como suya. El nombre basta; el parecido hay que confirmarlo.
    pub fn cuenta(&self) -> bool {
        self.respuesta.unwrap_or(self.via == Via::Nombre)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Duda {
    /// Lleva su nombre, pero con una skin que no se conocía: ¿esta skin también es suya?
    SkinNueva,
    /// Lleva una de sus skins, pero no se lee el nombre: ¿es esa persona?
    SinNombre,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Pregunta {
    pub duda: Duda,
    pub persona: String,
    pub skin: String,
    /// Capturas donde pasa y en qué sitio, de la más clara a la menos.
    pub casos: Vec<(String, Hallazgo)>,
}

/// Lo que falta por mirar en una captura.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Encargo {
    pub captura: String,
    /// Nombres que buscar.
    pub nombres: Vec<String>,
    /// Sitios donde se lee el nombre y hay que comparar con las skins nuevas de esa persona.
    pub repasar: Vec<(String, Hallazgo)>,
    /// Personas y skins cuya cara hay que buscar.
    pub caras: Vec<(String, String)>,
    /// Las skins que se conocen de cada persona de `nombres` y `repasar`.
    pub skins: BTreeMap<String, Vec<String>>,
}

/// Lo que se encontró al cumplir un encargo.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Resultado {
    pub encargo: Encargo,
    pub sitios: Vec<Sitio>,
}

impl Album {
    /// Un archivo que no existe o está roto da un álbum vacío.
    pub fn cargar(archivo: &Path) -> Album {
        std::fs::read(archivo).ok().and_then(|d| serde_json::from_slice(&d).ok()).unwrap_or_default()
    }

    pub fn guardar(&self, archivo: &Path) -> std::io::Result<()> {
        craftshots_core::config::escribir_entero(archivo, &serde_json::to_vec(self)?)
    }

    pub fn persona(&self, nombre: &str) -> Option<&Persona> {
        self.personas.iter().find(|p| p.nombre == nombre)
    }

    fn persona_mut(&mut self, nombre: &str) -> Option<&mut Persona> {
        self.personas.iter_mut().find(|p| p.nombre == nombre)
    }

    /// Devuelve `false` si ya estaba. En Minecraft, dos nombres que solo
    /// cambian en las mayúsculas son el mismo jugador.
    pub fn anadir_persona(&mut self, nombre: &str, propia: bool) -> bool {
        if self.personas.iter().any(|p| p.nombre.eq_ignore_ascii_case(nombre)) {
            return false;
        }
        self.personas.push(Persona { nombre: nombre.into(), propia, ..Persona::default() });
        true
    }

    pub fn quitar_persona(&mut self, nombre: &str) {
        let Some(i) = self.personas.iter().position(|p| p.nombre == nombre) else { return };
        let skins: HashSet<String> = self.personas.remove(i).skins.into_iter().map(|s| s.id).collect();
        for mirada in self.capturas.values_mut() {
            mirada.nombres.remove(nombre);
            mirada.sitios.retain(|s| s.persona != nombre);
            mirada.caras.retain(|id| !skins.contains(id));
        }
    }

    /// Devuelve `false` si la persona ya tenía esa skin.
    pub fn anadir_skin(&mut self, persona: &str, id: &str, a_mano: bool) -> bool {
        let Some(p) = self.persona_mut(persona) else { return false };
        if p.skins.iter().any(|s| s.id == id) {
            return false;
        }
        p.ajenas.retain(|a| a != id);
        p.skins.push(Skin { id: id.into(), a_mano });
        true
    }

    /// La skin deja de ser de esa persona, y no se le vuelve a preguntar por ella.
    pub fn quitar_skin(&mut self, persona: &str, id: &str) {
        let Some(p) = self.persona_mut(persona) else { return };
        p.skins.retain(|s| s.id != id);
        if !p.ajenas.iter().any(|a| a == id) {
            p.ajenas.push(id.into());
        }
        for mirada in self.capturas.values_mut() {
            mirada.caras.remove(id);
            mirada.sitios.retain(|s| !(s.persona == persona && s.via == Via::Cara && s.skin.as_deref() == Some(id)));
            for sitio in mirada.sitios.iter_mut().filter(|s| s.persona == persona) {
                sitio.comparadas = 0;
                if sitio.skin.as_deref() == Some(id) {
                    sitio.skin = None;
                }
            }
        }
    }

    /// Nombres de las capturas en las que sale esa persona.
    pub fn capturas_de(&self, persona: &str) -> HashSet<&str> {
        let sale = |m: &Mirada| m.sitios.iter().any(|s| s.persona == persona && s.cuenta());
        self.capturas.iter().filter(|(_, m)| sale(m)).map(|(n, _)| n.as_str()).collect()
    }

    /// En cuántas capturas se reconoció esa skin en esa persona.
    pub fn capturas_con_skin(&self, persona: &str, skin: &str) -> usize {
        let con = |s: &Sitio| s.persona == persona && s.cuenta() && s.skin.as_deref() == Some(skin);
        self.capturas.values().filter(|m| m.sitios.iter().any(con)).count()
    }

    /// Lo que conviene preguntar, empezando por lo que afecta a más capturas.
    pub fn preguntas(&self) -> Vec<Pregunta> {
        let mut grupos: BTreeMap<(&str, &str, bool), Vec<(f32, &String, Hallazgo)>> = BTreeMap::new();
        for (captura, mirada) in &self.capturas {
            for sitio in mirada.sitios.iter().filter(|s| s.respuesta.is_none()) {
                let (Some(skin), Some(persona)) = (&sitio.skin, self.persona(&sitio.persona)) else { continue };
                let suya = persona.skins.iter().any(|s| s.id == *skin);
                let por_nombre = sitio.via == Via::Nombre;
                if suya == por_nombre || persona.ajenas.contains(skin) {
                    continue;
                }
                let grupo = grupos.entry((&persona.nombre, skin, por_nombre)).or_default();
                grupo.push((sitio.parecido, captura, sitio.donde));
            }
        }
        let mut preguntas: Vec<Pregunta> = grupos
            .into_iter()
            .map(|((persona, skin, por_nombre), mut casos)| {
                casos.sort_by(|a, b| b.0.total_cmp(&a.0));
                Pregunta {
                    duda: if por_nombre { Duda::SkinNueva } else { Duda::SinNombre },
                    persona: persona.into(),
                    skin: skin.into(),
                    casos: casos.into_iter().map(|(_, captura, donde)| (captura.clone(), donde)).collect(),
                }
            })
            .collect();
        preguntas.sort_by_key(|p| (p.duda == Duda::SinNombre, std::cmp::Reverse(p.casos.len())));
        preguntas
    }

    /// Respuesta a una pregunta. En `excepto` van las capturas que son lo contrario de la respuesta.
    pub fn responder(&mut self, pregunta: &Pregunta, si: bool, excepto: &HashSet<String>) {
        match pregunta.duda {
            Duda::SkinNueva if si => {
                self.anadir_skin(&pregunta.persona, &pregunta.skin, false);
            }
            Duda::SkinNueva => {
                // Como si se le quitara: donde parecía llevarla hay que volver a mirar.
                self.quitar_skin(&pregunta.persona, &pregunta.skin);
            }
            Duda::SinNombre => {
                for (captura, donde) in &pregunta.casos {
                    let sitios = self.capturas.get_mut(captura).map(|m| &mut m.sitios);
                    for sitio in sitios.into_iter().flatten() {
                        if sitio.persona == pregunta.persona && sitio.via == Via::Cara && sitio.donde == *donde {
                            sitio.respuesta = Some(si != excepto.contains(captura));
                        }
                    }
                }
            }
        }
    }

    /// El usuario dice que esa persona no sale en esa captura.
    pub fn quitar_captura(&mut self, persona: &str, captura: &str) {
        let sitios = self.capturas.get_mut(captura).map(|m| &mut m.sitios);
        for sitio in sitios.into_iter().flatten().filter(|s| s.persona == persona) {
            sitio.respuesta = Some(false);
        }
    }

    // ───────────────────────── lo que falta ─────────────────────────

    /// Lo que falta por mirar en esa captura, o `None` si está al día.
    pub fn pendiente(&self, captura: &str) -> Option<Encargo> {
        let vacia = Mirada::default();
        let mirada = self.capturas.get(captura).unwrap_or(&vacia);
        let mut e = Encargo { captura: captura.into(), ..Encargo::default() };
        for p in &self.personas {
            if !p.propia && !mirada.nombres.contains(&p.nombre) {
                e.nombres.push(p.nombre.clone());
            }
        }
        // Las caras se buscan después de los nombres: si se lee el nombre, ya no hacen falta.
        if e.nombres.is_empty() {
            for p in &self.personas {
                let suyos = || mirada.sitios.iter().filter(|s| s.persona == p.nombre && s.via == Via::Nombre);
                // También donde ya se reconoció una: la nueva puede encajar mejor.
                let repasar = suyos().filter(|s| se_ve_la_cara(&s.donde) && s.comparadas < p.skins.len());
                e.repasar.extend(repasar.map(|s| (p.nombre.clone(), s.donde)));
                if suyos().all(|s| s.respuesta == Some(false)) {
                    let faltan = p.skins.iter().filter(|s| !mirada.caras.contains(&s.id));
                    e.caras.extend(faltan.map(|s| (p.nombre.clone(), s.id.clone())));
                }
            }
        }
        let de = |nombre: &String| {
            let skins = self.persona(nombre).map(|p| p.skins.iter().map(|s| s.id.clone()).collect());
            (nombre.clone(), skins.unwrap_or_default())
        };
        e.skins = e.nombres.iter().chain(e.repasar.iter().map(|(n, _)| n)).map(de).collect();
        (!e.nombres.is_empty() || !e.repasar.is_empty() || !e.caras.is_empty()).then_some(e)
    }

    /// Guarda lo encontrado. Lo que el usuario haya cambiado entretanto manda.
    pub fn apuntar(&mut self, r: Resultado) {
        let personas: HashSet<String> = self.personas.iter().map(|p| p.nombre.clone()).collect();
        let skins: HashSet<String> = self.personas.iter().flat_map(|p| &p.skins).map(|s| s.id.clone()).collect();
        let mirada = self.capturas.entry(r.encargo.captura).or_default();
        mirada.nombres.extend(r.encargo.nombres.into_iter().filter(|n| personas.contains(n)));
        mirada.caras.extend(r.encargo.caras.into_iter().map(|(_, id)| id).filter(|id| skins.contains(id)));
        // Lo repasado queda repasado aunque la captura no se haya podido abrir:
        // si no, se intentaría una y otra vez.
        for (persona, donde) in &r.encargo.repasar {
            let comparadas = r.encargo.skins.get(persona).map_or(0, Vec::len);
            for sitio in mirada.sitios.iter_mut().filter(|s| s.persona == *persona && s.donde == *donde) {
                sitio.comparadas = comparadas;
            }
        }
        for nuevo in r.sitios.into_iter().filter(|s| personas.contains(&s.persona)) {
            let mismo = |s: &Sitio| s.persona == nuevo.persona && s.via == nuevo.via && s.donde == nuevo.donde;
            // Una persona solo puede estar en un sitio: si dos skins suyas
            // aparecen en la misma captura, se queda la que más se parece.
            let rival = |s: &Sitio| nuevo.via == Via::Cara && s.via == Via::Cara && s.persona == nuevo.persona;
            match mirada.sitios.iter_mut().find(|s| mismo(s) || rival(s)) {
                None => mirada.sitios.push(nuevo),
                // Si ninguna de las suyas encaja tan bien, sigue en pie la que se propuso.
                Some(viejo)
                    if mismo(viejo)
                        && viejo.skin.is_some()
                        && (nuevo.skin.is_none() || nuevo.parecido + MEJORA < viejo.parecido) => {}
                Some(viejo) if mismo(viejo) => *viejo = Sitio { respuesta: viejo.respuesta, ..nuevo },
                Some(viejo) if viejo.respuesta.is_none() && viejo.parecido < nuevo.parecido => *viejo = nuevo,
                Some(_) => {}
            }
        }
    }
}

/// Si debajo del nombre se distingue la cara.
pub fn se_ve_la_cara(donde: &Hallazgo) -> bool {
    donde.escala >= ESCALA_CON_CARA
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn donde(x: f32) -> Hallazgo {
        Hallazgo { parecido: 0.9, x, y: 50.0, escala: 3.0, ancho: 40.0 }
    }

    fn sitio(persona: &str, via: Via, x: f32, skin: Option<&str>) -> Sitio {
        let skin = skin.map(str::to_string);
        Sitio { persona: persona.into(), via, donde: donde(x), skin, parecido: 0.95, comparadas: 0, respuesta: None }
    }

    /// Un álbum con Ana, a la que se leyó el nombre en `una.png` con la skin `rosa`.
    fn con_ana() -> Album {
        let mut album = Album::default();
        assert!(album.anadir_persona("Ana", false));
        let encargo = album.pendiente("una.png").unwrap();
        assert_eq!(encargo.nombres, ["Ana"]);
        album.apuntar(Resultado { encargo, sitios: vec![sitio("Ana", Via::Nombre, 10.0, Some("rosa"))] });
        album
    }

    #[test]
    fn otra_skin_bajo_el_mismo_nombre_se_pregunta_y_se_junta() {
        let mut album = con_ana();
        assert!(album.capturas_de("Ana").contains("una.png"), "el nombre basta para agrupar la captura");
        let preguntas = album.preguntas();
        assert_eq!(preguntas.len(), 1);
        assert_eq!((preguntas[0].duda, preguntas[0].skin.as_str()), (Duda::SkinNueva, "rosa"));
        album.responder(&preguntas[0], true, &HashSet::new());

        // Una segunda skin: se pregunta también y quedan las dos en la misma persona.
        let encargo = album.pendiente("dos.png").unwrap();
        assert_eq!(encargo.skins["Ana"], ["rosa"]);
        album.apuntar(Resultado { encargo, sitios: vec![sitio("Ana", Via::Nombre, 10.0, Some("azul"))] });
        let preguntas = album.preguntas();
        assert_eq!(preguntas.len(), 1);
        album.responder(&preguntas[0], true, &HashSet::new());
        let skins: Vec<&str> = album.persona("Ana").unwrap().skins.iter().map(|s| s.id.as_str()).collect();
        assert_eq!(skins, ["rosa", "azul"]);
        assert!(album.preguntas().is_empty());
        assert_eq!(album.capturas_de("Ana").len(), 2);
    }

    #[test]
    fn lo_que_no_es_suyo_no_se_vuelve_a_preguntar() {
        let mut album = con_ana();
        let pregunta = album.preguntas().remove(0);
        album.responder(&pregunta, false, &HashSet::new());
        assert!(album.preguntas().is_empty());
        assert!(album.persona("Ana").unwrap().skins.is_empty());
        assert!(album.capturas_de("Ana").contains("una.png"), "el nombre sigue siendo suyo");
        // Si luego la añade a mano, manda lo último.
        assert!(album.anadir_skin("Ana", "rosa", true));
        assert!(album.persona("Ana").unwrap().ajenas.is_empty());
    }

    #[test]
    fn una_cara_sin_nombre_no_cuenta_hasta_confirmarla() {
        let mut album = con_ana();
        album.anadir_skin("Ana", "rosa", true);
        let caras = album.pendiente("una.png").unwrap().caras;
        assert!(caras.is_empty(), "ya se leyó su nombre ahí: no hace falta buscar su cara");
        for (captura, x) in [("dos.png", 1.0), ("tres.png", 2.0)] {
            let encargo = album.pendiente(captura).unwrap();
            album.apuntar(Resultado { encargo, sitios: vec![] });
            let encargo = album.pendiente(captura).unwrap();
            assert_eq!(encargo.caras, [("Ana".to_string(), "rosa".to_string())]);
            album.apuntar(Resultado { encargo, sitios: vec![sitio("Ana", Via::Cara, x, Some("rosa"))] });
            assert_eq!(album.pendiente(captura), None);
        }
        assert_eq!(album.capturas_de("Ana").len(), 1);
        let pregunta = album.preguntas().remove(0);
        assert_eq!((pregunta.duda, pregunta.casos.len()), (Duda::SinNombre, 2));
        album.responder(&pregunta, true, &HashSet::from(["tres.png".to_string()]));
        assert_eq!(album.capturas_de("Ana"), HashSet::from(["una.png", "dos.png"]));
        assert!(album.preguntas().is_empty());
        album.quitar_captura("Ana", "una.png");
        assert_eq!(album.capturas_de("Ana"), HashSet::from(["dos.png"]));
    }

    #[test]
    fn de_dos_skins_de_la_misma_persona_se_queda_la_mas_parecida() {
        let mut album = Album::default();
        album.anadir_persona("Yo", true);
        album.anadir_skin("Yo", "a", true);
        album.anadir_skin("Yo", "b", true);
        let encargo = album.pendiente("una.png").unwrap();
        let mejor = Sitio { parecido: 0.99, ..sitio("Yo", Via::Cara, 5.0, Some("b")) };
        album.apuntar(Resultado { encargo, sitios: vec![sitio("Yo", Via::Cara, 4.0, Some("a")), mejor] });
        let preguntas = album.preguntas();
        assert_eq!(preguntas.len(), 1);
        assert_eq!(preguntas[0].skin, "b");
    }

    #[test]
    fn una_skin_nueva_se_compara_con_lo_que_quedo_sin_reconocer() {
        let mut album = Album::default();
        album.anadir_persona("Ana", false);
        let encargo = album.pendiente("una.png").unwrap();
        album.apuntar(Resultado { encargo, sitios: vec![sitio("Ana", Via::Nombre, 10.0, None)] });
        assert_eq!(album.pendiente("una.png"), None);
        album.anadir_skin("Ana", "verde", true);
        let encargo = album.pendiente("una.png").unwrap();
        assert_eq!((encargo.nombres.len(), encargo.caras.len()), (0, 0));
        assert_eq!(encargo.repasar, [("Ana".to_string(), donde(10.0))]);
        let reconocida = Sitio { comparadas: 1, ..sitio("Ana", Via::Nombre, 10.0, Some("verde")) };
        album.apuntar(Resultado { encargo, sitios: vec![reconocida] });
        assert_eq!(album.capturas["una.png"].sitios.len(), 1);
        assert_eq!(album.capturas_con_skin("Ana", "verde"), 1);
        assert_eq!(album.pendiente("una.png"), None);

        album.quitar_skin("Ana", "verde");
        assert_eq!(album.capturas_con_skin("Ana", "verde"), 0);
        assert!(album.capturas_de("Ana").contains("una.png"));
    }

    #[test]
    fn tras_un_no_se_compara_con_la_que_se_anada_despues() {
        let mut album = con_ana();
        album.responder(&album.preguntas()[0].clone(), false, &HashSet::new());
        album.anadir_skin("Ana", "verde", true);
        let encargo = album.pendiente("una.png").unwrap();
        assert_eq!(encargo.repasar.len(), 1);
        // La captura no se pudo abrir: no se insiste.
        album.apuntar(Resultado { encargo, sitios: vec![] });
        assert_eq!(album.pendiente("una.png"), None);
    }

    #[test]
    fn una_propuesta_sigue_en_pie_aunque_se_anada_otra_skin() {
        let mut album = con_ana();
        album.anadir_skin("Ana", "verde", true);
        let encargo = album.pendiente("una.png").unwrap();
        let no_es_verde = Sitio { comparadas: 1, ..sitio("Ana", Via::Nombre, 10.0, None) };
        album.apuntar(Resultado { encargo, sitios: vec![no_es_verde] });
        assert_eq!(album.pendiente("una.png"), None);
        assert_eq!(album.preguntas()[0].skin, "rosa");
    }

    #[test]
    fn al_anadir_otra_skin_se_queda_la_que_mejor_encaja() {
        let mut album = con_ana();
        album.anadir_skin("Ana", "rosa", true);
        for (skin, parecido, queda) in [("retocada", 0.999, "retocada"), ("otra", 0.9, "retocada")] {
            album.anadir_skin("Ana", skin, true);
            let encargo = album.pendiente("una.png").unwrap();
            let comparadas = album.personas[0].skins.len();
            let visto = Sitio { parecido, comparadas, ..sitio("Ana", Via::Nombre, 10.0, Some(skin)) };
            album.apuntar(Resultado { encargo, sitios: vec![visto] });
            assert_eq!(album.capturas_con_skin("Ana", queda), 1);
            assert_eq!(album.pendiente("una.png"), None);
        }
    }

    #[test]
    fn a_quien_saca_las_capturas_solo_se_le_busca_por_la_cara() {
        let mut album = Album::default();
        album.anadir_persona("Yo", true);
        assert!(!album.anadir_persona("yo", false), "el mismo nombre con otras mayúsculas");
        assert_eq!(album.pendiente("una.png"), None);
        album.anadir_skin("Yo", "mia", true);
        assert_eq!(album.pendiente("una.png").unwrap().caras.len(), 1);
    }

    #[test]
    fn se_guarda_y_se_lee_igual() {
        let tmp = tempfile::tempdir().unwrap();
        let archivo = tmp.path().join(ARCHIVO);
        let mut album = con_ana();
        album.anadir_skin("Ana", "rosa", false);
        album.guardar(&archivo).unwrap();
        assert_eq!(Album::cargar(&archivo), album);
        album.quitar_persona("Ana");
        assert!(album.personas.is_empty() && album.capturas["una.png"].sitios.is_empty());
        std::fs::write(&archivo, "{roto").unwrap();
        assert_eq!(Album::cargar(&archivo), Album::default());
    }
}
