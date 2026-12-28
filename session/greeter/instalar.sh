#!/usr/bin/env bash
set -eu

aqui="$(cd "$(dirname "$0")" && pwd)"
destino="${DESTDIR:-}"
binario="${BOOKOS_GREETER_BIN:-$aqui/../../target/release/bookos-greeter}"

if [ ! -x "$binario" ]; then
    echo "Compila primero: cargo build --release -p bookos-greeter" >&2
    exit 1
fi
greetd_bin=/usr/bin/greetd
if [ -z "$destino" ]; then
    if [ "$(id -u)" -ne 0 ]; then
        echo "Hace falta root: sudo bash session/greeter/instalar.sh" >&2
        exit 1
    fi
    if ! command -v greetd >/dev/null 2>&1; then
        echo "Falta greetd; instala greetd antes de continuar." >&2
        exit 1
    fi
    if ! command -v cage >/dev/null 2>&1 && [ ! -x /usr/local/bin/bookos-comp ] && [ ! -x /usr/libexec/bookos-comp ]; then
        echo "Falta bookos-comp o cage; instala BookOS o cage antes de continuar." >&2
        exit 1
    fi
    if { [ ! -f /etc/pam.d/greetd ] && [ ! -f /usr/lib/pam.d/greetd ]; } || [ ! -x /usr/local/bin/bookos-session ]; then
        echo "Hace falta la política PAM de greetd y BookOS instalado con session/instalar.sh." >&2
        exit 1
    fi
    greetd_bin="$(command -v greetd)"
    if ! id bookos-greeter >/dev/null 2>&1; then
        useradd --system --create-home --home-dir /var/lib/bookos-greeter \
            --shell /usr/sbin/nologin bookos-greeter
    fi
fi

install -Dm755 "$binario" "$destino/usr/local/libexec/bookos-greeter"
relevo_bin="${BOOKOS_RELEVO_BIN:-$aqui/../../target/release/bookos-relevo}"
if [ ! -x "$relevo_bin" ]; then
    echo "Compila primero: cargo build --release -p bookos-relevo" >&2
    exit 1
fi
install -Dm755 "$relevo_bin" "$destino/usr/local/libexec/bookos-relevo"
# Contraseña o huella a la vez: ver README.md.
modulo="${BOOKOS_PAM_HUELLA:-$aqui/../../target/release/libpam_bookos_huella.so}"
if [ ! -f "$modulo" ]; then
    echo "Compila primero: cargo build --release -p bookos-pam-huella" >&2
    exit 1
fi
install -Dm755 "$modulo" "$destino/usr/lib64/security/pam_bookos_huella.so"
install -Dm644 "$aqui/bookos-greetd.pam" "$destino/etc/pam.d/bookos-greetd"
# Los permisos de administrador usan el mismo módulo, y por eso se instala aquí:
# sin él, o con uno anterior, ese servicio no dejaría autorizar nada. No se pisa
# un polkit-1 puesto a mano.
if [ -e /etc/pam.d/password-auth ] && [ ! -e "$destino/etc/pam.d/polkit-1" ]; then
    install -Dm644 "$aqui/../bookos-polkit.pam" "$destino/etc/pam.d/polkit-1"
fi
# Sin el cage parcheado se arranca con el de serie: funciona, pero con el
# touchpad lento y sin toque para hacer clic.
cage_bin="${BOOKOS_CAGE_BIN:-$aqui/../../target/bookos-cage}"
if [ -x "$cage_bin" ]; then
    install -Dm755 "$cage_bin" "$destino/usr/local/libexec/bookos-cage"
else
    echo "Aviso: no está $cage_bin; compílalo con session/greeter/cage/compilar.sh." >&2
