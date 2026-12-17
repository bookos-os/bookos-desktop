#!/usr/bin/env python3
"""Pruebas unitarias para el bloqueo hardware de cámara en `bookos-camara.py`."""

import importlib.util
import os
from pathlib import Path
import struct
import sys
import tempfile
import unittest
import xml.etree.ElementTree as ET


def cargar_modulo():
    ruta = Path(__file__).with_name("bookos-camara.py")
    spec = importlib.util.spec_from_file_location("bookos_camara", ruta)
    assert spec is not None and spec.loader is not None
    modulo = importlib.util.module_from_spec(spec)
    sys.modules[spec.name] = modulo
    spec.loader.exec_module(modulo)
    return modulo


bc = cargar_modulo()


def empujar_nla(dst: bytearray, tipo: int, payload: bytes) -> None:
    nla_len = 4 + len(payload)
    dst.extend(struct.pack("<HH", nla_len, tipo))
    dst.extend(payload)
    pad = (4 - (len(dst) % 4)) % 4
    dst.extend(b"\x00" * pad)


def mensaje_acpi(clase: bytes, bus: bytes, evento: int, dato: int = 1) -> bytes:
    ev = bytearray(bc.ACPI_GENL_EVENT_LEN)
    ev[: len(clase)] = clase
    ev[20 : 20 + len(bus)] = bus
    struct.pack_into("<II", ev, 36, evento, dato)

    cuerpo = bytearray()
    empujar_nla(cuerpo, bc.ACPI_GENL_ATTR_EVENT, bytes(ev))

    total = 20 + len(cuerpo)
    msg = bytearray()
    msg.extend(struct.pack("<IHHII", total, 28, 0, 0, 0))
    msg.extend(bytes([bc.ACPI_GENL_CMD_EVENT, 1, 0, 0]))
    msg.extend(cuerpo)
    return bytes(msg)


def crear_sysfs_ipu7(root: Path) -> Path:
    sysfs = root / "sys"
    pci = sysfs / "devices/pci0000:00/0000:00:05.0"
    isys = pci / "intel_ipu7.isys.40"
    i2c = sysfs / "devices/pci0000:00/0000:00:15.3/i2c_designware.3/i2c-3/i2c-OVTI02E1:00"
    int3472 = sysfs / "devices/platform/INT3472:00"

    for d in (
        pci,
        isys,
        i2c,
        int3472 / "leds/OVTI02E1_00::privacy_led",
        sysfs / "bus/pci/drivers/intel-ipu7",
        sysfs / "bus/auxiliary/drivers/intel_ipu7_isys.isys",
        sysfs / "bus/auxiliary/devices",
        sysfs / "bus/i2c/drivers/ov02e10",
        sysfs / "bus/i2c/devices",
        sysfs / "bus/pci/devices",
        sysfs / "class/video4linux/video0",
        sysfs / "class/video4linux/v4l-subdev0",
        sysfs / "class/video4linux/v4l-subdev4",
        sysfs / "class/media/media0",
        sysfs / "class/leds",
    ):
        d.mkdir(parents=True, exist_ok=True)

    (pci / "subsystem").symlink_to("../../../bus/pci")
    (pci / "driver").symlink_to("../../../bus/pci/drivers/intel-ipu7")
    (isys / "subsystem").symlink_to("../../../../bus/auxiliary")
    (isys / "driver").symlink_to("../../../../bus/auxiliary/drivers/intel_ipu7_isys.isys")
    (i2c / "subsystem").symlink_to("../../../../../../bus/i2c")
    (i2c / "driver").symlink_to("../../../../../../bus/i2c/drivers/ov02e10")
    (i2c / "modalias").write_text("acpi:OVTI02E1:OVTI02E1:\n", encoding="utf-8")

    (sysfs / "bus/auxiliary/devices/intel_ipu7.isys.40").symlink_to(isys)
    (sysfs / "bus/i2c/devices/i2c-OVTI02E1:00").symlink_to(i2c)
    (sysfs / "bus/pci/devices/0000:00:05.0").symlink_to(pci)

    (sysfs / "bus/pci/drivers/intel-ipu7/unbind").write_text("", encoding="utf-8")
    (sysfs / "bus/pci/drivers/intel-ipu7/bind").write_text("", encoding="utf-8")
    (sysfs / "bus/auxiliary/drivers/intel_ipu7_isys.isys/unbind").write_text("", encoding="utf-8")
    (sysfs / "bus/auxiliary/drivers/intel_ipu7_isys.isys/bind").write_text("", encoding="utf-8")
    (sysfs / "bus/i2c/drivers/ov02e10/unbind").write_text("", encoding="utf-8")
    (sysfs / "bus/i2c/drivers/ov02e10/bind").write_text("", encoding="utf-8")

    (sysfs / "class/video4linux/video0/device").symlink_to(pci)
    (sysfs / "class/video4linux/v4l-subdev0/device").symlink_to(isys)
    (sysfs / "class/video4linux/v4l-subdev4/device").symlink_to(i2c)
    (sysfs / "class/media/media0/device").symlink_to(pci)

    led = int3472 / "leds/OVTI02E1_00::privacy_led"
    (led / "brightness").write_text("1\n", encoding="utf-8")
    (sysfs / "class/leds/OVTI02E1_00::privacy_led").symlink_to(led)
    return sysfs


