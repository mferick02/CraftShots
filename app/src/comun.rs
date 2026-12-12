//! Pequeñas utilidades que comparten el proceso de fondo y la ventana.

use std::path::Path;
use std::sync::{Mutex, MutexGuard};

/// Toma un candado aunque otro hilo haya fallado con él tomado: los datos
/// que protege siguen sirviendo.
pub fn tomar<T>(candado: &Mutex<T>) -> MutexGuard<'_, T> {
    candado.lock().unwrap_or_else(|e| e.into_inner())
}

/// Abre una carpeta en el explorador de archivos.
pub fn abrir_carpeta(carpeta: &Path) {
    let _ = std::fs::create_dir_all(carpeta);
    #[cfg(windows)]
    let programa = "explorer";
    #[cfg(target_os = "macos")]
    let programa = "open";
    #[cfg(all(unix, not(target_os = "macos")))]
    let programa = "xdg-open";
    let _ = std::process::Command::new(programa).arg(carpeta).spawn();
}

/// Abre el explorador con un archivo ya seleccionado.
pub fn mostrar_en_carpeta(archivo: &Path) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // `explorer` no entiende las comillas que pondría `arg` alrededor de todo.
        let _ = std::process::Command::new("explorer")
            .raw_arg(format!("/select,\"{}\"", archivo.display()))
            .spawn();
    }
    #[cfg(not(windows))]
    if let Some(carpeta) = archivo.parent() {
        abrir_carpeta(carpeta);
    }
}

/// Tamaño de un archivo: `850 KB`, `1,6 MB`.
pub fn tamano(bytes: u64) -> String {
    const MB: f64 = 1024.0 * 1024.0;
    let bytes = bytes as f64;
    if bytes >= MB { format!("{:.1} MB", bytes / MB).replace('.', ",") } else { format!("{:.0} KB", (bytes / 1024.0).ceil()) }
}

/// Escribe un número con punto de millares: `1.123`.
pub fn numero(n: usize) -> String {
    let cifras = n.to_string();
    let mut salida = String::with_capacity(cifras.len() + cifras.len() / 3);
    for (i, c) in cifras.chars().enumerate() {
        if i > 0 && (cifras.len() - i) % 3 == 0 {
            salida.push('.');
        }
        salida.push(c);
    }
    salida
}

/// `1 captura` / `2 capturas`.
pub fn capturas(n: usize) -> String {
    if n == 1 { "1 captura".to_string() } else { format!("{} capturas", numero(n)) }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn tamanos_legibles() {
        assert_eq!(tamano(1), "1 KB");
        assert_eq!(tamano(870_400), "850 KB");
        assert_eq!(tamano(1_677_722), "1,6 MB");
    }

    #[test]
    fn numeros_con_punto_de_millares() {
        assert_eq!(numero(0), "0");
        assert_eq!(numero(999), "999");
        assert_eq!(numero(1123), "1.123");
        assert_eq!(numero(1234567), "1.234.567");
        assert_eq!(capturas(1), "1 captura");
        assert_eq!(capturas(1123), "1.123 capturas");
    }
}
