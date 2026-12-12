---
description: Los scripts de un solo uso son archivos ZIP con formato de módulo que el gestor de KernelSU ejecuta una vez en un shell root en lugar de instalarlos. Abarca la estructura del paquete, params.json y la publicación.
---

# Scripts de un solo uso {#one-shot-scripts}

Un script de un solo uso es un ZIP que el gestor de KernelSU **ejecuta una vez** en lugar de instalarlo. Se empaqueta como un módulo, pero no queda nada en el dispositivo: el gestor extrae el ZIP en un directorio privado, solicita los parámetros que este declara, muestra el código fuente de `action.sh` y lo ejecuta en un shell root. Sirve para tareas como desbloquear un ajuste oculto o exportar un registro; todo lo que deba ejecutarse en el arranque o modificar las particiones del sistema debe ser un [módulo](module.md).

## Estructura del paquete {#package-layout}

```txt
<id>-<version>.zip
├── module.prop      # los campos habituales de module.prop + oneshot=true
├── action.sh        # obligatorio: el script que ejecuta el gestor
├── params.json      # opcional: parámetros que se solicitan antes de ejecutar
├── customize.sh     # opcional: solo se usa si el ZIP se instala como módulo
└── other files      # datos que el script lee mediante $MODPATH
```

`module.prop` usa los mismos campos que un [módulo](module.md#module-prop) y añade `oneshot`:

```txt
id=example_script
name=Example Script
version=v1
versionCode=1
author=Alice
description=Does a thing once
oneshot=true
```

`oneshot` se lee igual que `metamodule`: el valor, ignorando los espacios en blanco que lo rodean, es `1` o `true` (sin distinguir mayúsculas de minúsculas). Cualquier otro valor, o la ausencia de la línea `oneshot`, indica un módulo normal.

No se deben incluir archivos exclusivos de los módulos, como `post-fs-data.sh`, `service.sh`, `system.prop`, `sepolicy.rule` o un directorio `system/`: nunca se usan en una ejecución de un solo uso. Un script de un solo uso no puede ser un metamódulo.

## Ejecución de un script {#running-a-script}

Hay dos formas de ejecutar un script de un solo uso:

- **Desde la tienda de módulos**: las entradas del registro de [KernelSU Modules](https://modules.kernelsu.org) con `kind: script` muestran una insignia "Script" y un botón **Ejecutar** en lugar de **Instalar**. La descarga se verifica con el tamaño y el SHA-256 del registro, y `module.prop` debe contener el `id` registrado.
- **Desde un ZIP local**: si se selecciona un único ZIP del almacenamiento (o se abre uno desde otra aplicación) y su `module.prop` tiene `oneshot=true`, se abre la página de ejecución en lugar del instalador. La página también ofrece la opción **Instalar como módulo de todos modos**.

Antes de ejecutar, el gestor comprueba que `module.prop` declare `oneshot` con un `id` válido y que `action.sh` exista en la raíz del ZIP, y a continuación extrae el ZIP. Se rechazan las rutas absolutas, `..`, los enlaces simbólicos y los archivos especiales, y el contenido extraído está limitado a 64 MiB y 4096 entradas.

La página de ejecución muestra el formulario de parámetros, el código fuente de `action.sh` y la última ejecución en este dispositivo. Tras una confirmación, el gestor ejecuta el script en un nuevo shell root en el espacio de nombres de montaje global, igual que el botón de Acción de un módulo:

```sh
cd <dir> && <env> /data/adb/ksu/bin/busybox sh ./action.sh </dev/null
```

La salida se muestra igual que la salida de Acción y se puede guardar. Después, el directorio extraído se elimina. El gestor solo recuerda la última ejecución (versión y código de salida); no existe un estado de instalación ni comprobación de actualizaciones.

### Variables de entorno {#environment-variables}

| Variable | Valor |
| --- | --- |
| `ASH_STANDALONE` | `1` |
| `KSU` | `true` |
| `KSU_VER`, `KSU_VER_CODE`, `KSU_KERNEL_VER_CODE` | versiones de KernelSU, igual que para los módulos |
| `KSU_LATE_LOAD` | `1` solo en [modo de carga tardía](module.md#late-load-mode) |
| `KSU_MODULE` | el ID del script |
| `KSU_ONESHOT` | `1`, para distinguir una ejecución de un solo uso del botón de Acción de un módulo instalado |
| `MODPATH` | el directorio de extracción; los archivos de datos deben leerse desde aquí |
| `PATH` | `$PATH:/data/adb/ksu/bin` |
| `KSU_PARAM_<KEY>` | una por parámetro, ver [`params.json`](#params-json) |

Stdin es `/dev/null`, por lo que el script no puede leer entradas de forma interactiva; en su lugar hay que declarar parámetros.

### Códigos de salida {#exit-codes}

| Código de salida | Significado |
| --- | --- |
| `0` | Éxito. |
| `2` | No aplicable a este dispositivo; se muestra como un aviso, no como un fallo. |
| cualquier otro | Fallo. |

## `params.json` {#params-json}

`params.json` es opcional. Se ubica en la raíz del ZIP, es JSON en UTF-8 y ocupa como máximo 64 KiB. El gestor construye un formulario a partir de él y pasa cada valor a `action.sh` como `KSU_PARAM_<KEY>`.

```json
{
  "schemaVersion": 1,
  "params": [
    {
      "key": "ENABLE_FASTBOOT",
      "type": "bool",
      "label": "Also enable fastboot",
      "description": "Optional longer help text",
      "default": true
    },
    { "key": "MODE", "type": "enum", "label": "Mode", "default": "a",
      "options": [ { "value": "a", "label": "A" }, { "value": "b" } ] },
    { "key": "NAME", "type": "string", "label": "Name", "default": "", "maxLength": 64,
      "required": false },
    { "key": "COUNT", "type": "int", "label": "Count", "default": 1, "min": 0, "max": 10 }
  ]
}
```

| Campo | Regla |
| --- | --- |
| `schemaVersion` | Debe ser `1`. |
| `params` | Hasta 16 parámetros. |
| `key` | `^[A-Z][A-Z0-9_]{0,31}$`, única. El valor llega al script como `KSU_PARAM_<key>`. |
| `type` | `bool`, `enum`, `string` o `int`. |
| `label` | Obligatorio, de 1 a 200 caracteres. Las etiquetas se muestran tal como están escritas (un solo idioma). |
| `description` | Opcional, mismas reglas que `label`. |

Según el tipo:

| Tipo | Campos | Se pasa como |
| --- | --- | --- |
| `bool` | `default`: `true` / `false` (por defecto `false`). | `true` / `false` |
| `enum` | `options`: de 1 a 32 entradas `{value, label?}`; `value` coincide con `^[A-Za-z0-9._-]{1,64}$` y es único. `default` debe ser uno de los valores (por defecto: la primera opción). | el valor de la opción |
| `string` | `default` (por defecto `""`), `maxLength` de 1 a 1024 (por defecto 256), `required` (por defecto `false`; se permite un valor vacío salvo que sea obligatorio). Los valores no pueden contener NUL ni saltos de línea. | tal como se introdujo |
| `int` | `min` / `max` opcionales y `default` (por defecto `min`, o `0` si no hay `min`); enteros con signo de 32 bits. | decimal |

El `default` de cada parámetro debe cumplir sus propias restricciones. Si `params.json` no es válido, el gestor se niega a ejecutar el script.

::: warning
No hay ninguna comprobación de formato para los valores `string`. Cada valor se pasa entre comillas simples, por lo que el shell que inicia `action.sh` nunca lo expande, pero `action.sh` debe igualmente validarlo y entrecomillarlo al usarlo.
:::

## Ejemplo {#example}

```sh
#!/system/bin/sh
# action.sh
MODPATH=${MODPATH:-${0%/*}}

if [ "$(getprop ro.miui.ui.version.name)" = "" ]; then
  echo "Not a MIUI device"
  exit 2
fi

echo "Mode: ${KSU_PARAM_MODE:-a}"
if [ "$KSU_PARAM_ENABLE_FASTBOOT" = "true" ]; then
  sh "$MODPATH/fastboot.sh" || exit 1
fi
echo "Done"
```

## Compatibilidad con gestores anteriores {#compatibility-with-older-managers}

Los gestores sin soporte para scripts de un solo uso instalan el ZIP como un módulo normal cuyo botón de Acción ejecuta `action.sh`. Conviene que `action.sh` siga funcionando también en ese caso: ahí `KSU_ONESHOT`, `MODPATH` y `KSU_PARAM_*` no están definidas y el directorio de trabajo es el directorio del módulo. Hay que recurrir a valores por defecto, como en el ejemplo anterior:

```sh
MODPATH=${MODPATH:-${0%/*}}
MODE=${KSU_PARAM_MODE:-a}
```

## Publicación {#publishing}

Para publicar un script de un solo uso en [KernelSU Modules](https://modules.kernelsu.org), hay que establecer `kind: script` en `module.yaml`. Consultar [Script entries](https://github.com/KernelSU-Modules/tools/blob/main/docs/developers/module-yaml.md#script-entries-kind-script) para conocer las reglas del registro.
