# Prueba de punta a punta de CraftShots con el programa real.
#
# Monta launchers de mentira en una carpeta temporal, arranca la app
# apuntando a ellos y comprueba que junta las capturas, que recoge las
# nuevas, que detecta un "Minecraft" en marcha, que trae sin duplicar las
# capturas guardadas a mano en otra carpeta y que recuerda lo que hizo.
# No toca tus launchers, tu configuración ni tu inicio con Windows de verdad.
#
# Uso:  powershell -File herramientas\prueba-e2e.ps1 [-Exe ruta\craftshots.exe]
# Necesita Java en el PATH para la parte de detección de procesos. Esa parte
# solo se ejecuta si no hay otro CraftShots abierto, porque simula juegos en
# marcha que la app de verdad también vería.

param(
    [string]$Exe = (Join-Path $PSScriptRoot "..\target\debug\craftshots.exe"),
    [string]$Dir = (Join-Path $env:TEMP "craftshots-e2e")
)

$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing
$Exe = (Resolve-Path $Exe).Path
$script:fallos = 0

function Comprobar($condicion, $texto) {
    if ($condicion) { "OK     $texto" } else { "FALLO  $texto"; $script:fallos++ }
}

function Esperar([scriptblock]$condicion, [double]$segundos) {
    $fin = (Get-Date).AddSeconds($segundos)
    while ((Get-Date) -lt $fin) {
        if (& $condicion) { return $true }
        Start-Sleep -Milliseconds 200
    }
    return $false
}

# Escribe un PNG de verdad, de un color; con -Antigua le pone fecha de hace diez minutos.
function Nueva-Captura([string]$ruta, [int]$tono, [switch]$Antigua) {
    New-Item -ItemType Directory -Force (Split-Path $ruta) | Out-Null
    $mapa = New-Object System.Drawing.Bitmap 96, 54
    $lienzo = [System.Drawing.Graphics]::FromImage($mapa)
    $lienzo.Clear([System.Drawing.Color]::FromArgb(40, $tono, 255 - $tono))
    $lienzo.Dispose()
    $mapa.Save($ruta, [System.Drawing.Imaging.ImageFormat]::Png)
    $mapa.Dispose()
    if ($Antigua) { (Get-Item $ruta).LastWriteTime = (Get-Date).AddMinutes(-10) }
}

function En-Destino { @(Get-ChildItem -LiteralPath $destino -File -ErrorAction SilentlyContinue | ForEach-Object Name | Sort-Object) }

function Arrancar([string[]]$argumentos) {
    $anterior = @{ APPDATA = $env:APPDATA; LOCALAPPDATA = $env:LOCALAPPDATA; USERPROFILE = $env:USERPROFILE }
    try {
        $env:APPDATA = "$Dir\Roaming"; $env:LOCALAPPDATA = "$Dir\Local"; $env:USERPROFILE = "$Dir\home"
        # El registro de Windows no se puede desviar a una carpeta: que la app de prueba no lo toque.
        $env:CRAFTSHOTS_SIN_AUTOINICIO = '1'
        if ($argumentos) { Start-Process -FilePath $Exe -ArgumentList $argumentos -PassThru -WindowStyle Hidden }
        else { Start-Process -FilePath $Exe -PassThru -WindowStyle Hidden }
    } finally {
        $env:APPDATA = $anterior.APPDATA; $env:LOCALAPPDATA = $anterior.LOCALAPPDATA; $env:USERPROFILE = $anterior.USERPROFILE
        Remove-Item Env:\CRAFTSHOTS_SIN_AUTOINICIO -ErrorAction SilentlyContinue
    }
}

# Espera a que el proceso de fondo no tenga ninguna ventana abierta.
function Esperar-SinVentana {
    $nombre = Split-Path $Exe -Leaf
    Esperar { -not (Get-CimInstance Win32_Process -Filter "ParentProcessId=$($app.Id) AND Name='$nombre'") } 15
}

function Parar($proceso) {
    if ($proceso -and -not $proceso.HasExited) { & taskkill /PID $proceso.Id /T /F 2>$null | Out-Null }
}

# La app de prueba también vería un Minecraft de verdad y juntaría sus capturas
# en la carpeta temporal (copiándolas, sin tocar las originales).
$jugando = Get-CimInstance Win32_Process -Filter "Name='javaw.exe' OR Name='java.exe'" |
    Where-Object { $_.CommandLine -match '--gameDir|net\.minecraft|natives|prismlauncher|multimc' }
