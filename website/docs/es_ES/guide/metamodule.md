---
description: Los metamódulos son módulos intercambiables de KernelSU que controlan cómo se montan e instalan los módulos normales. Aquí se explica cómo usar uno, como meta-overlayfs, o cómo crear uno propio.
---

# Metamódulo {#metamodule}

Los metamódulos son una característica revolucionaria de KernelSU que traslada capacidades críticas del sistema de módulos desde el núcleo hacia módulos intercambiables. Este cambio de arquitectura mantiene la estabilidad y la seguridad de KernelSU, al tiempo que libera un mayor potencial de innovación para el ecosistema de módulos.

## ¿Qué es un metamódulo? {#what-is-a-metamodule}

Un metamódulo es un tipo especial de módulo de KernelSU que proporciona funciones de infraestructura básica para el sistema de módulos. A diferencia de los módulos normales, que modifican archivos del sistema, los metamódulos controlan *cómo* se instalan y se montan los módulos normales.

Los metamódulos son un mecanismo de extensión basado en plugins que permite personalizar por completo la infraestructura de gestión de módulos de KernelSU. Al delegar la lógica de montaje e instalación en los metamódulos, KernelSU evita convertirse en un punto frágil de detección y, a la vez, hace posibles diversas estrategias de implementación.

**Características principales:**

- **Función de infraestructura**: los metamódulos proporcionan servicios de los que dependen los módulos normales
- **Instancia única**: solo puede haber un metamódulo instalado a la vez
- **Ejecución prioritaria**: los scripts del metamódulo se ejecutan antes que los scripts de los módulos normales
- **Hooks especiales**: proporciona tres scripts de hook para la instalación, el montaje y la limpieza

## ¿Por qué metamódulos? {#why-metamodules}

Las soluciones root tradicionales incorporan la lógica de montaje en su núcleo, lo que las hace más fáciles de detectar y más difíciles de evolucionar. La arquitectura de metamódulos de KernelSU resuelve estos problemas mediante la separación de responsabilidades.

**Ventajas estratégicas:**

- **Menor superficie de detección**: KernelSU por sí mismo no realiza montajes, lo que reduce los vectores de detección
- **Estabilidad**: el núcleo se mantiene estable mientras las implementaciones de montaje pueden evolucionar
- **Innovación**: la comunidad puede desarrollar estrategias de montaje alternativas sin hacer un fork de KernelSU
- **Elección**: los usuarios pueden seleccionar la implementación que mejor se adapte a sus necesidades

**Flexibilidad de montaje:**

- **Sin montaje**: para los usuarios que solo tienen módulos que no requieren montaje, se evita por completo la sobrecarga del montaje
- **Montaje con OverlayFS**: el enfoque tradicional, con soporte para capa de lectura y escritura (mediante `meta-overlayfs`)
- **Magic mount**: montaje compatible con Magisk para una mejor compatibilidad con las aplicaciones
- **Implementaciones personalizadas**: overlays basados en FUSE, montajes VFS personalizados o enfoques completamente nuevos

**Más allá del montaje:**

- **Extensibilidad**: añadir funciones como el soporte para módulos del kernel sin modificar el núcleo de KernelSU
- **Modularidad**: actualizar las implementaciones con independencia de las versiones de KernelSU
- **Personalización**: crear soluciones especializadas para dispositivos o casos de uso específicos

::: warning IMPORTANTE
Sin un metamódulo instalado, los módulos **NO** se montarán. Las instalaciones nuevas de KernelSU requieren instalar un metamódulo (como `meta-overlayfs`) para que los módulos funcionen.
:::

## Para usuarios {#for-users}

### Instalar un metamódulo {#installing-a-metamodule}

Un metamódulo se instala de la misma forma que los módulos normales:

1. Descargar el archivo ZIP del metamódulo (p. ej., `meta-overlayfs.zip`)
2. Abrir el gestor de KernelSU
3. Tocar el botón de acción flotante (➕)
4. Seleccionar el archivo ZIP del metamódulo
5. Reiniciar el dispositivo

