#!/usr/bin/env python3
"""Demonio privilegiado de bloqueo hardware de cámara para BookOS.

En el Samsung Galaxy Book5 Pro (`SAM0430:00`), la tecla `Fn+F11` hace que el
driver `samsung-galaxybook` emita un evento ACPI `0x6f` por netlink
(`acpi_event`) y un interruptor en memoria (`SW_CAMERA_LENS_COVER`), pero no
corta el hardware de la cámara (`intel_ipu7` + `ov02e10` + `INT3472`).

Este servicio corre como `root`, escucha exclusivamente eventos originados en el
kernel (`nl_pid == 0`), y al bloquear:
1. Drena y libera procesos/enlaces que estén usando `/dev/video*` o `/dev/media*`.
2. Desvincula el puente de captura (`intel_ipu7.isys.40`) y el sensor I2C
   (`i2c-OVTI02E1:00`) en orden estricto —sin desvincular el PCI `intel-ipu7`
   padre para conservar `D3hot`/S0ix—, o dispositivos `uvcvideo` USB.
3. Persiste el estado en `/var/lib/bookos-camara/` y vigila `udev`/suspensión
   para impedir que la cámara vuelva a levantarse hasta pulsar `Fn+F11` de nuevo.

Su interfaz D-Bus (`org.bookos.Camara`) es estrictamente de solo lectura: ningún
proceso sin privilegios puede desbloquear la cámara.
"""

from __future__ import annotations

from dataclasses import asdict, dataclass
import json
import os
from pathlib import Path
import pwd
import signal
import socket
import struct
import subprocess
import sys
import tempfile
import time

try:
    import gi

    gi.require_version("Gio", "2.0")
    gi.require_version("GLib", "2.0")
    from gi.repository import Gio, GLib
except Exception:  # pragma: no cover - permite importar la lógica pura sin PyGObject
    Gio = None  # type: ignore[assignment]
    GLib = None  # type: ignore[assignment]


DEBOUNCE_S = 0.25

NETLINK_GENERIC = 16
NETLINK_KOBJECT_UEVENT = 15
SOL_NETLINK = 270
NETLINK_ADD_MEMBERSHIP = 1
GENL_ID_CTRL = 0x10
CTRL_CMD_GETFAMILY = 3
CTRL_ATTR_FAMILY_NAME = 2
CTRL_ATTR_MCAST_GROUPS = 7
CTRL_ATTR_MCAST_GRP_NAME = 1
CTRL_ATTR_MCAST_GRP_ID = 2
NLM_F_REQUEST = 1
NLA_TYPE_MASK = 0x3FFF
ACPI_GENL_CMD_EVENT = 1
ACPI_GENL_ATTR_EVENT = 1
ACPI_GENL_EVENT_LEN = 44
EVENTO_CAMARA_ACPI = 0x6F

INPUT_EVENT_FMT = "@llHHi"
INPUT_EVENT_SIZE = struct.calcsize(INPUT_EVENT_FMT)
EV_SW = 5
SW_CAMERA_LENS_COVER = 9
NOMBRE_TAPA_CAMARA = "Samsung Galaxy Book Camera Lens Cover"

ESTADO_RUN_PATH = Path("/run/bookos-camara/estado")
STATE_DIR = Path("/var/lib/bookos-camara")
BLOQUEADA_PATH = STATE_DIR / "bloqueada"
OBJETIVOS_PATH = STATE_DIR / "objetivos.json"
SYSFS_ROOT = Path("/sys")
PROC_ROOT = Path("/proc")
RUTA_BLOCK_RECORDING = Path(
    "class/firmware-attributes/samsung-galaxybook/attributes/block_recording/current_value"
)

BUS_CAMARA = "org.bookos.Camara"
OBJ_CAMARA = "/org/bookos/Camara"
IFACE_CAMARA = "org.bookos.Camara"

INTROSPECCION_XML = """
<node>
  <interface name="org.bookos.Camara">
    <method name="Estado">
      <arg name="bloqueada" type="b" direction="out"/>
      <arg name="detalle" type="s" direction="out"/>
    </method>
    <property name="Bloqueada" type="b" access="read"/>
    <signal name="EstadoCambiado">
      <arg name="bloqueada" type="b"/>
    </signal>
  </interface>
</node>
"""

PREFIJOS_SENSORES_I2C = (
    "i2c-OVTI",
    "i2c-OV",
    "i2c-INT",
    "i2c-SONY",
    "i2c-IMX",
    "i2c-HI",
    "i2c-GC",
    "i2c-HM",
)
MAPA_MODALIAS_SENSOR = {
    "OVTI02E1": "ov02e10",
    "OVTI02C1": "ov02c10",
    "OVTI01A0": "ov01a10",
    "OVTI2740": "ov2740",
    "OVTI5675": "ov5675",
    "INT3537": "hi556",
}
DAEMONS_CAMARA = ("wireplumber", "pipewire", "pipewire-media-session", "v4l2-relayd")


@dataclass(frozen=True)
class ObjetivoHardware:
    bus: str
    driver: str
    device: str
    rol: str  # "bridge" | "sensor" | "usb_iface" | "pci"
    usb_parent: str | None = None

    def to_dict(self) -> dict[str, str | None]:
        return asdict(self)

    @classmethod
    def from_dict(cls, data: dict[str, object]) -> ObjetivoHardware | None:
        bus = data.get("bus")
        driver = data.get("driver")
        device = data.get("device")
        rol = data.get("rol")
        usb_parent = data.get("usb_parent")
        if (
            isinstance(bus, str)
            and isinstance(driver, str)
            and isinstance(device, str)
            and isinstance(rol, str)
            and (usb_parent is None or isinstance(usb_parent, str))
            and bus
            and device
            and rol in {"bridge", "sensor", "usb_iface", "pci"}
        ):
            return cls(
                bus=bus,
                driver=driver,
                device=device,
                rol=rol,
                usb_parent=usb_parent,
            )
        return None


