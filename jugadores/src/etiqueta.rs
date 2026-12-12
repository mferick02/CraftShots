//! Busca un nombre escrito sobre la cabeza de un jugador.
//!
//! El juego dibuja esos nombres siempre de frente a la cámara y con la misma
//! letra; solo cambian el sitio y el tamaño. Por eso basta con comparar el
//! nombre dibujado, a cada tamaño posible, con todas las posiciones de la
//! captura, y quedarse con los parecidos muy altos.

use rustfft::num_complex::Complex32;
use serde::{Deserialize, Serialize};

use crate::fft::{Transformada, medida_comoda};
use crate::foto::{Foto, Plano};
use crate::letra::{ALTO, Dibujo, Letra};

/// Parecido mínimo (de 0 a 1) para dar un nombre por encontrado.
pub const UMBRAL: f32 = 0.67;
/// Veces que se reduce la foto a la mitad: cada vez se buscan nombres el doble de grandes.
const NIVELES: usize = 4;
/// Tamaños que se prueban en cada nivel, de 1 a 2 píxeles por punto de letra.
const TAMANOS: usize = 18;
/// Puntos de letra de un renglón al siguiente en los textos del juego.
const RENGLON: isize = 9;
/// Por debajo de este contraste no se distingue nada.
const CONTRASTE_MINIMO: f32 = 4.0;

/// Un nombre encontrado en una captura.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Hallazgo {
    pub parecido: f32,
    /// Esquina de arriba a la izquierda del texto, en píxeles de la captura.
    pub x: f32,
    pub y: f32,
    /// Píxeles de la captura por cada punto de la letra.
    pub escala: f32,
    /// Ancho del texto, en puntos de letra.
    pub ancho: f32,
}

/// La foto a un tamaño, lista para comparar recuadros con todas sus posiciones.
pub(crate) struct Nivel {
    pub reduccion: f32,
    ancho: usize,
    alto: usize,
    transformada: Transformada,
    espectro: Vec<Complex32>,
    /// Sumas acumuladas del brillo y de su cuadrado, para la media y el contraste de cualquier recuadro.
    suma: Vec<f64>,
    cuadrados: Vec<f64>,
}

/// Una captura preparada para buscar en ella uno o varios nombres.
pub struct Buscador {
    brillo: Plano,
    pub(crate) niveles: Vec<Nivel>,
    pub(crate) plantilla: Vec<Complex32>,
}

impl Buscador {
    pub fn nuevo(foto: &Foto) -> Buscador {
        let brillo = foto.brillo();
        let mut niveles = vec![Nivel::nuevo(&brillo, 1.0)];
        let mut plano = brillo.mitad();
        while niveles.len() < NIVELES && plano.ancho >= 32 && plano.alto >= 32 {
            niveles.push(Nivel::nuevo(&plano, (1 << niveles.len()) as f32));
            plano = plano.mitad();
        }
        let mayor = niveles.iter().map(|n| n.espectro.len()).max().unwrap_or(0);
        Buscador { brillo, niveles, plantilla: vec![Complex32::default(); mayor] }
    }

    /// Los sitios donde ese nombre flota sobre alguien, sin contar el chat ni
    /// otros textos de la pantalla.
    pub fn sobre_cabezas(&mut self, letra: &Letra, nombre: &str) -> Vec<Hallazgo> {
        let Some(dibujo) = letra.escribir(nombre) else { return Vec::new() };
        let mut hallazgos = self.buscar(letra, nombre);
        hallazgos.retain(|h| !es_interfaz(&self.brillo, letra, &dibujo, h) && !entre_renglones(&self.brillo, h));
        hallazgos
    }

