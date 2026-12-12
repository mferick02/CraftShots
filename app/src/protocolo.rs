//! Mensajes entre el proceso de fondo y la ventana.
//!
//! La ventana es un proceso aparte que solo existe mientras está abierta.
//! Los dos se hablan con una línea de JSON por mensaje: el de fondo escribe
//! en la entrada estándar de la ventana y lee su salida estándar.

use std::io::{self, Write};

use craftshots_core::EstadoUi;
use serde::{Deserialize, Serialize};

/// Lo que la ventana pide al proceso de fondo.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(tag = "tipo", rename_all = "snake_case")]
pub enum Orden {
    /// Primera configuración: carpeta común e inicio con Windows.
    Configurar { destino: String, autoinicio: bool },
    Destino { destino: String },
    Opcion { nombre: String, valor: bool },
    Fuente { id: String, activa: bool },
    Quitar { id: String },
    Agregar { ruta: String },
    Sincronizar,
    /// La ventana borró o recuperó una captura de la carpeta común.
    Recontar,
    /// Revisar una carpeta de capturas guardadas a mano, sin copiar nada todavía.
    Revisar { ruta: String },
    /// Copiar las capturas nuevas de la carpeta revisada.
    Traer,
    /// Cancelar la revisión o quitar su resumen.
    CerrarTraer,
}

/// Lo que el proceso de fondo cuenta a la ventana.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(tag = "tipo", content = "datos", rename_all = "snake_case")]
pub enum Mensaje {
    Estado(Box<EstadoUi>),
    /// Algo que el usuario debe saber (por ejemplo, una carpeta no válida).
    Aviso(String),
    /// Traer la ventana al frente.
    Enfocar,
}

/// Escribe un mensaje como una línea de JSON.
pub fn escribir<T: Serialize>(salida: &mut impl Write, mensaje: &T) -> io::Result<()> {
    let mut linea = serde_json::to_string(mensaje).map_err(io::Error::other)?;
    linea.push('\n');
    salida.write_all(linea.as_bytes())?;
    salida.flush()
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn los_mensajes_van_y_vuelven() {
        let ordenes = [
            Orden::Configurar { destino: "C:\\Fotos".into(), autoinicio: true },
            Orden::Fuente { id: "c:\\x".into(), activa: false },
            Orden::Sincronizar,
            Orden::Recontar,
            Orden::Revisar { ruta: "C:\\Copias".into() },
            Orden::Traer,
            Orden::CerrarTraer,
        ];
        for orden in ordenes {
            let mut bytes = Vec::new();
            escribir(&mut bytes, &orden).unwrap();
            assert_eq!(bytes.iter().filter(|b| **b == b'\n').count(), 1);
            assert_eq!(serde_json::from_slice::<Orden>(&bytes).unwrap(), orden);
        }
        let mensajes =
            [Mensaje::Estado(Box::default()), Mensaje::Aviso("No existe".into()), Mensaje::Enfocar];
        for mensaje in mensajes {
            let mut bytes = Vec::new();
            escribir(&mut bytes, &mensaje).unwrap();
            assert_eq!(serde_json::from_slice::<Mensaje>(&bytes).unwrap(), mensaje);
        }
    }
}