def _log(msg: str) -> None:
    print(f"[bookos-camara] {msg}", flush=True)


def escribir_atomico(ruta: Path, contenido: str, modo: int = 0o600) -> None:
    ruta.parent.mkdir(parents=True, exist_ok=True)
    if ruta.parent == STATE_DIR:
        os.chmod(ruta.parent, 0o700)
    fd, tmp_str = tempfile.mkstemp(prefix=".camara-", dir=str(ruta.parent))
    tmp = Path(tmp_str)
    try:
        os.chmod(fd, modo)
        with os.fdopen(fd, "w", encoding="utf-8") as f:
            f.write(contenido)
        os.replace(tmp, ruta)
    except Exception:
        tmp.unlink(missing_ok=True)
        raise


def iterar_nlas(buf: bytes):
    pos = 0
    total = len(buf)
    while pos + 4 <= total:
        nla_len, nla_type = struct.unpack_from("<HH", buf, pos)
        nla_type &= NLA_TYPE_MASK
        if nla_len < 4 or pos + nla_len > total:
            return
        yield nla_type, buf[pos + 4 : pos + nla_len]
        paso = (nla_len + 3) & ~3
        if paso == 0:
            return
        pos += paso


def extraer_grupo_multicast_acpi(msg: bytes) -> int | None:
    if len(msg) < 20:
        return None
    nlmsg_len = struct.unpack_from("<I", msg, 0)[0]
    if nlmsg_len < 20 or nlmsg_len > len(msg):
        return None
    for tipo, valor in iterar_nlas(msg[20:nlmsg_len]):
        if tipo != CTRL_ATTR_MCAST_GROUPS:
            continue
        for _, grupo in iterar_nlas(valor):
            nombre: str | None = None
            group_id: int | None = None
            for campo, dato in iterar_nlas(grupo):
                if campo == CTRL_ATTR_MCAST_GRP_NAME:
                    nombre_bytes = dato.split(b"\x00", 1)[0]
                    try:
                        nombre = nombre_bytes.decode("utf-8")
                    except UnicodeDecodeError:
                        nombre = None
                elif campo == CTRL_ATTR_MCAST_GRP_ID and len(dato) >= 4:
                    group_id = struct.unpack_from("<I", dato, 0)[0]
            if nombre == "acpi_mc_group" and group_id is not None:
                return group_id
    return None


def parsear_eventos_acpi_camara(buf: bytes) -> int:
    """Cuenta cuántos eventos `0x6f` de `samsung-galaxybook` hay en un paquete netlink."""
    cuenta = 0
    pos = 0
    total = len(buf)
    while pos + 20 <= total:
        nlmsg_len = struct.unpack_from("<I", buf, pos)[0]
        if nlmsg_len < 20 or pos + nlmsg_len > total:
            break
        cmd = buf[pos + 16]
        if cmd == ACPI_GENL_CMD_EVENT:
            for tipo, payload in iterar_nlas(buf[pos + 20 : pos + nlmsg_len]):
                if tipo == ACPI_GENL_ATTR_EVENT and len(payload) >= ACPI_GENL_EVENT_LEN:
                    clase_bytes = payload[:20].split(b"\x00", 1)[0]
                    try:
                        device_class = clase_bytes.decode("utf-8")
                    except UnicodeDecodeError:
                        continue
                    event = struct.unpack_from("<I", payload, 36)[0]
                    if device_class == "samsung-galaxybook" and event == EVENTO_CAMARA_ACPI:
                        cuenta += 1
        paso = (nlmsg_len + 3) & ~3
        if paso == 0:
            break
        pos += paso
    return cuenta


def es_evento_camara_reaparecida(payload: bytes) -> bool:
    """Detecta un uevent del kernel donde reaparece un nodo o driver de cámara."""
    campos: dict[str, str] = {}
    for parte in payload.split(b"\x00"):
        if not parte or b"=" not in parte:
            continue
        try:
            k, v = parte.decode("utf-8", errors="ignore").split("=", 1)
        except ValueError:
            continue
        campos[k] = v

    accion = campos.get("ACTION", "")
    if accion not in {"add", "bind"}:
        return False

    subsys = campos.get("SUBSYSTEM", "")
    if subsys in {"video4linux", "media"}:
        return True
    if subsys == "usb" and campos.get("DRIVER") == "uvcvideo":
        return True
    if subsys == "auxiliary" and ".isys." in campos.get("DEVPATH", ""):
        return True
    return False


def _leer_texto(ruta: Path) -> str | None:
    try:
        return ruta.read_text(encoding="utf-8").strip()
    except OSError:
        return None


def _escribir_sysfs(ruta: Path, valor: str) -> bool:
    try:
        ruta.write_text(valor, encoding="utf-8")
        return True
    except OSError as err:
        _log(f"error escribiendo {ruta}: {err}")
        return False


def _resolver_symlink(ruta: Path) -> Path | None:
    try:
        if not ruta.exists():
            return None
        return ruta.resolve(strict=True)
    except OSError:
        return None


def _driver_de_dispositivo(dev_dir: Path) -> str | None:
    driver_path = _resolver_symlink(dev_dir / "driver")
    return driver_path.name if driver_path is not None else None


def _bus_de_dispositivo(dev_dir: Path) -> str | None:
    subsys_path = _resolver_symlink(dev_dir / "subsystem")
    return subsys_path.name if subsys_path is not None else None


def _usb_parent_solo_video(usb_iface_dir: Path) -> str | None:
    parent = usb_iface_dir.parent
    if not (parent / "authorized").exists():
        return None
    hermanas = sorted(parent.glob(f"{parent.name}:*"))
    if not hermanas:
        return None
    for hermana in hermanas:
        clase = _leer_texto(hermana / "bInterfaceClass")
        if clase is None or clase.lower() != "0e":
            return None
    return parent.name


