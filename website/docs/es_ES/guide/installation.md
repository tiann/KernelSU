---
description: Cómo instalar KernelSU en dispositivos Android GKI. Comprueba si tu dispositivo es compatible, haz una copia de seguridad de la imagen boot original e instala en modo LKM o en modo GKI.
---

# Instalación {#installation}

## Comprueba si tu dispositivo es compatible {#check-if-your-device-is-supported}

Descarga el gestor de KernelSU desde [GitHub Releases](https://github.com/tiann/KernelSU/releases) e instálalo en tu dispositivo:

- Si la aplicación muestra `Unsupported`, significa que **tendrás que compilar el kernel por tu cuenta**; KernelSU no proporciona ni proporcionará nunca un archivo boot.img para que lo flashees.
- Si la aplicación muestra `Not installed`, tu dispositivo es compatible oficialmente con KernelSU.

::: info
Para los dispositivos que muestran `Unsupported`, puedes consultar la lista de [Dispositivos con soporte no oficial](unofficially-support-devices.md). Puedes compilar el kernel por tu cuenta.
:::

## Copia de seguridad del boot.img original {#backup-stock-boot-img}

Antes de flashear, es imprescindible hacer una copia de seguridad del boot.img original. Si te encuentras con un bootloop, siempre podrás restaurar el sistema volviendo a flashear con fastboot la imagen boot original de fábrica.

::: warning
Flashear puede provocar pérdida de datos. Asegúrate de completar bien este paso antes de continuar con el siguiente. Si lo consideras necesario, también puedes hacer una copia de seguridad de todos los datos del dispositivo.
:::

## Conocimientos necesarios {#necessary-knowledge}

### ADB y fastboot {#adb-and-fastboot}

En este tutorial se usan por defecto las herramientas ADB y fastboot, así que, si no las conoces, te recomendamos informarte antes sobre ellas con un buscador.

### KMI {#kmi}

Kernel Module Interface (KMI): las versiones del kernel con el mismo KMI son **compatibles**; a eso se refiere "generic" en GKI. Por el contrario, si el KMI es distinto, esos kernels no son compatibles entre sí, y flashear una imagen de kernel con un KMI diferente al de tu dispositivo puede provocar un bootloop.

En concreto, en los dispositivos GKI el formato de la versión del kernel debe ser el siguiente:

```txt
KernelRelease :=
Version.PatchLevel.SubLevel-AndroidRelease-KmiGeneration-suffix
w      .x         .y       -zzz           -k            -something
```

`w.x-zzz-k` es la versión del KMI. Por ejemplo, si la versión del kernel de un dispositivo es `5.10.101-android12-9-g30979850fc20`, su KMI es `5.10-android12-9`. En teoría, puede arrancar con normalidad con otros kernels del mismo KMI.

::: tip
Ten en cuenta que el SubLevel de la versión del kernel no forma parte del KMI. Esto significa que `5.10.101-android12-9-g30979850fc20` tiene el mismo KMI que `5.10.137-android12-9-g30979850fc20`.
:::

### Nivel del parche de seguridad {#security-patch-level}

Los dispositivos Android más recientes pueden contar con mecanismos anti-rollback que impiden flashear una imagen boot con un nivel de parche de seguridad antiguo. Por ejemplo, si el kernel de tu dispositivo es `5.10.101-android12-9-g30979850fc20`, el nivel del parche de seguridad es `2023-11`; aunque flashees el kernel correspondiente al KMI, si su nivel de parche de seguridad es anterior a `2023-11` (por ejemplo, `2023-06`), puede provocar un bootloop.

Por lo tanto, para mantener la compatibilidad con el KMI es preferible usar kernels con los niveles de parche de seguridad más recientes.

### Versión del kernel frente a versión de Android {#kernel-version-vs-android-version}

Ten en cuenta que **la versión del kernel y la versión de Android no son necesariamente la misma.**

Si ves que la versión de tu kernel es `android12-5.10.101`, pero la versión de tu sistema Android es Android 13 u otra, no te sorprendas: el número de versión del sistema Android no coincide necesariamente con el número de versión del kernel de Linux. Por lo general, el número de versión del kernel de Linux se corresponde con la versión del sistema Android que traía el **dispositivo cuando salió de fábrica**. Si el sistema Android se actualiza después, la versión del kernel normalmente no cambia. Por eso, antes de flashear cualquier cosa, **guíate siempre por la versión del kernel.**

## Introducción {#introduction}

Históricamente, KernelSU ha admitido dos modos de funcionamiento en dispositivos GKI:

1. `LKM`: carga el **módulo de kernel cargable** (Loadable Kernel Module, LKM) en el kernel del dispositivo sin reemplazar el kernel original.
2. `GKI`: reemplaza el kernel original del dispositivo por una **imagen genérica del kernel** (Generic Kernel Image, GKI).

::: warning
Desde KernelSU v3.0 se han interrumpido el soporte oficial y la distribución de versiones para el modo de imagen GKI. Las versiones actuales de KernelSU proporcionan artefactos LKM en lugar de archivos `boot.img` listos para flashear. Para instalaciones normales, usa el modo LKM. Las instrucciones de GKI que aparecen más adelante en esta página se conservan únicamente como referencia heredada para quienes compilan y mantienen su propia imagen de kernel.
:::

Las secciones siguientes describen ambos modos a modo de contexto, pero LKM es la vía de instalación soportada en las versiones actuales de KernelSU.

### Modo LKM {#lkm-mode}

En el modo LKM, el kernel original del dispositivo no se reemplaza, sino que el módulo de kernel cargable se carga en el kernel del dispositivo. Las ventajas del modo LKM son:

1. No reemplaza el kernel original del dispositivo. Si tienes requisitos especiales respecto al kernel original, o quieres usar KernelSU junto con un kernel de terceros, puedes usar el modo LKM.
2. Las actualizaciones y las OTA resultan más cómodas. Al actualizar KernelSU, puedes instalarlo directamente desde el gestor sin flashear manualmente. Tras una OTA del sistema, puedes instalarlo directamente en el segundo slot sin flashear manualmente.
3. Es adecuado para algunos escenarios especiales. Por ejemplo, el LKM también puede cargarse con permisos root temporales. Como no necesita reemplazar la partición boot, no activa AVB ni provoca que el dispositivo quede inutilizado (brick).
4. El LKM puede desinstalarse temporalmente. Si quieres desactivar el acceso root de forma temporal, puedes desinstalar el LKM. Este proceso no requiere flashear particiones, ni siquiera reiniciar el dispositivo. Si quieres volver a habilitar root, basta con reiniciar el dispositivo.

### Modo GKI {#gki-mode}

Históricamente, el modo GKI reemplazaba el kernel original por una Generic Kernel Image compatible. KernelSU ya no publica ni soporta oficialmente imágenes GKI listas para flashear. Las ventajas históricas de este modo eran:

1. Gran universalidad, adecuado para la mayoría de los dispositivos. Por ejemplo, en los dispositivos Samsung con KNOX habilitado el modo LKM no puede funcionar. También hay algunos dispositivos modificados poco comunes que solo pueden usar el modo GKI.
2. Puede usarse sin depender del firmware oficial y sin necesidad de esperar a sus actualizaciones; mientras el KMI coincida, se puede usar.

### ¿Cuál elegir? {#which-one}

En las versiones actuales de KernelSU, usa el modo LKM si tu dispositivo lo admite. KernelSU ya no publica archivos `boot.img` GKI listos para flashear. Los usuarios de emuladores, WSA, Waydroid y otros entornos basados en imágenes GKI deben compilar un kernel adecuado e integrar KernelSU en él por su cuenta.

## Instalación de LKM {#lkm-installation}

### Obtener el firmware oficial {#get-the-official-firmware}

Para usar el modo LKM, necesitas obtener el firmware oficial y parchearlo. Si usas un kernel de terceros, puedes usar el `boot.img` de ese kernel como firmware oficial.

Obtén la imagen boot original del firmware oficial de tu dispositivo. Si ya tienes root u otra fuente de root temporal, el gestor puede usar **Instalación directa** (Direct install) en lugar de exigirte extraer la imagen manualmente. De lo contrario, extrae del firmware el `boot.img` o el `init_boot.img` que corresponda y usa **Seleccionar un archivo** (Select a file) en el gestor.

El modo LKM parchea la imagen que contiene el ramdisk genérico. En los dispositivos que usan una partición `init_boot` independiente (habitualmente los lanzados con Android 13 o posterior), parchea `init_boot.img`; en caso contrario, parchea `boot.img`. No elijas el destino basándote únicamente en la versión de Android instalada actualmente: guíate por el esquema de particiones del dispositivo y de su firmware original.

### Usar el gestor {#use-the-manager}

Abre el gestor, pulsa el icono de instalación de la esquina superior derecha y aparecerán varias opciones:

1. Seleccionar un archivo. Si tu dispositivo no tiene privilegios root, puedes elegir esta opción y luego seleccionar tu firmware oficial. El gestor lo parcheará automáticamente. Después, solo tienes que flashear ese archivo parcheado para obtener privilegios root de forma permanente.
2. Instalación directa. Si tu dispositivo ya tiene root, puedes elegir esta opción. El gestor obtendrá automáticamente la información de tu dispositivo, parcheará la imagen boot original adecuada y la flasheará. Esta es también la forma principal de actualizar KernelSU.
3. Instalar en el slot inactivo. Si tu dispositivo admite particiones A/B, puedes elegir esta opción. El gestor parcheará automáticamente el firmware oficial y lo instalará en la otra partición. Este método es adecuado para dispositivos que acaban de recibir una OTA: tras la OTA, puedes instalarlo directamente en la otra partición y luego reiniciar el dispositivo.

:::tip Copia de seguridad de la imagen boot original
Al usar la "Instalación directa" del gestor se puede hacer automáticamente una copia de seguridad de la imagen boot (o init_boot) original, para restaurarla temporalmente durante las actualizaciones OTA incrementales. Ten en cuenta que esta copia solo se crea si el slot actual no ha sido parcheado ya por KernelSU.
El SHA1 de la imagen de respaldo se almacena en la imagen boot parcheada, y el archivo de respaldo se guarda en `/data/adb/ksu/ksu_backup_$SHA1`.
Cuando usas la función "Desinstalar → Restaurar imagen original" del gestor, si existe un archivo de respaldo que coincida con el SHA1 registrado en la imagen parcheada actual, se restaurará directamente.
Desde la versión 3.3.0, si instalas KernelSU por primera vez sin root, después de parchear la imagen boot mediante "Seleccionar un archivo" puedes elegir "Guardar copia como imagen original". En ese caso, la imagen de respaldo se guarda en el almacenamiento interno del gestor; después de flashear la imagen parcheada y arrancar con ella, al abrir el gestor por primera vez esa copia se moverá automáticamente a `/data/adb/ksu`.
:::

### Usar la línea de comandos {#use-the-command-line}

Si no quieres usar el gestor, también puedes instalar el LKM desde la línea de comandos. La herramienta `ksud` que proporciona KernelSU te ayuda a parchear rápidamente el firmware oficial para luego flashearlo.

Esta herramienta es compatible con macOS, Linux y Windows. Puedes descargar la versión correspondiente desde [GitHub Release](https://github.com/tiann/KernelSU/releases).

Uso: `ksud boot-patch`. Puedes consultar la ayuda de la línea de comandos para ver las opciones concretas.

```sh
oriole:/ # ksud boot-patch -h
Patch boot or init_boot images to apply KernelSU

Usage: ksud boot-patch [OPTIONS]

Options:
  -b, --boot <BOOT>              Boot image path. If not specified, it will try to find the boot image automatically
  -k, --kernel <KERNEL>          Kernel image path to be replaced
  -m, --module <MODULE>          LKM module path to be replaced. If not specified, the built-in module will be used
  -i, --init <INIT>              init to be replaced
  -u, --ota                      Will use another slot if the boot image is not specified
  -f, --flash                    Flash it to boot partition after patch
  -o, --out <OUT>                Output path. If not specified, the current directory will be used
      --magiskboot <MAGISKBOOT>  magiskboot path. If not specified, the built-in version will be used
      --kmi <KMI>                KMI version. If specified, the indicated KMI will be used
  -h, --help                     Print help
```

Algunas opciones que requieren explicación:

1. La opción `--magiskboot` permite indicar la ruta de magiskboot. Si no se especifica, ksud lo buscará en las variables de entorno. Si no sabes cómo conseguir magiskboot, consulta [aquí](#patch-boot-image).
2. La opción `--kmi` permite indicar la versión del `KMI`. Si el nombre del kernel de tu dispositivo no sigue la especificación KMI, puedes indicarla con esta opción.

El uso más habitual es:

```sh
ksud boot-patch -b <boot.img> --kmi android13-5.10
```

## Instalación en modo GKI heredado {#legacy-gki-mode-installation}

::: warning
KernelSU v3.0 y versiones posteriores ya no soportan ni publican oficialmente artefactos `boot.img` del modo de imagen GKI. Las secciones siguientes describen el flujo de trabajo histórico de GKI y pueden seguir siendo útiles si trabajas con una versión antigua o con una imagen de kernel que compilas y mantienes por tu cuenta. No constituyen la vía de instalación recomendada actualmente.
:::

Los flujos de trabajo heredados de GKI incluían fastboot, aplicaciones para flashear kernels, reempaquetado manual de imágenes y Recovery personalizado.

## Instalar con una imagen boot GKI {#install-with-a-gki-boot-image}

Esta sección solo se aplica si ya dispones de una imagen boot GKI compatible con KernelSU integrado, por ejemplo una de una versión antigua de KernelSU o una que hayas compilado tú. Las versiones actuales de KernelSU no proporcionan archivos `boot.img` listos para flashear.

### Encontrar el boot.img adecuado {#find-proper-boot-img}

Una imagen boot GKI debe coincidir con el KMI del dispositivo, con los requisitos de parche de seguridad y con la estructura de la imagen boot. Si usas una imagen de una versión antigua de KernelSU, o reempaquetas una imagen que has compilado tú, verifica cuidadosamente esas propiedades antes de flashearla.

El formato de compresión del kernel también debe coincidir con el que espera el dispositivo (por ejemplo, `lz4`, `gz` o sin comprimir). Usar una imagen o un formato de compresión incompatible puede provocar un bootloop.

::: info FORMATO DE COMPRESIÓN DE BOOT.IMG
1. Puedes usar magiskboot para averiguar el formato de compresión de tu boot.img original. Como alternativa, también puedes preguntar a miembros o desarrolladores de la comunidad que tengan el mismo modelo de dispositivo. Además, el formato de compresión del kernel no suele cambiar, de modo que, si consigues arrancar con un formato de compresión determinado, puedes volver a probar con ese formato más adelante.
2. Los dispositivos Xiaomi suelen usar `gz` o `uncompressed`.
3. Para los dispositivos Pixel, sigue las instrucciones que aparecen a continuación:
:::

### Flashear boot.img en el dispositivo {#flash-boot-img-to-device}

Conecta tu dispositivo mediante `adb`, ejecuta `adb reboot bootloader` para entrar en el modo fastboot y usa este comando para flashear KernelSU:

```sh
fastboot flash boot boot.img
```

::: info
Si tu dispositivo admite `fastboot boot`, puedes usar primero `fastboot boot boot.img` para probar a arrancar el sistema con ese boot.img. Si ocurre algo inesperado, basta con reiniciar de nuevo para que arranque con normalidad.
:::

### Reiniciar {#reboot}

Una vez completado el flasheo, reinicia el dispositivo:

```sh
fastboot reboot
```

## Instalar con Kernel Flasher {#install-with-kernel-flasher}

Pasos:

1. Descarga el ZIP de AnyKernel3. Si no sabes qué archivo descargar, lee con atención la descripción de [KMI](#kmi) y de [Nivel del parche de seguridad](#security-patch-level) en este documento.
2. Abre la aplicación Kernel Flasher, concédele los permisos root necesarios y flashea con el ZIP de AnyKernel3 descargado.

Este método requiere que la aplicación Kernel Flasher tenga permisos root. Puedes conseguirlo de las siguientes formas:

1. Tu dispositivo ya tiene root. Por ejemplo, ya has instalado KernelSU y quieres actualizar a la última versión, o has obtenido root por otros métodos (como Magisk).
2. Si tu dispositivo no tiene root pero admite `fastboot boot boot.img`, puedes arrancar temporalmente con una imagen compatible con KernelSU integrado que hayas compilado u obtenido de otro modo, y después usar la aplicación para flashear kernels. Las versiones actuales de KernelSU no publican este tipo de imágenes GKI.

Algunas aplicaciones para flashear kernels que se pueden usar para esto:

1. [Kernel Flasher](https://github.com/capntrips/KernelFlasher/releases)
2. [Franco Kernel Manager](https://play.google.com/store/apps/details?id=com.franco.kernel)
3. [Ex Kernel Manager](https://play.google.com/store/apps/details?id=flar2.exkernelmanager)

Nota: este método resulta más cómodo para actualizar KernelSU y puede realizarse sin un ordenador (haz antes una copia de seguridad).

## Parchear boot.img manualmente {#patch-boot-image}

En algunos dispositivos, el formato del boot.img no es de los habituales, como `lz4`, `gz` y `uncompressed`. Un ejemplo típico es el Pixel, cuyo boot.img está comprimido en formato `lz4_legacy`, mientras que el ramdisk puede estar en `gz` o comprimido también en `lz4_legacy`. Actualmente, si flasheas directamente el boot.img proporcionado por KernelSU, es posible que el dispositivo no arranque. En ese caso, puedes parchear el boot.img manualmente para conseguirlo.

Siempre se recomienda usar `magiskboot` para parchear imágenes. Hay dos opciones:

1. [magiskboot](https://github.com/topjohnwu/Magisk/releases)
2. [magiskboot_build](https://github.com/ookiineko/magiskboot_build/releases/tag/last-ci)

La compilación oficial de `magiskboot` solo puede ejecutarse en dispositivos Android; si quieres ejecutarlo en un PC, puedes probar la segunda opción.

::: tip
Por ahora no se recomienda Android-Image-Kitchen, porque no gestiona correctamente los metadatos de boot (como el nivel del parche de seguridad). Por ello, puede no funcionar en algunos dispositivos.
:::

### Preparación {#preparation}

1. Consigue el boot.img original de tu dispositivo. Puedes obtenerlo del fabricante de tu dispositivo. Es posible que necesites [payload-dumper-go](https://github.com/ssut/payload-dumper-go).
2. Descarga el archivo ZIP de AnyKernel3 proporcionado por KernelSU que coincida con la versión del KMI de tu dispositivo. Puedes consultar [Instalar con Recovery personalizado](#install-with-custom-recovery).
3. Descomprime el paquete AnyKernel3 y obtén el archivo `Image`, que es el archivo del kernel de KernelSU.

### Usar magiskboot en dispositivos Android {#using-magiskboot-on-Android-devices}

1. Descarga la última versión de Magisk desde [GitHub Releases](https://github.com/topjohnwu/Magisk/releases).
2. Cambia el nombre de `Magisk-*(version).apk` a `Magisk-*.zip` y descomprímelo.
3. Envía `Magisk-*/lib/arm64-v8a/libmagiskboot.so` a tu dispositivo mediante ADB: `adb push Magisk-*/lib/arm64-v8a/libmagiskboot.so /data/local/tmp/magiskboot`
4. Envía a tu dispositivo el boot.img original y el archivo Image de AnyKernel3.
5. Entra en ADB shell, ve al directorio con `cd /data/local/tmp/` y ejecuta `chmod +x magiskboot`
6. Entra en ADB shell, ve al directorio con `cd /data/local/tmp/` y ejecuta `./magiskboot unpack boot.img` para desempaquetar `boot.img`; obtendrás un archivo `kernel`, que es tu kernel original.
7. Reemplaza `kernel` por `Image` ejecutando el comando: `mv -f Image kernel`.
8. Ejecuta `./magiskboot repack boot.img` para reempaquetar la imagen boot; obtendrás un archivo `new-boot.img`. Flashea ese archivo en el dispositivo con fastboot.

### Usar magiskboot en un PC con Windows/macOS/Linux {#using-magiskboot-on-PC}

1. Descarga el binario de `magiskboot` correspondiente a tu sistema operativo desde [magiskboot_build](https://github.com/ookiineko/magiskboot_build/releases/tag/last-ci).
2. Prepara en tu PC el `boot.img` original y el archivo `Image`.
3. Ejecuta `chmod +x magiskboot`.
4. Entra en el directorio correspondiente y ejecuta `./magiskboot unpack boot.img` para desempaquetar `boot.img`; obtendrás un archivo `kernel`, que es tu kernel original.
5. Reemplaza `kernel` por `Image` ejecutando el comando: `mv -f Image kernel`.
6. Ejecuta `./magiskboot repack boot.img` para reempaquetar la imagen boot; obtendrás un archivo `new-boot.img`. Flashea ese archivo en el dispositivo con fastboot.

::: info
El `magiskboot` oficial funciona con normalidad en entornos `Linux`; si usas Linux, puedes utilizar la compilación oficial.
:::

## Instalar con Recovery personalizado {#install-with-custom-recovery}

Requisito previo: tu dispositivo debe tener un Recovery personalizado, como TWRP. Si no hay ningún Recovery personalizado disponible para tu dispositivo, usa otro método.

Pasos:

1. En [GitHub Releases](https://github.com/tiann/KernelSU/releases), descarga el paquete ZIP cuyo nombre empieza por `AnyKernel3` y que coincida con la versión de tu dispositivo. Por ejemplo, si la versión del kernel del dispositivo es `android12-5.10.66`, debes descargar el archivo `AnyKernel3-android12-5.10.66_yyyy-MM.zip` (donde `yyyy` es el año y `MM` es el mes).
2. Reinicia el dispositivo en TWRP.
3. Usa ADB para copiar AnyKernel3-*.zip a la ubicación `/sdcard` del dispositivo y elige instalarlo desde la interfaz gráfica de TWRP, o bien ejecuta directamente `adb sideload AnyKernel-*.zip` para instalarlo.

Nota: este método sirve para cualquier instalación (ya sea la instalación inicial o actualizaciones posteriores), siempre que uses TWRP.

## Otros métodos {#other-methods}

En realidad, todos estos métodos de instalación comparten una única idea central: **reemplazar el kernel original por el que proporciona KernelSU**. Mientras eso se consiga, se puede instalar. Estos son otros métodos posibles:

1. Instala primero Magisk, obtén privilegios root a través de Magisk y luego usa Kernel Flasher para flashear el ZIP de AnyKernel3 de KernelSU.
2. Usa cualquier herramienta de flasheo en un PC para flashear el kernel proporcionado por KernelSU.

No obstante, si no funciona, prueba el método con `magiskboot`.

## Después de la instalación: soporte de módulos {#post-installation-module-support}

::: warning METAMÓDULO PARA MODIFICAR ARCHIVOS DEL SISTEMA
Si quieres usar módulos que modifiquen archivos de `/system`, necesitas instalar un **metamódulo** después de instalar KernelSU. Los módulos que solo usan scripts, sepolicy o system.prop funcionan sin un metamódulo.
:::

**Para disponer de soporte de modificación de `/system`**, consulta la [Guía de metamódulos](metamodule.md) para:
- Entender qué son los metamódulos y por qué son necesarios
- Instalar el metamódulo oficial `meta-overlayfs`
- Conocer otras opciones de metamódulos
