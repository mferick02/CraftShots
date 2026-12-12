//! Hace sin ventana lo mismo que la pestaña «Jugadores», para probarlo con una
//! carpeta de verdad. El álbum se guarda en la carpeta que se le diga.
//!
//! `juntar <capturas> <álbum> <hilos> [orden...]`, donde cada orden es:
//! `+nombre`, `skin:nombre:archivo.png`, `si:nombre:skin` o `no:nombre:skin`
//! (basta el comienzo del identificador de la skin).

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

use craftshots_core::{Entorno, biblioteca};
use craftshots_jugadores::album::{ARCHIVO, Album, CARPETA_SKINS};
use craftshots_jugadores::analisis::{Analista, guardar_skin};
use craftshots_jugadores::recursos::Recursos;
use craftshots_jugadores::registros::Conocidos;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (capturas, dir, hilos) = (biblioteca::listar(Path::new(&args[0])), PathBuf::from(&args[1]), args[2].parse().unwrap());
    let recursos = Recursos::buscar(&Entorno::del_sistema());
    let t = Instant::now();
    let conocidos = Conocidos::leer(&recursos.registros);
    println!("registros en {:.1} s: cuenta {:?}", t.elapsed().as_secs_f32(), conocidos.cuenta);
    println!("con quien más juegas: {:?}", &conocidos.jugadores[..conocidos.jugadores.len().min(10)]);

    let mut album = Album::cargar(&dir.join(ARCHIVO));
    for orden in &args[3..] {
        if let Some(nombre) = orden.strip_prefix('+') {
            album.anadir_persona(nombre, conocidos.cuenta.as_deref() == Some(nombre));
            continue;
        }
        let partes: Vec<&str> = orden.splitn(3, ':').collect();
        let [que, nombre, resto] = partes[..] else { panic!("no entiendo {orden}") };
        if que == "skin" {
            let id = guardar_skin(Path::new(resto), &dir.join(CARPETA_SKINS)).unwrap();
            println!("{nombre}: skin {id}, nueva: {}", album.anadir_skin(nombre, &id, true));
        } else {
            let pregunta = album.preguntas().into_iter().find(|p| p.persona == nombre && p.skin.starts_with(resto));
            album.responder(&pregunta.expect("no hay esa pregunta"), que == "si", &HashSet::new());
        }
    }

    let t = Instant::now();
    let analista = Analista::preparar(&recursos, &dir);
    println!("preparado en {:.1} s; sabe leer nombres: {}", t.elapsed().as_secs_f32(), analista.sabe_leer());
    let t = Instant::now();
    let (album, hechas) = (Mutex::new(album), AtomicUsize::new(0));
    for pasada in 1.. {
        let encargos: HashMap<String, _> = {
            let album = album.lock().unwrap();
            capturas.iter().filter_map(|c| Some((c.nombre.clone(), album.pendiente(&c.nombre)?))).collect()
        };
        if encargos.is_empty() {
            break;
        }
        println!("pasada {pasada}: {} capturas", encargos.len());
        let siguiente = AtomicUsize::new(0);
        std::thread::scope(|s| {
            for _ in 0..hilos {
                s.spawn(|| {
                    while let Some(c) = capturas.get(siguiente.fetch_add(1, Ordering::Relaxed)) {
                        let Some(encargo) = encargos.get(&c.nombre).cloned() else { continue };
                        let resultado = analista.mirar(&c.ruta, c.momento(), encargo);
                        let mut album = album.lock().unwrap();
                        album.apuntar(resultado);
                        if hechas.fetch_add(1, Ordering::Relaxed) % 50 == 0 {
                            album.guardar(&dir.join(ARCHIVO)).unwrap();
                        }
                    }
                });
            }
        });
    }
    let album = album.into_inner().unwrap();
    album.guardar(&dir.join(ARCHIVO)).unwrap();
    println!("{} capturas miradas en {:.0} s", hechas.into_inner(), t.elapsed().as_secs_f32());
    for p in &album.personas {
        println!("{}: {} capturas", p.nombre, album.capturas_de(&p.nombre).len());
        for s in &p.skins {
            println!("   skin {} a mano: {}, en {} capturas", &s.id[..8], s.a_mano, album.capturas_con_skin(&p.nombre, &s.id));
        }
    }
    for p in album.preguntas() {
        let casos: Vec<_> = p.casos.iter().take(6).map(|(c, _)| c.as_str()).collect();
        println!("? {:?} {} {} en {}: {}", p.duda, p.persona, &p.skin[..8], p.casos.len(), casos.join(" "));
    }
}
