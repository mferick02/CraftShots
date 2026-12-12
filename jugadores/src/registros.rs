//! Lo que cuentan los registros de partida: con quién has jugado y con qué cuenta.

use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};

use flate2::read::MultiGzDecoder;

use crate::recursos::archivos_en;

const HILOS: usize = 4;
/// Partidas en las que tiene que salir alguien para no ser un desconocido de un servidor.
const PARTIDAS_MINIMAS: usize = 2;

#[derive(Debug, Default, PartialEq)]
pub struct Conocidos {
    /// La cuenta con la que más se juega en este equipo. Las demás (la de un
    /// amigo que entró una vez) cuentan como cualquier otro jugador.
    pub cuenta: Option<String>,
    /// Los demás jugadores, empezando por la compañía más habitual. Coincidir
    /// en una partida de tres dice más que en un servidor con cien.
    pub jugadores: Vec<String>,
}

impl Conocidos {
    pub fn leer(carpetas: &[PathBuf]) -> Conocidos {
        let archivos: Vec<PathBuf> = carpetas.iter().flat_map(|d| archivos_en(d)).collect();
        let mut cuentas: HashMap<String, f32> = HashMap::new();
        let mut companeros: HashMap<String, f32> = HashMap::new();
        let mut partidas: HashMap<String, usize> = HashMap::new();
        // Suelen ser cientos de archivos pequeños: se tarda más en abrirlos que en leerlos.
        let leidos: Vec<_> = std::thread::scope(|s| {
            let trabajos: Vec<_> = archivos
                .chunks(archivos.len().div_ceil(HILOS).max(1))
                .map(|parte| s.spawn(|| parte.iter().map(|a| leer_registro(a)).collect::<Vec<_>>()))
                .collect();
            trabajos.into_iter().filter_map(|t| t.join().ok()).flatten().collect()
        });
        for (propias, otros) in leidos {
            propias.into_iter().for_each(|n| *cuentas.entry(n).or_default() += 1.0);
            let peso = 1.0 / otros.len().max(1) as f32;
            for n in otros {
                *partidas.entry(n.clone()).or_default() += 1;
                *companeros.entry(n).or_default() += peso;
            }
        }
        let cuenta = de_mas_a_menos(cuentas).into_iter().next();
        companeros.retain(|n, _| Some(n) != cuenta.as_ref() && partidas[n] >= PARTIDAS_MINIMAS);
        Conocidos { cuenta, jugadores: de_mas_a_menos(companeros) }
    }

    /// El nombre con sus mayúsculas de verdad, que son las que se leen en el juego.
    pub fn como_se_escribe(&self, nombre: &str) -> Option<&str> {
        self.cuenta.iter().chain(&self.jugadores).find(|n| n.eq_ignore_ascii_case(nombre)).map(String::as_str)
    }
}

fn de_mas_a_menos(cuentas: HashMap<String, f32>) -> Vec<String> {
    let mut lista: Vec<(String, f32)> = cuentas.into_iter().collect();
    lista.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    lista.into_iter().map(|(nombre, _)| nombre).collect()
}

/// Cuentas propias y otros jugadores que salen en un registro.
fn leer_registro(archivo: &Path) -> (HashSet<String>, HashSet<String>) {
    let (mut cuentas, mut otros) = (HashSet::new(), HashSet::new());
    let Ok(abierto) = File::open(archivo) else { return (cuentas, otros) };
    let contenido: Box<dyn Read> = match archivo.extension().and_then(|e| e.to_str()) {
        Some("gz") => Box::new(MultiGzDecoder::new(BufReader::new(abierto))),
        Some("log") => Box::new(abierto),
        _ => return (cuentas, otros),
    };
    let mut lector = BufReader::new(contenido);
    let mut linea = Vec::new();
    loop {
        linea.clear();
        match lector.read_until(b'\n', &mut linea) {
            Ok(n) if n > 0 => {}
            _ => return (cuentas, otros),
        }
        // La mayoría de las líneas son mensajes de los mods: fuera cuanto antes.
        if !contiene(&linea, b"[CHAT] ") && !contiene(&linea, b"Setting user: ") {
            continue;
        }
        let texto = String::from_utf8_lossy(&linea);
        if let Some((_, nombre)) = texto.split_once("Setting user: ") {
            cuentas.extend(es_nombre(nombre.trim()));
        } else if let Some((_, chat)) = texto.split_once("[CHAT] ") {
            otros.extend(quien_habla(chat.trim()));
        }
    }
}