if ($jugando) { "AVISO  hay un Minecraft abierto: cierra el juego para pasar esta prueba"; exit 2 }

# ── Preparación ──────────────────────────────────────────────────────────
if (Test-Path $Dir) { Remove-Item -Recurse -Force $Dir }
foreach ($d in 'Roaming', 'Local', 'home') { New-Item -ItemType Directory -Force "$Dir\$d" | Out-Null }
$destino = "$Dir\Todas las capturas"
$config = "$Dir\Roaming\CraftShots"

$prism = "$Dir\Roaming\PrismLauncher\instances\Fabric 26.2"
New-Item -ItemType Directory -Force "$prism\minecraft" | Out-Null
Set-Content "$prism\instance.cfg" "name=Fabric 26.2"
Set-Content "$prism\minecraft\options.txt" "version:4671`nfov:0.0"
Nueva-Captura "$prism\minecraft\screenshots\2026-01-01_10.00.00.png" 10 -Antigua
Nueva-Captura "$prism\minecraft\screenshots\2026-01-02_10.00.00.png" 20 -Antigua
Nueva-Captura "$prism\minecraft\screenshots\2026-01-03_10.00.00.png" 30 -Antigua
$modrinth = "$Dir\Roaming\ModrinthApp\profiles\Granja"
Nueva-Captura "$modrinth\screenshots\2026-01-01_10.00.00.png" 200 -Antigua   # mismo nombre, otra imagen
Nueva-Captura "$modrinth\screenshots\2026-02-01_10.00.00.png" 210 -Antigua

$orden = @{ tipo = 'configurar'; destino = $destino; autoinicio = $false } | ConvertTo-Json -Compress
[IO.File]::WriteAllText("$Dir\ordenes.jsonl", $orden, (New-Object System.Text.UTF8Encoding($false)))
$env:CRAFTSHOTS_CAPTURA = "$Dir\ventana.png"
$env:CRAFTSHOTS_PRUEBA_ORDENES = "$Dir\ordenes.jsonl"