    /// Los sitios de la captura donde está escrito ese nombre, del más claro al más dudoso.
    pub fn buscar(&mut self, letra: &Letra, nombre: &str) -> Vec<Hallazgo> {
        let Some(dibujo) = letra.escribir(nombre) else { return Vec::new() };
        let mut hallazgos = Vec::new();
        for nivel in &mut self.niveles {
            for t in 0..TAMANOS {
                let escala = 2f32.powf(t as f32 / TAMANOS as f32);
                nivel.comparar(&dibujo, escala, &mut self.plantilla, &mut hallazgos);
            }
        }
        sin_repetir(hallazgos)
    }
}

impl Nivel {
    fn nuevo(plano: &Plano, reduccion: f32) -> Nivel {
        let mut transformada = Transformada::nueva(medida_comoda(plano.ancho), medida_comoda(plano.alto));
        let mut espectro = vec![Complex32::default(); transformada.medida_espectro()];
        transformada.directa(&plano.datos, plano.ancho, &mut espectro);
        let acumular = |f: fn(f64) -> f64| {
            let w = plano.ancho + 1;
            let mut s = vec![0.0; w * (plano.alto + 1)];
            for y in 0..plano.alto {
                let mut fila = 0.0;
                for x in 0..plano.ancho {
                    fila += f(plano.datos[y * plano.ancho + x] as f64);
                    s[(y + 1) * w + x + 1] = s[y * w + x + 1] + fila;
                }
            }
            s
        };
        Nivel {
            reduccion,
            ancho: plano.ancho,
            alto: plano.alto,
            espectro,
            suma: acumular(|v| v),
            cuadrados: acumular(|v| v * v),
            transformada,
        }
    }

    fn comparar(&mut self, dibujo: &Dibujo, escala: f32, trabajo: &mut [Complex32], hallazgos: &mut Vec<Hallazgo>) {
        let (plantilla, w, h) = agrandar(dibujo, escala);
        let reduccion = self.reduccion;
        self.correlacionar(plantilla, (w, h), UMBRAL, trabajo, |parecido, x, y| {
            hallazgos.push(Hallazgo {
                parecido,
                x: (x as f32 + escala) * reduccion,
                y: (y as f32 + escala) * reduccion,
                escala: escala * reduccion,
                ancho: dibujo.ancho as f32,
            });
        });
    }

    /// Compara la plantilla con todas las posiciones de la foto y avisa de
    /// las que se parecen al menos `umbral` (de 0 a 1), sin contar el brillo.
    pub fn correlacionar(
        &mut self,
        mut plantilla: Vec<f32>,
        (w, h): (usize, usize),
        umbral: f32,
        trabajo: &mut [Complex32],
        mut hallado: impl FnMut(f32, usize, usize),
    ) {
        if w >= self.ancho || h >= self.alto {
            return;
        }
        let n = (w * h) as f32;
        let media = plantilla.iter().sum::<f32>() / n;
        plantilla.iter_mut().for_each(|v| *v -= media);
        let norma = plantilla.iter().map(|v| v * v).sum::<f32>().sqrt();
        if norma <= 0.0 {
            return;
        }

        let trabajo = &mut trabajo[..self.espectro.len()];
        self.transformada.directa(&plantilla, w, trabajo);
        for (t, e) in trabajo.iter_mut().zip(&self.espectro) {
            *t = e * t.conj();
        }
        let (utiles_x, utiles_y) = (self.ancho - w + 1, self.alto - h + 1);
        let total = (self.transformada.ancho * self.transformada.alto) as f32;
        let paso = self.ancho + 1;
        let (suma, cuadrados) = (&self.suma, &self.cuadrados);
        let minimo = n * CONTRASTE_MINIMO;
        self.transformada.inversa(trabajo, utiles_y, |y, fila| {
            let (a, b) = (y * paso, (y + h) * paso);
            let caja = |s: &[f64], x: usize| s[b + x + w] - s[b + x] - s[a + x + w] + s[a + x];
            for (x, v) in fila[..utiles_x].iter().enumerate() {
                let v = v / (total * norma);
                // Casi todo se descarta aquí, sin calcular el contraste de la zona.
                if v < umbral * minimo.sqrt() {
                    continue;
                }
                let s = caja(suma, x);
                let varianza = (caja(cuadrados, x) - s * s / n as f64) as f32;
                let parecido = v / varianza.max(minimo).sqrt();
                if parecido >= umbral {
                    hallado(parecido, x, y);
                }
            }
        });
    }
}