def _objetivo_desde_dispositivo(
    dev_dir: Path,
    sysfs_root: Path,
) -> list[ObjetivoHardware]:
    bus = _bus_de_dispositivo(dev_dir)
    if bus is None:
        return []

    if bus == "pci":
        # Nunca desvinculamos el PCI `intel-ipu7` cuando existe un hijo auxiliar
        # `*.isys.*`, para conservar runtime PM (`D3hot`) y S0ix en Lunar Lake.
        hijos_isys = sorted(dev_dir.glob("*.isys.*"))
        if hijos_isys:
            encontrados: list[ObjetivoHardware] = []
            for hijo in hijos_isys:
                drv = _driver_de_dispositivo(hijo)
                if drv:
                    encontrados.append(
                        ObjetivoHardware(
                            bus="auxiliary",
                            driver=drv,
                            device=hijo.name,
                            rol="bridge",
                        )
                    )
            return encontrados
        drv = _driver_de_dispositivo(dev_dir)
        if drv:
            return [ObjetivoHardware(bus="pci", driver=drv, device=dev_dir.name, rol="pci")]
        return []

    drv = _driver_de_dispositivo(dev_dir)
    if not drv:
        return []

    if bus == "auxiliary" and ".isys." in dev_dir.name:
        return [ObjetivoHardware(bus="auxiliary", driver=drv, device=dev_dir.name, rol="bridge")]
    if bus == "i2c":
        return [ObjetivoHardware(bus="i2c", driver=drv, device=dev_dir.name, rol="sensor")]
    if bus == "usb":
        return [
            ObjetivoHardware(
                bus="usb",
                driver=drv,
                device=dev_dir.name,
                rol="usb_iface",
                usb_parent=_usb_parent_solo_video(dev_dir),
            )
        ]
    return []


def descubrir_objetivos_camara(sysfs_root: Path = SYSFS_ROOT) -> list[ObjetivoHardware]:
    """Descubre los dispositivos reales de cámara actualmente vinculados."""
    encontrados: dict[tuple[str, str], ObjetivoHardware] = {}

    for clase in ("video4linux", "media"):
        base = sysfs_root / "class" / clase
        if not base.is_dir():
            continue
        for entry in sorted(base.iterdir()):
            dev_dir = _resolver_symlink(entry / "device")
            if dev_dir is None:
                continue
            for obj in _objetivo_desde_dispositivo(dev_dir, sysfs_root):
                encontrados[(obj.bus, obj.device)] = obj

    uvc_dir = sysfs_root / "bus" / "usb" / "drivers" / "uvcvideo"
    if uvc_dir.is_dir():
        for entry in sorted(uvc_dir.iterdir()):
            if not entry.is_symlink() or entry.name in {"module"}:
                continue
            dev_dir = _resolver_symlink(entry)
            if dev_dir is None or _bus_de_dispositivo(dev_dir) != "usb":
                continue
            obj = ObjetivoHardware(
                bus="usb",
                driver="uvcvideo",
                device=dev_dir.name,
                rol="usb_iface",
                usb_parent=_usb_parent_solo_video(dev_dir),
            )
            encontrados[(obj.bus, obj.device)] = obj

    return sorted(encontrados.values(), key=lambda o: (o.rol, o.bus, o.device))


def _inferir_driver_desvinculado(
    bus: str, dev_dir: Path, sysfs_root: Path
) -> str | None:
    drivers_dir = sysfs_root / "bus" / bus / "drivers"
    if bus == "auxiliary" and ".isys." in dev_dir.name:
        prefijo = dev_dir.name.split(".", 1)[0]
        candidato = f"{prefijo}_isys.isys"
        if (drivers_dir / candidato).is_dir():
            return candidato
        if drivers_dir.is_dir():
            for d in sorted(drivers_dir.iterdir()):
                if d.is_dir() and ".isys" in d.name:
                    return d.name
    if bus == "i2c":
        modalias = _leer_texto(dev_dir / "modalias") or ""
        for clave, drv in MAPA_MODALIAS_SENSOR.items():
            if clave in modalias or clave in dev_dir.name:
                if (drivers_dir / drv).is_dir():
                    return drv
        # Si hay un único driver de sensor ya cargado cuyo nombre aparece en modalias
        if drivers_dir.is_dir():
            for d in sorted(drivers_dir.iterdir()):
                if d.is_dir() and d.name.lower() in modalias.lower():
                    return d.name
    return None


def descubrir_objetivos_desvinculados(
    sysfs_root: Path = SYSFS_ROOT,
) -> list[ObjetivoHardware]:
    """Respaldo al desbloquear si `objetivos.json` faltara o estuviera vacío."""
    encontrados: list[ObjetivoHardware] = []

    aux_devs = sysfs_root / "bus" / "auxiliary" / "devices"
    if aux_devs.is_dir():
        for entry in sorted(aux_devs.iterdir()):
            if ".isys." not in entry.name:
                continue
            dev_dir = _resolver_symlink(entry) or entry
            if (dev_dir / "driver").exists():
                continue
            drv = _inferir_driver_desvinculado("auxiliary", dev_dir, sysfs_root) or ""
            encontrados.append(
                ObjetivoHardware(
                    bus="auxiliary",
                    driver=drv,
                    device=dev_dir.name,
                    rol="bridge",
                )
            )

    i2c_devs = sysfs_root / "bus" / "i2c" / "devices"
    if i2c_devs.is_dir():
        for entry in sorted(i2c_devs.iterdir()):
            if not entry.name.startswith(PREFIJOS_SENSORES_I2C):
                continue
            dev_dir = _resolver_symlink(entry) or entry
            if (dev_dir / "driver").exists():
                continue
            drv = _inferir_driver_desvinculado("i2c", dev_dir, sysfs_root) or ""
            encontrados.append(
                ObjetivoHardware(
                    bus="i2c",
                    driver=drv,
                    device=dev_dir.name,
                    rol="sensor",
                )
            )

    return sorted(encontrados, key=lambda o: (o.rol, o.bus, o.device))


