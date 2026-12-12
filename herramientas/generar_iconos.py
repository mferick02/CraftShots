"""Dibuja el icono de CraftShots y lo guarda en los formatos que usa la app.

Uso:  python herramientas/generar_iconos.py
Necesita Pillow. Escribe en app/iconos/.
"""

from pathlib import Path

from PIL import Image, ImageDraw

LADO = 1024
SALIDA = Path(__file__).resolve().parent.parent / "app" / "iconos"

VERDE_CLARO = (76, 175, 80)
VERDE_OSCURO = (27, 94, 32)
BLANCO = (255, 255, 255)
CIELO = (187, 222, 251)
MONTE = (46, 125, 50)
MONTE_SOMBRA = (27, 94, 32)
SOL = (255, 202, 40)


def fondo() -> Image.Image:
    """Cuadrado redondeado con degradado vertical."""
    degradado = Image.new("RGBA", (LADO, LADO))
    pix = degradado.load()
    for y in range(LADO):
        t = y / (LADO - 1)
        color = tuple(round(a + (b - a) * t) for a, b in zip(VERDE_CLARO, VERDE_OSCURO)) + (255,)
        for x in range(LADO):
            pix[x, y] = color
    mascara = Image.new("L", (LADO, LADO), 0)
    ImageDraw.Draw(mascara).rounded_rectangle((0, 0, LADO - 1, LADO - 1), radius=220, fill=255)
    degradado.putalpha(mascara)
    return degradado


def foto(opacidad: int, con_paisaje: bool) -> Image.Image:
    """Una foto: marco blanco y, si se pide, un paisaje de bloques dentro."""
    capa = Image.new("RGBA", (LADO, LADO), (0, 0, 0, 0))
    d = ImageDraw.Draw(capa)
    x0, y0, x1, y1 = 212, 292, 812, 732
    d.rounded_rectangle((x0, y0, x1, y1), radius=56, fill=BLANCO + (opacidad,))
    if con_paisaje:
        m = 44  # grosor del marco
        ix0, iy0, ix1, iy1 = x0 + m, y0 + m, x1 - m, y1 - m
        d.rounded_rectangle((ix0, iy0, ix1, iy1), radius=20, fill=CIELO + (255,))
        # Sol cuadrado.
        d.rectangle((ix1 - 150, iy0 + 44, ix1 - 62, iy0 + 132), fill=SOL + (255,))
        # Monte escalonado, hecho de bloques.
        paso = (ix1 - ix0) // 8
        alturas = [1, 2, 3, 4, 3, 2, 2, 1]
        for i, h in enumerate(alturas):
            bx0 = ix0 + i * paso
            bx1 = ix1 if i == len(alturas) - 1 else bx0 + paso
            by0 = iy1 - h * paso * 0.62
            color = MONTE if i < 4 else MONTE_SOMBRA
            d.rectangle((bx0, by0, bx1, iy1), fill=color + (255,))
        # Vuelve a redondear las esquinas inferiores del paisaje.
        recorte = Image.new("L", (LADO, LADO), 0)
        ImageDraw.Draw(recorte).rounded_rectangle((ix0, iy0, ix1, iy1), radius=20, fill=255)
        marco = Image.new("L", (LADO, LADO), 0)
        ImageDraw.Draw(marco).rounded_rectangle((x0, y0, x1, y1), radius=56, fill=255)
        ImageDraw.Draw(marco).rectangle((ix0, iy0, ix1, iy1), fill=0)
        alfa = Image.composite(Image.new("L", (LADO, LADO), 255), Image.new("L", (LADO, LADO), 0), recorte)
        alfa = Image.composite(Image.new("L", (LADO, LADO), 255), alfa, marco)
        capa.putalpha(alfa)
    return capa


def icono() -> Image.Image:
    img = fondo()
    # Dos fotos detrás, giradas: la idea es "juntar".
    for angulo, opacidad in ((-13, 110), (9, 170)):
        atras = foto(opacidad, con_paisaje=False).rotate(angulo, resample=Image.BICUBIC, center=(512, 512))
        img = Image.alpha_composite(img, atras)
    return Image.alpha_composite(img, foto(255, con_paisaje=True))


def main() -> None:
    SALIDA.mkdir(parents=True, exist_ok=True)
    maestro = icono()
    tamanos = [16, 20, 24, 32, 40, 48, 64, 128, 256]
    versiones = {t: maestro.resize((t, t), Image.LANCZOS) for t in tamanos}

    versiones[256].save(SALIDA / "icono.png")
    versiones[256].save(
        SALIDA / "icono.ico",
        format="ICO",
        sizes=[(t, t) for t in tamanos],
        append_images=[versiones[t] for t in tamanos if t != 256],
        bitmap_format="bmp",
    )
    # Píxeles RGBA sin cabecera, para cargarlos en la app sin decodificar nada.
    for t in (32, 128):
        (SALIDA / f"icono_{t}.rgba").write_bytes(versiones[t].tobytes())
    print("Iconos escritos en", SALIDA)


if __name__ == "__main__":
    main()
