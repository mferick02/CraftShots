//! Detecta instancias de Minecraft mirando los procesos en marcha.
//!
//! Minecraft Java es un proceso `java`/`javaw`. Su carpeta de juego se puede
//! deducir sin tocar el juego, probando en este orden:
//!
//! 1. el argumento `--gameDir`, que usan el launcher oficial y la mayoría;
//! 2. `-Djava.library.path`, que en Prism y MultiMC apunta a la carpeta
//!    `natives` de la instancia (ellos pasan `--gameDir` por otra vía);
//! 3. el directorio de trabajo del proceso.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};

use crate::fuentes::{es_cliente, juego_en};

/// Veces que se reintenta un proceso cuya carpeta aún no se pudo deducir
/// (una instancia recién creada tarda en escribir su `options.txt`).
const INTENTOS_MAXIMOS: u8 = 40;

/// Deduce la carpeta de juego a partir de la línea de comandos y el
/// directorio de trabajo de un proceso Java.
pub fn carpeta_de_juego(cmd: &[String], cwd: Option<&Path>) -> Option<PathBuf> {
    // 1. --gameDir <ruta> o --gameDir=<ruta>
    for (i, arg) in cmd.iter().enumerate() {
        let valor = if arg == "--gameDir" {
            cmd.get(i + 1).map(|s| s.as_str())
        } else {
            arg.strip_prefix("--gameDir=")
        };
        if let Some(valor) = valor {
            let dir = PathBuf::from(valor.trim_matches('"'));
            if dir.is_dir() {
                return Some(dir);
            }
        }
    }
    // 2. -Djava.library.path=<instancia>/natives
    for arg in cmd {
        let Some(valor) = arg.strip_prefix("-Djava.library.path=") else {
            continue;
        };
        for trozo in std::env::split_paths(valor.trim_matches('"')) {
            let mut actual = Some(trozo.as_path());
            for _ in 0..3 {
                let Some(dir) = actual else { break };
                if let Some(juego) = juego_en(dir) {
                    return Some(juego);
                }
                actual = dir.parent();
            }
        }
    }
    // 3. directorio de trabajo
    cwd.filter(|d| es_cliente(d)).map(|d| d.to_path_buf())
}

fn es_java(nombre: &str) -> bool {
    let n = nombre.to_ascii_lowercase();
    n == "java" || n == "javaw" || n == "java.exe" || n == "javaw.exe"
}

/// Vigila los procesos Java y avisa una sola vez por cada carpeta de juego.
pub struct Detector {
    sistema: System,
    /// Procesos Java ya vistos → intentos que les quedan (0 = resuelto o descartado).
    vistos: HashMap<Pid, u8>,
}

impl Detector {
    pub fn nuevo() -> Option<Detector> {
        Some(Detector { sistema: System::new().ok()?, vistos: HashMap::new() })
    }

    /// Revisa los procesos y devuelve las carpetas de juego recién deducidas.
    pub fn sondear(&mut self) -> Vec<PathBuf> {
        // Primero solo la lista de procesos, que es barata.
        self.sistema
            .refresh_processes_specifics(ProcessesToUpdate::All, true, ProcessRefreshKind::nothing());
        let java: Vec<Pid> = self
            .sistema
            .processes()
            .iter()
            .filter(|(_, p)| es_java(&p.name().to_string_lossy()))
            .map(|(pid, _)| *pid)
            .collect();
        self.vistos.retain(|pid, _| java.contains(pid));

        let pendientes: Vec<Pid> = java
            .iter()
            .copied()
            .filter(|pid| self.vistos.get(pid).copied().unwrap_or(INTENTOS_MAXIMOS) > 0)
            .collect();
        if pendientes.is_empty() {
            return Vec::new();
        }
        // Solo para los Java pendientes se leen la línea de comandos y el directorio.
        self.sistema.refresh_processes_specifics(
            ProcessesToUpdate::Some(&pendientes),
            false,
            ProcessRefreshKind::nothing()
                .with_cmd(UpdateKind::OnlyIfNotSet)
                .with_cwd(UpdateKind::Always),
        );

        let mut encontradas = Vec::new();
        for pid in pendientes {
            let restantes = self.vistos.entry(pid).or_insert(INTENTOS_MAXIMOS);
            let Some(proceso) = self.sistema.process(pid) else {
                *restantes = 0;
                continue;
            };
            let cmd: Vec<String> = proceso.cmd().iter().map(|a| a.to_string_lossy().into_owned()).collect();
            match carpeta_de_juego(&cmd, proceso.cwd()) {
                Some(dir) => {
                    *restantes = 0;
                    encontradas.push(dir);
                }
                None => *restantes -= 1,
            }
        }
        encontradas
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use std::fs;

    fn args(lista: &[&str]) -> Vec<String> {
        lista.iter().map(|s| s.to_string()).collect()
    }

    fn cliente(dir: &Path) {
        fs::create_dir_all(dir).unwrap();
        fs::write(dir.join("options.txt"), "version:4671\nfov:0.0\n").unwrap();
    }

    #[test]
    fn launcher_oficial_usa_game_dir() {
        let tmp = tempfile::tempdir().unwrap();
        let juego = tmp.path().join("perfil nuevo");
        fs::create_dir_all(&juego).unwrap(); // aún sin options.txt: el argumento basta
        let j = juego.to_string_lossy().into_owned();
        let cmd = args(&["javaw.exe", "-Xmx2G", "net.minecraft.client.main.Main", "--gameDir", &j, "--width", "854"]);
        assert_eq!(carpeta_de_juego(&cmd, None), Some(juego.clone()));
        let cmd = args(&["javaw.exe", &format!("--gameDir={j}")]);
        assert_eq!(carpeta_de_juego(&cmd, None), Some(juego));
    }

    #[test]
    fn prism_se_deduce_por_la_carpeta_natives() {
        let tmp = tempfile::tempdir().unwrap();
        let instancia = tmp.path().join("instances/Fabric 26.2");
        cliente(&instancia.join("minecraft"));
        fs::create_dir_all(instancia.join("natives")).unwrap();
        let natives = instancia.join("natives").to_string_lossy().into_owned();
        let cmd = args(&[
            "javaw.exe",
            "-Xms512m",
            &format!("-Djava.library.path={natives}"),
            "-cp",
            "NewLaunch.jar",
            "org.prismlauncher.EntryPoint",
        ]);
        assert_eq!(carpeta_de_juego(&cmd, None), Some(instancia.join("minecraft")));
    }

    #[test]
    fn directorio_de_trabajo_como_ultimo_recurso() {
        let tmp = tempfile::tempdir().unwrap();
        let juego = tmp.path().join("perfil");
        cliente(&juego);
        let cmd = args(&["java", "-jar", "cliente.jar"]);
        assert_eq!(carpeta_de_juego(&cmd, Some(&juego)), Some(juego));
    }

    #[test]
    fn un_java_cualquiera_no_cuenta() {
        let tmp = tempfile::tempdir().unwrap();
        // Un servidor o un proyecto con carpeta screenshots pero sin options.txt del juego.
        let dir = tmp.path().join("servidor");
        fs::create_dir_all(dir.join("screenshots")).unwrap();
        fs::write(dir.join("server.properties"), "motd=hola\n").unwrap();
        let natives = dir.join("libs").to_string_lossy().into_owned();
        let cmd = args(&["java", &format!("-Djava.library.path={natives}"), "-jar", "paper.jar", "nogui"]);
        assert_eq!(carpeta_de_juego(&cmd, Some(&dir)), None);
    }
}
