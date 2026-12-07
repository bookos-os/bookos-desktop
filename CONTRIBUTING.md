# Cómo contribuir

Gracias por querer mejorar BookOS Desktop. Antes de nada, una advertencia: es
software propietario (consulta la [licencia](LICENSE)). El código está a la
vista, pero copiarlo, modificarlo o redistribuirlo requiere autorización por
escrito de BookOS. Esto afecta a cómo se puede colaborar.

## Avisar de un fallo o proponer una mejora

Es la forma más útil de ayudar y no necesita ningún permiso. Abre un
[issue](https://github.com/bookos-os/bookos-desktop/issues/new/choose) con la
plantilla que corresponda. Para que podamos reproducir un fallo, incluye:

- los pasos mínimos para que ocurra;
- dónde lo ves: anidado dentro de otro escritorio (`winit`) o en la sesión
  BookUI real (DRM/KMS);
- el registro: en la sesión real está en `$XDG_RUNTIME_DIR/bookos-session.log`.

Las vulnerabilidades **no** van en un issue público. Sigue la
[política de seguridad](SECURITY.md).

## Enviar código

Por la licencia, solo podemos incorporar código ajeno si antes acordamos por
escrito cómo se hace. Así que, antes de ponerte a programar, abre un issue con
lo que quieres cambiar y espera a que te contestemos. Un pull request que llega
sin ese acuerdo puede quedarse sin revisar, por bueno que sea.

Si ya lo hemos hablado, esto es lo que miramos al revisar:

- **Idioma.** Comentarios, mensajes de commit, nombres de tests y trazas, en
  castellano. Los identificadores pueden ir en inglés si lo impone un tipo o un
  trait de fuera.
- **Comentarios que explican por qué.** Qué alternativa se descartó, qué
  invariante no se ve en el código, qué mediste y cuánto dio. Lo que ya dice el
  código no hace falta comentarlo.
- **Cambios acotados.** Toca solo lo que necesitas. No reformatees ni renombres
  nada que no venga a cuento: ensucia el diff y esconde el cambio de verdad.
- **Sin dependencias nuevas** sin hablarlo antes en el issue.
- **Errores visibles.** En Rust, propaga los errores con `?`. Nada de
  `.unwrap()`; usa `.expect()` solo cuando el invariante sea local y el mensaje
  lo enuncie.
- **Capturas** si cambia algo que se ve, antes y después, en tema claro y
  oscuro.

## Compilar y comprobar

Las dependencias del sistema y el resto de pruebas están en el
[README](README.md#build-and-verify). Antes de abrir el pull request:

```bash
test_config=$(mktemp -d)
XDG_CONFIG_HOME="$test_config" cargo test --workspace -- --test-threads=1
cargo clippy --workspace --all-targets
rustfmt --edition 2024 <archivos que has tocado>
```

Los tests comparten ajustes de apariencia: con un `XDG_CONFIG_HOME` temporal y
en serie no se pisan entre ellos ni tocan tu sesión. Pasa `rustfmt` solo por
los archivos que has cambiado, porque `cargo fmt` reformatea también archivos
que no son tuyos.

Si un test falla, arregla el código, no el test. Algunos fallos ya están
identificados y aparecen en la hoja de ruta del README.

## Conducta

Al participar aceptas el [código de conducta](CODE_OF_CONDUCT.md).
