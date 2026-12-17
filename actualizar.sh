#!/usr/bin/env bash
# Compila e instala la versión del árbol de trabajo: lo de siempre tras un
# cambio, en una orden. Se ejecuta como usuario normal, **no** con sudo: pide la
# contraseña solo para instalar.
#
#     ./actualizar.sh
#
# Después hay que cerrar sesión y volver a entrar: el compositor que está
# corriendo sigue siendo el viejo hasta que se relanza.
set -euo pipefail

uso() {
    cat <<'AYUDA'
Uso: ./actualizar.sh [--check] [--offline] [--sin-extras]

Compila e instala solamente el código local de este árbol.
  --check       comprueba el árbol y muestra el plan, sin compilar ni usar sudo
  --offline     obliga a Cargo a usar sólo las dependencias en caché
  --sin-extras omite Extras en esta actualización; no desinstala nada
AYUDA
}

solo_comprobar=0
offline=()
extras=1
for arg in "$@"; do
    case "$arg" in
        --check|--comprobar|--dry-run) solo_comprobar=1 ;;
        --offline) offline=(--offline) ;;
        --sin-extras) extras=0 ;;
        -h|--help) uso; exit 0 ;;
        *) printf 'Opción desconocida: %s\n' "$arg" >&2; uso >&2; exit 2 ;;
    esac
done

if [ "$solo_comprobar" -eq 0 ] && [ "$(id -u)" -eq 0 ]; then
    # Cargo nunca debe compilar como root: deja ficheros que la usuaria no
    # puede actualizar luego.
    echo "Ejecútalo sin sudo: ./actualizar.sh (la contraseña se pide al instalar)." >&2
    exit 1
fi

aqui="$(cd "$(dirname "$0")" && pwd)"
cd "$aqui"
for herramienta in cargo python3; do
    if ! command -v "$herramienta" >/dev/null 2>&1; then
        printf 'Falta %s. Instálalo antes de continuar.\n' "$herramienta" >&2
        exit 1
    fi
done

# El greeter solo se toca si ya está puesto: instalarlo de cero crea una cuenta
# de sistema y cambia greetd, y eso no es «actualizar».
paquetes=(bookos-comp bookos-system bookos-budsd)
artefactos=(bookos-comp bookos-system bookos-budsd)
greeter=0
if [ -x /usr/local/libexec/bookos-greeter ]; then
    greeter=1
    paquetes+=(bookos-greeter bookos-pam-huella bookos-relevo)
    artefactos+=(bookos-greeter libpam_bookos_huella.so bookos-relevo)
fi
opciones_sesion=()
if [ -x /usr/local/bin/bookos-comp ]; then
    opciones_sesion+=(--actualizar)
fi
if [ "$extras" -eq 1 ]; then
    paquetes+=(bookos-extras)
    artefactos+=(bookos-extras)
    opciones_sesion+=(--extras)
fi
args_cargo=()
for paquete in "${paquetes[@]}"; do
    args_cargo+=(-p "$paquete")
done

# Sin resolver dependencias ni ejecutar build.rs. El build real sí valida
# Cargo.lock completo con --locked.
[ -r Cargo.lock ] || { echo "Falta Cargo.lock en el árbol local." >&2; exit 1; }
target_dir="$(
    cargo metadata --format-version 1 --no-deps --locked --offline |
        python3 -c '
import json, sys
m = json.load(sys.stdin)
members = set(m["workspace_members"])
missing = set(sys.argv[1:]) - {p["name"] for p in m["packages"] if p["id"] in members}
if missing:
    sys.exit("Faltan paquetes del árbol local: " + ", ".join(sorted(missing)))
print(m["target_directory"])
' "${paquetes[@]}"
)"
if [ "$solo_comprobar" -eq 1 ]; then
    printf 'Árbol local: %s\nCargo target: %s\nPaquetes release: %s\n' \
        "$aqui" "$target_dir" "${paquetes[*]}"
    echo "No se ha compilado, descargado ni instalado nada."
    exit 0
fi

if ! command -v sudo >/dev/null 2>&1; then
    echo "Falta sudo para la fase de instalación." >&2
    exit 1