/// Distingue el nombre que flota sobre un jugador del que está escrito en el
/// chat, el minimapa o una lista: esos llevan sombra, o el texto sigue a los lados.
fn es_interfaz(brillo: &Plano, letra: &Letra, dibujo: &Dibujo, h: &Hallazgo) -> bool {
    let ancho = dibujo.ancho as isize;
    let alto = ALTO as isize;
    let pintado = |x: isize, y: isize| {
        (0..ancho).contains(&x) && (0..alto).contains(&y) && dibujo.puntos[(y * ancho + x) as usize]
    };
    let punto = |x: isize, y: isize| {
        punto_de_letra(brillo, h.x + x as f32 * h.escala, h.y + y as f32 * h.escala, h.escala)
    };

    // Brillo de las letras, de donde caería su sombra y del fondo al otro lado.
    let (mut letras, mut sombra, mut fondo) = (Media::default(), Media::default(), Media::default());
    for y in -1..=alto {
        for x in -1..=ancho {
            let Some(v) = punto(x, y) else { continue };
            if pintado(x, y) {
                letras.sumar(v);
            } else if pintado(x - 1, y - 1) {
                sombra.sumar(v);
            } else if pintado(x + 1, y - 1) || pintado(x - 1, y + 1) {
                fondo.sumar(v);
            }
        }
    }
    let contraste = (letras.valor() - fondo.valor()).max(1.0);
    let con_sombra = (sombra.valor() - fondo.valor()) / contraste;

    // «<nombre>», como en el chat.
    let abre = letra.escribir("<").is_some_and(|signo| {
        let (mut dentro, mut fuera) = (Media::default(), Media::default());
        for y in 0..alto {
            for x in 0..signo.ancho as isize {
                let Some(v) = punto(x - signo.ancho as isize - 1, y) else { continue };
                let parte = if signo.puntos[(y * signo.ancho as isize + x) as usize] { &mut dentro } else { &mut fuera };
                parte.sumar(v);
            }
        }
        (dentro.valor() - fuera.valor()) / contraste > 0.5
    });

    let (x, y) = (h.x / brillo.ancho as f32, h.y / brillo.alto as f32);
    let zona_del_chat = x < 0.4 && y > 0.45;
    let rotulo_pequeno = h.escala < 1.6 && con_sombra > 0.15;
    let muy_a_la_izquierda = x < 0.1 && y > 0.3;
    let mas_texto = |desde: isize, hasta: isize| {
        let mut m = Media::default();
        (0..alto).flat_map(|y| (desde..hasta).map(move |x| (x, y))).filter_map(|(x, y)| punto(x, y)).for_each(|v| m.sumar(v));
        m.desviacion() / contraste > 0.25
    };
    abre || rotulo_pequeno
        || muy_a_la_izquierda && con_sombra.abs() > 0.1
        || zona_del_chat && (con_sombra.abs() > 0.1 || mas_texto(ancho + 1, ancho + 12) || mas_texto(-10, -1))
}