$app = $null; $javas = @()
# La versión anterior se llamaba CapturasMC y también detectaría los juegos de mentira.
$appReal = @(Get-Process -Name 'CraftShots', 'CapturasMC' -ErrorAction SilentlyContinue).Count -gt 0
try {
    # ── 1. Primer arranque: la ventana configura la carpeta y se junta todo ──
    "`n== Primer arranque =="
    $app = Arrancar @()
    Comprobar (Esperar { Test-Path "$Dir\ventana.png" } 30) "la ventana se abre, recibe el estado y manda la orden de configurar"
    Comprobar (Esperar { (En-Destino).Count -eq 5 } 10) "junta las 5 capturas que ya habia"
    $nombres = En-Destino
    Comprobar ($nombres -contains '2026-01-01_10.00.00.png') "conserva el nombre original"
    Comprobar (@($nombres | Where-Object { $_ -like '2026-01-01_10.00.00 (*).png' }).Count -eq 1) "dos capturas con el mismo nombre no se pisan: $($nombres -join ', ')"
    Copy-Item "$Dir\ventana.png" "$Dir\ventana-primer-arranque.png"

    # ── 2. Captura nueva con el juego abierto ──
    "`n== Captura nueva =="
    $nueva = "$prism\minecraft\screenshots\2026-12-09_14.32.05.png"
    Nueva-Captura "$Dir\tmp.png" 99
    $bytes = [IO.File]::ReadAllBytes("$Dir\tmp.png")
    [IO.File]::WriteAllBytes($nueva, $bytes[0..39])
    Start-Sleep -Milliseconds 1800
    Comprobar (-not (Test-Path "$destino\2026-12-09_14.32.05.png")) "una captura a medio escribir no se copia"
    [IO.File]::WriteAllBytes($nueva, $bytes)
    $t = [Diagnostics.Stopwatch]::StartNew()
    Comprobar (Esperar { Test-Path "$destino\2026-12-09_14.32.05.png" } 8) ("la captura terminada llega sola ({0:n1} s)" -f $t.Elapsed.TotalSeconds)
    Comprobar ((Get-FileHash "$destino\2026-12-09_14.32.05.png").Hash -eq (Get-FileHash $nueva).Hash) "la copia es identica al original"

    # ── 3. Detección de un Minecraft en marcha, en carpetas que ningún launcher conoce ──
    "`n== Deteccion con el juego en marcha =="
    $java = Get-Command java -ErrorAction SilentlyContinue
    if ($appReal) {
        # Los procesos de mentira se parecen a un Minecraft de verdad: la app
        # instalada también los detectaría y copiaría sus capturas de prueba.
        "AVISO  hay un CraftShots de verdad en marcha: se omite la deteccion de procesos (cierralo desde la bandeja para probarla)"
    } elseif ($java) {
        New-Item -ItemType Directory -Force "$Dir\java" | Out-Null
        Set-Content "$Dir\java\Dormir.java" 'public class Dormir { public static void main(String[] a) throws Exception { Thread.sleep(45000); } }'
        $porCwd = "$Dir\Portable\juego"; $porArg = "$Dir\Otro disco\mc"; $porNativos = "$Dir\MultiMC\instances\pack"
        foreach ($d in $porCwd, $porArg, "$porNativos\.minecraft", "$porNativos\natives") { New-Item -ItemType Directory -Force $d | Out-Null }
        Set-Content "$porCwd\options.txt" "version:4671`nfov:0.0"
        Set-Content "$porNativos\.minecraft\options.txt" "version:4671`nfov:0.0"
        $javas += Start-Process java -ArgumentList "`"$Dir\java\Dormir.java`"" -WorkingDirectory $porCwd -PassThru -WindowStyle Hidden
        $javas += Start-Process java -ArgumentList "`"$Dir\java\Dormir.java`"", '--gameDir', "`"$porArg`"" -WorkingDirectory "$Dir\java" -PassThru -WindowStyle Hidden
        $javas += Start-Process java -ArgumentList "`"-Djava.library.path=$porNativos\natives`"", "`"$Dir\java\Dormir.java`"" -WorkingDirectory "$Dir\java" -PassThru -WindowStyle Hidden
        $extras = { @((Get-Content -Raw "$config\config.json" | ConvertFrom-Json).fuentes_extra) }
        Comprobar (Esperar { (& $extras).Count -ge 3 } 25) "detecta las tres instancias en marcha"
        $carpetas = @((& $extras) | ForEach-Object { $_.carpeta })
        Comprobar ($carpetas -contains "$porCwd\screenshots") "por el directorio de trabajo"
        Comprobar ($carpetas -contains "$porArg\screenshots") "por el argumento --gameDir"
        Comprobar ($carpetas -contains "$porNativos\.minecraft\screenshots") "por la carpeta natives (como Prism y MultiMC)"
        # La carpeta screenshots aún no existía: se crea con la primera captura.
        Nueva-Captura "$porCwd\screenshots\2026-12-09_15.00.00.png" 120
        Comprobar (Esperar { Test-Path "$destino\2026-12-09_15.00.00.png" } 15) "recoge la primera captura de una instancia recien detectada"
    } else {
        "AVISO  java no esta en el PATH: se omite la deteccion de procesos"
    }

    # ── 4. Abrir la app por segunda vez no crea otra copia ──
    "`n== Segunda apertura =="
    Remove-Item "$Dir\ventana.png" -ErrorAction SilentlyContinue
    $segunda = Arrancar @()
    Comprobar ($segunda.WaitForExit(5000)) "la segunda copia termina sola"
    Comprobar (Esperar { Test-Path "$Dir\ventana.png" } 30) "y la primera vuelve a mostrar la ventana"

    # ── 5. Traer las capturas que se guardaban a mano en otra carpeta ──
    "`n== Traer capturas guardadas a mano =="
    $mano = "$Dir\Escritorio\copias a mano"
    New-Item -ItemType Directory -Force "$mano\viejas" | Out-Null
    Copy-Item "$prism\minecraft\screenshots\2026-01-01_10.00.00.png" "$mano\2026-01-01_10.00.00.png"   # ya esta, mismo nombre
    Copy-Item "$prism\minecraft\screenshots\2026-01-03_10.00.00.png" "$mano\mi base.png"               # ya esta, otro nombre
    Nueva-Captura "$mano\2025-05-05_12.00.00.png" 77                                                    # nueva
    Nueva-Captura "$mano\viejas\2025-05-06_12.00.00.png" 78                                             # nueva, en subcarpeta
    Nueva-Captura "$mano\2026-02-01_10.00.00.png" 79                                                    # mismo nombre, otra imagen
    $antes = (En-Destino).Count
    $sin_bom = New-Object System.Text.UTF8Encoding($false)

    Comprobar (Esperar-SinVentana) "la ventana anterior ya se cerro"
    [IO.File]::WriteAllText("$Dir\ordenes.jsonl", (@{ tipo = 'revisar'; ruta = $mano } | ConvertTo-Json -Compress), $sin_bom)
    Remove-Item "$Dir\ventana.png" -ErrorAction SilentlyContinue
    (Arrancar @()).WaitForExit(5000) | Out-Null
    Comprobar (Esperar { Test-Path "$Dir\ventana.png" } 30) "la ventana pide revisar la carpeta"
    Copy-Item "$Dir\ventana.png" "$Dir\ventana-revision.png"
    Comprobar ((En-Destino).Count -eq $antes) "revisar no copia nada"

    Comprobar (Esperar-SinVentana) "la ventana de la revision ya se cerro"
    [IO.File]::WriteAllText("$Dir\ordenes.jsonl", (@{ tipo = 'traer' } | ConvertTo-Json -Compress), $sin_bom)
    Remove-Item "$Dir\ventana.png" -ErrorAction SilentlyContinue
    (Arrancar @()).WaitForExit(5000) | Out-Null
    Comprobar (Esperar { (En-Destino).Count -eq $antes + 3 } 15) "al confirmar trae solo las 3 que faltaban (de 5)"
    $nombres = En-Destino
    Comprobar ($nombres -contains '2025-05-05_12.00.00.png' -and $nombres -contains '2025-05-06_12.00.00.png') "incluye la de la subcarpeta"
    Comprobar ($nombres -contains '2026-02-01_10.00.00 (copias a mano).png') "mismo nombre y otra imagen: se guarda aparte, sin pisar"
    Comprobar (-not ($nombres -contains 'mi base.png')) "una copia con otro nombre no se duplica"
    Comprobar (@(Get-ChildItem -LiteralPath $mano -Recurse -File).Count -eq 5) "la carpeta de origen queda como estaba"
    Comprobar (Esperar { Test-Path "$Dir\ventana.png" } 30) "la ventana muestra el resumen"
    Copy-Item "$Dir\ventana.png" "$Dir\ventana-traida.png"
    [IO.File]::WriteAllText("$Dir\ordenes.jsonl", $orden, $sin_bom)

    # ── 6. Con la app cerrada ──
    "`n== App cerrada y vuelta a abrir =="
    Start-Sleep -Seconds 3   # deja que guarde el registro
    Parar $app
    Comprobar (Test-Path "$config\importadas.json") "guarda el registro de lo ya juntado"
    Remove-Item "$destino\2026-01-02_10.00.00.png"
    Nueva-Captura "$modrinth\screenshots\2026-12-09_16.00.00.png" 180 -Antigua
    Remove-Item Env:\CRAFTSHOTS_CAPTURA, Env:\CRAFTSHOTS_PRUEBA_ORDENES
    $app = Arrancar @('--oculto')
    Comprobar (Esperar { Test-Path "$destino\2026-12-09_16.00.00.png" } 12) "al volver recoge lo que se saco con la app cerrada"
    Start-Sleep -Seconds 2
    Comprobar (-not (Test-Path "$destino\2026-01-02_10.00.00.png")) "una captura borrada de la carpeta comun no vuelve"
    Comprobar (-not (Get-Process craftshots -ErrorAction SilentlyContinue | Where-Object { $_.Id -ne $app.Id -and $_.StartTime -gt (Get-Date).AddSeconds(-20) })) "con --oculto no abre ventana"
} finally {
    Parar $app
    foreach ($j in $javas) { Parar $j }
    Remove-Item Env:\CRAFTSHOTS_CAPTURA, Env:\CRAFTSHOTS_PRUEBA_ORDENES -ErrorAction SilentlyContinue
}

"`n== Carpeta comun =="
En-Destino | ForEach-Object { "  $_" }
"`n== Bitacora de la app =="
Get-Content "$config\actividad.log" -Encoding UTF8 -ErrorAction SilentlyContinue | ForEach-Object { "  $_" }
"`nResultado: " + $(if ($script:fallos -eq 0) { "todo bien" } else { "$($script:fallos) fallos" })
exit $script:fallos
