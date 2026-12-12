//! Encuentra las carpetas de capturas de los launchers conocidos.
//!
//! Cada launcher guarda sus instancias en un sitio fijo, así que basta con
//! mirar esos sitios para saber dónde hay capturas sin preguntar al usuario.

use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::rutas;

/// Cómo se conoció una carpeta de capturas.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Origen {
    /// Está en la carpeta de un launcher conocido.
    Launcher,
    /// Se detectó porque el juego estaba en marcha.
    EnUso,
    /// La añadió el usuario.
    Manual,
}

/// Una carpeta de la que se recogen capturas.
#[derive(Clone, Debug, PartialEq)]
pub struct Fuente {
    /// Identificador estable: la ruta normalizada de la carpeta.
    pub id: String,
    /// Nombre de la instancia.
    pub nombre: String,
    pub launcher: String,
    /// Carpeta `screenshots` (puede no existir todavía).
    pub carpeta: PathBuf,
    pub origen: Origen,
    /// Bedrock guarda las capturas en subcarpetas.
    pub recursiva: bool,
}

impl Fuente {
    pub fn nueva(nombre: &str, launcher: &str, carpeta: &Path, origen: Origen, recursiva: bool) -> Fuente {
        let carpeta = rutas::normalizar(carpeta);
        Fuente {
            id: rutas::clave(&carpeta),
            nombre: nombre.to_string(),
            launcher: launcher.to_string(),
            carpeta,
            origen,
            recursiva,
        }
    }

    /// Fuente a partir de la carpeta de juego (la que contiene `screenshots`).
    pub fn de_juego(nombre: &str, launcher: &str, juego: &Path, origen: Origen) -> Fuente {
        Fuente::nueva(nombre, launcher, &juego.join("screenshots"), origen, false)
    }
}

/// Carpetas del sistema desde las que se buscan los launchers.
#[derive(Clone, Debug, Default)]
pub struct Entorno {
    /// `%APPDATA%` en Windows.
    pub appdata: Option<PathBuf>,
    /// `%LOCALAPPDATA%` en Windows.
    pub localappdata: Option<PathBuf>,
    /// Carpeta personal del usuario.
    pub home: Option<PathBuf>,
}

impl Entorno {
    pub fn del_sistema() -> Entorno {
        fn var(nombre: &str) -> Option<PathBuf> {
            std::env::var_os(nombre).filter(|v| !v.is_empty()).map(PathBuf::from)
        }
        Entorno {
            appdata: var("APPDATA").or_else(dirs::config_dir),
            localappdata: var("LOCALAPPDATA").or_else(dirs::data_local_dir),
            home: var("USERPROFILE").or_else(dirs::home_dir),
        }
    }

    /// Carpeta donde la app guarda su configuración.
    pub fn dir_config(&self) -> PathBuf {
        self.appdata
            .clone()
            .or_else(|| self.home.clone())
            .unwrap_or_else(|| PathBuf::from("."))
            .join("CraftShots")
    }

    /// Carpeta de configuración de cuando la app se llamaba «Capturas MC».
    pub fn dir_config_anterior(&self) -> PathBuf {
        self.dir_config().with_file_name("CapturasMC")
    }

    /// Carpeta que se propone para juntar las capturas.
    pub fn destino_sugerido(&self) -> PathBuf {
        dirs::picture_dir()
            .or_else(|| self.home.as_ref().map(|h| h.join("Pictures")))
            .unwrap_or_else(|| PathBuf::from("."))
            .join("Minecraft")
    }
}