def crear_sysfs_usb(root: Path, clases_hermanas: list[str]) -> Path:
    sysfs = root / "sys"
    usb_dev = sysfs / "devices/pci0000:00/usb1/1-2"
    (usb_dev).mkdir(parents=True, exist_ok=True)
    (usb_dev / "authorized").write_text("1\n", encoding="utf-8")

    for d in (
        sysfs / "bus/usb/drivers/uvcvideo",
        sysfs / "bus/usb/devices",
        sysfs / "class/video4linux/video0",
    ):
        d.mkdir(parents=True, exist_ok=True)
    (sysfs / "bus/usb/devices/1-2").symlink_to(usb_dev)
    (sysfs / "bus/usb/drivers/uvcvideo/unbind").write_text("", encoding="utf-8")
    (sysfs / "bus/usb/drivers/uvcvideo/bind").write_text("", encoding="utf-8")

    for idx, clase in enumerate(clases_hermanas):
        iface = usb_dev / f"1-2:1.{idx}"
        iface.mkdir(parents=True, exist_ok=True)
        (iface / "bInterfaceClass").write_text(f"{clase}\n", encoding="utf-8")
        if idx == 0:
            (iface / "driver").symlink_to(sysfs / "bus/usb/drivers/uvcvideo")
            (sysfs / "bus/usb/drivers/uvcvideo/1-2:1.0").symlink_to(iface)
            (sysfs / "class/video4linux/video0/device").symlink_to(iface)
        (iface / "subsystem").symlink_to(sysfs / "bus/usb")
        (sysfs / f"bus/usb/devices/1-2:1.{idx}").symlink_to(iface)

    return sysfs