El metamódulo `meta-overlayfs` es la implementación de referencia oficial, que proporciona el montaje tradicional de módulos basado en overlayfs con soporte para imágenes ext4.

### Comprobar el metamódulo activo {#checking-active-metamodule}

Se puede comprobar qué metamódulo está activo actualmente en la página Módulos del gestor de KernelSU. El metamódulo activo aparece en la lista de módulos con su distintivo especial.

### Desinstalar un metamódulo {#uninstalling-a-metamodule}

::: danger ADVERTENCIA
Desinstalar un metamódulo afecta a **TODOS** los módulos. Tras eliminarlo, los módulos dejarán de montarse hasta que se instale otro metamódulo.
:::

Para desinstalarlo:

1. Abrir el gestor de KernelSU
2. Buscar el metamódulo en la lista de módulos
3. Tocar desinstalar (aparecerá una advertencia especial)
4. Confirmar la acción
5. Reiniciar el dispositivo

Después de la desinstalación, hay que instalar otro metamódulo si se desea que los módulos sigan funcionando.

### Restricción de metamódulo único {#single-metamodule-constraint}

Solo puede haber un metamódulo instalado a la vez. Si se intenta instalar un segundo metamódulo, KernelSU impedirá la instalación para evitar conflictos.

Para cambiar de metamódulo:

1. Desinstalar todos los módulos normales
2. Desinstalar el metamódulo actual
3. Reiniciar
4. Instalar el nuevo metamódulo
5. Reinstalar los módulos normales
6. Reiniciar de nuevo

## Para desarrolladores de módulos {#for-module-developers}

Quien desarrolla módulos normales de KernelSU no necesita preocuparse demasiado por los metamódulos. Los módulos funcionarán siempre que los usuarios tengan instalado un metamódulo compatible (como `meta-overlayfs`).

**Lo que hay que saber:**

- **El montaje requiere un metamódulo**: el directorio `system` del módulo solo se montará si el usuario tiene instalado un metamódulo que proporcione la función de montaje
- **No se necesitan cambios en el código**: los módulos existentes siguen funcionando sin modificaciones

::: tip
Para quien esté familiarizado con el desarrollo de módulos de Magisk: los módulos funcionarán de la misma manera en KernelSU cuando haya un metamódulo instalado, ya que este proporciona un montaje compatible con Magisk.
:::

## Para desarrolladores de metamódulos {#for-metamodule-developers}

Crear un metamódulo permite personalizar cómo KernelSU gestiona la instalación, el montaje y la desinstalación de los módulos.

### Requisitos básicos {#basic-requirements}

Un metamódulo se identifica mediante una propiedad especial en su `module.prop`:

```txt
id=meta-example
name=My Custom Metamodule
version=1.0
versionCode=1
author=Your Name
description=Custom module mounting implementation
metamodule=1
```

**Requisitos clave:**

- La propiedad `metamodule=1` (o `metamodule=true`) marca el módulo como metamódulo. Sin esta propiedad, el módulo se tratará como un módulo normal.
- **Convención de nombres**: se recomienda encarecidamente que el ID del metamódulo comience por `meta-` (p. ej., `meta-overlayfs`, `meta-magicmount`, `meta-custom`). Esto ayuda a los usuarios a identificar fácilmente los metamódulos y evita conflictos de nombres con los módulos normales.

### Estructura de archivos {#file-structure}

Estructura de un metamódulo:

```txt
meta-example/
├── module.prop              (must include metamodule=1)
│
│      *** Metamodule-specific hooks ***
├── metamount.sh             (optional: custom mount handler)
├── metainstall.sh           (optional: installation hook for regular modules)
├── metauninstall.sh         (optional: cleanup hook for regular modules)
│
│      *** Standard module files (all optional) ***
├── customize.sh             (installation customization)
├── post-fs-data.sh          (post-fs-data stage script)
├── service.sh               (late_start service script)
├── boot-completed.sh        (boot completed script)
├── uninstall.sh             (metamodule's own uninstallation script)
└── [any additional files]
```

Los metamódulos pueden usar todas las funciones estándar de los módulos (scripts del ciclo de vida, etc.) además de sus hooks especiales de metamódulo.