/// Busca las carpetas de capturas de todos los launchers conocidos.
pub fn descubrir(env: &Entorno) -> Vec<Fuente> {
    let mut lista = Vec::new();
    let appdata = env.appdata.as_deref();
    let local = env.localappdata.as_deref();
    let home = env.home.as_deref();

    // Launcher oficial y los que comparten su carpeta (Lunar clásico, Feather, TLauncher…).
    for raiz in [
        appdata.map(|d| d.join(".minecraft")),
        home.map(|d| d.join(".minecraft")),
        home.map(|d| d.join("Library/Application Support/minecraft")),
    ]
    .into_iter()
    .flatten()
    {
        oficial(&raiz, &mut lista);
    }

    // Familia MultiMC: una carpeta por instancia con el juego en `.minecraft` o `minecraft`.
    for (raiz, etiqueta, cfg) in [
        (appdata.map(|d| d.join("PrismLauncher")), "Prism Launcher", "prismlauncher.cfg"),
        (home.map(|d| d.join(".local/share/PrismLauncher")), "Prism Launcher", "prismlauncher.cfg"),
        (
            home.map(|d| d.join("Library/Application Support/PrismLauncher")),
            "Prism Launcher",
            "prismlauncher.cfg",
        ),
        (appdata.map(|d| d.join("PolyMC")), "PolyMC", "polymc.cfg"),
        (home.map(|d| d.join(".local/share/PolyMC")), "PolyMC", "polymc.cfg"),
    ] {
        if let Some(raiz) = raiz {
            familia_multimc(&raiz, etiqueta, cfg, &mut lista);
        }
    }

    // Launchers donde cada subcarpeta es directamente una carpeta de juego.
    for (carpeta, etiqueta, sub) in [
        (appdata.map(|d| d.join("ModrinthApp/profiles")), "Modrinth App", None),
        (appdata.map(|d| d.join("com.modrinth.theseus/profiles")), "Modrinth App", None),
        (home.map(|d| d.join(".local/share/ModrinthApp/profiles")), "Modrinth App", None),
        (
            home.map(|d| d.join("Library/Application Support/ModrinthApp/profiles")),
            "Modrinth App",
            None,
        ),
        (home.map(|d| d.join("curseforge/minecraft/Instances")), "CurseForge", None),
        (home.map(|d| d.join(".lunarclient/profiles")), "Lunar Client", None),
        (appdata.map(|d| d.join("ATLauncher/instances")), "ATLauncher", None),
        (appdata.map(|d| d.join("gdlauncher_next/instances")), "GDLauncher", None),
        (
            appdata.map(|d| d.join("gdlauncher_carbon/data/instances")),
            "GDLauncher",
            Some("instance"),
        ),
        (appdata.map(|d| d.join(".technic/modpacks")), "Technic", None),
        (local.map(|d| d.join(".ftba/instances")), "FTB App", None),
    ] {
        if let Some(carpeta) = carpeta {
            subcarpetas(&carpeta, etiqueta, sub, &mut lista);
        }
    }

    bedrock(env, &mut lista);

    sin_repetir(lista)
}

fn sin_repetir(lista: Vec<Fuente>) -> Vec<Fuente> {
    let mut vistas = std::collections::HashSet::new();
    lista.into_iter().filter(|f| vistas.insert(f.id.clone())).collect()
}

fn oficial(raiz: &Path, lista: &mut Vec<Fuente>) {
    if !raiz.is_dir() {
        return;
    }
    lista.push(Fuente::de_juego("Carpeta global", "Minecraft (.minecraft)", raiz, Origen::Launcher));
    // Perfiles del launcher oficial con carpeta de juego propia.
    for archivo in ["launcher_profiles.json", "launcher_profiles_microsoft_store.json"] {
        let Ok(texto) = fs::read_to_string(raiz.join(archivo)) else {
            continue;
        };
        let Ok(json) = serde_json::from_str::<serde_json::Value>(&texto) else {
            continue;
        };
        let Some(perfiles) = json.get("profiles").and_then(|p| p.as_object()) else {
            continue;
        };
        for (id, perfil) in perfiles {
            let Some(dir) = perfil.get("gameDir").and_then(|g| g.as_str()).filter(|g| !g.is_empty()) else {
                continue;
            };
            let dir = PathBuf::from(dir);
            if !dir.is_dir() {
                continue;
            }
            let nombre = perfil
                .get("name")
                .and_then(|n| n.as_str())
                .filter(|n| !n.is_empty())
                .unwrap_or(id);
            lista.push(Fuente::de_juego(nombre, "Minecraft (.minecraft)", &dir, Origen::Launcher));
        }
    }
}

fn familia_multimc(raiz: &Path, etiqueta: &str, cfg: &str, lista: &mut Vec<Fuente>) {
    if !raiz.is_dir() {
        return;
    }
    let instancias = match leer_clave_ini(&raiz.join(cfg), "InstanceDir") {
        Some(valor) => {
            let ruta = PathBuf::from(valor);
            if ruta.is_absolute() { ruta } else { raiz.join(ruta) }
        }
        None => raiz.join("instances"),
    };
    for dir in carpetas_en(&instancias) {
        let cfg_instancia = dir.join("instance.cfg");
        if !cfg_instancia.is_file() {
            continue;
        }
        let Some(juego) = [".minecraft", "minecraft"].iter().map(|n| dir.join(n)).find(|d| d.is_dir()) else {
            continue;
        };
        let nombre = leer_clave_ini(&cfg_instancia, "name")
            .filter(|n| !n.is_empty() && !n.contains('\\'))
            .unwrap_or_else(|| nombre_de(&dir));
        lista.push(Fuente::de_juego(&nombre, etiqueta, &juego, Origen::Launcher));
    }
}

fn subcarpetas(carpeta: &Path, etiqueta: &str, sub: Option<&str>, lista: &mut Vec<Fuente>) {
    for dir in carpetas_en(carpeta) {
        let juego = match sub {
            Some(s) => dir.join(s),
            None => dir.clone(),
        };
        if !parece_juego(&juego) {
            continue;
        }
        let nombre = nombre_en_json(&dir.join("instance.json")).unwrap_or_else(|| nombre_de(&dir));
        lista.push(Fuente::de_juego(&nombre, etiqueta, &juego, Origen::Launcher));
    }
}