def combinar_objetivos(
    actuales: list[ObjetivoHardware],
    guardados: list[ObjetivoHardware],
) -> list[ObjetivoHardware]:
    mapa: dict[tuple[str, str], ObjetivoHardware] = {}
    for obj in guardados:
        mapa[(obj.bus, obj.device)] = obj
    for obj in actuales:
        clave = (obj.bus, obj.device)
        prev = mapa.get(clave)
        if prev is None:
            mapa[clave] = obj
        else:
            mapa[clave] = ObjetivoHardware(
                bus=obj.bus,
                driver=obj.driver or prev.driver,
                device=obj.device,
                rol=obj.rol,
                usb_parent=obj.usb_parent or prev.usb_parent,
            )
    return sorted(mapa.values(), key=lambda o: (o.rol, o.bus, o.device))


def _leer_uid_proc(proc_entry: Path) -> int | None:
    status = _leer_texto(proc_entry / "status")
    if status:
        for linea in status.splitlines():
            if linea.startswith("Uid:"):
                partes = linea.split()
                if len(partes) >= 2:
                    try:
                        return int(partes[1])
                    except ValueError:
                        pass
    try:
        return proc_entry.stat().st_uid
    except OSError:
        return None


def usuarios_camara_activos(proc_root: Path = PROC_ROOT) -> list[tuple[int, str, int]]:
    """Lista `(pid, comm, uid)` con descriptores abiertos en `/dev/video*`, `/dev/media*` o `/dev/v4l-subdev*`."""
    if not proc_root.is_dir():
        return []
    mi_pid = os.getpid()
    encontrados: list[tuple[int, str, int]] = []
    for entry in proc_root.iterdir():
        if not entry.name.isdigit():
            continue
        pid = int(entry.name)
        if pid == mi_pid:
            continue
        comm = _leer_texto(entry / "comm") or ""
        if comm in {"systemd-udevd", "udevd"}:
            continue
        fd_dir = entry / "fd"
        if not fd_dir.is_dir():
            continue
        usa_camara = False
        try:
            for fd in fd_dir.iterdir():
                try:
                    destino = os.readlink(fd)
                except OSError:
                    continue
                if destino.startswith(("/dev/video", "/dev/media", "/dev/v4l-subdev")):
                    usa_camara = True
                    break
        except OSError:
            continue
        if usa_camara:
            uid = _leer_uid_proc(entry)
            if uid is not None:
                encontrados.append((pid, comm, uid))
    return encontrados


def _ejecutar_como_uid(uid: int, argv: list[str], timeout: float = 2.0) -> subprocess.CompletedProcess[str] | None:
    try:
        pw = pwd.getpwuid(uid)
    except KeyError:
        return None

    env = {
        "PATH": os.environ.get("PATH", "/usr/local/bin:/usr/bin:/bin"),
        "HOME": pw.pw_dir,
        "USER": pw.pw_name,
        "LOGNAME": pw.pw_name,
        "XDG_RUNTIME_DIR": f"/run/user/{uid}",
        "DBUS_SESSION_BUS_ADDRESS": f"unix:path=/run/user/{uid}/bus",
    }

    def _soltar_privilegios() -> None:
        os.initgroups(pw.pw_name, pw.pw_gid)
        os.setgid(pw.pw_gid)
        os.setuid(uid)

    try:
        return subprocess.run(
            argv,
            env=env,
            preexec_fn=_soltar_privilegios,
            capture_output=True,
            text=True,
            timeout=timeout,
            check=False,
        )
    except (OSError, subprocess.SubprocessError):
        return None


def _destruir_enlaces_pipewire_camara(uid: int) -> None:
    res = _ejecutar_como_uid(uid, ["pw-dump"], timeout=2.0)
    if res is None or res.returncode != 0 or not res.stdout.strip():
        return
    try:
        objetos = json.loads(res.stdout)
    except json.JSONDecodeError:
        return
    if not isinstance(objetos, list):
        return

    nodos_camara: set[int] = set()
    for obj in objetos:
        if not isinstance(obj, dict):
            continue
        if obj.get("type") != "PipeWire:Interface:Node":
            continue
        info = obj.get("info")
        if not isinstance(info, dict):
            continue
        props = info.get("props")
        if not isinstance(props, dict):
            continue
        if props.get("media.class") == "Video/Source":
            obj_id = obj.get("id")
            if isinstance(obj_id, int):
                nodos_camara.add(obj_id)

    if not nodos_camara:
        return

    for obj in objetos:
        if not isinstance(obj, dict):
            continue
        if obj.get("type") != "PipeWire:Interface:Link":
            continue
        info = obj.get("info")
        if not isinstance(info, dict):
            continue
        props = info.get("props")
        if not isinstance(props, dict):
            continue
        if props.get("link.output.node") in nodos_camara:
            link_id = obj.get("id")
            if isinstance(link_id, int):
                _ejecutar_como_uid(uid, ["pw-cli", "destroy", str(link_id)], timeout=1.5)


