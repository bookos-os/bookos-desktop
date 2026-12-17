#!/usr/bin/env python3
"""Pruebas unitarias para la máquina de estados térmica de `bookos-termico.py`."""

import importlib.util
from pathlib import Path
import tempfile
import unittest
from unittest.mock import Mock, patch


def cargar_modulo():
    ruta = Path(__file__).with_name("bookos-termico.py")
    spec = importlib.util.spec_from_file_location("bookos_termico", ruta)
    assert spec is not None and spec.loader is not None
    modulo = importlib.util.module_from_spec(spec)
    import sys

    sys.modules[spec.name] = modulo
    spec.loader.exec_module(modulo)
    return modulo


bt = cargar_modulo()


def lectura(
    temp_c: float = 44.0,
    cpu_pct: float = 5.0,
    perfil_ppd: str = "balanced",
    ac: bool = True,
    choices: tuple[str, ...] = ("low-power", "quiet", "balanced", "performance"),
):
    return bt.Lectura(
        temp_c=temp_c,
        cpu_pct=cpu_pct,
        perfil_ppd=perfil_ppd,
        ac=ac,
        choices=choices,
    )


class TestControlTermico(unittest.TestCase):
    def test_entra_en_low_power_con_balance_power_en_ac_y_power_en_bateria(self):
        ctrl = bt.ControlTermico()
        # No entra antes de cumplir ENTRAR_S (15 s)
        for t in (0.0, 3.0, 6.0, 9.0, 12.0):
            self.assertIsNone(ctrl.evaluar(lectura(ac=True), t))
            self.assertFalse(ctrl.sosteniendo)

        # A los 15 s entra en low-power + balance_power con AC
        accion = ctrl.evaluar(lectura(ac=True), 15.0)
        self.assertEqual(accion, bt.ActivarSilencio("low-power", "balance_power"))
        self.assertTrue(ctrl.sosteniendo)

        # Desenchufar mientras sostiene cambia a low-power + power sin soltar hold
        ajuste = ctrl.evaluar(lectura(ac=False, perfil_ppd="power-saver"), 18.0)
        self.assertEqual(ajuste, bt.AjustarSilencio("low-power", "power"))
        self.assertTrue(ctrl.sosteniendo)

        # Volver a enchufar restaura low-power + balance_power
        ajuste_ac = ctrl.evaluar(lectura(ac=True, perfil_ppd="power-saver"), 21.0)
        self.assertEqual(ajuste_ac, bt.AjustarSilencio("low-power", "balance_power"))

    def test_sin_low_power_recurre_a_quiet(self):
        ctrl = bt.ControlTermico()
        self.assertIsNone(ctrl.evaluar(lectura(ac=True, choices=("quiet", "balanced")), 0.0))
        accion = ctrl.evaluar(lectura(ac=True, choices=("quiet", "balanced")), 15.0)
        self.assertEqual(accion, bt.ActivarSilencio("quiet", "balance_power"))

    def test_ignora_picos_breves_debajo_de_salida(self):
        ctrl = bt.ControlTermico()
        ctrl.evaluar(lectura(), 0.0)
        ctrl.evaluar(lectura(), 15.0)
        self.assertTrue(ctrl.sosteniendo)

        # Ráfaga corta de CPU (< 6 s) y temperatura moderada (60 °C < 65 °C)
        self.assertIsNone(ctrl.evaluar(lectura(temp_c=60.0, cpu_pct=50.0, perfil_ppd="power-saver"), 18.0))
        # Vuelve a bajar antes de SALIR_CARGA_S -> sigue en silencio
        self.assertIsNone(ctrl.evaluar(lectura(temp_c=58.0, cpu_pct=12.0, perfil_ppd="power-saver"), 21.0))
        self.assertTrue(ctrl.sosteniendo)

    def test_sale_por_temperatura_sostenida_pico_y_carga(self):
        # 1. Temperatura sostenida >= 65 °C durante 3 s
        ctrl = bt.ControlTermico()
        ctrl.evaluar(lectura(), 0.0)
        ctrl.evaluar(lectura(), 15.0)
        self.assertIsNone(ctrl.evaluar(lectura(temp_c=65.0, perfil_ppd="power-saver"), 20.0))
        accion = ctrl.evaluar(lectura(temp_c=66.0, perfil_ppd="power-saver"), 23.0)
        self.assertIsInstance(accion, bt.SoltarSilencio)
        self.assertFalse(ctrl.sosteniendo)

        # 2. Pico >= 72 °C sale en el acto
        ctrl = bt.ControlTermico()
        ctrl.evaluar(lectura(), 0.0)
        ctrl.evaluar(lectura(), 15.0)
        accion = ctrl.evaluar(lectura(temp_c=72.0, perfil_ppd="power-saver"), 18.0)
        self.assertIsInstance(accion, bt.SoltarSilencio)
        self.assertFalse(ctrl.sosteniendo)

        # 3. Carga CPU >= 45 % sostenida 6 s
        ctrl = bt.ControlTermico()
        ctrl.evaluar(lectura(), 0.0)
        ctrl.evaluar(lectura(), 15.0)
        self.assertIsNone(ctrl.evaluar(lectura(cpu_pct=55.0, perfil_ppd="power-saver"), 20.0))
        self.assertIsNone(ctrl.evaluar(lectura(cpu_pct=60.0, perfil_ppd="power-saver"), 23.0))
        accion = ctrl.evaluar(lectura(cpu_pct=48.0, perfil_ppd="power-saver"), 26.0)
        self.assertIsInstance(accion, bt.SoltarSilencio)
        self.assertFalse(ctrl.sosteniendo)

    def test_histeresis_no_reentra_en_zona_templada(self):
        ctrl = bt.ControlTermico()
        ctrl.evaluar(lectura(), 0.0)
        ctrl.evaluar(lectura(), 15.0)
        ctrl.evaluar(lectura(temp_c=73.0, perfil_ppd="power-saver"), 18.0)
        self.assertFalse(ctrl.sosteniendo)

        # Con 60 °C (por encima de 56 °C) no reentra nunca
        for t in (21.0, 30.0, 50.0, 80.0):
            self.assertIsNone(ctrl.evaluar(lectura(temp_c=60.0, cpu_pct=5.0), t))

        # Cuando baja <= 56 °C y <= 22 % CPU necesita de nuevo 15 s
        self.assertIsNone(ctrl.evaluar(lectura(temp_c=55.0, cpu_pct=10.0), 83.0))
        self.assertIsNone(ctrl.evaluar(lectura(temp_c=55.0, cpu_pct=10.0), 95.0))
        accion = ctrl.evaluar(lectura(temp_c=55.0, cpu_pct=10.0), 98.0)
        self.assertIsInstance(accion, bt.ActivarSilencio)

    def test_no_interfiere_con_performance_ni_power_saver_manual(self):
        ctrl = bt.ControlTermico()
        for perfil in ("performance", "power-saver"):
            self.assertIsNone(ctrl.evaluar(lectura(perfil_ppd=perfil), 0.0))
            self.assertIsNone(ctrl.evaluar(lectura(perfil_ppd=perfil), 20.0))
            self.assertFalse(ctrl.sosteniendo)

    def test_cooldown_tras_liberacion_manual_o_reanudacion(self):
        ctrl = bt.ControlTermico()
        ctrl.evaluar(lectura(), 0.0)
        ctrl.evaluar(lectura(), 15.0)
        self.assertTrue(ctrl.al_liberar_usuario(20.0))
        self.assertFalse(ctrl.sosteniendo)

        # Durante COOLDOWN_MANUAL_S (45 s -> hasta t=65) no vuelve a empezar
        self.assertIsNone(ctrl.evaluar(lectura(), 30.0))
        self.assertIsNone(ctrl.evaluar(lectura(), 64.0))
        self.assertIsNone(ctrl.evaluar(lectura(), 66.0))
        accion = ctrl.evaluar(lectura(), 81.0)
        self.assertIsInstance(accion, bt.ActivarSilencio)

        # En suspensión suelta el hold y tras despertar respeta COOLDOWN_REANUDAR_S (10 s)
        self.assertTrue(ctrl.al_sueno(True, 90.0))
        self.assertIsNone(ctrl.evaluar(lectura(), 95.0))
        self.assertFalse(ctrl.al_sueno(False, 100.0))
        self.assertIsNone(ctrl.evaluar(lectura(), 109.0))
        self.assertIsNone(ctrl.evaluar(lectura(), 110.0))
        self.assertIsInstance(ctrl.evaluar(lectura(), 125.0), bt.ActivarSilencio)