fi
if ! command -v kwin_wayland >/dev/null 2>&1 || ! python3 -c 'import PySide6.QtWidgets' >/dev/null 2>&1; then
    echo "La recuperación gráfica requiere kwin_wayland, python3 y PySide6 (QtWidgets)." >&2
    exit 1
fi
if [ "$greeter" -eq 1 ] && ! command -v greetd >/dev/null 2>&1; then
    echo "El greeter está instalado, pero falta greetd." >&2
    exit 1
fi

echo "==> Compilando en release: ${paquetes[*]}"
# No deducir la ruta a partir de target/release: puede haber un directorio
# personalizado o una subcarpeta de arquitectura. Solo se instala lo que
# Cargo devuelve en este build exitoso, incluidos artefactos reutilizados.
release_dir="$(
    cargo build --locked --release --message-format=json-render-diagnostics \
        "${offline[@]}" "${args_cargo[@]}" |
        python3 -c '
import json, os, sys
from pathlib import Path
needed = set(sys.argv[1:])
found = {}
for line in sys.stdin:
    try:
        msg = json.loads(line)
    except ValueError:
        print(line, end="", file=sys.stderr)
        continue
    if msg["reason"] == "compiler-message":
        rendered = msg["message"].get("rendered")
        if rendered:
            print(rendered, end="", file=sys.stderr)
    elif msg["reason"] == "compiler-artifact":
        outputs = [msg["executable"]] if msg.get("executable") else msg["filenames"]
        for output in outputs:
            path = Path(output)
            if path.name in needed and path.is_file() and (path.suffix == ".so" or os.access(path, os.X_OK)):
                found[path.name] = path.parent
missing = needed - found.keys()
if missing:
    sys.exit("Cargo no devolvió los artefactos release: " + ", ".join(sorted(missing)))
dirs = set(found.values())
if len(dirs) != 1:
    sys.exit("Los artefactos release no están en un directorio común; no se ha instalado nada.")
print(dirs.pop())
' "${artefactos[@]}"
)"

echo "==> Instalando la sesión (pide la contraseña)"
sudo "$aqui/session/instalar.sh" --release-dir "$release_dir" "${opciones_sesion[@]}"
if [ "$greeter" -eq 1 ]; then
    echo "==> Instalando la pantalla de acceso"
    sudo env BOOKOS_GREETER_BIN="$release_dir/bookos-greeter" \
        BOOKOS_RELEVO_BIN="$release_dir/bookos-relevo" \
        BOOKOS_PAM_HUELLA="$release_dir/libpam_bookos_huella.so" \
        bash "$aqui/session/greeter/instalar.sh"
fi

# Lo que se instaló tiene que ser lo devuelto por Cargo, no una copia antigua.
comprobar() {
    if ! cmp -s "$release_dir/$1" "$2"; then
        echo "ERROR: $2 no coincide con $release_dir/$1" >&2
        exit 1
    fi
}
comprobar bookos-comp /usr/local/bin/bookos-comp
comprobar bookos-system /usr/local/libexec/bookos-system
comprobar bookos-budsd /usr/local/libexec/bookos-budsd
if [ "$greeter" -eq 1 ]; then
    comprobar bookos-greeter /usr/local/libexec/bookos-greeter
    comprobar bookos-relevo /usr/local/libexec/bookos-relevo
    comprobar libpam_bookos_huella.so /usr/lib64/security/pam_bookos_huella.so
fi
if [ "$extras" -eq 1 ]; then
    comprobar bookos-extras /usr/local/bin/bookos-extras
fi

# No activar unidades que ya estaban desactivadas/intencionadamente paradas.
if ! systemctl --user daemon-reload || ! systemctl --user try-restart bookos-budsd.service; then
    echo "Aviso: no se pudo refrescar el servicio de Buds; se usará la versión nueva al reiniciar." >&2
fi
if [ "$extras" -eq 1 ] && ! systemctl --user try-restart bookos-extras.service; then
    echo "Aviso: Extras está instalado; no se pudo refrescar su servicio." >&2
fi

echo
echo "Listo. Cierra sesión y vuelve a entrar para usar la versión nueva."
