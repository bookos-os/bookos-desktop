#!/usr/bin/python3 -I
"""Guarda pruebas de cada cuelgue de la GPU Intel (xe).

xe conserva un único volcado y descarta los siguientes hasta que alguien lo
libera o pasa una hora. El 22/12/2026 el de XWayland de las 02:26 ocupó el hueco
y se perdieron los dos de Rocket League. Aquí se copia y se libera al momento.

  capturar DISPOSITIVO   lo lanza udev al aparecer un devcoredump
  medir                  métricas de los últimos minutos, solo en memoria
"""

import glob
import gzip
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import time

GT = Path("/sys/class/drm/card1/device/tile0/gt0")
MAX_CAPTURAS = 20
FILAS_POR_ARCHIVO = 900
# Lista cerrada: el entorno de los juegos de Epic lleva credenciales.
VARIABLES = re.compile(rb"^(INTEL|MESA|ANV|PROTON|DXVK|VKD3D|WINE_?D3D)_\w+=")
CONTROLADORES = re.compile(r"libgallium|libvulkan_intel|libEGL_mesa|wined3d|dxvk|d3d1[12]\.|winewayland|winex11")


def leer(ruta):
    try:
        return Path(ruta).read_text().strip()
    except OSError as error:
        return f"error:{error.errno}"


def salida(*orden):
    r = subprocess.run(orden, capture_output=True, text=True, timeout=20)
    return r.stdout + r.stderr


def proceso(pid):
    base = Path("/proc") / pid
    try:
        entorno = [v.decode(errors="replace") for v in (base / "environ").read_bytes().split(b"\0") if VARIABLES.match(v)]
        mapas = {l.split()[-1] for l in (base / "maps").read_text().splitlines() if CONTROLADORES.search(l)}
    except OSError as error:
        return f"PID {pid}: ya no existe ({error})\n"
    return "\n".join([f"PID {pid}: {leer(base / 'comm')}", *sorted(entorno), *sorted(mapas), ""])


def capturar(dispositivo):
    base = Path(os.environ["STATE_DIRECTORY"])
    destino = base / time.strftime("%Y%m%d-%H%M%S")
    destino.mkdir(mode=0o750)
    datos = Path(dispositivo) / "data"
    with open(datos, "rb") as origen, gzip.open(destino / "volcado.txt.gz", "wb", 6) as copia:
        shutil.copyfileobj(origen, copia, 1 << 20)
    # Se libera solo después de cerrar la copia: escribir en `data` borra el volcado.
    datos.write_bytes(b"0")

    kernel = salida("journalctl", "-k", "-b", "--since", "-15min", "-o", "short-iso-precise", "--no-pager")
    (destino / "kernel.log").write_text(kernel)
    pids = dict.fromkeys(re.findall(r"Timedout job: .* in .* \[(\d+)\]", kernel))
    (destino / "procesos.txt").write_text("\n".join(proceso(p) for p in pids))
    (destino / "sistema.txt").write_text(
        salida("uname", "-r")
        + salida("rpm", "-qa", "mesa-*-drivers", "intel-gpu-firmware", "xorg-x11-server-Xwayland")
        + leer("/proc/cmdline") + "\n"
        + salida("uptime")
        + leer("/proc/meminfo") + "\n"
        + leer("/proc/pressure/memory") + "\n"
    )
    for medida in glob.glob("/run/bookos-gpu/metricas*.csv"):
        shutil.copy(medida, destino)
    # Son nombres de fecha, así que el orden alfabético es el cronológico.
    for vieja in sorted(d for d in base.iterdir() if re.fullmatch(r"\d{8}-\d{6}", d.name))[:-MAX_CAPTURAS]:
        shutil.rmtree(vieja)
    print(f"cuelgue de GPU guardado en {destino}", flush=True)


def hay_juego():
    return any(leer(c) == "wineserver" for c in glob.glob("/proc/[0-9]*/comm"))


def medir():
    actual = Path(os.environ["RUNTIME_DIRECTORY"]) / "metricas.csv"
    zona = next(z for z in glob.glob("/sys/class/thermal/thermal_zone*") if leer(f"{z}/type") == "x86_pkg_temp")
    energia = "/sys/class/powercap/intel-rapl:0/energy_uj"
    while True:
        # Leer act_freq despierta la GPU; sin un juego gastaría batería para nada.
        if not hay_juego():
            time.sleep(15)
            continue
        with open(actual, "w") as f:
            f.write("hora,mhz_real,mhz_pedida,limite,temp_mC,energia_uJ,mem_disponible_kB,psi_mem,rc6_ms\n")
            for _ in range(FILAS_POR_ARCHIVO):
                memoria = re.search(r"MemAvailable:\s+(\d+)", leer("/proc/meminfo"))[1]
                fila = [
                    time.strftime("%H:%M:%S"), leer(GT / "freq0/act_freq"), leer(GT / "freq0/cur_freq"),
                    leer(GT / "freq0/throttle/reasons").replace(",", " "), leer(f"{zona}/temp"), leer(energia), memoria,
                    leer("/proc/pressure/memory").split()[1], leer(GT / "gtidle/idle_residency_ms"),
                ]
                f.write(",".join(fila) + "\n")
                f.flush()
                time.sleep(1)
        actual.replace(actual.with_name("metricas-anterior.csv"))


match sys.argv[1:]:
    case ["capturar", dispositivo]:
        capturar(dispositivo)
    case ["medir"]:
        medir()
    case _:
        sys.exit(__doc__)