/// Si tiene otros renglones de texto justo encima o debajo, como en la lista
/// de jugadores, el marcador o la pantalla de F3. Un nombre que flota está solo.
fn entre_renglones(brillo: &Plano, h: &Hallazgo) -> bool {
    // La interfaz nunca es más grande que esto; más de cerca, es un nombre.
    let mayor = (brillo.ancho as f32 / 320.0).min(brillo.alto as f32 / 240.0).floor().max(1.0);
    if h.escala > mayor + 0.2 {
        return false;
    }
    // Un solo píxel por punto: con la media, los bordes parecerían tonos intermedios.
    let fila = |y: isize| -> Vec<f32> {
        let (izquierda, py) = (h.x + 0.5 * h.escala, h.y + (y as f32 + 0.5) * h.escala);
        let punto = |x: usize| {
            let px = izquierda + x as f32 * h.escala;
            let dentro = px >= 0.0 && py >= 0.0 && px < brillo.ancho as f32 && py < brillo.alto as f32;
            dentro.then(|| brillo.datos[py as usize * brillo.ancho + px as usize])
        };
        (0..h.ancho as usize).filter_map(punto).collect()
    };
    // Los puntos de un renglón, su fondo y cuánto destacan sobre él las letras.
    let renglon = |n: isize, claros: f32| {
        let puntos: Vec<f32> = (0..ALTO as isize).flat_map(|y| fila(n * RENGLON + y)).collect();
        if puntos.len() < h.ancho as usize * ALTO {
            return None; // se sale de la captura
        }
        let mut orden = puntos.clone();
        orden.sort_by(f32::total_cmp);
        let valor = |parte: f32| orden[(orden.len() as f32 * parte) as usize];
        Some((puntos, valor(0.3), (valor(claros) - valor(0.3)).max(1.0)))
    };
    let Some((.., destaca)) = renglon(0, 0.9) else { return false };
    let (mut renglones, mut separados) = (0, 0);
    for n in [-2, -1, 1, 2] {
        let Some((puntos, fondo, fuerza)) = renglon(n, 0.93) else { continue };
        // En un texto casi todo es letra o fondo, sin tonos intermedios.
        let parte = |de: f32, a: f32| {
            let dentro = puntos.iter().filter(|v| (de..a).contains(&((*v - fondo) / fuerza))).count();
            dentro as f32 / puntos.len() as f32
        };
        let es_texto = (0.09..0.42).contains(&parte(0.6, f32::INFINITY))
            && parte(0.3, 0.6) <= 0.04
            && (0.85..1.25).contains(&(fuerza / destaca));
        if es_texto {
            let hueco = fila(n * RENGLON - 1).into_iter().fold(f32::MIN, f32::max);
            renglones += 1;
            separados += ((hueco - fondo).abs() / fuerza <= 0.1) as usize;
        }
    }
    separados > 0 || renglones > 1
}

/// Brillo del centro de un punto de letra. `None` si se sale de la captura.
fn punto_de_letra(brillo: &Plano, x: f32, y: f32, lado: f32) -> Option<f32> {
    let tramo = |v: f32, hasta: usize| {
        let a = (v + lado * 0.2).round();
        let b = (v + lado * 0.8).round().max(a + 1.0);
        (a >= 0.0 && b <= hasta as f32).then_some(a as usize..b as usize)
    };
    let (columnas, filas) = (tramo(x, brillo.ancho)?, tramo(y, brillo.alto)?);
    let n = (columnas.len() * filas.len()) as f32;
    Some(filas.map(|y| brillo.datos[y * brillo.ancho..][columnas.clone()].iter().sum::<f32>()).sum::<f32>() / n)
}

#[derive(Default)]
struct Media {
    n: f32,
    suma: f32,
    cuadrados: f32,
}

impl Media {
    fn sumar(&mut self, v: f32) {
        self.n += 1.0;
        self.suma += v;
        self.cuadrados += v * v;
    }

    fn valor(&self) -> f32 {
        self.suma / self.n.max(1.0)
    }

    fn desviacion(&self) -> f32 {
        (self.cuadrados / self.n.max(1.0) - self.valor().powi(2)).max(0.0).sqrt()
    }
}

