//! Las capturas que ya están en la carpeta común, tal como las enseña la galería.

use std::fs::Metadata;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use chrono::{DateTime, Datelike, Local, NaiveDateTime, Timelike};

use crate::motor::listar_imagenes;

const MESES: [&str; 12] = [
    "enero", "febrero", "marzo", "abril", "mayo", "junio", "julio", "agosto", "septiembre", "octubre", "noviembre",
    "diciembre",
];

/// Una imagen de la carpeta común.
#[derive(Clone, Debug, PartialEq)]
pub struct Captura {
    pub ruta: PathBuf,
    pub nombre: String,
    /// Cuándo se sacó: la fecha del nombre si la tiene y, si no, la del archivo.
    pub fecha: NaiveDateTime,
    pub modificada: Option<SystemTime>,
    pub tam: u64,
}

impl Captura {
    fn nueva(ruta: PathBuf, meta: &Metadata) -> Captura {
        let nombre = ruta.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let modificada = meta.modified().ok();
        let fecha = fecha_del_nombre(&nombre)
            .or_else(|| modificada.map(|t| DateTime::<Local>::from(t).naive_local()))
            .unwrap_or_default();
        Captura { ruta, nombre, fecha, modificada, tam: meta.len() }
    }

    /// Cuándo se sacó, para compararlo con la fecha de otros archivos.
    pub fn momento(&self) -> SystemTime {
        let local = self.fecha.and_local_timezone(Local).earliest().map(SystemTime::from);
        local.or(self.modificada).unwrap_or(SystemTime::UNIX_EPOCH)
    }

    /// Año y mes, para agrupar.
    pub fn mes(&self) -> (i32, u32) {
        (self.fecha.year(), self.fecha.month())
    }

    /// `Diciembre 2026`
    pub fn titulo_mes(&self) -> String {
        let mes = self.nombre_mes();
        format!("{}{} {}", mes[..1].to_uppercase(), &mes[1..], self.fecha.year())
    }

    /// `9 dic, 14:32`
    pub fn fecha_corta(&self) -> String {
        let f = &self.fecha;
        format!("{} {}, {}:{:02}", f.day(), &self.nombre_mes()[..3], f.hour(), f.minute())
    }

    /// `9 de diciembre de 2026, 14:32`
    pub fn fecha_larga(&self) -> String {
        let f = &self.fecha;
        format!("{} de {} de {}, {}:{:02}", f.day(), self.nombre_mes(), f.year(), f.hour(), f.minute())
    }

    fn nombre_mes(&self) -> &'static str {
        MESES[self.fecha.month0() as usize]
    }
}

/// Las capturas de la carpeta común, de la más nueva a la más antigua.
pub fn listar(destino: &Path) -> Vec<Captura> {
    let mut lista: Vec<Captura> =
        listar_imagenes(destino, false).into_iter().map(|(ruta, meta)| Captura::nueva(ruta, &meta)).collect();
    lista.sort_by(|a, b| b.fecha.cmp(&a.fecha).then_with(|| b.nombre.cmp(&a.nombre)));
    lista
}

/// Minecraft nombra las capturas con su fecha: `2026-12-09_14.32.05.png`.
fn fecha_del_nombre(nombre: &str) -> Option<NaiveDateTime> {
    NaiveDateTime::parse_from_str(nombre.get(..19)?, "%Y-%m-%d_%H.%M.%S").ok()
}

#[cfg(test)]
mod pruebas {
    use std::fs::{self, File};
    use std::time::Duration;

    use super::*;

    #[test]
    fn la_fecha_sale_del_nombre_y_van_de_nueva_a_antigua() {
        let tmp = tempfile::tempdir().unwrap();
        for nombre in ["2026-01-19_21.37.39.png", "2026-12-09_14.32.05 (Fabric 26.2).png", "2025-03-01_09.05.00.jpeg"] {
            fs::write(tmp.path().join(nombre), b"x").unwrap();
        }
        fs::write(tmp.path().join("notas.txt"), b"x").unwrap();
        let lista = listar(tmp.path());
        let nombres: Vec<&str> = lista.iter().map(|c| c.nombre.as_str()).collect();
        assert_eq!(
            nombres,
            ["2026-12-09_14.32.05 (Fabric 26.2).png", "2026-01-19_21.37.39.png", "2025-03-01_09.05.00.jpeg"]
        );
        assert_eq!(lista[0].titulo_mes(), "Diciembre 2026");
        assert_eq!(lista[0].fecha_corta(), "9 dic, 14:32");
        assert_eq!(lista[2].fecha_larga(), "1 de marzo de 2025, 9:05");
        assert_eq!(lista[1].mes(), (2026, 1));
    }

    #[test]
    fn sin_fecha_en_el_nombre_usa_la_del_archivo() {
        let tmp = tempfile::tempdir().unwrap();
        // 2026-06-15 12:00 UTC: cae en junio en cualquier zona horaria.
        let junio = SystemTime::UNIX_EPOCH + Duration::from_secs(1_781_524_800);
        for nombre in ["ñandú en la base al atardecer.png", "corta.png"] {
            let ruta = tmp.path().join(nombre);
            fs::write(&ruta, b"x").unwrap();
            File::options().write(true).open(&ruta).unwrap().set_modified(junio).unwrap();
        }
        let lista = listar(tmp.path());
        assert_eq!(lista.len(), 2);
        assert!(lista.iter().all(|c| c.mes() == (2026, 6)), "{lista:?}");
    }
}