fn bedrock(env: &Entorno, lista: &mut Vec<Fuente>) {
    let mut carpetas = Vec::new();
    if let Some(appdata) = &env.appdata {
        for usuario in carpetas_en(&appdata.join("Minecraft Bedrock/Users")) {
            carpetas.push(usuario.join("games/com.mojang/Screenshots"));
        }
    }
    if let Some(local) = &env.localappdata {
        let estado = local.join("Packages/Microsoft.MinecraftUWP_8wekyb3d8bbwe/LocalState");
        carpetas.push(estado.join("games/com.mojang/Screenshots"));
        carpetas.push(estado.join("Screenshots"));
    }
    let existentes: Vec<PathBuf> = carpetas.into_iter().filter(|c| c.is_dir()).collect();
    for (i, carpeta) in existentes.iter().enumerate() {
        let nombre = if existentes.len() > 1 { format!("Bedrock {}", i + 1) } else { "Bedrock".to_string() };
        lista.push(Fuente::nueva(&nombre, "Minecraft Bedrock", carpeta, Origen::Launcher, true));
    }
}

/// Subcarpetas directas de `dir`, ordenadas por nombre.
fn carpetas_en(dir: &Path) -> Vec<PathBuf> {
    let Ok(entradas) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut lista: Vec<PathBuf> = entradas
        .flatten()
        .filter(|e| e.file_type().map(|t| t.is_dir() || t.is_symlink()).unwrap_or(false))
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect();
    lista.sort_by_key(|p| p.to_string_lossy().to_lowercase());
    lista
}

/// Una carpeta parece de juego si tiene algo de lo que crea Minecraft.
fn parece_juego(dir: &Path) -> bool {
    ["screenshots", "options.txt", "saves", "mods", "resourcepacks", "logs"]
        .iter()
        .any(|n| dir.join(n).exists())
}

/// Comprueba que `dir` sea la carpeta de juego de un cliente de Minecraft:
/// tiene un `options.txt` con las opciones del juego.
pub fn es_cliente(dir: &Path) -> bool {
    let Ok(bytes) = fs::read(dir.join("options.txt")) else {
        return false;
    };
    let texto = String::from_utf8_lossy(&bytes[..bytes.len().min(64 * 1024)]);
    texto.contains("fov:") || texto.contains("renderDistance:") || texto.contains("key_key.")
}

/// Busca una carpeta de juego en `dir` o en su subcarpeta `.minecraft`/`minecraft`.
pub fn juego_en(dir: &Path) -> Option<PathBuf> {
    if es_cliente(dir) {
        return Some(dir.to_path_buf());
    }
    [".minecraft", "minecraft"].iter().map(|n| dir.join(n)).find(|d| es_cliente(d))
}

/// Nombre legible para una carpeta de juego encontrada fuera de los launchers.
pub fn nombre_de_juego(juego: &Path) -> String {
    let nombre = nombre_de(juego);
    if nombre.eq_ignore_ascii_case(".minecraft") || nombre.eq_ignore_ascii_case("minecraft") {
        if let Some(padre) = juego.parent().filter(|p| p.file_name().is_some()) {
            let n = nombre_de(padre);
            if !n.eq_ignore_ascii_case("Roaming") {
                return n;
            }
        }
    }
    nombre
}

fn nombre_de(dir: &Path) -> String {
    dir.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| dir.to_string_lossy().into_owned())
}

/// Lee `clave=valor` de un archivo de configuración estilo INI.
fn leer_clave_ini(archivo: &Path, clave: &str) -> Option<String> {
    let texto = fs::read_to_string(archivo).ok()?;
    for linea in texto.lines() {
        let Some((k, v)) = linea.split_once('=') else {
            continue;
        };
        if k.trim() == clave {
            let v = v.trim();
            let v = v.strip_prefix('"').and_then(|s| s.strip_suffix('"')).unwrap_or(v);
            return Some(v.to_string());
        }
    }
    None
}

