# CraftShots

Junta en una sola carpeta las capturas de pantalla de todas tus instancias de
Minecraft, sin mods y sin tener que decirle dónde está cada instancia, y te las
enseña en una galería.

## Cómo se usa

1. Abre `dist\CraftShots.exe` (es un solo archivo; puedes moverlo a donde quieras).
2. La primera vez muestra las instancias que encontró y te pregunta en qué
   carpeta juntar las capturas. Pulsa **Juntar capturas**.
3. Listo. Queda un icono en la bandeja del sistema (junto al reloj) y cada
   captura nueva aparece en esa carpeta al cabo de un segundo.

Clic en el icono: abre la ventana. Clic derecho: abrir la carpeta de capturas o salir.

## La ventana

Se abre maximizada; con F11 pasa a pantalla completa. Tiene cinco pestañas:

- **Galería**: todas las capturas de la carpeta común, por meses y de la más
  nueva a la más antigua. Un clic abre el visor.
- **Jugadores**: en qué capturas sale cada persona (ver más abajo).
- **Instancias**: las que encontró, agrupadas por launcher, con un interruptor
  para dejar de juntar las de alguna.
- **Importar**: para capturas que guardabas a mano en otra carpeta.
- **Ajustes**: carpeta de capturas, inicio con Windows y cómo se guardan.

En el visor:

| Acción | Cómo |
| --- | --- |
| Pasar de captura | ← y →, o las flechas de los lados |
| Acercar y alejar | rueda del ratón o los botones; doble clic para verla a tamaño real |
| Mover la imagen | arrastrar, cuando está acercada |
| Eliminar | Supr o el botón **Eliminar** |
| Deshacer lo eliminado | Ctrl+Z o **Deshacer** en el aviso |
| Copiar la imagen | Ctrl+C |
| Pantalla completa | F11 |
| Volver a la galería | Esc |

Eliminar manda la captura a la papelera de Windows. Solo quita la copia de la
carpeta común: la original de la instancia se queda donde estaba, salvo que
uses «Mover en vez de copiar», porque entonces no hay otra.

## Jugadores

Añade a alguien por su nombre de Minecraft y la app busca en qué capturas sale:

1. **Por el nombre sobre la cabeza.** Lo lee con la letra del propio juego, así
   que funciona con la letra normal de Minecraft, no con paquetes que la cambien.
2. **Por la skin.** Debajo de ese nombre mira la cara y la busca entre las skins
   que el juego ya guardó en tu equipo. Si es una que esa persona no tenía,
   pregunta «¿Esta skin también es de…?». Con un **Sí** se junta a las demás:
   cada persona puede tener todas las skins que haya usado.
3. **Por la cara, sin nombre.** Con las skins confirmadas busca también en las
   capturas donde no se lee el nombre, y pregunta antes de añadirlas.

Para no depender de lo que deduzca, en la página de cada jugador está **Añadir
skin…**: eliges el PNG de la skin (64×64) y se usa tal cual. Hace falta para las
skins que el juego ya no guarda.

En el visor, abierto desde un jugador, **No sale…** quita esa captura de las suyas.

Límites: con casco o de espaldas no se reconoce la skin (el nombre sí), y una
skin con la cara casi lisa no se propone nunca, porque se parece a cualquiera.
Un nombre corto se puede confundir a veces con otro texto de la pantalla (la de
F3, una lista borrosa): para eso está **No sale…**.
La primera vez tarda un buen rato con muchas capturas; va en segundo plano, a
baja prioridad y solo con la ventana abierta, y sigue donde se quedó. Ninguna
captura sale de tu equipo.

## Cómo encuentra las instancias

- **Launchers conocidos**: carpeta global `.minecraft` (y los perfiles con
  carpeta propia), Prism Launcher, MultiMC, PolyMC, Modrinth App, CurseForge,
  Lunar Client, ATLauncher, GDLauncher, Technic, FTB App y Minecraft Bedrock.
  Las instancias nuevas aparecen solas.