/// El dibujo con un punto de margen, a `escala` píxeles por punto: cada píxel
/// vale la parte de él que cubre la letra.
fn agrandar(dibujo: &Dibujo, escala: f32) -> (Vec<f32>, usize, usize) {
    let (pw, ph) = (dibujo.ancho + 2, ALTO + 2);
    let (w, h) = ((pw as f32 * escala).round() as usize, (ph as f32 * escala).round() as usize);
    let reparto = |salida: usize, puntos: usize| -> Vec<Vec<(usize, f32)>> {
        let paso = puntos as f32 / salida as f32;
        (0..salida)
            .map(|i| {
                let (a, b) = (i as f32 * paso, (i + 1) as f32 * paso);
                (a as usize..(b.ceil() as usize).min(puntos))
                    .map(|p| (p, ((p + 1) as f32).min(b) - (p as f32).max(a)))
                    .map(|(p, parte)| (p, parte / paso))
                    .collect()
            })
            .collect()
    };
    let (columnas, filas) = (reparto(w, pw), reparto(h, ph));
    let punto = |x: usize, y: usize| {
        let dentro = (1..=dibujo.ancho).contains(&x) && (1..=ALTO).contains(&y);
        (dentro && dibujo.puntos[(y - 1) * dibujo.ancho + x - 1]) as u8 as f32
    };
    let mut datos = Vec::with_capacity(w * h);
    for fila in &filas {
        for columna in &columnas {
            let v = fila.iter().flat_map(|(y, b)| columna.iter().map(move |(x, a)| (x, y, a * b)));
            datos.push(v.map(|(x, y, parte)| punto(*x, *y) * parte).sum());
        }
    }
    (datos, w, h)
}

/// De cada sitio se queda con el mejor parecido.
fn sin_repetir(mut todos: Vec<Hallazgo>) -> Vec<Hallazgo> {
    todos.sort_by(|a, b| b.parecido.total_cmp(&a.parecido));
    let mut buenos: Vec<Hallazgo> = Vec::new();
    for h in todos {
        let lejos = |b: &Hallazgo| {
            let (ancho, alto) = (b.ancho * b.escala, ALTO as f32 * b.escala);
            (h.x - b.x).abs() > ancho * 0.5 || (h.y - b.y).abs() > alto
        };
        if buenos.iter().all(lejos) {
            buenos.push(h);
        }
    }
    buenos
}

#[cfg(test)]
mod pruebas {
    use super::*;

    /// Una captura gris con renglones de letras inventadas a partir de `y`, a tres píxeles por punto.
    fn con_renglones(renglones: usize) -> (Plano, Hallazgo) {
        let (ancho, alto, escala) = (960, 720, 3);
        let mut plano = Plano { ancho, alto, datos: vec![60.0; ancho * alto] };
        let (x0, y0) = (300, 300);
        for n in 0..renglones {
            for (x, y) in (0..40).flat_map(|x| (0..7).map(move |y| (x, y))) {
                if (x * 7 + y * 5 + n * 3) % 4 != 0 {
                    continue;
                }
                for (i, j) in (0..escala).flat_map(|i| (0..escala).map(move |j| (i, j))) {
                    let (px, py) = (x0 + x * escala + i, y0 + (y + n * RENGLON as usize) * escala + j);
                    plano.datos[py * ancho + px] = 230.0;
                }
            }
        }
        (plano, Hallazgo { parecido: 0.9, x: x0 as f32, y: y0 as f32, escala: escala as f32, ancho: 40.0 })
    }

    #[test]
    fn un_nombre_en_una_lista_no_flota_sobre_nadie() {
        let (solo, h) = con_renglones(1);
        assert!(!entre_renglones(&solo, &h));
        let (lista, h) = con_renglones(4);
        assert!(entre_renglones(&lista, &h), "el primero de la lista");
        let segundo = Hallazgo { y: h.y + 27.0, ..h };
        assert!(entre_renglones(&lista, &segundo));
        // Con letras más grandes que las de la interfaz no puede ser una lista.
        let mut grande = con_renglones(4).0;
        (grande.ancho, grande.alto) = (640, 1080);
        assert!(!entre_renglones(&grande, &h));
    }
}