class TestNetlinkYEventos(unittest.TestCase):
    def test_extraer_grupo_multicast_acpi(self):
        otro = bytearray()
        empujar_nla(otro, bc.CTRL_ATTR_MCAST_GRP_NAME, b"otro\x00")
        empujar_nla(otro, bc.CTRL_ATTR_MCAST_GRP_ID, struct.pack("<I", 4))

        acpi = bytearray()
        empujar_nla(acpi, bc.CTRL_ATTR_MCAST_GRP_NAME, b"acpi_mc_group\x00")
        empujar_nla(acpi, bc.CTRL_ATTR_MCAST_GRP_ID, struct.pack("<I", 19))

        grupos = bytearray()
        empujar_nla(grupos, 1, bytes(otro))
        empujar_nla(grupos, 2, bytes(acpi))

        cuerpo = bytearray()
        empujar_nla(cuerpo, bc.CTRL_ATTR_FAMILY_NAME, b"acpi_event\x00")
        empujar_nla(cuerpo, bc.CTRL_ATTR_MCAST_GROUPS, bytes(grupos))

        msg = bytearray(struct.pack("<IHHII", 20 + len(cuerpo), bc.GENL_ID_CTRL, 0, 1, 0))
        msg.extend(b"\x01\x01\x00\x00")
        msg.extend(cuerpo)

        self.assertEqual(bc.extraer_grupo_multicast_acpi(bytes(msg)), 19)
        self.assertIsNone(bc.extraer_grupo_multicast_acpi(b"\x00" * 8))

    def test_parsear_eventos_acpi_camara_filtra_solo_0x6f_galaxybook(self):
        buf = bytearray()
        buf.extend(mensaje_acpi(b"samsung-galaxybook", b"SAM0430:00", 0x6F))
        buf.extend(mensaje_acpi(b"samsung-galaxybook", b"SAM0430:00", 0x7C))
        buf.extend(mensaje_acpi(b"samsung-galaxybook", b"SAM0430:00", 0x7F))
        buf.extend(mensaje_acpi(b"samsung-galaxybook", b"SAM0430:00", 0x80))
        buf.extend(mensaje_acpi(b"samsung-galaxybook", b"SAM0430:00", 0x6E))
        buf.extend(mensaje_acpi(b"ac_adapter", b"ACPI0003:00", 0x6F))
        buf.extend(mensaje_acpi(b"samsung-galaxybook", b"SAM0430:00", 0x6F))

        self.assertEqual(bc.parsear_eventos_acpi_camara(bytes(buf)), 2)
        self.assertEqual(bc.parsear_eventos_acpi_camara(b"\x00" * 10), 0)

    def test_es_evento_camara_reaparecida(self):
        self.assertTrue(
            bc.es_evento_camara_reaparecida(
                b"add@/devices/...\x00ACTION=add\x00SUBSYSTEM=video4linux\x00DEVPATH=/devices/pci0000:00/0000:00:05.0/video4linux/video0\x00"
            )
        )
        self.assertTrue(
            bc.es_evento_camara_reaparecida(
                b"bind@/devices/...\x00ACTION=bind\x00SUBSYSTEM=media\x00DEVPATH=/devices/pci0000:00/0000:00:05.0/media0\x00"
            )
        )
        self.assertTrue(
            bc.es_evento_camara_reaparecida(
                b"bind@/devices/...\x00ACTION=bind\x00SUBSYSTEM=usb\x00DRIVER=uvcvideo\x00DEVPATH=/devices/pci0000:00/usb1/1-2/1-2:1.0\x00"
            )
        )
        self.assertTrue(
            bc.es_evento_camara_reaparecida(
                b"bind@/devices/...\x00ACTION=bind\x00SUBSYSTEM=auxiliary\x00DEVPATH=/devices/pci0000:00/0000:00:05.0/intel_ipu7.isys.40\x00"
            )
        )
        self.assertFalse(
            bc.es_evento_camara_reaparecida(
                b"remove@/devices/...\x00ACTION=remove\x00SUBSYSTEM=video4linux\x00"
            )
        )
        self.assertFalse(
            bc.es_evento_camara_reaparecida(
                b"add@/devices/...\x00ACTION=add\x00SUBSYSTEM=input\x00DEVPATH=/devices/virtual/input/input9\x00"
            )
        )


