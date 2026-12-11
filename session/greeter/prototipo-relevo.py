#!/usr/bin/env python3
"""Prueba del relevo gráfico con el greeter real y una cuenta ficticia."""

import json
import os
from pathlib import Path
import shlex
import signal
import socket
import struct
import subprocess
import sys
import tempfile
import time


RAIZ = Path(__file__).resolve().parents[2]
BINARIOS = RAIZ / "target/debug"
FONDO_PREDETERMINADO = Path(
    "/usr/share/wallpapers/BookOS/0.7/Wallpapers-0.7/Dark/albera_dark.png"
)
LONGITUD = struct.Struct("=I")
GUION = """espera 1600
captura
escribir incorrecta
tecla intro
espera 800
captura
escribir bookui
tecla intro
espera 2200
captura
espera 2500
fin
"""


def autenticar(canal):
    # El socket privado solo sirve la cuenta ficticia. Las órdenes recibidas
    # se verifican para la prueba y nunca se ejecutan.
    rechazado = False
    aceptado = False
    with canal.makefile("rb") as flujo:
        while cabecera := flujo.read(LONGITUD.size):
            pedido = json.loads(flujo.read(LONGITUD.unpack(cabecera)[0]))
            respuesta = {"type": "success"}
            match pedido["type"]:
                case "cancel_session":
                    aceptado = False
                case "create_session":
                    if pedido["username"] != "prueba":
                        raise RuntimeError("el prototipo solo admite la cuenta ficticia")
                    respuesta = {
                        "type": "auth_message", "auth_message_type": "secret",
                        "auth_message": "Contraseña de prueba:",
                    }
                case "post_auth_message_response":
                    time.sleep(0.35)
                    aceptado = pedido["response"] == "bookui"
                    if not aceptado:
                        rechazado = True
                        respuesta = {
                            "type": "error", "error_type": "auth_error",
                            "description": "Contraseña de prueba incorrecta",
                        }
                        print("rechazo simulado", flush=True)
                case "start_session":
                    if not (rechazado and aceptado and pedido["cmd"] == ["/usr/bin/true"]):
                        raise RuntimeError("falta el reintento sin devolver el foco a mano")
                    print("acceso simulado confirmado tras el reintento", flush=True)
                case _:
                    raise RuntimeError("petición ajena a la prueba")
            datos = json.dumps(respuesta).encode()
            canal.sendall(LONGITUD.pack(len(datos)) + datos)
            if pedido["type"] == "start_session":
                return
    raise RuntimeError("el greeter salió sin completar el relevo")


def cliente(carpeta):
    ruta_socket = carpeta / "greetd.sock"
    with socket.socket(socket.AF_UNIX) as escucha:
        escucha.bind(str(ruta_socket))
        escucha.listen(1)
        escucha.settimeout(10)
        greeter = subprocess.Popen(
            [BINARIOS / "bookos-greeter", "--prototipo-relevo", "--session", "/usr/bin/true"],
            env={**os.environ, "BOOKOS_PROTO_RELEVO_SOCKET": str(ruta_socket)},
        )
        ruta_registro = carpeta / "grabacion.log"
        bruto = carpeta / "relevo-bruto.mp4"
        with ruta_registro.open("w") as registro:
            grabacion = subprocess.Popen(
                ["wf-recorder", "--no-dmabuf", "-D", "-c", "libopenh264",
                 "-p", "b=4000000", "-x", "yuv420p", "-F", "scale=960:-2",
                 "-f", str(bruto)],
                stdout=registro, stderr=subprocess.STDOUT,
            )
            try:
                conectado, _ = escucha.accept()
                with conectado:
                    conectado.settimeout(18)
                    autenticar(conectado)
                if greeter.wait(timeout=3):
                    raise RuntimeError("falló el greeter de prueba")
                # Deja que se presenten las barras y que el grabador reciba esos fotogramas.
                time.sleep(3)
            finally:
                if greeter.poll() is None:
                    greeter.terminate()
                    greeter.wait(timeout=3)
                if grabacion.poll() is None:
                    grabacion.send_signal(signal.SIGINT)
                    grabacion.wait(timeout=5)
        if not bruto.is_file():
            raise RuntimeError("wf-recorder no dejó el vídeo de la prueba")
        (carpeta / "relevo-verificado").touch()