### Scripts de hook {#hook-scripts}

Los metamódulos pueden proporcionar hasta tres scripts de hook especiales:

#### 1. metamount.sh - Gestor de montaje {#_1-metamount-sh-mount-handler}

**Propósito**: controla cómo se montan los módulos durante el arranque.

**Cuándo se ejecuta**: ver [Orden de ejecución](#execution-order) más abajo.

**Variables de entorno:**

- `MODDIR`: la ruta del directorio del metamódulo (p. ej., `/data/adb/modules/meta-example`)
- Todas las variables de entorno estándar de KernelSU

**Responsabilidades:**

- Montar de forma systemless todos los módulos habilitados
- Comprobar los indicadores `skip_mount`
- Atender los requisitos de montaje específicos de cada módulo

::: danger REQUISITO CRÍTICO
Al realizar operaciones de montaje, se **DEBE** establecer el nombre del origen/dispositivo como `"KSU"`. Esto identifica los montajes como pertenecientes a KernelSU.

**Ejemplo (correcto):**

```sh
mount -t overlay -o lowerdir=/lower,upperdir=/upper,workdir=/work KSU /target
```

**Para las API de montaje modernas**, hay que establecer la cadena de origen:

```rust
fsconfig_set_string(fs, "source", "KSU")?;
```

Esto es esencial para que KernelSU identifique y gestione correctamente sus montajes.
:::

**Script de ejemplo:**

```sh
#!/system/bin/sh
MODDIR="${0%/*}"

# Ejemplo: implementación sencilla con bind mount
for module in /data/adb/modules/*; do
    if [ -f "$module/disable" ] || [ -f "$module/skip_mount" ]; then
        continue
    fi

    if [ -d "$module/system" ]; then
        # Montar con source=KSU (¡OBLIGATORIO!)
        mount -o bind,dev=KSU "$module/system" /system
    fi
done
```

#### 2. metainstall.sh - Hook de instalación {#_2-metainstall-sh-installation-hook}

**Propósito**: personalizar cómo se instalan los módulos normales.

**Cuándo se ejecuta**: durante la instalación de un módulo, después de extraer los archivos pero antes de que la instalación termine. El instalador integrado carga este script con **source** (no lo ejecuta), de forma similar a como funciona `customize.sh`.

**Variables de entorno y funciones:**

Este script hereda todas las variables y funciones del `install.sh` integrado:

- **Variables**: `MODPATH`, `TMPDIR`, `ZIPFILE`, `ARCH`, `API`, `IS64BIT`, `KSU`, `KSU_VER`, `KSU_VER_CODE`, `KSU_UAPI_VER`, `KSU_RUNTIME_MODE`, `KSU_LATE_LOAD`, `BOOTMODE`, etc.
- **Funciones**:
  - `ui_print <msg>` - Imprime un mensaje en la consola
  - `abort <msg>` - Imprime un error y termina la instalación
  - `set_perm <target> <owner> <group> <permission> [context]` - Establece los permisos de un archivo
  - `set_perm_recursive <directory> <owner> <group> <dirpermission> <filepermission> [context]` - Establece los permisos de forma recursiva
  - `install_module` - Invoca el proceso integrado de instalación de módulos

**Casos de uso:**

- Procesar los archivos del módulo antes o después de la instalación integrada (llamar a `install_module` cuando corresponda)
- Mover archivos del módulo
- Validar la compatibilidad del módulo
- Preparar estructuras de directorios especiales
- Inicializar recursos específicos del módulo

**Nota**: este script **NO** se invoca al instalar el propio metamódulo.

**Instalación en caliente**: KernelSU aplica por sí mismo las solicitudes de [instalación en caliente](module.md#hot-install) después de que `metainstall.sh` retorna. Si el metamódulo implementa su propia instalación en caliente, debe omitirla cuando `KSU_HAS_HOT_INSTALL` sea `true`.

#### 3. metauninstall.sh - Hook de limpieza {#_3-metauninstall-sh-cleanup-hook}

**Propósito**: liberar recursos cuando se desinstalan módulos normales.

**Cuándo se ejecuta**: durante la desinstalación de un módulo, antes de que se elimine el directorio del módulo.

**Variables de entorno:**

- `MODULE_ID`: el ID del módulo que se está desinstalando

**Casos de uso:**

- Procesar archivos
- Limpiar enlaces simbólicos
- Liberar los recursos asignados
- Actualizar el seguimiento interno

**Script de ejemplo:**

```sh
#!/system/bin/sh
# Se invoca al desinstalar módulos normales
[ -n "$MODULE_ID" ] || exit 1
IMG_MNT="/data/adb/metamodule/mnt"

# Eliminar los archivos del módulo de la imagen
if [ -d "$IMG_MNT/$MODULE_ID" ]; then
    rm -rf "$IMG_MNT/$MODULE_ID"
fi
```

### Orden de ejecución {#execution-order}

Comprender el orden de ejecución durante el arranque es crucial para el desarrollo de metamódulos:

```txt
post-fs-data stage:
  1. Common post-fs-data.d scripts execute
  2. Prune modules, restorecon, load sepolicy.rule
  3. Metamodule's post-fs-data.sh executes (if exists)
  4. Regular modules' post-fs-data.sh execute
  5. Load system.prop
  6. Metamodule's metamount.sh executes
     └─> Mounts all modules systemlessly
  7. post-mount.d stage runs
     - Common post-mount.d scripts
     - Metamodule's post-mount.sh (if exists)
     - Regular modules' post-mount.sh

service stage:
  1. Common service.d scripts execute
  2. Metamodule's service.sh executes (if exists)
  3. Regular modules' service.sh execute

boot-completed stage:
  1. Common boot-completed.d scripts execute
  2. Metamodule's boot-completed.sh executes (if exists)
  3. Regular modules' boot-completed.sh execute
```

**Puntos clave:**

- `metamount.sh` se ejecuta **DESPUÉS** de todos los scripts post-fs-data (tanto del metamódulo como de los módulos normales)
- Los scripts del ciclo de vida del metamódulo (`post-fs-data.sh`, `service.sh`, `boot-completed.sh`) siempre se ejecutan antes que los scripts de los módulos normales
- Los scripts comunes de los directorios `.d` se ejecutan antes que los scripts del metamódulo
- La etapa `post-mount` se ejecuta una vez completado el montaje

### Mecanismo de enlace simbólico {#symlink-mechanism}

Cuando se instala un metamódulo, KernelSU crea un enlace simbólico:

```sh
/data/adb/metamodule -> /data/adb/modules/<metamodule_id>
```

Esto proporciona una ruta estable para acceder al metamódulo activo, sea cual sea su ID.

**Ventajas:**

- Ruta de acceso uniforme
- Detección sencilla del metamódulo activo
- Simplifica la configuración

### Ejemplo real: meta-overlayfs {#real-world-example-meta-overlayfs}

El metamódulo `meta-overlayfs` es la implementación de referencia oficial. Muestra las mejores prácticas para el desarrollo de metamódulos.

#### Arquitectura {#architecture}

`meta-overlayfs` usa una **arquitectura de doble directorio**:

1. **Directorio de metadatos**: `/data/adb/modules/`
   - Contiene `module.prop` y los marcadores `disable` y `skip_mount`
   - Se escanea rápidamente durante el arranque
   - Ocupa poco espacio de almacenamiento

2. **Directorio de contenido**: `/data/adb/metamodule/mnt/`
   - Contiene los archivos reales de los módulos (system, vendor, product, etc.)
   - Se almacena en una imagen ext4 (`modules.img`)
   - Espacio optimizado gracias a las características de ext4

#### Implementación de metamount.sh {#metamount-sh-implementation}

Así es como `meta-overlayfs` implementa el gestor de montaje:

```sh
#!/system/bin/sh
MODDIR="${0%/*}"
IMG_FILE="$MODDIR/modules.img"
MNT_DIR="$MODDIR/mnt"

# Montar la imagen ext4 si aún no está montada
if ! mountpoint -q "$MNT_DIR"; then
    mkdir -p "$MNT_DIR"
    mount -t ext4 -o loop,rw,noatime "$IMG_FILE" "$MNT_DIR"
fi

# Establecer las variables de entorno para el soporte de doble directorio
export MODULE_METADATA_DIR="/data/adb/modules"
export MODULE_CONTENT_DIR="$MNT_DIR"

# Ejecutar el binario de montaje
# (La lógica real de montaje está en un binario de Rust)
"$MODDIR/meta-overlayfs"
```

#### Características principales {#key-features}

**Montaje con overlayfs:**

- Usa el overlayfs del kernel para lograr modificaciones verdaderamente systemless
- Admite múltiples particiones (system, vendor, product, system_ext, odm, oem)
- Soporte para capa de lectura y escritura mediante `/data/adb/modules/.rw/`

**Identificación del origen:**

```rust
// De meta-overlayfs/src/mount.rs
fsconfig_set_string(fs, "source", "KSU")?;  // ¡OBLIGATORIO!
```

Esto establece `dev=KSU` en todos los montajes overlay, lo que permite identificarlos correctamente.

### Buenas prácticas {#best-practices}

Al desarrollar metamódulos:

1. **Establecer siempre el origen como "KSU"** en las operaciones de montaje: el desmontaje del kernel y el desmontaje de zygisksu lo necesitan para desmontar correctamente
2. **Gestionar los errores con cuidado**: los procesos de arranque son sensibles al tiempo
3. **Respetar los indicadores estándar**: admitir `skip_mount` y `disable`
4. **Registrar las operaciones**: usar `echo` o un sistema de registro para la depuración
5. **Probar exhaustivamente**: los errores de montaje pueden provocar bootloops
6. **Documentar el comportamiento**: explicar claramente qué hace el metamódulo
7. **Ofrecer vías de migración**: ayudar a los usuarios a cambiar desde otras soluciones

### Pruebas del metamódulo {#testing-your-metamodule}

Antes de publicarlo:

1. **Probar la instalación** en una instalación limpia de KernelSU
2. **Verificar el montaje** con varios tipos de módulos
3. **Comprobar la compatibilidad** con los módulos más comunes
4. **Probar la desinstalación** y la limpieza
5. **Validar el rendimiento del arranque** (¡metamount.sh es bloqueante!)
6. **Asegurar una gestión de errores adecuada** para evitar bootloops

## Preguntas frecuentes {#frequently-asked-questions}

### ¿Se necesita un metamódulo? {#do-i-need-a-metamodule}

**Para usuarios**: solo si se desea usar módulos que requieran montaje. Si solo se usan módulos que ejecutan scripts sin modificar archivos del sistema, no se necesita un metamódulo.

**Para desarrolladores de módulos**: no, los módulos se desarrollan con normalidad. Los usuarios solo necesitan un metamódulo si el módulo requiere montaje.

**Para usuarios avanzados**: solo si se desea personalizar el comportamiento del montaje o crear implementaciones de montaje alternativas.

### ¿Se pueden tener varios metamódulos? {#can-i-have-multiple-metamodules}

No. Solo puede haber un metamódulo instalado a la vez. Esto evita conflictos y garantiza un comportamiento predecible.

### ¿Qué ocurre si se desinstala el único metamódulo? {#what-happens-if-i-uninstall-my-only-metamodule}

Los módulos dejarán de montarse. El dispositivo arrancará con normalidad, pero las modificaciones de los módulos no se aplicarán hasta que se instale otro metamódulo.

### ¿Es obligatorio meta-overlayfs? {#is-meta-overlayfs-required}

No. Proporciona un montaje overlayfs estándar compatible con la mayoría de los módulos. Se puede crear un metamódulo propio si se necesita un comportamiento diferente.

## Véase también {#see-also}

- [Guía de módulos](module.md) - Desarrollo general de módulos
- [Diferencias con Magisk](difference-with-magisk.md) - Comparación entre KernelSU y Magisk
- [Cómo compilar](how-to-build.md) - Compilación de KernelSU desde el código fuente
