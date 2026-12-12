//! CraftShots: junta en una sola carpeta las capturas de todas tus
//! instancias de Minecraft.
//!
//! El mismo programa tiene tres modos:
//!
//! - sin argumentos (o `--oculto`): proceso de fondo con icono en la bandeja;
//! - `--ventana`: la ventana, que el proceso de fondo abre cuando hace falta;
//! - `--diagnostico [archivo]`: escribe qué carpetas encuentra y termina;
//! - `--revisar <carpeta>`: escribe cuántas capturas de esa carpeta faltan
//!   en la carpeta común, sin copiar nada.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod autoinicio;
mod comun;
mod fondo;
mod protocolo;
mod unica;
mod ventana;

use std::path::Path;
use std::time::Duration;

use craftshots_core::Entorno;
use craftshots_core::motor::listar_imagenes;
use craftshots_core::procesos::Detector;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let tiene = |nombre: &str| args.iter().any(|a| a == nombre);
    let valor = |nombre: &str| {
        args.iter().position(|a| a == nombre).and_then(|i| args.get(i + 1)).filter(|v| !v.starts_with("--")).cloned()
    };

    if tiene("--diagnostico") {
        diagnostico(valor("--diagnostico"));
    } else if tiene("--revisar") {
        revisar(valor("--revisar"));
    } else if tiene("--ventana") {
        ventana::ejecutar(ventana::Prueba {
            estado: valor("--estado"),
            captura: valor("--captura"),
            tema: valor("--tema"),
            pestana: valor("--pestana"),
            visor: valor("--visor"),
            album: valor("--album"),
            jugador: valor("--jugador"),
        });
    } else {
        fondo::ejecutar(tiene("--oculto"));
    }
}

/// Compara una carpeta de capturas guardadas a mano con la carpeta común y
/// escribe cuántas faltan. No copia ni cambia nada.
fn revisar(carpeta: Option<String>) {
    let env = Entorno::del_sistema();
    let config = craftshots_core::Config::cargar(&env.dir_config().join(craftshots_core::motor::ARCHIVO_CONFIG));
    let (Some(carpeta), Some(destino)) = (carpeta, config.destino) else {
        eprintln!("Uso: craftshots --revisar <carpeta>  (con la carpeta común ya elegida en la app)");
        return;
    };
    match craftshots_core::Traida::nueva(Path::new(&carpeta), &destino) {
        Ok(mut traida) => {
            // Sin confirmar, la traída se detiene al acabar la revisión.
            while traida.avanzar(Duration::from_millis(200)) {}
            println!("{}", serde_json::to_string_pretty(&traida.estado()).unwrap_or_default());
        }
        Err(e) => eprintln!("{e}"),
    }
}

/// Escribe en JSON lo que la app ve en este equipo, sin copiar ni cambiar nada.
fn diagnostico(archivo: Option<String>) {
    let env = Entorno::del_sistema();
    let fuentes = craftshots_core::fuentes::descubrir(&env);
    let mut total = 0;
    let carpetas: Vec<serde_json::Value> = fuentes
        .iter()
        .map(|f| {
            let n = listar_imagenes(&f.carpeta, f.recursiva).len();
            total += n;
            serde_json::json!({
                "launcher": f.launcher,
                "instancia": f.nombre,
                "carpeta": f.carpeta,
                "existe": f.carpeta.is_dir(),
                "capturas": n,
            })
        })
        .collect();
    let en_marcha = Detector::nuevo().map(|mut d| d.sondear()).unwrap_or_default();
    let informe = serde_json::json!({
        "configuracion": env.dir_config(),
        "destino_sugerido": env.destino_sugerido(),
        "carpetas": carpetas,
        "total_capturas": total,
        "minecraft_en_marcha": en_marcha,
    });
    let texto = serde_json::to_string_pretty(&informe).unwrap_or_default();
    match archivo {
        Some(ruta) => {
            if let Err(e) = std::fs::write(&ruta, texto) {
                eprintln!("No pude escribir {ruta}: {e}");
            }
        }
        None => println!("{texto}"),
    }
}
