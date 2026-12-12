//! Pruebas del motor completo sobre carpetas temporales que imitan los
//! launchers reales.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use craftshots_core::imagen::png_minimo;
use craftshots_core::{Entorno, FaseTraer, Motor, Origen};

struct Mundo {
    _tmp: tempfile::TempDir,
    base: PathBuf,
    env: Entorno,
    destino: PathBuf,
}

impl Mundo {
    fn nuevo() -> Mundo {
        let tmp = tempfile::tempdir().unwrap();
        let base = tmp.path().to_path_buf();
        let env = Entorno {
            appdata: Some(base.join("Roaming")),
            localappdata: Some(base.join("Local")),
            home: Some(base.join("home")),
        };
        let destino = base.join("Imagenes").join("Minecraft");
        Mundo { _tmp: tmp, base, env, destino }
    }

    /// Crea una instancia de Prism con las capturas indicadas.
    fn prism(&self, nombre: &str, capturas: &[&str]) -> PathBuf {
        let inst = self.base.join("Roaming/PrismLauncher/instances").join(nombre);
        let shots = inst.join("minecraft/screenshots");
        fs::create_dir_all(&shots).unwrap();
        fs::write(inst.join("instance.cfg"), format!("name={nombre}\n")).unwrap();
        fs::write(inst.join("minecraft/options.txt"), "version:4671\nfov:0.0\n").unwrap();
        for (i, c) in capturas.iter().enumerate() {
            captura(&shots.join(c), i as u8);
        }
        shots
    }

    fn motor(&self) -> Motor {
        Motor::con_opciones(self.env.clone(), false)
    }

    fn en_destino(&self) -> Vec<String> {
        let mut v: Vec<String> = fs::read_dir(&self.destino)
            .map(|d| d.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect())
            .unwrap_or_default();
        v.sort();
        v
    }
}

/// Escribe un PNG distinto según `sello`, con fecha antigua para que el motor
/// no crea que aún se está escribiendo.
fn captura(ruta: &Path, sello: u8) {
    let mut bytes = png_minimo();
    let n = bytes.len();
    bytes.splice(n - 12..n - 12, [0, 0, 0, 1, b't', b'E', b'X', b't', sello, 0, 0, 0, 0]);
    fs::write(ruta, bytes).unwrap();
    let antes = std::time::SystemTime::now() - Duration::from_secs(600);
    fs::File::options().write(true).open(ruta).unwrap().set_modified(antes).unwrap();
}

