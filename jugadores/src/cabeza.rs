//! Averigua qué cara tiene la cabeza que hay debajo de un nombre.
//!
//! El nombre dice dónde está la cabeza y a qué distancia. Solo falta saber
//! hacia dónde mira: se prueban posturas, se leen los colores que tendría
//! cada punto de la cara en esa postura y se comparan con los de la skin.
//!
//! Solo se usa la cara. El resto de la cabeza suele ser pelo liso, que se
//! parece al de miles de skins, y lo que deja ver un casco es tan poco que
//! encaja con cualquiera.

use crate::etiqueta::Hallazgo;
use crate::foto::Foto;
use crate::skin::{Cara, LADO, PUNTOS};

/// Bloques por punto de letra y por punto de skin, en el tamaño al que el juego dibuja a los jugadores.
const BLOQUE_LETRA: f32 = 0.025;
const BLOQUE_SKIN: f32 = 0.9375 / 16.0;
/// Del nombre al cuello, en bloques.
const HASTA_EL_CUELLO: f32 = 2.3 - 24.0 * BLOQUE_SKIN;
/// Por debajo de esto, la cara está demasiado de lado para reconocerla.
const CARA_VISIBLE: f32 = 0.35;
/// Lo que sobresale la capa exterior, en puntos de skin.
const CAPA_EXTERIOR: f32 = 0.5;

/// Los colores leídos en la foto para cada punto de la cara.
pub type Vista = [[f32; 3]; PUNTOS];

/// Cómo está colocada la cabeza respecto a la cámara. Los ángulos, en grados.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Postura {
    /// Cuánto mira la cámara hacia abajo.
    pub camara: f32,
    /// Giro de la cabeza: 0 si mira hacia la cámara, 90 hacia la derecha de la foto.
    pub giro: f32,
    /// Cuánto mira la cabeza hacia abajo.
    pub inclinacion: f32,
    /// Distancia del nombre al cuello, en veces la normal (cambia al agacharse o sentarse).
    pub cuello: f32,
    /// Corrección del sitio, en puntos de skin, y del tamaño.
    pub lado: f32,
    pub tamano: f32,
    /// Campo de visión del juego: el normal es 70 y mucha gente juega con 90.
    pub campo: f32,
}

type V3 = [f32; 3];

fn combinar(partes: [(f32, V3); 3]) -> V3 {
    std::array::from_fn(|i| partes.iter().map(|(k, v)| k * v[i]).sum())
}