fn nombre_en_json(archivo: &Path) -> Option<String> {
    let texto = fs::read_to_string(archivo).ok()?;
    let json: serde_json::Value = serde_json::from_str(&texto).ok()?;
    json.get("name")
        .and_then(|n| n.as_str())
        .filter(|n| !n.is_empty())
        .map(|n| n.to_string())
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn entorno(base: &Path) -> Entorno {
        Entorno {
            appdata: Some(base.join("Roaming")),
            localappdata: Some(base.join("Local")),
            home: Some(base.join("home")),
        }
    }

    fn crear(ruta: &Path) {
        fs::create_dir_all(ruta).unwrap();
    }

    #[test]
    fn encuentra_cada_launcher() {
        let tmp = tempfile::tempdir().unwrap();
        let base = tmp.path();
        let env = entorno(base);

        // Oficial, con un perfil que usa otra carpeta.
        let global = base.join("Roaming/.minecraft");
        crear(&global.join("screenshots"));
        let aparte = base.join("juegos/perfil-aparte");
        crear(&aparte);
        fs::write(
            global.join("launcher_profiles.json"),
            serde_json::json!({ "profiles": {
                "a1": { "name": "Supervivencia", "gameDir": aparte },
                "b2": { "name": "Normal" }
            }})
            .to_string(),
        )
        .unwrap();

        // Prism: una instancia con `minecraft` y otra con `.minecraft`.
        let prism = base.join("Roaming/PrismLauncher");
        crear(&prism.join("instances/uno/minecraft/screenshots"));
        fs::write(prism.join("instances/uno/instance.cfg"), "[General]\nname=Fabric 26.2\n").unwrap();
        crear(&prism.join("instances/dos/.minecraft"));
        fs::write(prism.join("instances/dos/instance.cfg"), "name=Dos\n").unwrap();
        crear(&prism.join("instances/_LAUNCHER_TEMP")); // sin instance.cfg: se ignora
        fs::write(prism.join("prismlauncher.cfg"), "InstanceDir=instances\n").unwrap();

        // Modrinth y Lunar.
        crear(&base.join("Roaming/ModrinthApp/profiles/Granja/screenshots"));
        crear(&base.join("Roaming/ModrinthApp/profiles/vacia")); // no parece juego
        crear(&base.join("home/.lunarclient/profiles/26.3-a/screenshots"));

        // Bedrock.
        crear(&base.join("Roaming/Minecraft Bedrock/Users/123/games/com.mojang/Screenshots"));

        let fuentes = descubrir(&env);
        let resumen: Vec<(String, String)> =
            fuentes.iter().map(|f| (f.launcher.clone(), f.nombre.clone())).collect();
        assert_eq!(
            resumen,
            vec![
                ("Minecraft (.minecraft)".to_string(), "Carpeta global".to_string()),
                ("Minecraft (.minecraft)".to_string(), "Supervivencia".to_string()),
                ("Prism Launcher".to_string(), "Dos".to_string()),
                ("Prism Launcher".to_string(), "Fabric 26.2".to_string()),
                ("Modrinth App".to_string(), "Granja".to_string()),
                ("Lunar Client".to_string(), "26.3-a".to_string()),
                ("Minecraft Bedrock".to_string(), "Bedrock".to_string()),
            ]
        );
        let prism_uno = fuentes.iter().find(|f| f.nombre == "Fabric 26.2").unwrap();
        assert!(prism_uno.carpeta.ends_with("uno/minecraft/screenshots"));
        assert!(fuentes.iter().find(|f| f.nombre == "Bedrock").unwrap().recursiva);
    }

    #[test]
    fn prism_con_carpeta_de_instancias_propia() {
        let tmp = tempfile::tempdir().unwrap();
        let base = tmp.path();
        let otra = base.join("D/instancias");
        crear(&otra.join("x/.minecraft"));
        fs::write(otra.join("x/instance.cfg"), "name=Equis\n").unwrap();
        let prism = base.join("Roaming/PrismLauncher");
        crear(&prism);
        fs::write(prism.join("prismlauncher.cfg"), format!("InstanceDir={}\n", otra.display())).unwrap();
        let fuentes = descubrir(&entorno(base));
        assert_eq!(fuentes.len(), 1);
        assert_eq!(fuentes[0].nombre, "Equis");
    }

    #[test]
    fn reconoce_un_cliente_por_su_options_txt() {
        let tmp = tempfile::tempdir().unwrap();
        let juego = tmp.path().join("inst/minecraft");
        crear(&juego);
        assert!(!es_cliente(&juego));
        fs::write(juego.join("options.txt"), "version:4671\nfov:0.0\n").unwrap();
        assert!(es_cliente(&juego));
        assert_eq!(juego_en(&tmp.path().join("inst")), Some(tmp.path().join("inst/minecraft")));
        // Un options.txt cualquiera no cuenta.
        let otro = tmp.path().join("proyecto");
        crear(&otro);
        fs::write(otro.join("options.txt"), "color=azul\n").unwrap();
        assert!(!es_cliente(&otro));
    }

    #[test]
    fn nombres_de_carpetas_de_juego() {
        assert_eq!(nombre_de_juego(Path::new("/x/instancias/Mi pack/.minecraft")), "Mi pack");
        assert_eq!(nombre_de_juego(Path::new("/x/Roaming/.minecraft")), ".minecraft");
        assert_eq!(nombre_de_juego(Path::new("/x/perfiles/Granja")), "Granja");
    }
}