def liberar_usuarios_camara(proc_root: Path = PROC_ROOT) -> bool:
    """Drena enlaces PipeWire y termina procesos directos antes de desvincular ISYS."""
    activos = usuarios_camara_activos(proc_root)
    if not activos:
        return True

    uids_pw = {uid for _, comm, uid in activos if comm in {"pipewire", "wireplumber"}}
    for uid in sorted(uids_pw):
        _destruir_enlaces_pipewire_camara(uid)

    for pid, comm, _ in activos:
        if comm in DAEMONS_CAMARA:
            continue
        try:
            os.kill(pid, signal.SIGTERM)
        except OSError:
            pass

    limite_sigkill = time.monotonic() + 0.4
    while time.monotonic() < limite_sigkill:
        restantes = usuarios_camara_activos(proc_root)
        directos = [p for p, c, _ in restantes if c not in DAEMONS_CAMARA]
        if not directos:
            break
        time.sleep(0.05)

    for pid, comm, _ in usuarios_camara_activos(proc_root):
        if comm in DAEMONS_CAMARA:
            continue
        try:
            os.kill(pid, signal.SIGKILL)
        except OSError:
            pass

    limite_pw = time.monotonic() + 0.4
    while time.monotonic() < limite_pw:
        if not usuarios_camara_activos(proc_root):
            return True
        time.sleep(0.05)

    # Último recurso: si PipeWire/WirePlumber sigue reteniendo el fd de cámara,
    # reiniciar solo wireplumber para ese UID suelta los nodos de vídeo sin cortar audio.
    restantes = usuarios_camara_activos(proc_root)
    uids_restantes = {
        uid for _, comm, uid in restantes if comm in {"pipewire", "wireplumber"}
    }
    for uid in sorted(uids_restantes):
        _ejecutar_como_uid(
            uid, ["systemctl", "--user", "restart", "wireplumber"], timeout=2.0
        )

    limite_final = time.monotonic() + 1.0
    while time.monotonic() < limite_final:
        if not usuarios_camara_activos(proc_root):
            return True
        time.sleep(0.05)

    return not usuarios_camara_activos(proc_root)


def _orden_bloqueo(obj: ObjetivoHardware) -> tuple[int, str, str]:
    prioridad = {"bridge": 0, "sensor": 1, "usb_iface": 2, "pci": 3}.get(obj.rol, 9)
    return (prioridad, obj.bus, obj.device)


def _orden_desbloqueo(obj: ObjetivoHardware) -> tuple[int, str, str]:
    prioridad = {"usb_iface": 0, "sensor": 1, "bridge": 2, "pci": 3}.get(obj.rol, 9)
    return (prioridad, obj.bus, obj.device)


def _sincronizar_block_recording(sysfs_root: Path, bloqueada: bool, acciones: list[str]) -> None:
    ruta = sysfs_root / RUTA_BLOCK_RECORDING
    if not ruta.exists():
        return
    objetivo = "1" if bloqueada else "0"
    actual = _leer_texto(ruta)
    if actual != objetivo and _escribir_sysfs(ruta, f"{objetivo}\n"):
        acciones.append(f"firmware:block_recording={objetivo}")


def aplicar_bloqueo(
    sysfs_root: Path,
    objetivos: list[ObjetivoHardware],
    proc_root: Path = PROC_ROOT,
    liberar_usuarios: bool = True,
) -> list[str]:
    """Desvincula en orden seguro bridge -> sensor -> usb_iface/parent -> pci."""
    acciones: list[str] = []
    if liberar_usuarios and proc_root.exists():
        if not liberar_usuarios_camara(proc_root):
            _log("aviso: aún quedan descriptores de cámara abiertos tras el drenaje")

    for obj in sorted(objetivos, key=_orden_bloqueo):
        dev_path = sysfs_root / "bus" / obj.bus / "devices" / obj.device
        driver_real = _driver_de_dispositivo(dev_path) or obj.driver
        if (dev_path / "driver").exists() and driver_real:
            unbind_path = sysfs_root / "bus" / obj.bus / "drivers" / driver_real / "unbind"
            if unbind_path.exists() and _escribir_sysfs(unbind_path, obj.device):
                acciones.append(f"unbind:{obj.bus}:{driver_real}:{obj.device}")

        if obj.rol == "usb_iface" and obj.usb_parent:
            auth_path = sysfs_root / "bus" / "usb" / "devices" / obj.usb_parent / "authorized"
            if auth_path.exists() and _leer_texto(auth_path) != "0":
                if _escribir_sysfs(auth_path, "0"):
                    acciones.append(f"deauthorize:usb:{obj.usb_parent}")

    leds_dir = sysfs_root / "class" / "leds"
    if leds_dir.is_dir():
        for led in sorted(leds_dir.glob("*privacy_led*")):
            brightness = led / "brightness"
            if brightness.exists() and _leer_texto(brightness) != "0":
                if _escribir_sysfs(brightness, "0"):
                    acciones.append(f"led:0:{led.name}")

    _sincronizar_block_recording(sysfs_root, True, acciones)
    return acciones


def aplicar_desbloqueo(
    sysfs_root: Path,
    objetivos: list[ObjetivoHardware],
    ejecutar_settle: bool = True,
) -> list[str]:
    """Revierte en orden inverso: usb_parent -> usb_iface -> sensor -> bridge -> pci."""
    acciones: list[str] = []

    padres_vistos: set[str] = set()
    for obj in sorted(objetivos, key=_orden_desbloqueo):
        if obj.rol == "usb_iface" and obj.usb_parent and obj.usb_parent not in padres_vistos:
            padres_vistos.add(obj.usb_parent)
            auth_path = sysfs_root / "bus" / "usb" / "devices" / obj.usb_parent / "authorized"
            if auth_path.exists() and _leer_texto(auth_path) != "1":
                if _escribir_sysfs(auth_path, "1"):
                    acciones.append(f"authorize:usb:{obj.usb_parent}")

    for obj in sorted(objetivos, key=_orden_desbloqueo):
        dev_path = sysfs_root / "bus" / obj.bus / "devices" / obj.device
        if not dev_path.exists():
            continue
        if (dev_path / "driver").exists():
            continue

        vinculado = False
        driver_nombre = obj.driver or _inferir_driver_desvinculado(obj.bus, dev_path, sysfs_root) or ""
        if driver_nombre:
            bind_path = sysfs_root / "bus" / obj.bus / "drivers" / driver_nombre / "bind"
            if bind_path.exists() and _escribir_sysfs(bind_path, obj.device):
                acciones.append(f"bind:{obj.bus}:{driver_nombre}:{obj.device}")
                vinculado = True

        if not vinculado:
            probe_path = sysfs_root / "bus" / obj.bus / "drivers_probe"
            if probe_path.exists() and _escribir_sysfs(probe_path, obj.device):
                acciones.append(f"probe:{obj.bus}:{obj.device}")

    _sincronizar_block_recording(sysfs_root, False, acciones)

    if ejecutar_settle:
        try:
            subprocess.run(
                ["udevadm", "settle", "--timeout=3"],
                capture_output=True,
                timeout=4,
                check=False,
            )
        except (OSError, subprocess.SubprocessError):
            pass

    return acciones


