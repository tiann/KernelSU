---
description: Guía para desarrollar módulos de KernelSU, que incluye la estructura del módulo, module.prop, el instalador customize.sh, los scripts de arranque y el modo de carga tardía.
---

# Guía de módulos {#module-guide}

KernelSU ofrece un mecanismo de módulos que permite modificar el directorio del sistema manteniendo la integridad de la partición del sistema. Este mecanismo se conoce comúnmente como "systemless".

El mecanismo de módulos de KernelSU es casi idéntico al de Magisk. Si ya conoces el desarrollo de módulos para Magisk, desarrollar módulos para KernelSU es muy parecido. Puedes saltarte la introducción a los módulos que sigue y leer únicamente [Diferencias con Magisk](difference-with-magisk.md).

::: warning EL METAMÓDULO SOLO ES NECESARIO PARA MODIFICAR ARCHIVOS DEL SISTEMA
KernelSU usa una arquitectura de [metamódulos](metamodule.md) para montar el directorio `system`. **Solo si tu módulo necesita modificar archivos de `/system`** (mediante el directorio `system`) tendrás que instalar un metamódulo (como [meta-overlayfs](https://github.com/tiann/KernelSU/releases)). Las demás funciones de los módulos, como los scripts, las reglas de sepolicy y system.prop, funcionan sin un metamódulo.
:::

## WebUI {#webui}

Los módulos de KernelSU pueden mostrar interfaces e interactuar con los usuarios. Para más detalles, consulta la [documentación de WebUI](module-webui.md).

## Configuración de módulos {#module-configuration}

KernelSU incluye un sistema de configuración integrado que permite a los módulos almacenar ajustes de tipo clave-valor, persistentes o temporales. Para más detalles, consulta la [documentación de Configuración de módulos](module-config.md).

## Scripts de un solo uso {#one-shot-scripts}

Un ZIP de módulo también puede ser un script de un solo uso que el gestor de KernelSU ejecuta una vez en lugar de instalarlo. Para más detalles, consulta la [documentación de Scripts de un solo uso](module-script.md).

## BusyBox {#busybox}

KernelSU incluye un binario de BusyBox con todas las funciones (incluido soporte completo de SELinux). El ejecutable se encuentra en `/data/adb/ksu/bin/busybox`. El BusyBox de KernelSU admite el "ASH Standalone Shell Mode", que se puede activar y desactivar en tiempo de ejecución. Este modo Standalone significa que, al ejecutarse en el shell `ash` de BusyBox, cada comando usará directamente el applet integrado en BusyBox, sin importar lo que esté definido en `PATH`. Por ejemplo, comandos como `ls`, `rm` o `chmod` **NO** usarán lo que haya en `PATH` (en Android, por defecto serían `/system/bin/ls`, `/system/bin/rm` y `/system/bin/chmod`, respectivamente), sino que llamarán directamente a los applets internos de BusyBox. Esto garantiza que los scripts se ejecuten siempre en un entorno predecible y dispongan siempre del conjunto completo de comandos, sea cual sea la versión de Android en la que se ejecuten. Para forzar que un comando _no_ use BusyBox, hay que llamar al ejecutable con su ruta completa.

Todos los scripts de shell que se ejecutan en el contexto de KernelSU lo hacen en el shell `ash` de BusyBox con el modo Standalone habilitado. En lo que concierne a los desarrolladores de terceros, esto incluye todos los scripts de arranque y los scripts de instalación de módulos.

Para quienes quieran usar este modo Standalone fuera de KernelSU, hay 2 formas de habilitarlo:

1. Establecer la variable de entorno `ASH_STANDALONE` en `1` <br>Ejemplo: `ASH_STANDALONE=1 /data/adb/ksu/bin/busybox sh <script>`
2. Activarlo con opciones de la línea de comandos:<br>`/data/adb/ksu/bin/busybox sh -o standalone <script>`

Para asegurarse de que todos los shells `sh` que se ejecuten a continuación también funcionen en modo Standalone, la opción 1 es el método preferido (y es el que KernelSU y el gestor de KernelSU usan internamente), ya que las variables de entorno se heredan en los procesos hijo.

::: tip DIFERENCIA CON MAGISK
El BusyBox de KernelSU usa ahora el binario compilado directamente a partir del proyecto Magisk. **¡Gracias a Magisk!** Por lo tanto, no tienes que preocuparte por problemas de compatibilidad entre los scripts de BusyBox en Magisk y en KernelSU, ya que son exactamente iguales.
:::

## Módulos de KernelSU {#kernelsu-modules}

Un módulo de KernelSU es una carpeta ubicada en `/data/adb/modules` con la siguiente estructura:

```txt
/data/adb/modules
├── .
├── .
|
├── $MODID                  <--- La carpeta lleva como nombre el ID del módulo
│   │
│   │      *** Identidad del módulo ***
│   │
│   ├── module.prop         <--- Este archivo almacena los metadatos del módulo
│   │
│   │      *** Contenido principal ***
│   │
│   ├── system              <--- Esta carpeta se montará si skip_mount no existe
│   │   ├── ...
│   │   ├── ...
│   │   └── ...
│   │
│   │      *** Indicadores de estado ***
│   │
│   ├── skip_mount          <--- Si existe, KernelSU NO montará tu carpeta system
│   ├── disable             <--- Si existe, el módulo se deshabilitará
│   ├── remove              <--- Si existe, el módulo se eliminará en el próximo reinicio
│   │
│   │      *** Archivos opcionales ***
│   │
│   ├── post-fs-data.sh     <--- Este script se ejecutará en post-fs-data
│   ├── post-mount.sh       <--- Este script se ejecutará en post-mount
│   ├── service.sh          <--- Este script se ejecutará en el servicio late_start
│   ├── boot-completed.sh   <--- Este script se ejecutará al completarse el arranque
|   ├── uninstall.sh        <--- Este script se ejecutará cuando KernelSU elimine tu módulo
|   ├── action.sh           <--- Este script se ejecutará cuando el usuario pulse el botón Acción en la app de KernelSU
│   ├── system.prop         <--- Las propiedades de este archivo se cargarán como propiedades del sistema mediante resetprop
│   ├── sepolicy.rule       <--- Reglas de sepolicy personalizadas adicionales
│   ├── initrc/             <--- Los archivos .rc de este directorio se inyectarán en init.rc durante el arranque
│   │   ├── myservice.rc
│   │   └── ...
│   ├── preinit/            <--- preinit.conf y sus archivos, ejecutados antes de cargar la política de SELinux
│   │
│   │      *** Generados automáticamente, NO LOS CREES NI MODIFIQUES MANUALMENTE ***
│   │
│   ├── vendor              <--- Un enlace simbólico a $MODID/system/vendor
│   ├── product             <--- Un enlace simbólico a $MODID/system/product
│   ├── system_ext          <--- Un enlace simbólico a $MODID/system/system_ext
│   │
│   │      *** Se permite cualquier archivo o carpeta adicional ***
│   │
│   ├── ...
│   └── ...
|
├── another_module
│   ├── .
│   └── .
├── .
├── .
```

::: tip DIFERENCIA CON MAGISK
KernelSU no incluye soporte integrado para Zygisk, por lo que el módulo no contiene nada relacionado con Zygisk. Sin embargo, puedes usar [ZygiskNext](https://github.com/Dr-TSNG/ZygiskNext) para dar soporte a los módulos de Zygisk. En ese caso, el contenido del módulo de Zygisk es idéntico al que admite Magisk.
:::

### module.prop {#module-prop}

`module.prop` es el archivo de configuración de un módulo. En KernelSU, si un módulo no contiene este archivo, no se reconocerá como módulo. El formato de este archivo es el siguiente:

```txt
id=<string>
name=<string>
version=<string>
versionCode=<int>
author=<string>
description=<string>
updateJson=<url> (optional)
actionIcon=<path> (optional)
webuiIcon=<path> (optional)
```

- `id` debe coincidir con esta expresión regular: `^[a-zA-Z][a-zA-Z0-9._-]+$`<br>
  Ejemplo: ✓ `a_module`, ✓ `a.module`, ✓ `module-101`, ✗ `a module`, ✗ `1_module`, ✗ `-a-module`<br>
  Este es el **identificador único** de tu módulo. No debes cambiarlo una vez publicado.
- `versionCode` debe ser un **entero**. Se usa para comparar versiones.
- Los demás campos no mencionados arriba pueden ser cualquier cadena de **una sola línea**.
- Asegúrate de usar el tipo de salto de línea `UNIX (LF)` y no `Windows (CR+LF)` ni `Macintosh (CR)`.
- `actionIcon` y `webuiIcon` son rutas de iconos opcionales que se usan como
  iconos predeterminados del acceso directo a la acción del módulo y del acceso
  directo a la WebUI en el gestor. Estas rutas deben ser relativas al directorio
  raíz del módulo. Por ejemplo, `actionIcon=icon/icon.png` se resolverá como
  `<MODDIR>/icon/icon.png`.

::: tip DESCRIPCIÓN DINÁMICA
El campo `description` puede sobrescribirse dinámicamente en tiempo de ejecución mediante el sistema de configuración de módulos. Consulta [Sobrescribir la descripción del módulo](module-config.md#overriding-module-description) para más detalles.
:::

### Scripts de shell {#shell-scripts}

Lee la sección [Scripts de arranque](#boot-scripts) para entender la diferencia entre `post-fs-data.sh` y `service.sh`. Para la mayoría de los desarrolladores de módulos, `service.sh` debería ser suficiente si solo necesitan ejecutar un script de arranque; si necesitas ejecutar el script una vez completado el arranque, usa `boot-completed.sh`. Si quieres hacer algo después de montar OverlayFS, usa `post-mount.sh`.

En todos los scripts de tu módulo, usa `MODDIR=${0%/*}` para obtener la ruta del directorio base de tu módulo; **NO** escribas la ruta de tu módulo de forma fija en los scripts.

::: tip DIFERENCIA CON MAGISK
Puedes usar la variable de entorno `KSU` para determinar si un script se está ejecutando en KernelSU o en Magisk. Si se ejecuta en KernelSU, su valor será `true`.
:::

### Directorio `system` {#system-directory}

El contenido de este directorio se superpondrá a la partición `/system` del sistema una vez que este haya arrancado. Esto significa que:

::: tip REQUISITO DE METAMÓDULO
El directorio `system` solo se monta si tienes instalado un metamódulo que proporcione la funcionalidad de montaje (como `meta-overlayfs`). El metamódulo se encarga de cómo se montan los módulos. Consulta la [Guía de metamódulos](metamodule.md) para más información.
:::

1. Los archivos que tengan el mismo nombre que los del directorio correspondiente del sistema serán sobrescritos por los archivos de este directorio.
2. Las carpetas que tengan el mismo nombre que las del directorio correspondiente del sistema se fusionarán con las carpetas de este directorio.

Si quieres eliminar un archivo o una carpeta del directorio original del sistema, debes crear en el directorio del módulo un archivo con el mismo nombre que ese archivo o carpeta usando `mknod filename c 0 0`. De este modo, OverlayFS aplicará automáticamente un "whiteout" a ese archivo, como si se hubiera eliminado (la partición /system no se modifica realmente).

También puedes declarar en `customize.sh` una variable llamada `REMOVE` que contenga una lista de directorios sobre los que ejecutar operaciones de eliminación, y KernelSU ejecutará automáticamente `mknod <TARGET> c 0 0` en los directorios correspondientes del módulo. Por ejemplo:

```sh
REMOVE="
/system/app/YouTube
/system/app/Bloatware
"
```

La lista anterior ejecutará `mknod $MODPATH/system/app/YouTube c 0 0` y `mknod $MODPATH/system/app/Bloatware c 0 0`; `/system/app/YouTube` y `/system/app/Bloatware` se eliminarán cuando el módulo surta efecto.

Si quieres reemplazar un directorio del sistema, debes crear un directorio con la misma ruta en el directorio de tu módulo y, a continuación, establecer en él el atributo `setfattr -n trusted.overlay.opaque -v y <TARGET>`. De este modo, OverlayFS reemplazará automáticamente el directorio correspondiente del sistema (sin modificar la partición /system).

Puedes declarar en tu archivo `customize.sh` una variable llamada `REPLACE` que incluya una lista de directorios que se van a reemplazar, y KernelSU realizará automáticamente las operaciones correspondientes en el directorio de tu módulo. Por ejemplo:

```sh
REPLACE="
/system/app/YouTube
/system/app/Bloatware
"
```

Esta lista creará automáticamente los directorios `$MODPATH/system/app/YouTube` y `$MODPATH/system/app/Bloatware`, y después ejecutará `setfattr -n trusted.overlay.opaque -v y $MODPATH/system/app/YouTube` y `setfattr -n trusted.overlay.opaque -v y $MODPATH/system/app/Bloatware`. Cuando el módulo surta efecto, `/system/app/YouTube` y `/system/app/Bloatware` quedarán reemplazados por directorios vacíos.

::: tip DIFERENCIA CON MAGISK
KernelSU usa una [arquitectura de metamódulos](metamodule.md) en la que el montaje se delega en metamódulos conectables. El metamódulo oficial `meta-overlayfs` usa el OverlayFS del kernel para las modificaciones systemless, mientras que Magisk usa magic mount (bind mount) integrado directamente en su núcleo. Ambos logran el mismo objetivo: modificar archivos de `/system` sin modificar físicamente la partición `/system`. El enfoque de KernelSU aporta más flexibilidad y reduce la superficie de detección.
:::

Si te interesa OverlayFS, se recomienda leer la [documentación sobre OverlayFS](https://docs.kernel.org/filesystems/overlayfs.html) del kernel de Linux. Para más detalles sobre el sistema de metamódulos de KernelSU, consulta la [Guía de metamódulos](metamodule.md).

### system.prop {#system-prop}

Este archivo sigue el mismo formato que `build.prop`. Cada línea tiene la forma `[key]=[value]`.

### sepolicy.rule {#sepolicy-rule}

Si tu módulo requiere parches de sepolicy adicionales, añade esas reglas a este archivo. Cada línea de este archivo se tratará como una declaración de política.

### Inyección de initrc {#initrc-injection}

KernelSU ofrece un mecanismo para inyectar directivas Android Init RC personalizadas en el `init.rc` del sistema. Esto permite a los módulos registrar servicios de Android personalizados, definir disparadores (triggers) de propiedades o realizar otras acciones del lenguaje Init sin modificar la partición del sistema.

Durante el arranque, el módulo de kernel de KernelSU intercepta las llamadas al sistema `read()` y `fstat()`. Cuando el proceso init de Android lee `/system/etc/init/hw/init.rc`, KernelSU añade de forma transparente el contenido RC personalizado al final del archivo. El proceso init analiza estas directivas inyectadas igual que el contenido original de init.rc.

En el espacio de usuario, ksud concatena todos los archivos `.rc` de los módulos habilitados en un único archivo `modules.rc`, almacenado en la partición `/metadata`. Este archivo se regenera automáticamente cada vez que cambia el estado de un módulo (instalación, habilitación, deshabilitación, desinstalación, etc.).

#### Archivos initrc de módulos {#module-initrc-files}

Crea un subdirectorio `initrc/` en el directorio de tu módulo y coloca en él tus archivos `.rc`:

```txt
/data/adb/modules/<MODID>/
├── initrc/
│   ├── myservice.rc
│   └── another.rc
└── ...
```

::: tip
- Los archivos deben tener la extensión `.rc`.
- Mientras el módulo esté habilitado, se incluirán todos los archivos `.rc` del directorio `initrc/` (no se requiere permiso de ejecución).
- Los archivos se procesan en **orden alfabético de nombre de archivo** dentro del directorio, y los módulos se procesan en **orden alfabético de ID de módulo**.
:::

#### Archivos initrc generales {#general-initrc-files}

Además de los archivos RC a nivel de módulo, puedes colocar archivos `.rc` en el directorio global:

```txt
/data/adb/initrc.d/
├── myservice.rc
└── another.rc
```

::: warning Los archivos initrc generales requieren permiso de ejecución
A diferencia del directorio `initrc/` de los módulos, los archivos de `/data/adb/initrc.d/` **deben tener permisos de ejecución** para ser incluidos. Los archivos `.rc` no ejecutables se omitirán sin aviso.
:::

Los archivos generales de `initrc.d/` se procesan antes que cualquier archivo RC de los módulos.

#### Ejemplo {#example}

Este es un ejemplo de archivo `.rc` que registra un servicio de Android personalizado:

```rc
service myservice /data/adb/modules/mymodule/bin/myservice
    user root
    group root
    disabled
    seclabel u:r:ksu:s0

on property:sys.boot_completed=1
    start myservice
```

Si este archivo se coloca en `/data/adb/modules/mymodule/initrc/myservice.rc`, registrará un servicio llamado `myservice` durante el arranque y lo iniciará cuando se alcance `sys.boot_completed=1`.

#### Actualización manual {#manual-refresh}

Puedes forzar manualmente la regeneración de `modules.rc` con el siguiente comando (los cambios surten efecto en el siguiente arranque):

```sh
ksud initrc refresh
```

::: tip
- La inyección de initrc ocurre en una fase extremadamente temprana del arranque (cuando init lee init.rc), **antes** de post-fs-data y de que se ejecute cualquier script de módulo.
- init trata el contenido RC inyectado como parte del init.rc original, por lo que se admite toda la sintaxis del lenguaje Android Init (definiciones de servicios, disparadores, ajustes de propiedades, etc.).
- La inyección de initrc **no está disponible** en el **modo de carga tardía**, ya que en ese modo no se instalan los hooks de llamadas al sistema.
- La inyección de RC de módulos puede deshabilitarse pasando el parámetro `--no-custom-rc` al parchear la imagen con ksud.
:::

### preinit {#preinit}

Un módulo puede ejecutar algunas acciones **antes de que se cargue la política de SELinux y antes de que se analice init.rc**, por ejemplo para cargar un módulo de kernel, ejecutar un programa estático o escribir en procfs/sysfs. Colócalas en un directorio `preinit/` descrito por `preinit/preinit.conf`:

```txt
/data/adb/modules/<MODID>/
├── preinit/
│   ├── preinit.conf
│   ├── kmod/foo.ko
│   └── bin/fixup
└── ...
```

ksud copia el directorio `preinit/` completo de cada módulo habilitado a la partición `/metadata`. En el siguiente arranque, un ejecutor integrado en el módulo de kernel de KernelSU ejecuta las acciones cuando el init de primera etapa cede el control a `/system/bin/init selinux_setup`. En ese momento, `/metadata`, `/system` y `/vendor` están montados y `/proc`, `/sys` y `/dev` están disponibles, pero todavía no hay política, ni servicio de propiedades, ni ueventd. Los módulos se procesan en orden alfabético de ID de módulo.

#### preinit.conf {#preinit-conf}

Una acción por línea. Las líneas que empiezan por `#` y las líneas vacías se ignoran. Los argumentos se separan con espacios en blanco; usa comillas dobles para conservar los espacios dentro de un argumento, y `\"` / `\\` para una comilla o una barra invertida literales. Las variables **no** se expanden. Las rutas relativas lo son respecto al directorio preinit del módulo. Las líneas pueden tener como máximo 4 KB y el archivo, 64 KB.

| Acción | Sintaxis | Significado |
|---|---|---|
| `insmod` | `insmod <ko> [params...]` | Carga un módulo de kernel. Los símbolos no definidos se buscan en el kallsyms del kernel y se enlazan antes de `init_module`, por lo que el módulo puede usar símbolos no exportados; un módulo que no necesita ese enlace se carga con `finit_module`. Los parámetros se unen con espacios |
| `exec` | `exec [-t <ms>] <prog> [args...]` | Ejecuta un programa y espera a que termine. Un código de salida distinto de cero se considera un fallo. Por defecto, se mata el proceso tras 5000 ms |
| `write` | `write <path> <content>` | Escribe `content` en un archivo existente, sin salto de línea final. Pensado para procfs/sysfs |

Añade `?` a una acción para ignorar su fallo. Cualquier otra acción que falle detiene el resto de **ese** módulo; el siguiente módulo se ejecuta igualmente.

```txt
# preinit/preinit.conf
insmod   kmod/foo.ko  debug=1 name="a b"
insmod?  kmod/optional.ko
exec -t 10000  bin/fixup --flag
write    /proc/sys/kernel/printk_devkmsg on
```

Los programas iniciados por `exec` se ejecutan como root, con todas las capabilities y sin restricciones de SELinux. Su directorio de trabajo es el directorio preinit del módulo, stdin es `/dev/null` y stdout/stderr se reenvían al registro del kernel línea a línea con el prefijo `ksu_preinit[<MODID>]:`. El entorno contiene únicamente `KSU=true`, `KSU_PREINIT=1`, `MODID`, `PREINIT_DIR` y `PATH=/system/bin:/vendor/bin`.

::: warning LIMITACIONES
- No hay shell: solo funcionan los programas **enlazados estáticamente**; `/apex` todavía no está montado.
- `/dev` solo contiene los nodos creados por el init de primera etapa; ueventd no está en ejecución.
- El cargador de firmware no dispone del mecanismo de respaldo en espacio de usuario; el firmware debe poder cargarse directamente desde `/vendor/firmware` y rutas similares.
- Las propiedades no se pueden leer ni establecer.
- Solo están cargados los módulos de vendor de la primera etapa. Un `.ko` que dependa de símbolos de vendor_dlkm (que se carga en la segunda etapa) no se podrá cargar.
- Nada puede seguir en ejecución: todos los procesos que queden al terminar preinit se matan. Toda la etapa preinit está limitada a 30 segundos.
- Los cambios surten efecto en el **siguiente arranque**; una instalación en caliente no ejecuta preinit.
- El directorio y `preinit.conf` (así como los archivos `.ko` y de programa que se usen) deben pertenecer a root y no ser modificables por el grupo ni por otros. ksud se encarga de ello al copiar.
- ksud conserva los bits de permiso de cada archivo (salvo el de escritura para grupo/otros). El instalador asigna `0644` a los archivos del módulo, por lo que los programas ejecutados por `exec` necesitan `set_perm $MODPATH/preinit/bin/xxx 0 0 0755` en `customize.sh`.
:::

#### Espacio en /metadata {#space-on-metadata}

`/metadata` es pequeña (a menudo de unos 10 MB) y además contiene las claves de cifrado y el estado de las OTA. Por ello, ksud mantiene al menos 8 MB libres y usa como máximo 4 MB para preinit. Los módulos se copian en orden alfabético de ID de módulo; un módulo que no cabe se omite por completo y el instalador muestra una advertencia. Comprueba el resultado con:

```sh
ksud module preinit status
```

#### Protección contra bootloop {#bootloop-protection}

Antes de ejecutar cualquier acción, el ejecutor incrementa un contador de arranques, que ksud pone a cero cuando el arranque se completa. Tras 3 arranques seguidos que no se han completado, preinit se omite y permanece deshabilitado hasta que cambie el contenido preinit de algún módulo o hasta que ejecutes:

```sh
ksud module preinit reset
```

preinit tampoco se ejecuta en el modo de carga de batería (charger mode), y el modo seguro deshabilita todos los módulos, lo que elimina su contenido preinit para el siguiente arranque. Para salir manualmente de un bootloop, elimina `/metadata/vold/ksu/preinit` (o `/metadata/watchdog/ksu/preinit`, `/metadata/ksu/preinit`, el que exista) desde el Recovery, o bien arranca la imagen original con `fastboot boot` y elimínalo desde ahí.

::: tip
- preinit **no está disponible** en el **modo de carga tardía** ni en los dispositivos que no usan un init de dos etapas (dispositivos lanzados con system-as-root antes de Android 10).
- Cuando el kernel en ejecución no ejecuta preinit (modo de carga tardía, `preinit=0` o un kernel compilado sin esta función), ksud no copia nada a `/metadata` y `ksud module preinit status` indica los módulos como `unsupported`.
- preinit puede deshabilitarse por completo con el parámetro `preinit=0` del módulo de kernel de KernelSU, que `ksud boot-patch` / `boot-patch-v2` establecen con `--no-preinit`.
- Cualquiera que pueda escribir en `/metadata` puede ejecutar código en esta fase tan temprana. Instala únicamente módulos en los que confíes.
:::

## Instalador de módulos {#module-installer}

Un instalador de módulos de KernelSU es un módulo de KernelSU empaquetado en un archivo ZIP que se puede flashear desde el gestor de KernelSU. El instalador de módulos más sencillo es simplemente un módulo de KernelSU empaquetado como archivo ZIP.

```txt
module.zip
│
├── customize.sh                       <--- (Opcional, más detalles más adelante)
│                                           Este script será cargado (source) por update-binary
├── ...
├── ...  /* El resto de los archivos del módulo */
│
```

::: warning
Los módulos de KernelSU **NO** son compatibles con la instalación desde un Recovery personalizado.
:::

### Personalización {#customization}

Si necesitas personalizar el proceso de instalación del módulo, puedes crear opcionalmente en el instalador un script llamado `customize.sh`. El script de instalación del módulo **cargará este script con source** (no lo ejecutará) después de extraer todos los archivos y aplicar los permisos y el secontext predeterminados. Esto resulta muy útil si tu módulo requiere una configuración adicional según la ABI del dispositivo, o si necesitas establecer permisos o secontext especiales para algunos archivos de tu módulo.

Si quieres controlar y personalizar por completo el proceso de instalación, declara `SKIPUNZIP=1` en `customize.sh` para omitir todos los pasos de instalación predeterminados. Al hacerlo, tu `customize.sh` será responsable de instalarlo todo por sí mismo.

El script `customize.sh` se ejecuta en el shell `ash` del BusyBox de KernelSU con el modo Standalone habilitado. Están disponibles las siguientes variables y funciones:

#### Variables {#variables}

- `KSU` (bool): una variable que indica que el script se está ejecutando en el entorno de KernelSU; su valor siempre será true. Puedes usarla para distinguir entre KernelSU y Magisk.
- `KSU_VER` (string): la cadena de versión del KernelSU instalado actualmente (p. ej., `v0.4.0`).
- `KSU_VER_CODE` (int): el código de versión del KernelSU instalado actualmente en el espacio de usuario (p. ej., `10672`).
- `KSU_KERNEL_VER_CODE` (int): el código de versión del KernelSU instalado actualmente en el espacio del kernel (p. ej., `10672`).
- `BOOTMODE` (bool): siempre es `true` en KernelSU.
- `MODPATH` (path): la ruta donde deben instalarse los archivos de tu módulo.
- `TMPDIR` (path): un lugar donde puedes almacenar archivos temporalmente.
- `ZIPFILE` (path): el ZIP de instalación de tu módulo.
- `ARCH` (string): la arquitectura de CPU del dispositivo. El valor es `arm`, `arm64`, `x86` o `x64`.
- `IS64BIT` (bool): `true` si `$ARCH` es `arm64` o `x64`.
- `API` (int): el nivel de API (versión de Android) del dispositivo (p. ej., `23` para Android 6.0).
- `KSU_UAPI_VER` (int): la versión de la UAPI del espacio de usuario de KernelSU (ksud) (p. ej., `2`). Esta versión se incrementa cuando hay cambios incompatibles en el driver del kernel, y los módulos pueden usarla para comprobar la compatibilidad.
- `KSU_RUNTIME_MODE` (string): el modo de ejecución actual de KernelSU. Los valores posibles son `built-in` (también conocido como modo GKI, compilado dentro del kernel), `lkm` (cargado como módulo de kernel durante el arranque) o `late-load` (cargado como módulo de kernel después del arranque).
- `KSU_LATE_LOAD` (int?): si KernelSU se carga de forma tardía después del arranque, esta variable vale `1`; en caso contrario, no está definida.
- `KSU_HAS_HOT_INSTALL` (bool): `true` si el instalador admite la [instalación en caliente](#hot-install).

::: warning
En KernelSU, `MAGISK_VER_CODE` siempre es `25200` y `MAGISK_VER` siempre es `v25.2`. No uses estas dos variables para determinar si se está ejecutando KernelSU o no.
:::

#### Funciones {#functions}

```txt
ui_print <msg>
    imprime <msg> en la consola
    Evita usar 'echo', ya que no se mostrará en la consola de un recovery personalizado

abort <msg>
    imprime el mensaje de error <msg> en la consola y termina la instalación
    Evita usar 'exit', ya que omitirá los pasos de limpieza al terminar

set_perm <target> <owner> <group> <permission> [context]
    si no se establece [context], el valor predeterminado es "u:object_r:system_file:s0"
    esta función es una abreviatura de los siguientes comandos:
       chown owner.group target
       chmod permission target
       chcon context target

set_perm_recursive <directory> <owner> <group> <dirpermission> <filepermission> [context]
    si no se establece [context], el valor predeterminado es "u:object_r:system_file:s0"
    para todos los archivos de <directory>, llamará a:
       set_perm file owner group filepermission context
    para todos los directorios de <directory> (incluido él mismo), llamará a:
       set_perm dir owner group dirpermission context
```

### Instalación en caliente {#hot-install}

De forma predeterminada, un módulo recién instalado o actualizado se deja preparado en `/data/adb/modules_update` y solo surte efecto tras un reinicio. Si tu módulo no depende de nada que ocurra únicamente durante el arranque, `customize.sh` puede pedirle a KernelSU que lo aplique de inmediato:

```sh
# customize.sh
export MODULE_HOT_INSTALL_REQUEST=true
# Opcional: un script de tu módulo que se ejecutará cuando la nueva versión esté activa
export MODULE_HOT_RUN_SCRIPT=hotinstall.sh
```

La solicitud se evalúa en el momento de la instalación, de modo que es el módulo quien decide si hace falta un reinicio; por ejemplo, solicitando una instalación en caliente únicamente cuando la nueva versión no cambia sus archivos de `system`.

Una vez que el instalador (incluidos `customize.sh` y el `metainstall.sh` de un metamódulo) termina correctamente, KernelSU:

1. Reemplaza `/data/adb/modules/<id>` por la nueva versión. El directorio antiguo se aparta y solo se elimina en el siguiente arranque, de modo que los procesos y montajes que sigan usando la versión antigua continúan funcionando hasta entonces.
2. Carga el `sepolicy.rule` del módulo. Las reglas únicamente se añaden, así que las reglas que la nueva versión haya eliminado siguen activas hasta el siguiente reinicio.
3. Ejecuta `MODULE_HOT_RUN_SCRIPT`, una ruta relativa al directorio del módulo, del mismo modo que los scripts de arranque: en el espacio de nombres de montaje global y con el directorio del script como directorio de trabajo. Su salida se muestra en el instalador, stdin es `/dev/null` y `SIGPIPE` se ignora, por lo que los procesos en segundo plano no se matan cuando el instalador desaparece. El instalador espera hasta 30 segundos a que termine; inicia en segundo plano los servicios de larga duración. Si el script no existe, se omite.
4. No deja ningún indicador `update`, por lo que el gestor no pide reiniciar.

El módulo queda instalado en caliente aunque falle la carga de `sepolicy.rule` o aunque el script falle o agote el tiempo de espera; revisa la salida del instalador.

Como en cualquier instalación, esto habilita el módulo aunque la versión anterior estuviera deshabilitada.

Surten efecto de inmediato: los propios archivos del módulo, la WebUI, `action.sh` y la información de `module.prop`.

Solo se aplican en el siguiente arranque: los archivos situados en `system` y en los directorios de las demás particiones (montados por el metamódulo), `system.prop`, `initrc`, `preinit` y las etapas `post-fs-data.sh`, `post-mount.sh`, `service.sh` y `boot-completed.sh`. **No** se ejecutan durante una instalación en caliente, pero siguen ejecutándose en cada arranque como de costumbre. Si necesitas su efecto ahora, hazlo en `MODULE_HOT_RUN_SCRIPT`, por ejemplo iniciando tu servicio o llamando a `resetprop`.

La versión antigua no se detiene automáticamente, y `uninstall.sh` no se ejecuta en las actualizaciones. Si tu módulo ejecuta un daemon, `MODULE_HOT_RUN_SCRIPT` debe detener la instancia antigua antes de iniciar la nueva.

KernelSU recurre a aplicar el módulo en el siguiente reinicio, e imprime el motivo, cuando:

- El módulo que se está instalando es un metamódulo.
- El dispositivo está en modo seguro.
- `MODULE_HOT_RUN_SCRIPT` no es una ruta relativa a un archivo dentro del módulo (se rechazan los enlaces simbólicos que apuntan fuera del módulo).
- No se puede reemplazar el directorio del módulo.

## Scripts de arranque {#boot-scripts}

En KernelSU, los scripts se dividen en dos tipos según su modo de ejecución: modo post-fs-data y modo de servicio late_start.

- Modo post-fs-data
  - Esta etapa es BLOQUEANTE. El proceso de arranque se pausa hasta que termina la ejecución o hasta que transcurren 10 segundos.
  - Los scripts se ejecutan antes de que se monte ningún módulo. Esto permite al desarrollador de un módulo ajustar dinámicamente sus módulos antes de que se monten.
  - Esta etapa ocurre antes de que se inicie Zygote, lo que prácticamente equivale a decir antes que todo en Android.
  - **ADVERTENCIA:** usar `setprop` provocará un interbloqueo (deadlock) del proceso de arranque. Usa `resetprop -n <prop_name> <prop_value>` en su lugar.
  - **Ejecuta scripts en este modo solo si es necesario**.
- Modo de servicio late_start
  - Esta etapa es NO BLOQUEANTE. Tu script se ejecuta en paralelo con el resto del proceso de arranque.
  - **Esta es la etapa recomendada para ejecutar la mayoría de los scripts**.

En KernelSU, los scripts de arranque se dividen en dos tipos según su ubicación de almacenamiento: scripts generales y scripts de módulo.

- Scripts generales
  - Se colocan en `/data/adb/post-fs-data.d`, `/data/adb/service.d`, `/data/adb/post-mount.d` o `/data/adb/boot-completed.d`.
  - Solo se ejecutan si el script está marcado como ejecutable (`chmod +x script.sh`).
  - Los scripts de `post-fs-data.d` se ejecutan en modo post-fs-data, y los scripts de `service.d` se ejecutan en modo de servicio late_start.
  - Los módulos **NO** deben añadir scripts generales durante la instalación.
- Scripts de módulo
  - Se colocan en la carpeta propia del módulo.
  - Solo se ejecutan si el módulo está habilitado.
  - `post-fs-data.sh` se ejecuta en modo post-fs-data, `service.sh` se ejecuta en modo de servicio late_start, `boot-completed.sh` se ejecuta al completarse el arranque y `post-mount.sh` se ejecuta cuando se ha montado OverlayFS.

Todos los scripts de arranque se ejecutan en el shell `ash` del BusyBox de KernelSU con el modo Standalone habilitado.

### Explicación del proceso de los scripts de arranque {#boot-scripts-process-explanation}

A continuación se muestra el proceso de arranque de Android relevante (se omiten algunas partes), que incluye las operaciones de KernelSU (marcadas con asteriscos iniciales) y puede ayudarte a entender mejor la finalidad de estos scripts de módulo:

```txt
0. Bootloader (nada en pantalla)
carga el boot.img parcheado
carga el kernel:
    - Modo GKI: kernel GKI con KernelSU integrado
    - Modo LKM: kernel original
...

1. kernel exec init (logo del OEM en pantalla):
    - Modo GKI: init original
    - Modo LKM: exec ksuinit, insmod kernelsu.ko, exec init original
mount /dev, /dev/pts, /proc, /sys, etc.
  *preinit: antes de cargar la política de SELinux, el kernel ejecuta el preinit.conf de los módulos
property-init -> lee las propiedades predeterminadas
lee init.rc
  *inyección de initrc: el hook del kernel añade a init.rc el RC del núcleo de KernelSU y el modules.rc de los módulos
...
early-init -> init -> late_init
early-fs
   start vold
fs
  mount /vendor, /system, /persist, etc.
post-fs-data
  *comprobación del modo seguro
  *ejecuta los scripts generales de post-fs-data.d/
  *carga sepolicy.rule
  *ejecuta el post-fs-data.sh del metamódulo (si existe)
  *ejecuta los scripts post-fs-data.sh de los módulos
    **(Zygisk)./bin/zygisk-ptrace64 monitor
  *(pre)carga system.prop (igual que resetprop -n)
  *ejecuta el metamount.sh del metamódulo (monta todos los módulos)
  *ejecuta los scripts generales de post-mount.d/
  *ejecuta el post-mount.sh del metamódulo (si existe)
  *ejecuta los scripts post-mount.sh de los módulos
zygote-start
load_all_props_action
  *ejecuta resetprop (establece realmente las propiedades de resetprop con la opción -n)
... -> boot
  class_start core
    start-service logd, console, vold, etc.
  class_start main
    start-service adb, netd (iptables), zygote, etc.

2. kernel2user init (animación de la ROM en pantalla, iniciada por el servicio bootanim)
*ejecuta los scripts generales de service.d/
*ejecuta el service.sh del metamódulo (si existe)
*ejecuta los scripts service.sh de los módulos
*establece las propiedades de resetprop sin la opción -p
  **(Zygisk) hook de zygote (inicia zygiskd)
  **(Zygisk) monta zygisksu/module.prop
inicia las apps del sistema (inicio automático)
...
arranque completado (difunde el evento ACTION_BOOT_COMPLETED)
*ejecuta los scripts generales de boot-completed.d/
*ejecuta el boot-completed.sh del metamódulo (si existe)
*ejecuta los scripts boot-completed.sh de los módulos

3. Operable por el usuario (pantalla de bloqueo)
se introduce la contraseña para descifrar /data/data
*establece realmente las propiedades de resetprop con la opción -p
inicia las apps del usuario (inicio automático)
```

Si te interesa el lenguaje Android Init, se recomienda leer su [documentación](https://android.googlesource.com/platform/system/core/+/master/init/README.md).

## Modo de carga tardía {#late-load-mode}

Además del flujo de arranque estándar descrito arriba, KernelSU admite un **modo de carga tardía** para escenarios con LKM (Loadable Kernel Module). En este modo, el módulo de kernel de KernelSU se carga **después de que el sistema haya arrancado por completo**, en lugar de hacerlo durante el proceso init.

### ¿Cuándo se produce la carga tardía? {#when-does-late-load-happen}

La carga tardía se desencadena al ejecutar el comando `ksud late-load`. Este comando:

1. Detecta la versión actual del KMI y carga el `kernelsu.ko` correspondiente desde los recursos integrados.
2. Realiza la inicialización del módulo (reglas de SELinux, lista de permitidos, funciones, etc.) que normalmente tendría lugar durante el arranque.

Como el sistema ya está completamente en funcionamiento, ciertos mecanismos propios del arranque no están disponibles o no son necesarios.

### Diferencias con el arranque estándar {#differences-from-standard-boot}

| Comportamiento | Arranque estándar | Modo de carga tardía |
|----------|:---:|:---:|
| Módulo de kernel cargado por init (PID 1) | Sí | No (se carga después del arranque) |
| Inyección de initrc (archivos `.rc` de módulos en init.rc) | Sí | No disponible |
| preinit (`preinit/preinit.conf` de los módulos) | Sí | No disponible |
| Hooks kprobe para ksud (execve/read/fstat/input) | Sí | Omitido |
| Detección del modo seguro (tecla de volumen) | Sí | Siempre deshabilitada |
| Captura de registros de arranque (logcat/dmesg) | Sí | Omitido |
| Comprobación de coexistencia con Magisk | Sí | Omitido |
| Evento `post-fs-data` notificado al kernel | Sí | Omitido |
| Evento `boot-completed` notificado al kernel | Sí | Se establece directamente durante la inicialización |
| Scripts `post-fs-data.sh` / `post-fs-data.d/` | Sí | Reemplazados por la etapa `late-load` |
| Carga de `system.prop` | Sí | Sí |
| Montaje de OverlayFS (metamódulo) | Sí | Sí |
| Scripts `post-mount.sh` / `post-mount.d/` | Sí | Sí |
| Scripts `service.sh` / `service.d/` | Sí | Sí |
| Scripts `boot-completed.sh` / `boot-completed.d/` | Sí | Sí |
| Variable de entorno `KSU_LATE_LOAD` | No definida | Establecida en `1` |
| Indicador de información del kernel `0x4` | No establecido | Establecido |

### Orden de ejecución de los scripts {#script-execution-order}

En el modo de carga tardía, el orden de ejecución de los scripts es:

```txt
ksud late-load:
  1. Carga kernelsu.ko (si aún no está cargado)
  2. Extrae los binarios, gestiona las actualizaciones de módulos, carga las reglas de SELinux e inicializa las funciones
  3. Ejecuta late-load.d/ y los scripts late-load de los módulos (bloqueante)
  4. Carga system.prop (resetprop -n)
  5. Ejecuta el script de montaje del metamódulo (OverlayFS)
  6. Ejecuta post-mount.d/ y el post-mount.sh de los módulos (bloqueante)
  7. Ejecuta service.d/ y el service.sh de los módulos (no bloqueante)
  8. Ejecuta boot-completed.d/ y el boot-completed.sh de los módulos (no bloqueante)
```

### Scripts específicos de la carga tardía {#late-load-specific-scripts}

Los módulos pueden incluir un script `late-load.sh` que se ejecuta **únicamente** en el modo de carga tardía, como sustituto de `post-fs-data.sh`. Este script se ejecuta antes del montaje de OverlayFS, de forma similar a `post-fs-data.sh` en el flujo estándar.

Además, se pueden colocar scripts generales en `/data/adb/late-load.d/` para que se ejecuten durante esta etapa.

### Detectar el modo de carga tardía en los scripts {#detecting-late-load-mode-in-scripts}

Los módulos pueden detectar el modo de carga tardía comprobando la variable de entorno `KSU_LATE_LOAD`:

```sh
if [ "$KSU_LATE_LOAD" = "1" ]; then
    # Ejecución en modo de carga tardía
    echo "Late-load mode detected"
fi
```

Esto permite a los módulos ajustar su comportamiento en consecuencia, por ejemplo omitiendo operaciones que solo son necesarias durante las primeras fases del arranque.