fn escalar(a: V3, b: V3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// La cabeza colocada en la escena, vista desde la cámara.
struct Escena {
    cuello: V3,
    /// Ejes de la cabeza: derecha de quien mira, arriba y delante, por punto de skin.
    ejes: [V3; 3],
    focal: f32,
    centro: (f32, f32),
}

impl Escena {
    fn nueva(foto: &Foto, nombre: &Hallazgo, p: &Postura) -> Escena {
        let focal = foto.alto as f32 / 2.0 / (p.campo.to_radians() / 2.0).tan();
        let centro = (foto.ancho as f32 / 2.0, foto.alto as f32 / 2.0);
        let fondo = focal * BLOQUE_LETRA / nombre.escala;
        let ancla = [
            (nombre.x + nombre.ancho * nombre.escala / 2.0 - centro.0) * fondo / focal,
            (nombre.y - centro.1) * fondo / focal,
            fondo,
        ];
        let (sc, cc) = p.camara.to_radians().sin_cos();
        let (arriba, adelante, derecha) = ([0.0, -cc, -sc], [0.0, -sc, cc], [1.0, 0.0, 0.0]);
        let (sg, cg) = p.giro.to_radians().sin_cos();
        let (si, ci) = p.inclinacion.to_radians().sin_cos();
        let mirada = combinar([(-cg, adelante), (sg, derecha), (0.0, arriba)]);
        let lado = combinar([(cg, derecha), (sg, adelante), (0.0, arriba)]);
        let k = BLOQUE_SKIN * p.tamano;
        let ejes = [
            lado.map(|v| v * k),
            combinar([(si * k, mirada), (ci * k, arriba), (0.0, lado)]),
            combinar([(ci * k, mirada), (-si * k, arriba), (0.0, lado)]),
        ];
        let cuello = combinar([(1.0, ancla), (-HASTA_EL_CUELLO * p.cuello, arriba), (p.lado * BLOQUE_SKIN, derecha)]);
        Escena { cuello, ejes, focal, centro }
    }

    /// Sitio en la escena de un punto de la cabeza: derecha, arriba desde el cuello y hacia delante.
    fn punto(&self, p: V3) -> V3 {
        let q = combinar([(p[0], self.ejes[0]), (p[1], self.ejes[1]), (p[2], self.ejes[2])]);
        std::array::from_fn(|i| self.cuello[i] + q[i])
    }

    fn en_la_foto(&self, p: V3) -> Option<(f32, f32)> {
        let q = self.punto(p);
        (q[2] > 0.05).then(|| (self.centro.0 + q[0] * self.focal / q[2], self.centro.1 + q[1] * self.focal / q[2]))
    }

    /// Cuánto se ve la cara: 1 de frente, 0 de perfil.
    fn cara_visible(&self) -> f32 {
        let (centro, normal) = (self.punto([0.0, 4.0, 4.0]), self.ejes[2]);
        -escalar(normal, centro) / (escalar(normal, normal) * escalar(centro, centro)).sqrt()
    }
}

/// Lee en la foto los colores de la cara en esa postura. `None` si no se ve o se sale de la foto.
pub fn mirar(foto: &Foto, nombre: &Hallazgo, postura: &Postura, cara: Option<&Cara>) -> Option<Vista> {
    let escena = Escena::nueva(foto, nombre, postura);
    if escena.cara_visible() < CARA_VISIBLE {
        return None;
    }
    let mut vista = [[0.0; 3]; PUNTOS];
    for (i, color) in vista.iter_mut().enumerate() {
        let capa = cara.map_or(CAPA_EXTERIOR / 2.0, |c| (c.sobresale >> i & 1) as f32 * CAPA_EXTERIOR);
        let k = 1.0 + capa / 4.0;
        let (u, v) = ((i % LADO) as f32 - 3.5, 3.5 - (i / LADO) as f32);
        let (x, y) = escena.en_la_foto([u * k, v * k + 4.0, 4.0 * k])?;
        *color = foto.color(x, y)?;
    }
    Some(vista)
}

/// Parecido entre dos caras, de 0 a 1.
///
/// La luz cambia el brillo, así que se compara el dibujo y no el brillo. La
/// mitad de la nota quita el brillo medio (cuenta el tono) y la otra mitad, la
/// media de cada canal (cuenta solo el dibujo, aunque la luz sea de color).
pub fn parecido(a: &Vista, b: &Vista) -> f32 {
    let (mut sa, mut sb) = ([0.0f32; 3], [0.0f32; 3]);
    let (mut saa, mut sbb, mut sab) = ([0.0f32; 3], [0.0f32; 3], [0.0f32; 3]);
    for (p, q) in a.iter().zip(b) {
        for c in 0..3 {
            sa[c] += p[c];
            sb[c] += q[c];
            saa[c] += p[c] * p[c];
            sbb[c] += q[c] * q[c];
            sab[c] += p[c] * q[c];
        }
    }
    let n = PUNTOS as f32;
    let suma = |v: [f32; 3]| v.iter().sum::<f32>();
    let cuadrado = |xy: f32, xx: f32, yy: f32| if xy > 0.0 && xx > 1.0 && yy > 1.0 { xy * xy / (xx * yy) } else { 0.0 };
    let color = cuadrado(
        suma(sab) - suma(sa) * suma(sb) / (3.0 * n),
        suma(saa) - suma(sa).powi(2) / (3.0 * n),
        suma(sbb) - suma(sb).powi(2) / (3.0 * n),
    );
    let por_canal = |xy: [f32; 3], x: [f32; 3], y: [f32; 3]| (0..3).map(|c| xy[c] - x[c] * y[c] / n).sum::<f32>();
    let (da, db) = (por_canal(saa, sa, sa), por_canal(sbb, sb, sb));
    // Una cara sin contraste (muy oscura o lejana) no dice nada.
    if da < n * 12.0 {
        return 0.0;
    }
    (color + cuadrado(por_canal(sab, sa, sb), da, db)) / 2.0
}

/// Posturas de partida en las que se ve la cara.
pub fn posturas() -> Vec<Postura> {
    let mut lista = Vec::new();
    for camara in [-30.0, 0.0, 30.0] {
        for inclinacion in [-45.0, -30.0, -15.0, 0.0, 15.0, 30.0, 45.0] {
            for g in -7..=7 {
                for (cuello, campo) in [(0.95, 75.0), (1.03, 75.0), (1.11, 75.0), (0.95, 92.0), (1.03, 92.0)] {
                    let giro = g as f32 * 10.0;
                    lista.push(Postura { camara, giro, inclinacion, cuello, lado: 0.0, tamano: 1.0, campo });
                }
            }
        }
    }
    lista
}

/// Afina una postura hasta que la skin encaje lo mejor posible.
pub fn afinar(foto: &Foto, nombre: &Hallazgo, cara: &Cara, desde: Postura) -> (f32, Postura) {
    let suya = cara.vista();
    let medir = |p: &Postura| mirar(foto, nombre, p, Some(cara)).map_or(0.0, |v| parecido(&v, &suya));
    let (mut mejor, mut postura) = (medir(&desde), desde);
    let mut paso = 1.0;
    while paso > 0.12 {
        let antes = mejor;
        for eje in 0..7 {
            for signo in [1.0, -1.0] {
                let mut p = postura;
                let d = signo * paso;
                match eje {
                    0 => p.giro += d * 8.0,
                    1 => p.inclinacion += d * 8.0,
                    2 => p.camara += d * 8.0,
                    3 => p.cuello += d * 0.06,
                    4 => p.lado += d * 0.6,
                    5 => p.tamano += d * 0.04,
                    _ => p.campo += d * 8.0,
                }
                if !(0.85..=1.2).contains(&p.cuello)
                    || !(0.93..=1.07).contains(&p.tamano)
                    || !(65.0..=110.0).contains(&p.campo)
                    || p.lado.abs() > 1.5
                    || p.camara.abs() > 75.0
                    || p.inclinacion.abs() > 75.0
                {
                    continue;
                }
                let v = medir(&p);
                if v > mejor {
                    (mejor, postura) = (v, p);
                }
            }
        }
        if mejor - antes < 0.002 {
            paso *= 0.5;
        }
    }
    (mejor, postura)
}

#[cfg(test)]
pub mod pruebas {
    use super::*;
    use crate::skin::pruebas::inventada;

    /// Pinta una cabeza debajo de donde estaría el nombre, vista en esa postura.
    pub fn pintar(foto: &mut Foto, nombre: &Hallazgo, cara: &Cara, postura: &Postura) {
        let escena = Escena::nueva(foto, nombre, postura);
        for i in 0..LADO * LADO * 400 {
            // Muchos puntos por cada punto de la cara, para no dejar huecos.
            let (u, v) = ((i % 160) as f32 / 20.0, (i / 160) as f32 / 20.0);
            let color = cara.colores[v as usize * LADO + u as usize];
            let (x, y) = escena.en_la_foto([u - 4.0, 8.0 - v, 4.0]).unwrap();
            let k = (y.round() as usize * foto.ancho + x.round() as usize) * 3;
            for c in 0..3 {
                foto.rgb[k + c] = (color[c] as f32 * 0.6) as u8;
            }
        }
    }

    #[test]
    fn encuentra_la_postura_de_una_cabeza() {
        let cara = Cara::de_skin(&inventada(7)).unwrap();
        let mut foto = Foto::nueva(image::RgbImage::from_pixel(1280, 720, image::Rgb([90; 3])));
        let nombre = Hallazgo { parecido: 1.0, x: 560.0, y: 200.0, escala: 5.0, ancho: 36.0 };
        let real = Postura { camara: 8.0, giro: 24.0, inclinacion: 12.0, cuello: 1.0, lado: 0.0, tamano: 1.0, campo: 78.0 };
        pintar(&mut foto, &nombre, &cara, &real);
        let (parecido, _) = posturas()
            .into_iter()
            .map(|p| afinar(&foto, &nombre, &cara, p))
            .max_by(|a, b| a.0.total_cmp(&b.0))
            .unwrap();
        assert!(parecido > 0.95, "{parecido}");
        let otra = Cara::de_skin(&inventada(8)).unwrap();
        assert!(afinar(&foto, &nombre, &otra, real).0 < 0.5);
    }
}