class TestAutonomia(unittest.TestCase):
    def test_sin_perfil_silencioso_anunciado_no_toma_hold(self):
        for choices in ((), ("balanced", "performance")):
            ctrl = bt.ControlTermico()
            for t in (0, 15, 30):
                self.assertIsNone(ctrl.evaluar(lectura(choices=choices), t))
            self.assertFalse(ctrl.sosteniendo)

    def test_perder_perfil_anunciado_libera_hold(self):
        ctrl = bt.ControlTermico()
        ctrl.evaluar(lectura(), 0)
        ctrl.evaluar(lectura(), 15)
        self.assertIsInstance(ctrl.evaluar(lectura(choices=()), 18), bt.SoltarSilencio)

    def test_datos_estables_no_consultan_bus_y_respetan_cambios(self):
        s = object.__new__(bt.ServicioTermico)
        s.bus = Mock()
        s._ppd = Mock()
        s._ppd.get_name_owner.return_value = ":1.5"
        dato = s._ppd.get_cached_property.return_value
        dato.unpack.return_value = "balanced"
        for _ in range(20):
            self.assertEqual(s._leer_perfil_ppd(), "balanced")
        dato.unpack.return_value = "performance"
        self.assertEqual(s._leer_perfil_ppd(), "performance")
        s._ppd.get_cached_property.return_value = None
        self.assertIsNone(s._leer_perfil_ppd())
        s._ppd.get_name_owner.return_value = None
        self.assertIsNone(s._leer_perfil_ppd())
        s.bus.call_sync.assert_not_called()

    def test_hold_manual_y_cambio_de_dueno(self):
        s = object.__new__(bt.ServicioTermico)
        s._ppd = Mock()
        s._ppd.get_name_owner.return_value = ":1.5"
        s.bus, s.hw, s.control = Mock(), Mock(), bt.ControlTermico()
        s.cookie = s._dueno_hold = None
        with patch.object(bt, "GLib", Mock()), patch.object(bt, "Gio", Mock()):
            s.bus.call_sync.return_value.unpack.return_value = ("performance",)
            self.assertFalse(s._tomar_hold())
            self.assertEqual([x.args[3] for x in s.bus.call_sync.call_args_list], ["Get"])
            s.bus.call_sync.reset_mock()
            s.bus.call_sync.return_value.unpack.side_effect = [("balanced",), (10,)]
            self.assertTrue(s._tomar_hold())
            self.assertEqual([x.args[3] for x in s.bus.call_sync.call_args_list], ["Get", "HoldProfile"])
            self.assertEqual(s._dueno_hold, ":1.5")
            s._ppd.get_name_owner.return_value = ":1.8"
            with patch.object(bt.GLib, "get_monotonic_time", return_value=3_000_000):
                s._on_dueno_ppd(s._ppd, None)
            self.assertIsNone(s.cookie)
            s._liberar_hold()
            self.assertNotIn("ReleaseProfile", [x.args[3] for x in s.bus.call_sync.call_args_list])


class TestSysfsHelpers(unittest.TestCase):
    def test_parsear_proc_stat(self):
        muestra = "cpu  100 0 50 800 50 0 0 0 0 0\ncpu0 50 0 25 400 25 0 0 0 0 0\n"
        self.assertEqual(bt.parsear_proc_stat(muestra), (150, 1000))

    def test_buscar_zona_termica_prefiere_tcpu_e_ignora_hwmon(self):
        with tempfile.TemporaryDirectory() as tmp:
            raiz = Path(tmp)
            (raiz / "thermal_zone0").mkdir()
            (raiz / "thermal_zone0" / "type").write_text("acpitz\n")
            (raiz / "thermal_zone0" / "temp").write_text("41000\n")

            (raiz / "thermal_zone5").mkdir()
            (raiz / "thermal_zone5" / "type").write_text("TCPU\n")
            (raiz / "thermal_zone5" / "temp").write_text("43050\n")

            elegida = bt.SysfsHardware.buscar_zona_termica(raiz)
            self.assertEqual(elegida, raiz / "thermal_zone5" / "temp")


if __name__ == "__main__":
    unittest.main()