fi
# Cada sesión deja aquí su apariencia; con el bit pegajoso, como /tmp, nadie
# puede borrar ni sustituir la carpeta de otro.
install -d -m 1777 "$destino/var/lib/bookos/apariencia"
install -Dm755 "$aqui/bookos-greeter-start" "$destino/usr/local/libexec/bookos-greeter-start"
# La reinstalación actualiza el ejecutable, pero conserva los ajustes locales.
if [ ! -e "$destino/etc/greetd/bookos.toml" ]; then
    install -Dm644 "$aqui/bookos.toml" "$destino/etc/greetd/bookos.toml"
fi
# Las instalaciones de antes de pam_bookos_huella no tienen `service`: sin él
# greetd usa el `greetd` de Fedora y la huella vuelve a ir antes que la
# contraseña. Se añade sin tocar lo demás que haya en el fichero.
if ! grep -q '^\[general\]' "$destino/etc/greetd/bookos.toml"; then
    printf '[general]\nservice = "bookos-greetd"\n\n%s\n' \
        "$(cat "$destino/etc/greetd/bookos.toml")" > "$destino/etc/greetd/bookos.toml.nuevo"
    mv "$destino/etc/greetd/bookos.toml.nuevo" "$destino/etc/greetd/bookos.toml"
    chmod 644 "$destino/etc/greetd/bookos.toml"
fi
# /etc/default/bookos-greeter ya no se crea: con XKB_DEFAULT_LAYOUT=es dentro
# tapaba la distribución del sistema, la que deja el asistente de primer
# arranque. Sin él, bookos-greeter-start la toma de localed.
install -Dm644 "$aqui/50-bookos-greeter.rules" "$destino/etc/polkit-1/rules.d/50-bookos-greeter.rules"
# Cambio rápido de usuario: el guion que llaman el menú del logo, el bloqueo y
# el greeter, la segunda ventana de inicio por terminal y su permiso.
install -Dm755 "$aqui/bookos-cambiar-usuario" "$destino/usr/local/bin/bookos-cambiar-usuario"
install -Dm644 "$aqui/51-bookos-cambiar-usuario.rules" "$destino/etc/polkit-1/rules.d/51-bookos-cambiar-usuario.rules"
install -d "$destino/etc/systemd/system"
install -Dm644 "$aqui/bookos-relevo.socket" "$destino/etc/systemd/system/bookos-relevo.socket"
install -Dm644 "$aqui/bookos-relevo.service" "$destino/etc/systemd/system/bookos-relevo.service"
sed "s|@GREETD@|$greetd_bin|" "$aqui/bookos-greetd@.service" > "$destino/etc/systemd/system/bookos-greetd@.service.nuevo"
mv "$destino/etc/systemd/system/bookos-greetd@.service.nuevo" "$destino/etc/systemd/system/bookos-greetd@.service"
chmod 644 "$destino/etc/systemd/system/bookos-greetd@.service"
install -d "$destino/etc/systemd/system/greetd.service.d"
# Limpia e invisibiliza tty1 antes de arrancar greetd y manda su salida fuera de
# la consola para que ningún mensaje de arranque o de servicio reaparezca en el
# breve hueco entre cage y el compositor.
printf '[Service]\nTTYPath=/dev/tty1\nTTYReset=yes\nTTYVHangup=yes\nTTYVTDisallocate=yes\nStandardOutput=null\nStandardError=journal\nExecStartPre=-/bin/sh -c '\''printf "\\033[?25l\\033[30;40m\\033[3J\\033[2J\\033[H" > /dev/tty1 2>/dev/null || true'\''\nExecStart=\nExecStart=%s --config /etc/greetd/bookos.toml\n' \
    "$greetd_bin" > "$destino/etc/systemd/system/greetd.service.d/bookos.conf"
chmod 644 "$destino/etc/systemd/system/greetd.service.d/bookos.conf"
if [ -z "$destino" ]; then
    systemctl daemon-reload
    systemctl enable --now bookos-relevo.socket
fi
echo "Greeter instalado. No se ha activado greetd ni detenido el gestor actual."
echo "Consulta session/greeter/README.md para activarlo y volver al gestor anterior."