def principal():
    if len(sys.argv) == 3 and sys.argv[1] == "--cliente":
        cliente(Path(sys.argv[2]))
        return

    # Exigir un anfitrión Wayland evita que BookUI elija el backend KMS por accidente.
    anfitrion = Path(os.environ["XDG_RUNTIME_DIR"]) / os.environ["WAYLAND_DISPLAY"]
    if not anfitrion.is_socket():
        raise RuntimeError("ejecuta la prueba desde una sesión Wayland")
    fondo = Path(os.environ.get("BOOKOS_PROTO_RELEVO_FONDO", FONDO_PREDETERMINADO)).resolve()
    if not fondo.is_file():
        raise RuntimeError("indica un PNG en BOOKOS_PROTO_RELEVO_FONDO")
    carpeta = Path(tempfile.mkdtemp(prefix="bookos-relevo-"))
    (carpeta / "runtime").mkdir(mode=0o700)
    for subdir in ("config/bookos", "datos", "estado", "cache", "fotos", "escritorio"):
        (carpeta / subdir).mkdir(parents=True)
    (carpeta / "config/bookos/panel.conf").write_text(
        f"escala = 2\nfondo = {fondo}\nfondo_encaje = rellenar\n", encoding="utf-8"
    )
    (carpeta / "guion").write_text(GUION, encoding="utf-8")
    lanzador = carpeta / "cliente"
    orden = shlex.join([sys.executable, __file__, "--cliente", str(carpeta)])
    lanzador.write_text(f"#!/bin/sh\nexec {orden}\n", encoding="utf-8")
    lanzador.chmod(0o700)
    entorno = {
        **os.environ,
        "WAYLAND_DISPLAY": str(anfitrion),
        "XDG_RUNTIME_DIR": str(carpeta / "runtime"),
        "XDG_CONFIG_HOME": str(carpeta / "config"),
        "XDG_DATA_HOME": str(carpeta / "datos"),
        "XDG_STATE_HOME": str(carpeta / "estado"),
        "XDG_CACHE_HOME": str(carpeta / "cache"),
        "XDG_PICTURES_DIR": str(carpeta / "fotos"),
        "BOOKOS_ESCRITORIO": str(carpeta / "escritorio"),
        "BOOKOS_INPUT_SELFTEST": "1",
        "BOOKOS_SELFTEST_GUION": str(carpeta / "guion"),
        "BOOKOS_PROTO_RELEVO": "1",
        "BOOKOS_PROTO_RELEVO_FONDO": str(fondo),
        "PIPEWIRE_RUNTIME_DIR": "/nonexistent",
        "RUST_LOG": "bookos_comp=info",
    }
    print(carpeta, flush=True)
    with (carpeta / "sesion.log").open("w") as registro:
        subprocess.run(
            ["dbus-run-session", "--", BINARIOS / "bookos-comp", lanzador], env=entorno,
            stdout=registro, stderr=subprocess.STDOUT, timeout=35, check=False,
        )
    if not (carpeta / "relevo-verificado").exists():
        raise RuntimeError("no se completó el relevo simulado; consulta sesion.log")
    registro = (carpeta / "sesion.log").read_text(encoding="utf-8", errors="replace")
    if "relevo visual: el mismo compositor presenta las barras" not in registro:
        raise RuntimeError("el compositor no presentó las barras tras cerrar el greeter")

    # La codificación puede durar más que la sesión anidada. Hazla tras cerrarla.
    # Si wf-recorder giró los píxeles ya orientados por el backend, se deshace aquí.
    filtros = (carpeta / "grabacion.log").read_text(encoding="utf-8", errors="replace")
    giro = ["-vf", "vflip"] if any(
        "vflip" in linea for linea in filtros.splitlines()
        if linea.startswith("Using video filter:")
    ) else []
    subprocess.run(
        ["ffmpeg", "-n", "-v", "error", "-i", carpeta / "relevo-bruto.mp4", *giro,
         "-fps_mode", "passthrough", "-c:v", "libvpx-vp9", "-crf", "20", "-b:v", "0",
         "-cpu-used", "4", "-an", carpeta / "relevo.webm"],
        check=True,
    )


if __name__ == "__main__":
    principal()