class TestSysfsBloqueo(unittest.TestCase):
    def test_descubre_ipu7_sin_incluir_pci_padre(self):
        with tempfile.TemporaryDirectory() as tmp:
            sysfs = crear_sysfs_ipu7(Path(tmp))
            objetivos = bc.descubrir_objetivos_camara(sysfs)
            self.assertEqual(
                objetivos,
                [
                    bc.ObjetivoHardware(
                        bus="auxiliary",
                        driver="intel_ipu7_isys.isys",
                        device="intel_ipu7.isys.40",
                        rol="bridge",
                    ),
                    bc.ObjetivoHardware(
                        bus="i2c",
                        driver="ov02e10",
                        device="i2c-OVTI02E1:00",
                        rol="sensor",
                    ),
                ],
            )
            self.assertTrue(all(o.bus != "pci" for o in objetivos))

    def test_descubre_usb_solo_video_y_compuesto(self):
        with tempfile.TemporaryDirectory() as tmp:
            sysfs_video = crear_sysfs_usb(Path(tmp) / "solo", ["0e", "0e"])
            objs_video = bc.descubrir_objetivos_camara(sysfs_video)
            self.assertEqual(
                objs_video,
                [
                    bc.ObjetivoHardware(
                        bus="usb",
                        driver="uvcvideo",
                        device="1-2:1.0",
                        rol="usb_iface",
                        usb_parent="1-2",
                    )
                ],
            )

            sysfs_compuesto = crear_sysfs_usb(Path(tmp) / "comp", ["0e", "01"])
            objs_compuesto = bc.descubrir_objetivos_camara(sysfs_compuesto)
            self.assertEqual(
                objs_compuesto,
                [
                    bc.ObjetivoHardware(
                        bus="usb",
                        driver="uvcvideo",
                        device="1-2:1.0",
                        rol="usb_iface",
                        usb_parent=None,
                    )
                ],
            )

    def test_descubre_pci_sin_auxiliary_isys(self):
        with tempfile.TemporaryDirectory() as tmp:
            sysfs = Path(tmp) / "sys"
            pci = sysfs / "devices/pci0000:00/0000:00:10.0"
            (pci).mkdir(parents=True)
            (sysfs / "bus/pci/drivers/cam_pci").mkdir(parents=True)
            (sysfs / "class/video4linux/video0").mkdir(parents=True)
            (pci / "subsystem").symlink_to("../../../bus/pci")
            (pci / "driver").symlink_to("../../../bus/pci/drivers/cam_pci")
            (sysfs / "class/video4linux/video0/device").symlink_to(pci)

            objs = bc.descubrir_objetivos_camara(sysfs)
            self.assertEqual(
                objs,
                [
                    bc.ObjetivoHardware(
                        bus="pci",
                        driver="cam_pci",
                        device="0000:00:10.0",
                        rol="pci",
                    )
                ],
            )

    def test_orden_bloqueo_desbloqueo_e_idempotencia(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            sysfs = crear_sysfs_ipu7(root)
            objetivos = bc.descubrir_objetivos_camara(sysfs)
            proc_vacio = root / "proc"
            proc_vacio.mkdir()

            acciones_bloq = bc.aplicar_bloqueo(
                sysfs, objetivos, proc_root=proc_vacio, liberar_usuarios=False
            )
            self.assertEqual(
                acciones_bloq,
                [
                    "unbind:auxiliary:intel_ipu7_isys.isys:intel_ipu7.isys.40",
                    "unbind:i2c:ov02e10:i2c-OVTI02E1:00",
                    "led:0:OVTI02E1_00::privacy_led",
                ],
            )
            self.assertEqual(
                (sysfs / "bus/auxiliary/drivers/intel_ipu7_isys.isys/unbind").read_text(),
                "intel_ipu7.isys.40",
            )
            self.assertEqual(
                (sysfs / "bus/i2c/drivers/ov02e10/unbind").read_text(),
                "i2c-OVTI02E1:00",
            )
            self.assertEqual(
                (sysfs / "class/leds/OVTI02E1_00::privacy_led/brightness").read_text(),
                "0",
            )

            # Simular que el kernel retiró los enlaces driver al desvincular.
            (sysfs / "bus/auxiliary/devices/intel_ipu7.isys.40/driver").unlink()
            (sysfs / "bus/i2c/devices/i2c-OVTI02E1:00/driver").unlink()

            # Segunda llamada idempotente: no vuelve a escribir.
            self.assertEqual(
                bc.aplicar_bloqueo(
                    sysfs, objetivos, proc_root=proc_vacio, liberar_usuarios=False
                ),
                [],
            )

            # Desbloqueo en orden inverso: sensor antes que bridge.
            acciones_desbloq = bc.aplicar_desbloqueo(
                sysfs, objetivos, ejecutar_settle=False
            )
            self.assertEqual(
                acciones_desbloq,
                [
                    "bind:i2c:ov02e10:i2c-OVTI02E1:00",
                    "bind:auxiliary:intel_ipu7_isys.isys:intel_ipu7.isys.40",
                ],
            )

    def test_orden_bloqueo_y_desbloqueo_usb(self):
        with tempfile.TemporaryDirectory() as tmp:
            sysfs = crear_sysfs_usb(Path(tmp), ["0e"])
            objetivos = bc.descubrir_objetivos_camara(sysfs)

            acciones_bloq = bc.aplicar_bloqueo(
                sysfs, objetivos, proc_root=Path(tmp) / "nope", liberar_usuarios=False
            )
            self.assertEqual(
                acciones_bloq,
                [
                    "unbind:usb:uvcvideo:1-2:1.0",
                    "deauthorize:usb:1-2",
                ],
            )
            (sysfs / "bus/usb/devices/1-2:1.0/driver").unlink()

            acciones_desbloq = bc.aplicar_desbloqueo(
                sysfs, objetivos, ejecutar_settle=False
            )
            self.assertEqual(
                acciones_desbloq,
                [
                    "authorize:usb:1-2",
                    "bind:usb:uvcvideo:1-2:1.0",
                ],
            )

    def test_usuarios_camara_activos_detecta_fd_video(self):
        with tempfile.TemporaryDirectory() as tmp:
            proc = Path(tmp) / "proc"
            p1 = proc / "4321"
            (p1 / "fd").mkdir(parents=True)
            (p1 / "comm").write_text("bookos-camera\n", encoding="utf-8")
            (p1 / "status").write_text("Name:\tbookos-camera\nUid:\t1000\t1000\t1000\t1000\n")
            (p1 / "fd/5").symlink_to("/dev/video0")

            p_udev = proc / "99"
            (p_udev / "fd").mkdir(parents=True)
            (p_udev / "comm").write_text("systemd-udevd\n", encoding="utf-8")
            (p_udev / "status").write_text("Uid:\t0\t0\t0\t0\n")
            (p_udev / "fd/3").symlink_to("/dev/video0")

            self.assertEqual(bc.usuarios_camara_activos(proc), [(4321, "bookos-camera", 1000)])


class TestMaquinaYSeguridad(unittest.TestCase):
    def test_maquina_persiste_y_aplica_antirrebote(self):
        with tempfile.TemporaryDirectory() as tmp:
            ruta = Path(tmp) / "bloqueada"
            bc.guardar_bloqueada_persistida(True, ruta)
            self.assertTrue(bc.leer_bloqueada_persistida(ruta))

            m = bc.MaquinaCamara(bloqueada_inicial=bc.leer_bloqueada_persistida(ruta))
            self.assertTrue(m.bloqueada)

            # Primera pulsación desbloquea.
            self.assertFalse(m.al_pulsar_fn_f11(10.0))
            # Rebote dentro de 250 ms ignorado.
            self.assertIsNone(m.al_pulsar_fn_f11(10.15))
            self.assertFalse(m.bloqueada)
            # Segunda pulsación real vuelve a bloquear.
            self.assertTrue(m.al_pulsar_fn_f11(10.30))
            self.assertTrue(m.bloqueada)

    def test_interfaz_dbus_es_estrictamente_solo_lectura(self):
        raiz = ET.fromstring(bc.INTROSPECCION_XML)
        iface = raiz.find("interface")
        assert iface is not None
        self.assertEqual(iface.attrib["name"], "org.bookos.Camara")

        metodos = [m.attrib["name"] for m in iface.findall("method")]
        self.assertEqual(metodos, ["Estado"])

        props = {p.attrib["name"]: p.attrib["access"] for p in iface.findall("property")}
        self.assertEqual(props, {"Bloqueada": "read"})

        senales = [s.attrib["name"] for s in iface.findall("signal")]
        self.assertEqual(senales, ["EstadoCambiado"])


if __name__ == "__main__":
    unittest.main()