- **Juego en marcha**: cada pocos segundos mira si hay un Minecraft Java abierto
  y de dónde saca su carpeta (`--gameDir`, la carpeta `natives` o el directorio
  de trabajo). Así detecta instancias de launchers que no conoce o que están en
  otro disco: basta con abrir el juego una vez con la app en marcha.
- **A mano**: **Añadir a mano…**, en Instancias, para lo que no caiga en los dos casos anteriores.

## Capturas que guardabas a mano en otra carpeta

Si antes ibas copiando capturas a una carpeta tuya, la pestaña **Importar** las
pasa a la carpeta común de una vez:

1. Eliges la carpeta (cuenta también sus subcarpetas).
2. La app la revisa sin copiar nada y te dice cuántas capturas son nuevas y
   cuántas ya tienes. Compara el contenido de las imágenes, así que reconoce
   una captura repetida aunque le hayas cambiado el nombre.
3. Al confirmar, copia solo las que faltan.

Tu carpeta no se toca: cuando termina, todo lo que había en ella está en la
carpeta común y puedes borrarla tú. Si una captura nueva se llama igual que
otra distinta que ya estaba, se guarda con el nombre de tu carpeta añadido.

## Qué hace con los archivos

- **Copia** las capturas; los originales se quedan en su instancia. En el mismo
  disco usa enlaces duros, que no ocupan espacio extra. Si la carpeta común está
  en OneDrive hace copias reales (y OneDrive las subirá a la nube).
- Conserva el nombre de Minecraft (`2026-12-09_14.32.05.png`). Si dos instancias
  tienen una captura con el mismo nombre, a la segunda le añade el nombre de la
  instancia. Las de Bedrock reciben la fecha como nombre.
- Recuerda lo que ya juntó: si borras una captura, desde el visor o desde la
  carpeta, no vuelve a copiarse.
- Opciones: mover en vez de copiar, añadir siempre el nombre de la instancia,
  iniciar con Windows.

La configuración, el registro de lo juntado, los jugadores (`jugadores.json` y
la carpeta `skins`) y una bitácora (`actividad.log`) están en
`%APPDATA%\CraftShots`. `skins-vistas.bin` es un resumen que se rehace solo. Para desinstalar: desmarca «Iniciar con
Windows», sal desde la bandeja y borra el `.exe` y esa carpeta.

## Si usabas Capturas MC

CraftShots es el nuevo nombre de Capturas MC. Cierra la versión anterior desde
su icono de la bandeja y abre `CraftShots.exe`: la primera vez copia tu
configuración y el registro de lo ya juntado desde `%APPDATA%\CapturasMC`, así
que sigue con la misma carpeta y no repite capturas. Si tenías activado el
inicio con Windows, pasa a abrir la versión nueva. Después puedes borrar
`CapturasMC.exe` y su carpeta de `%APPDATA%`.

## Código

- `nucleo/`: toda la lógica, sin interfaz (descubrir carpetas, vigilar, copiar).
- `jugadores/`: reconocer nombres y skins en las capturas. No usa nada de Windows.
- `app/`: el programa. Un proceso de fondo con el icono de la bandeja y, solo
  mientras está abierta, la ventana (egui, en `app/src/ventana/`) como proceso
  aparte.

```powershell
cargo test --workspace
cargo build --release -p craftshots
powershell -File herramientas\prueba-e2e.ps1 -Exe target\release\craftshots.exe
```

La última línea es una prueba de punta a punta con launchers de mentira en una
carpeta temporal; no toca tus instancias, tu configuración ni tu inicio con
Windows. Con un Minecraft abierto no empieza. Si tienes CraftShots abierto, se salta la parte que simula un juego
en marcha, porque la app de verdad también lo detectaría.

Dos modos de solo lectura, que no copian nada: `craftshots.exe --diagnostico`
escribe qué carpetas ve en este equipo, y `craftshots.exe --revisar <carpeta>`
cuántas capturas de esa carpeta faltan en la carpeta común.

Compila con Rust `windows-gnu` (sin Visual Studio). Para incrustar el icono
hace falta `windres` en el `PATH` (viene con MinGW o Strawberry Perl).