/// El jugador del que trata una línea del chat, si es de un tipo inequívoco:
/// lo que dice, cuándo entra o sale y los logros que consigue.
fn quien_habla(chat: &str) -> Option<String> {
    const HECHOS: [&str; 8] = [
        "joined the game",
        "left the game",
        "has made the",
        "has completed the",
        "has reached the goal",
        "se ha unido",
        "ha completado",
        "ha conseguido",
    ];
    let dice = || chat.strip_prefix('<')?.split_once("> ").map(|(n, _)| n);
    let entra_o_sale = || chat.strip_prefix("[+] ").or_else(|| chat.strip_prefix("[-] "));
    let hace = || chat.split_once(' ').filter(|(_, resto)| HECHOS.iter().any(|h| resto.starts_with(h))).map(|(n, _)| n);
    es_nombre(dice().or_else(entra_o_sale).or_else(hace)?)
}

fn contiene(linea: &[u8], parte: &[u8]) -> bool {
    linea.windows(parte.len()).any(|v| v == parte)
}

/// Los nombres de Minecraft tienen de 3 a 16 letras, cifras o guiones bajos.
pub fn es_nombre(texto: &str) -> Option<String> {
    let valido = (3..=16).contains(&texto.len()) && texto.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_');
    valido.then(|| texto.to_string())
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use std::io::Write;

    #[test]
    fn ordena_los_jugadores_por_partidas() {
        let tmp = tempfile::tempdir().unwrap();
        let una = "[10:00:00] [Render thread/INFO]: Setting user: Yo_Mismo\n\
                   [10:00:30] [Render thread/INFO]: [System] [CHAT] <Nadie_1> solo una vez\n\
                   [10:01:00] [Render thread/INFO]: [System] [CHAT] <Ana> hola\n\
                   [10:01:05] [Render thread/INFO]: [System] [CHAT] <Yo_Mismo> hola\n\
                   [10:02:00] [Render thread/INFO]: [System] [CHAT] Ana joined the game\n\
                   [10:02:01] [Render thread/INFO]: [System] [CHAT] El servidor joined the game\n";
        std::fs::write(tmp.path().join("latest.log"), una).unwrap();
        let mut gz = flate2::write::GzEncoder::new(
            File::create(tmp.path().join("2026-12-01-1.log.gz")).unwrap(),
            flate2::Compression::fast(),
        );
        gz.write_all(b"[09:00:00] [Render thread/INFO]: [CHAT] <Ana> otra vez\n").unwrap();
        gz.finish().unwrap();
        std::fs::write(tmp.path().join("otra.txt"), "[CHAT] <Nadie_1> x").unwrap();
        // Un amigo entró dos veces con su cuenta en este equipo, y yo tres.
        for (n, cuenta) in ["Yo_Mismo", "Yo_Mismo", "Ana_Dos", "Ana_Dos"].iter().enumerate() {
            let texto = format!("Setting user: {cuenta}\n[CHAT] <Ana_Dos> hola\n");
            std::fs::write(tmp.path().join(format!("{n}.log")), texto).unwrap();
        }
        // En un servidor lleno, Carla sale en más partidas que Ana, pero con mucha más gente.
        let multitud: String = (0..20).map(|n| format!("[CHAT] [+] Gente_{n}\n")).collect();
        for n in 5..9 {
            std::fs::write(tmp.path().join(format!("{n}.log")), format!("{multitud}[CHAT] [-] Carla\n")).unwrap();
        }
        let c = Conocidos::leer(&[tmp.path().to_path_buf()]);
        assert_eq!(c.cuenta.as_deref(), Some("Yo_Mismo"));
        assert_eq!(c.jugadores[..3], ["Ana_Dos", "Ana", "Carla"]);
        assert!(!c.jugadores.iter().any(|n| n == "Nadie_1"), "quien salió una vez no se propone");
        assert_eq!(c.como_se_escribe("ana"), Some("Ana"));
    }

    #[test]
    fn reconoce_de_quien_habla_cada_linea() {
        for linea in ["<Ana> hola", "[+] Ana", "[-] Ana", "Ana left the game", "Ana ha completado el desafío [X]"] {
            assert_eq!(quien_habla(linea).as_deref(), Some("Ana"), "{linea}");
        }
        for linea in ["Crates » You recieved x1", "Error: Player not found.", "[+] dos palabras", "Ana dijo algo"] {
            assert_eq!(quien_habla(linea), None, "{linea}");
        }
    }
}
