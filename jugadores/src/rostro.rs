//! Busca la cara de una skin conocida en una captura donde no se lee el
//! nombre: con la interfaz oculta, en tercera persona o detrás de una pared.
//!
//! Sin el nombre no se sabe dónde mirar, así que solo se encuentran caras
//! casi de frente y sin casco. Por eso el resultado es siempre una pregunta.

use crate::cabeza::{Postura, afinar, mirar};
use crate::etiqueta::{Buscador, Hallazgo};
use crate::foto::Foto;
use crate::skin::{Cara, LADO, PUNTOS};

/// Parecido del brillo a partir del cual merece la pena mirar con cuidado.
const UMBRAL_BRILLO: f32 = 0.70;
/// Sitios que se miran con cuidado por cada skin.
const CANDIDATOS: usize = 24;
/// Lado de la cara en la foto reducida: de este tamaño al doble en cada nivel.
const LADO_MINIMO: f32 = 12.0;
const TAMANOS: usize = 6;
/// Cuánto se estrecha la cara al girar a los lados y al mirar arriba o abajo.
const GIROS: [f32; 3] = [0.0, 30.0, 48.0];
const INCLINACIONES: [f32; 2] = [0.0, 32.0];
/// Puntos de letra que medirían la cara y su distancia al nombre.
const LETRA_POR_CARA: f32 = 18.75;
const DEL_NOMBRE_A_LA_CARA: f32 = 26.4;

/// Una cara parecida a la de una skin. `donde` es donde estaría su nombre.
#[derive(Clone, Copy, Debug)]
pub struct Aparicion {
    pub parecido: f32,
    pub donde: Hallazgo,
    pub postura: Postura,
    /// Cuánto cambian los colores respecto a la skin, comparado con su brillo.
    /// En el juego la luz siempre los cambia; en la lista de jugadores y en el
    /// mapa son los mismos.
    pub diferencia: f32,
}

/// Un recuadro que se parece a la cara: su centro y sus medidas.
struct Candidato {
    parecido: f32,
    x: f32,
    y: f32,
    ancho: f32,
    alto: f32,
}

impl Buscador {
    /// El sitio de la captura donde mejor encaja esa cara.
    pub fn cara(&mut self, foto: &Foto, cara: &Cara) -> Option<Aparicion> {
        let mut candidatos = Vec::new();
        // El nivel sin reducir solo añadiría caras diminutas, que no se distinguen.
        for nivel in self.niveles.iter_mut().skip(1) {
            let reduccion = nivel.reduccion;
            for t in 0..TAMANOS {
                let lado = LADO_MINIMO * 2f32.powf(t as f32 / TAMANOS as f32);
                for giro in GIROS {
                    for inclinacion in INCLINACIONES {
                        let w = (lado * giro.to_radians().cos()).round() as usize;
                        let h = (lado * inclinacion.to_radians().cos()).round() as usize;
                        let plantilla = dibujar(cara, w, h);
                        nivel.correlacionar(plantilla, (w, h), UMBRAL_BRILLO, &mut self.plantilla, |parecido, x, y| {
                            candidatos.push(Candidato {
                                parecido,
                                x: (x as f32 + w as f32 / 2.0) * reduccion,
                                y: (y as f32 + h as f32 / 2.0) * reduccion,
                                ancho: w as f32 * reduccion,
                                alto: h as f32 * reduccion,
                            });
                        });
                    }
                }
            }
        }
        sin_repetir(candidatos)
            .into_iter()
            .flat_map(|c| de_cerca(foto, cara, &c))
            .max_by(|a, b| a.parecido.total_cmp(&b.parecido))
    }
}

/// Compara la cara en color, afinando la postura. El mismo recuadro puede ser
/// una cara grande muy girada o una más pequeña de frente: se prueban todas.
fn de_cerca(foto: &Foto, cara: &Cara, c: &Candidato) -> Option<Aparicion> {
    let mut mejor: Option<Aparicion> = None;
    let brillo = cara.diferencia(&[[0.0; 3]; PUNTOS]).max(1.0);
    for inclinacion in [0.0f32, 32.0, -32.0] {
        let lado = (c.alto / inclinacion.to_radians().cos()).max(c.ancho);
        let escala = lado / LETRA_POR_CARA;
        let donde = Hallazgo { parecido: 0.0, x: c.x, y: c.y - DEL_NOMBRE_A_LA_CARA * escala, escala, ancho: 0.0 };
        let giro = (c.ancho / lado).acos().to_degrees();
        for giro in [giro, -giro] {
            let desde = Postura { camara: 0.0, giro, inclinacion, cuello: 1.0, lado: 0.0, tamano: 1.0, campo: 80.0 };
            let (parecido, postura) = afinar(foto, &donde, cara, desde);
            if mejor.is_none_or(|m| parecido > m.parecido) {
                let diferencia = mirar(foto, &donde, &postura, Some(cara)).map_or(1.0, |v| cara.diferencia(&v) / brillo);
                mejor = Some(Aparicion { parecido, donde, postura, diferencia });
            }
        }
    }
    mejor
}

/// El brillo de la cara a ese tamaño.
fn dibujar(cara: &Cara, w: usize, h: usize) -> Vec<f32> {
    const FINO: usize = 3;
    let punto = |i: usize, n: usize| (i * LADO / (n * FINO)).min(LADO - 1);
    let mut datos = vec![0.0; w * h];
    for y in 0..h * FINO {
        for x in 0..w * FINO {
            let [r, g, b] = cara.colores[punto(y, h) * LADO + punto(x, w)];
            datos[(y / FINO) * w + x / FINO] += r.max(g).max(b) as f32;
        }
    }
    datos
}

/// De cada sitio se queda con el mejor, y solo con los mejores sitios.
fn sin_repetir(mut todos: Vec<Candidato>) -> Vec<Candidato> {
    todos.sort_by(|a, b| b.parecido.total_cmp(&a.parecido));
    let mut buenos: Vec<Candidato> = Vec::new();
    for c in todos {
        if buenos.iter().all(|b| (c.x - b.x).abs().max((c.y - b.y).abs()) > b.alto * 0.4) {
            buenos.push(c);
            if buenos.len() == CANDIDATOS {
                break;
            }
        }
    }
    buenos
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use crate::cabeza::pruebas::pintar;
    use crate::skin::pruebas::inventada;

    #[test]
    fn encuentra_una_cara_sin_nombre() {
        let cara = Cara::de_skin(&inventada(11)).unwrap();
        let mut foto = Foto::nueva(image::RgbImage::from_fn(1280, 720, |x, y| {
            image::Rgb([(x % 97) as u8, (y % 61) as u8 * 2, ((x + y) % 43) as u8 * 3])
        }));
        let donde = Hallazgo { parecido: 0.0, x: 700.0, y: 250.0, escala: 4.0, ancho: 0.0 };
        let postura =
            Postura { camara: 0.0, giro: 20.0, inclinacion: 5.0, cuello: 1.0, lado: 0.0, tamano: 1.0, campo: 78.0 };
        pintar(&mut foto, &donde, &cara, &postura);
        let mut buscador = Buscador::nuevo(&foto);
        let vista = buscador.cara(&foto, &cara).unwrap();
        assert!(vista.parecido > 0.9, "{vista:?}");
        assert!((vista.donde.x - 700.0).abs() < 25.0 && (vista.donde.y - 250.0).abs() < 25.0, "{vista:?}");
        let otra = Cara::de_skin(&inventada(12)).unwrap();
        assert!(buscador.cara(&foto, &otra).is_none_or(|v| v.parecido < 0.6));
    }
}