class MaquinaCamara:
    """Máquina de estados pura con antirrebote para el conmutador físico `Fn+F11`."""

    def __init__(self, bloqueada_inicial: bool = False) -> None:
        self.bloqueada: bool = bloqueada_inicial
        self.ultimo_evento_s: float | None = None

    def al_pulsar_fn_f11(
        self, ahora: float, estado_firmware: bool | None = None
    ) -> bool | None:
        if self.ultimo_evento_s is not None and (ahora - self.ultimo_evento_s) < DEBOUNCE_S:
            return None
        self.ultimo_evento_s = ahora
        if estado_firmware is not None:
            self.bloqueada = estado_firmware
        else:
            self.bloqueada = not self.bloqueada
        return self.bloqueada


def leer_bloqueada_persistida(ruta: Path = BLOQUEADA_PATH) -> bool:
    return _leer_texto(ruta) == "1"


def guardar_bloqueada_persistida(bloqueada: bool, ruta: Path = BLOQUEADA_PATH) -> None:
    escribir_atomico(ruta, "1\n" if bloqueada else "0\n", modo=0o600)


def leer_objetivos_persistidos(ruta: Path = OBJETIVOS_PATH) -> list[ObjetivoHardware]:
    texto = _leer_texto(ruta)
    if not texto:
        return []
    try:
        datos = json.loads(texto)
    except json.JSONDecodeError:
        return []
    if not isinstance(datos, list):
        return []
    salida: list[ObjetivoHardware] = []
    for item in datos:
        if isinstance(item, dict):
            obj = ObjetivoHardware.from_dict(item)
            if obj is not None:
                salida.append(obj)
    return salida


def guardar_objetivos_persistidos(
    objetivos: list[ObjetivoHardware], ruta: Path = OBJETIVOS_PATH
) -> None:
    payload = json.dumps([obj.to_dict() for obj in objetivos], indent=2) + "\n"
    escribir_atomico(ruta, payload, modo=0o600)


def escribir_estado_runtime(bloqueada: bool, ruta: Path = ESTADO_RUN_PATH) -> None:
    escribir_atomico(ruta, "bloqueada\n" if bloqueada else "activa\n", modo=0o644)


def _abrir_socket_acpi_netlink() -> socket.socket:
    sock = socket.socket(socket.AF_NETLINK, socket.SOCK_RAW | socket.SOCK_CLOEXEC, NETLINK_GENERIC)
    sock.settimeout(0.5)
    sock.bind((0, 0))

    familia = b"acpi_event\x00"
    nla_len = 4 + len(familia)
    total_len = 20 + ((nla_len + 3) & ~3)
    req = bytearray(total_len)
    struct.pack_into("<IHHII", req, 0, total_len, GENL_ID_CTRL, NLM_F_REQUEST, 1, 0)
    req[16] = CTRL_CMD_GETFAMILY
    req[17] = 1
    struct.pack_into("<HH", req, 20, nla_len, CTRL_ATTR_FAMILY_NAME)
    req[24 : 24 + len(familia)] = familia
    sock.send(req)

    resp = sock.recv(4096)
    group_id = extraer_grupo_multicast_acpi(resp)
    if group_id is None:
        sock.close()
        raise OSError("grupo multicast acpi_mc_group no encontrado")

    sock.setsockopt(SOL_NETLINK, NETLINK_ADD_MEMBERSHIP, struct.pack("<I", group_id))
    sock.setblocking(False)
    return sock


def _abrir_socket_uevent_kernel() -> socket.socket:
    sock = socket.socket(
        socket.AF_NETLINK,
        socket.SOCK_DGRAM | socket.SOCK_CLOEXEC,
        NETLINK_KOBJECT_UEVENT,
    )
    # Grupo 1 = eventos uevent directos del kernel (no de udevd).
    sock.bind((0, 1))
    sock.setblocking(False)
    return sock


def _buscar_evdev_tapa_camara(sysfs_root: Path = SYSFS_ROOT) -> Path | None:
    input_dir = sysfs_root / "class" / "input"
    if not input_dir.is_dir():
        return None
    for entry in sorted(input_dir.iterdir()):
        if not entry.name.startswith("event"):
            continue
        nombre = _leer_texto(entry / "device" / "name")
        if nombre != NOMBRE_TAPA_CAMARA:
            continue
        # Excluir dispositivos virtuales (`/sys/devices/virtual/...`) para evitar falsos triggers.
        dev_real = _resolver_symlink(entry / "device")
        if dev_real is not None and "/virtual/" in str(dev_real):
            continue
        nodo = Path("/dev/input") / entry.name
        if nodo.exists():
            return nodo
    return None