/// Da pasos al motor hasta que se cumpla la condición o pase el plazo.
fn hasta(motor: &mut Motor, plazo: Duration, mut listo: impl FnMut(&Motor) -> bool) -> bool {
    let fin = Instant::now() + plazo;
    loop {
        let paso = motor.paso();
        if listo(motor) {
            return true;
        }
        if Instant::now() > fin {
            return false;
        }
        if !paso.ocupado {
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

fn ocioso(motor: &Motor) -> bool {
    motor.estado().juntando.is_none()
}

#[test]
fn junta_todo_lo_que_ya_habia() {
    let mundo = Mundo::nuevo();
    mundo.prism("Fabric 26.2", &["2026-01-01_10.00.00.png", "2026-01-02_10.00.00.png"]);
    mundo.prism("Vanilla", &["2026-01-03_10.00.00.png"]);
    let mut motor = mundo.motor();

    // Antes de elegir carpeta ya sabe qué hay, pero no copia nada.
    let estado = motor.estado();
    assert!(!estado.configurado);
    assert_eq!(estado.fuentes.len(), 2);
    assert_eq!(estado.capturas_encontradas, 3);
    motor.paso();
    assert!(mundo.en_destino().is_empty());

    motor.fijar_destino(&mundo.destino).unwrap();
    assert!(hasta(&mut motor, Duration::from_secs(10), |m| m.estado().en_destino == 3 && ocioso(m)));
    assert_eq!(
        mundo.en_destino(),
        vec!["2026-01-01_10.00.00.png", "2026-01-02_10.00.00.png", "2026-01-03_10.00.00.png"]
    );
}

#[test]
fn recoge_una_captura_recien_sacada() {
    let mundo = Mundo::nuevo();
    let shots = mundo.prism("Fabric 26.2", &[]);
    let mut motor = mundo.motor();
    motor.fijar_destino(&mundo.destino).unwrap();
    assert!(hasta(&mut motor, Duration::from_secs(5), ocioso));

    // El juego escribe el archivo en dos tiempos; a medias no se copia.
    let nueva = shots.join("2026-12-09_14.32.05.png");
    let bytes = png_minimo();
    fs::write(&nueva, &bytes[..20]).unwrap();
    assert!(!hasta(&mut motor, Duration::from_millis(1500), |m| m.estado().en_destino > 0));
    fs::write(&nueva, &bytes).unwrap();
    assert!(hasta(&mut motor, Duration::from_secs(10), |m| m.estado().en_destino == 1));
    assert_eq!(fs::read(mundo.destino.join("2026-12-09_14.32.05.png")).unwrap(), bytes);
}

#[test]
fn una_captura_borrada_del_destino_no_vuelve() {
    let mundo = Mundo::nuevo();
    mundo.prism("Fabric 26.2", &["a.png", "b.png"]);
    {
        let mut motor = mundo.motor();
        motor.fijar_destino(&mundo.destino).unwrap();
        assert!(hasta(&mut motor, Duration::from_secs(10), |m| m.estado().en_destino == 2 && ocioso(m)));
        motor.guardar_todo();
    }
    fs::remove_file(mundo.destino.join("a.png")).unwrap();

    // Al volver a abrir la app repasa todo, pero recuerda lo que ya juntó.
    let mut motor = mundo.motor();
    assert!(motor.estado().configurado);
    assert!(hasta(&mut motor, Duration::from_secs(2), |m| m.estado().fuentes[0].capturas == 2));
    assert!(!hasta(&mut motor, Duration::from_secs(2), |m| m.estado().en_destino != 1));
    assert_eq!(mundo.en_destino(), vec!["b.png"]);
}

#[test]
fn recoge_lo_que_se_saco_con_la_app_cerrada() {
    let mundo = Mundo::nuevo();
    let shots = mundo.prism("Fabric 26.2", &["a.png"]);
    {
        let mut motor = mundo.motor();
        motor.fijar_destino(&mundo.destino).unwrap();
        assert!(hasta(&mut motor, Duration::from_secs(10), |m| m.estado().en_destino == 1 && ocioso(m)));
        motor.guardar_todo();
    }
    captura(&shots.join("b.png"), 7);
    mundo.prism("Nueva instancia", &["c.png"]);

    let mut motor = mundo.motor();
    assert!(hasta(&mut motor, Duration::from_secs(10), |m| m.estado().en_destino == 3 && ocioso(m)));
    assert_eq!(mundo.en_destino(), vec!["a.png", "b.png", "c.png"]);
}

#[test]
fn una_carpeta_desactivada_no_se_junta() {
    let mundo = Mundo::nuevo();
    mundo.prism("Si", &["si.png"]);
    mundo.prism("No", &["no.png"]);
    let mut motor = mundo.motor();
    let id_no = motor.estado().fuentes.iter().find(|f| f.nombre == "No").unwrap().id.clone();
    motor.activar_fuente(&id_no, false);
    motor.fijar_destino(&mundo.destino).unwrap();
    assert!(hasta(&mut motor, Duration::from_secs(10), |m| m.estado().en_destino == 1 && ocioso(m)));
    assert_eq!(mundo.en_destino(), vec!["si.png"]);

    // Al activarla después, se pone al día.
    motor.activar_fuente(&id_no, true);
    assert!(hasta(&mut motor, Duration::from_secs(10), |m| m.estado().en_destino == 2 && ocioso(m)));
    assert_eq!(mundo.en_destino(), vec!["no.png", "si.png"]);
}

#[test]
fn detecta_una_instancia_creada_despues() {
    let mundo = Mundo::nuevo();
    mundo.prism("Primera", &["a.png"]);
    let mut motor = mundo.motor();
    motor.fijar_destino(&mundo.destino).unwrap();
    assert!(hasta(&mut motor, Duration::from_secs(10), |m| m.estado().en_destino == 1 && ocioso(m)));

    mundo.prism("Segunda", &["b.png"]);
    motor.sincronizar();
    assert!(hasta(&mut motor, Duration::from_secs(10), |m| m.estado().en_destino == 2 && ocioso(m)));
    assert_eq!(motor.estado().fuentes.len(), 2);
}

#[test]
fn carpeta_anadida_a_mano() {
    let mundo = Mundo::nuevo();
    let portable = mundo.base.join("D/Portable/mi-pack");
    fs::create_dir_all(portable.join(".minecraft/screenshots")).unwrap();
    fs::write(portable.join(".minecraft/options.txt"), "fov:0.0\n").unwrap();
    captura(&portable.join(".minecraft/screenshots/p.png"), 1);

    let mut motor = mundo.motor();
    motor.fijar_destino(&mundo.destino).unwrap();
    // Vale elegir la carpeta de la instancia, no hace falta la de capturas.
    assert_eq!(motor.agregar_manual(&portable).unwrap(), "mi-pack");
    assert!(motor.agregar_manual(&portable).is_err(), "no se añade dos veces");
    assert!(motor.agregar_manual(&mundo.base.join("no-existe")).is_err());
    assert!(hasta(&mut motor, Duration::from_secs(10), |m| m.estado().en_destino == 1 && ocioso(m)));

    // Se recuerda al reiniciar y se puede quitar.
    motor.guardar_todo();
    drop(motor);
    let mut motor = mundo.motor();
    let fuentes = motor.estado().fuentes;
    assert_eq!(fuentes.len(), 1);
    assert_eq!(fuentes[0].origen, Origen::Manual);
    motor.quitar_fuente(&fuentes[0].id);
    assert!(motor.estado().fuentes.is_empty());
}

#[test]
fn el_destino_no_puede_ser_una_carpeta_de_capturas() {
    let mundo = Mundo::nuevo();
    let shots = mundo.prism("Fabric 26.2", &["a.png"]);
    let mut motor = mundo.motor();
    assert!(motor.fijar_destino(&shots).is_err());
    assert!(motor.fijar_destino(Path::new("relativa")).is_err());
    assert!(!motor.estado().configurado);
}

#[test]
fn cambiar_de_destino_vuelve_a_juntar_alli() {
    let mundo = Mundo::nuevo();
    mundo.prism("Fabric 26.2", &["a.png", "b.png"]);
    let mut motor = mundo.motor();
    motor.fijar_destino(&mundo.destino).unwrap();
    assert!(hasta(&mut motor, Duration::from_secs(10), |m| m.estado().en_destino == 2 && ocioso(m)));

    let otro = mundo.base.join("Otro sitio");
    motor.fijar_destino(&otro).unwrap();
    assert!(hasta(&mut motor, Duration::from_secs(10), |m| m.estado().en_destino == 2 && ocioso(m)));
    let mut nombres: Vec<String> =
        fs::read_dir(&otro).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    nombres.sort();
    assert_eq!(nombres, vec!["a.png", "b.png"]);
}

#[test]
fn mover_vacia_la_carpeta_de_la_instancia() {
    let mundo = Mundo::nuevo();
    let shots = mundo.prism("Fabric 26.2", &["a.png"]);
    let mut motor = mundo.motor();
    assert!(motor.fijar_opcion("mover", true));
    assert!(!motor.fijar_opcion("inventada", true));
    motor.fijar_destino(&mundo.destino).unwrap();
    assert!(hasta(&mut motor, Duration::from_secs(10), |m| m.estado().en_destino == 1 && ocioso(m)));
    assert!(!shots.join("a.png").exists());
    assert!(mundo.destino.join("a.png").exists());
}

#[test]
fn bedrock_se_recoge_de_subcarpetas() {
    let mundo = Mundo::nuevo();
    let shots = mundo.base.join("Roaming/Minecraft Bedrock/Users/123/games/com.mojang/Screenshots/456");
    fs::create_dir_all(&shots).unwrap();
    let jpeg = shots.join("5ea5248e-c9e9-41a9-bd91-cb62ab0c7deb.jpeg");
    fs::write(&jpeg, [0xFF, 0xD8, 1, 2, 3, 0xFF, 0xD9]).unwrap();
    fs::write(shots.join("5ea5248e-c9e9-41a9-bd91-cb62ab0c7deb.json"), "{}").unwrap();
    let antes = std::time::SystemTime::now() - Duration::from_secs(600);
    fs::File::options().write(true).open(&jpeg).unwrap().set_modified(antes).unwrap();

    let mut motor = mundo.motor();
    motor.fijar_destino(&mundo.destino).unwrap();
    assert!(hasta(&mut motor, Duration::from_secs(10), |m| m.estado().en_destino == 1 && ocioso(m)));
    let nombres = mundo.en_destino();
    assert_eq!(nombres.len(), 1);
    assert!(nombres[0].ends_with(".jpeg") && nombres[0].starts_with("20"), "{nombres:?}");
}

#[test]
fn trae_las_capturas_guardadas_a_mano_sin_duplicar() {
    let mundo = Mundo::nuevo();
    let shots = mundo.prism("Fabric 26.2", &["2026-01-01_10.00.00.png", "2026-01-02_10.00.00.png"]);
    let mut motor = mundo.motor();
    let en_fase = |m: &Motor, fase: FaseTraer| m.estado().traer.is_some_and(|t| t.fase == fase);

    // Carpeta donde el usuario iba copiando capturas a mano: dos que siguen en
    // la instancia (una con otro nombre) y dos de una instancia ya borrada.
    let mano = mundo.base.join("Escritorio").join("minecraft_screenshots");
    fs::create_dir_all(&mano).unwrap();
    fs::copy(shots.join("2026-01-01_10.00.00.png"), mano.join("2026-01-01_10.00.00.png")).unwrap();
    fs::copy(shots.join("2026-01-02_10.00.00.png"), mano.join("mi casa.png")).unwrap();
    captura(&mano.join("2025-06-01_09.00.00.png"), 50);
    captura(&mano.join("2025-06-02_09.00.00.png"), 51);

    assert!(motor.revisar_carpeta(&mano).is_err(), "sin carpeta común no hay con qué comparar");
    motor.fijar_destino(&mundo.destino).unwrap();
    assert!(hasta(&mut motor, Duration::from_secs(10), |m| m.estado().en_destino == 2 && ocioso(m)));
    assert!(motor.revisar_carpeta(&shots).is_err(), "la carpeta de una instancia ya se junta sola");

    // La revisión cuenta, pero no copia.
    motor.revisar_carpeta(&mano).unwrap();
    assert!(hasta(&mut motor, Duration::from_secs(10), |m| en_fase(m, FaseTraer::Lista)));
    let revision = motor.estado().traer.unwrap();
    assert_eq!((revision.total, revision.nuevas, revision.repetidas), (4, 2, 2));
    assert_eq!(revision.nombre, "minecraft_screenshots");
    assert_eq!(mundo.en_destino().len(), 2);

    assert!(motor.confirmar_traer());
    assert!(hasta(&mut motor, Duration::from_secs(10), |m| en_fase(m, FaseTraer::Terminada)));
    let estado = motor.estado();
    assert_eq!(estado.traer.as_ref().map(|t| (t.copiadas, t.fallidas)), Some((2, 0)));
    assert_eq!(estado.en_destino, 4);
    assert_eq!(
        mundo.en_destino(),
        vec![
            "2025-06-01_09.00.00.png",
            "2025-06-02_09.00.00.png",
            "2026-01-01_10.00.00.png",
            "2026-01-02_10.00.00.png",
        ]
    );
    assert_eq!(fs::read_dir(&mano).unwrap().count(), 4, "la carpeta de origen no se toca");

    // Traerla otra vez no añade nada.
    motor.cerrar_traer();
    assert!(motor.estado().traer.is_none());
    motor.revisar_carpeta(&mano).unwrap();
    assert!(hasta(&mut motor, Duration::from_secs(10), |m| en_fase(m, FaseTraer::Terminada)));
    let repaso = motor.estado().traer.unwrap();
    assert_eq!((repaso.nuevas, repaso.repetidas, repaso.copiadas), (0, 4, 0));
    assert_eq!(mundo.en_destino().len(), 4);

    // Cancelar una revisión no deja rastro.
    let otra = mundo.base.join("otra");
    fs::create_dir_all(&otra).unwrap();
    captura(&otra.join("x.png"), 90);
    motor.revisar_carpeta(&otra).unwrap();
    assert!(hasta(&mut motor, Duration::from_secs(10), |m| en_fase(m, FaseTraer::Lista)));
    motor.cerrar_traer();
    assert!(!motor.confirmar_traer());
    motor.paso();
    assert_eq!(mundo.en_destino().len(), 4);
}