class ServicioCamara:
    """Conecta `Fn+F11` (ACPI netlink), `udev` y `logind` con el bloqueo hardware."""

    def __init__(self) -> None:
        if Gio is None or GLib is None:
            raise RuntimeError("PyGObject (Gio/GLib) es obligatorio para ejecutar el servicio")
        self.bus = Gio.bus_get_sync(Gio.BusType.SYSTEM, None)
        self.loop = GLib.MainLoop()
        self.maquina = MaquinaCamara(bloqueada_inicial=leer_bloqueada_persistida())
        self.objetivos: list[ObjetivoHardware] = leer_objetivos_persistidos()
        self._subscripciones: list[int] = []
        self._watches: list[int] = []
        self._sockets: list[socket.socket] = []
        self._evdev_fd: int | None = None
        self._reg_id: int | None = None
        self._own_id: int | None = None

    def iniciar(self) -> None:
        actuales = descubrir_objetivos_camara(SYSFS_ROOT)
        self.objetivos = combinar_objetivos(actuales, self.objetivos)
        if not self.objetivos:
            self.objetivos = descubrir_objetivos_desvinculados(SYSFS_ROOT)
        guardar_objetivos_persistidos(self.objetivos)

        if self.maquina.bloqueada:
            self._aplicar_y_guardar(True, emitir_dbus=False)
        else:
            guardar_bloqueada_persistida(False)
            escribir_estado_runtime(False)

        _log(
            f"iniciado (bloqueada={self.maquina.bloqueada}, objetivos={len(self.objetivos)})"
        )

        node_info = Gio.DBusNodeInfo.new_for_xml(INTROSPECCION_XML)
        self._reg_id = self.bus.register_object(
            OBJ_CAMARA,
            node_info.interfaces[0],
            self._on_method_call,
            self._on_get_property,
            None,
        )
        self._own_id = Gio.bus_own_name_on_connection(
            self.bus,
            BUS_CAMARA,
            Gio.BusNameOwnerFlags.REPLACE,
            None,
            None,
        )

        self._instalar_fuente_hotkey()
        self._instalar_vigia_uevent()

        self._subscripciones.append(
            self.bus.signal_subscribe(
                "org.freedesktop.login1",
                "org.freedesktop.login1.Manager",
                "PrepareForSleep",
                "/org/freedesktop/login1",
                None,
                Gio.DBusSignalFlags.NONE,
                self._on_prepare_for_sleep,
                None,
            )
        )

    def _instalar_fuente_hotkey(self) -> None:
        tiene_samsung = (SYSFS_ROOT / "bus/platform/drivers/samsung-galaxybook").exists()
        if tiene_samsung:
            try:
                sock = _abrir_socket_acpi_netlink()
                self._sockets.append(sock)
                watch_id = GLib.io_add_watch(
                    sock.fileno(),
                    GLib.IOCondition.IN | GLib.IOCondition.ERR | GLib.IOCondition.HUP,
                    self._on_acpi_netlink,
                    sock,
                )
                self._watches.append(watch_id)
                return
            except OSError as err:
                _log(f"sin netlink acpi_event, intentando respaldo evdev: {err}")

        nodo = _buscar_evdev_tapa_camara(SYSFS_ROOT)
        if nodo is None:
            _log("sin fuente física de Fn+F11 disponible")
            return
        try:
            fd = os.open(nodo, os.O_RDONLY | os.O_NONBLOCK | os.O_CLOEXEC)
        except OSError as err:
            _log(f"no se pudo abrir {nodo}: {err}")
            return
        self._evdev_fd = fd
        watch_id = GLib.io_add_watch(
            fd,
            GLib.IOCondition.IN | GLib.IOCondition.ERR | GLib.IOCondition.HUP,
            self._on_evdev,
        )
        self._watches.append(watch_id)

    def _instalar_vigia_uevent(self) -> None:
        try:
            sock = _abrir_socket_uevent_kernel()
        except OSError as err:
            _log(f"sin vigía uevent del kernel: {err}")
            return
        self._sockets.append(sock)
        watch_id = GLib.io_add_watch(
            sock.fileno(),
            GLib.IOCondition.IN | GLib.IOCondition.ERR | GLib.IOCondition.HUP,
            self._on_uevent_kernel,
            sock,
        )
        self._watches.append(watch_id)

    def _on_acpi_netlink(self, _fd: int, condition: GLib.IOCondition, sock: socket.socket) -> bool:
        if condition & (GLib.IOCondition.ERR | GLib.IOCondition.HUP):
            return False
        pulsaciones = 0
        while True:
            try:
                datos, addr = sock.recvfrom(4096)
            except BlockingIOError:
                break
            except OSError:
                return False
            # Solo aceptar mensajes originados en el kernel (nl_pid == 0).
            if not addr or addr[0] != 0:
                continue
            pulsaciones += parsear_eventos_acpi_camara(datos)

        if pulsaciones % 2 == 1:
            self._procesar_pulsacion_fn_f11()
        return True

    def _on_evdev(self, fd: int, condition: GLib.IOCondition) -> bool:
        if condition & (GLib.IOCondition.ERR | GLib.IOCondition.HUP):
            return False
        ultimo_bloqueado: bool | None = None
        while True:
            try:
                datos = os.read(fd, INPUT_EVENT_SIZE * 16)
            except BlockingIOError:
                break
            except OSError:
                return False
            if not datos:
                return False
            for off in range(0, len(datos) - (len(datos) % INPUT_EVENT_SIZE), INPUT_EVENT_SIZE):
                _, _, tipo, codigo, valor = struct.unpack_from(INPUT_EVENT_FMT, datos, off)
                if tipo == EV_SW and codigo == SW_CAMERA_LENS_COVER:
                    ultimo_bloqueado = valor != 0

        if ultimo_bloqueado is not None:
            ahora = GLib.get_monotonic_time() / 1_000_000.0
            if self.maquina.al_pulsar_fn_f11(ahora, estado_firmware=ultimo_bloqueado) is not None:
                self._aplicar_y_guardar(ultimo_bloqueado, emitir_dbus=True)
        return True

    def _on_uevent_kernel(self, _fd: int, condition: GLib.IOCondition, sock: socket.socket) -> bool:
        if condition & (GLib.IOCondition.ERR | GLib.IOCondition.HUP):
            return False
        reaparecida = False
        while True:
            try:
                datos, addr = sock.recvfrom(8192)
            except BlockingIOError:
                break
            except OSError:
                return False
            # Solo eventos kobject del kernel (nl_pid == 0).
            if not addr or addr[0] != 0:
                continue
            if self.maquina.bloqueada and es_evento_camara_reaparecida(datos):
                reaparecida = True

        if reaparecida and self.maquina.bloqueada:
            self._reforzar_bloqueo("uevent del kernel")
        return True

    def _procesar_pulsacion_fn_f11(self) -> None:
        ahora = GLib.get_monotonic_time() / 1_000_000.0
        nuevo = self.maquina.al_pulsar_fn_f11(ahora)
        if nuevo is None:
            return
        self._aplicar_y_guardar(nuevo, emitir_dbus=True)

    def _reforzar_bloqueo(self, motivo: str) -> None:
        actuales = descubrir_objetivos_camara(SYSFS_ROOT)
        if actuales:
            self.objetivos = combinar_objetivos(actuales, self.objetivos)
            guardar_objetivos_persistidos(self.objetivos)
        acciones = aplicar_bloqueo(SYSFS_ROOT, self.objetivos, PROC_ROOT)
        if acciones:
            _log(f"bloqueo reforzado ({motivo}): {', '.join(acciones)}")

    def _aplicar_y_guardar(self, bloqueada: bool, emitir_dbus: bool) -> None:
        if bloqueada:
            actuales = descubrir_objetivos_camara(SYSFS_ROOT)
            self.objetivos = combinar_objetivos(actuales, self.objetivos)
            if not self.objetivos:
                self.objetivos = descubrir_objetivos_desvinculados(SYSFS_ROOT)
            guardar_objetivos_persistidos(self.objetivos)
            acciones = aplicar_bloqueo(SYSFS_ROOT, self.objetivos, PROC_ROOT)
            _log(f"cámara bloqueada en hardware ({', '.join(acciones) or 'sin cambios'})")
        else:
            if not self.objetivos:
                self.objetivos = descubrir_objetivos_desvinculados(SYSFS_ROOT)
                guardar_objetivos_persistidos(self.objetivos)
            acciones = aplicar_desbloqueo(SYSFS_ROOT, self.objetivos, ejecutar_settle=True)
            actuales = descubrir_objetivos_camara(SYSFS_ROOT)
            if actuales:
                self.objetivos = combinar_objetivos(actuales, self.objetivos)
                guardar_objetivos_persistidos(self.objetivos)
            _log(f"cámara desbloqueada en hardware ({', '.join(acciones) or 'sin cambios'})")

        guardar_bloqueada_persistida(bloqueada)
        escribir_estado_runtime(bloqueada)
        if emitir_dbus:
            self._emitir_estado_cambiado(bloqueada)

    def _emitir_estado_cambiado(self, bloqueada: bool) -> None:
        try:
            self.bus.emit_signal(
                None,
                OBJ_CAMARA,
                IFACE_CAMARA,
                "EstadoCambiado",
                GLib.Variant("(b)", (bloqueada,)),
            )
        except GLib.Error as err:
            _log(f"no se pudo emitir EstadoCambiado: {err}")

    def _on_prepare_for_sleep(
        self,
        _connection: Gio.DBusConnection,
        _sender: str,
        _object_path: str,
        _interface_name: str,
        _signal_name: str,
        parameters: GLib.Variant,
        _user_data: object,
    ) -> None:
        durmiendo = bool(parameters.unpack()[0])
        if not durmiendo and self.maquina.bloqueada:
            self._reforzar_bloqueo("reanudación tras suspensión")

    def _on_method_call(
        self,
        _connection: Gio.DBusConnection,
        _sender: str,
        _object_path: str,
        _interface_name: str,
        method_name: str,
        _parameters: GLib.Variant,
        invocation: Gio.DBusMethodInvocation,
        _user_data: object,
    ) -> None:
        if method_name == "Estado":
            bloqueada = self.maquina.bloqueada
            detalle = "bloqueada" if bloqueada else "activa"
            invocation.return_value(GLib.Variant("(bs)", (bloqueada, detalle)))
        else:
            invocation.return_dbus_error(
                "org.freedesktop.DBus.Error.UnknownMethod",
                f"Método desconocido: {method_name}",
            )

    def _on_get_property(
        self,
        _connection: Gio.DBusConnection,
        _sender: str,
        _object_path: str,
        _interface_name: str,
        property_name: str,
    ) -> GLib.Variant | None:
        if property_name == "Bloqueada":
            return GLib.Variant("b", self.maquina.bloqueada)
        return None

    def detener(self) -> None:
        # Nunca desbloquear al apagar o reiniciar el servicio: la cámara debe
        # seguir bloqueada hasta otra pulsación física de Fn+F11.
        for sub in self._subscripciones:
            self.bus.signal_unsubscribe(sub)
        self._subscripciones.clear()
        for watch_id in self._watches:
            GLib.source_remove(watch_id)
        self._watches.clear()
        for sock in self._sockets:
            try:
                sock.close()
            except OSError:
                pass
        self._sockets.clear()
        if self._evdev_fd is not None:
            try:
                os.close(self._evdev_fd)
            except OSError:
                pass
            self._evdev_fd = None
        if self._own_id is not None:
            Gio.bus_unown_name(self._own_id)
            self._own_id = None
        if self._reg_id is not None:
            self.bus.unregister_object(self._reg_id)
            self._reg_id = None
        if self.loop.is_running():
            self.loop.quit()


def main() -> int:
    servicio = ServicioCamara()

    def _salir(_sig: int, _frame: object) -> None:
        servicio.detener()

    signal.signal(signal.SIGTERM, _salir)
    signal.signal(signal.SIGINT, _salir)

    servicio.iniciar()
    try:
        servicio.loop.run()
    finally:
        servicio.detener()
    return 0


if __name__ == "__main__":
    sys.exit(main())
