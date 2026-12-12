---
description: Configuración clave-valor integrada para los módulos de KernelSU, con valores persistentes y temporales gestionados mediante el comando ksud module config.
---

# Configuración de módulos {#module-configuration}

KernelSU proporciona un sistema de configuración integrado que permite a los módulos almacenar ajustes clave-valor persistentes o temporales. Las configuraciones se almacenan en formato binario en `/data/adb/ksu/module_configs/<module_id>/` con las siguientes características:

## Tipos de configuración {#configuration-types}

- **Configuración persistente** (`persist.config`): sobrevive a los reinicios y se conserva hasta que se elimina explícitamente o se desinstala el módulo
- **Configuración temporal** (`tmp.config`): se borra automáticamente durante la etapa post-fs-data en cada arranque

Al leer las configuraciones, los valores temporales tienen prioridad sobre los valores persistentes para una misma clave.

## Uso de la configuración en los scripts del módulo {#using-configuration-in-module-scripts}

Todos los scripts del módulo (`post-fs-data.sh`, `service.sh`, `boot-completed.sh`, etc.) se ejecutan con la variable de entorno `KSU_MODULE` establecida con el ID del módulo. Se pueden usar los comandos `ksud module config` para gestionar la configuración del módulo:

```bash
# Obtener un valor de configuración
value=$(ksud module config get my_setting)

# Establecer un valor de configuración persistente
ksud module config set my_setting "some value"

# Establecer un valor de configuración temporal (se borra al reiniciar)
ksud module config set --temp runtime_state "active"

# Establecer el valor desde stdin (útil para datos multilínea o complejos)
ksud module config set my_key <<EOF
multiline
text value
EOF

# O bien mediante una tubería desde un comando
echo "value" | ksud module config set my_key

# Indicador explícito de stdin
cat file.json | ksud module config set json_data --stdin

# Listar todas las entradas de configuración (persistentes + temporales combinadas)
ksud module config list

# Eliminar una entrada de configuración
ksud module config delete my_setting

# Eliminar una entrada de configuración temporal
ksud module config delete --temp runtime_state

# Borrar todas las configuraciones persistentes
ksud module config clear

# Borrar todas las configuraciones temporales
ksud module config clear --temp
```

## Límites de validación {#validation-limits}

El sistema de configuración aplica los siguientes límites:

- **Longitud máxima de la clave**: 256 bytes
- **Longitud máxima del valor**: 1MB (1048576 bytes)
- **Número máximo de entradas de configuración**: 32 por módulo
- **Formato de la clave**: debe coincidir con `^[a-zA-Z][a-zA-Z0-9._-]+$` (igual que el ID del módulo)
  - Debe comenzar con una letra (a-zA-Z)
  - Puede contener letras, números, puntos (`.`), guiones bajos (`_`) o guiones (`-`)
  - Longitud mínima: 2 caracteres
- **Formato del valor**: sin restricciones; puede contener cualquier carácter UTF-8, incluidos saltos de línea, caracteres de control, etc.
  - Se almacena en formato binario con prefijo de longitud, lo que garantiza un tratamiento seguro de todos los datos

## Ciclo de vida {#lifecycle}

- **En el arranque**: todas las configuraciones temporales se borran durante la etapa post-fs-data
- **Al desinstalar el módulo**: todas las configuraciones (tanto persistentes como temporales) se eliminan automáticamente
- Las configuraciones se almacenan en formato binario con el número mágico `0x4b53554d` ("KSUM") y validación de versión

## Casos de uso {#use-cases}

El sistema de configuración es ideal para:

- **Preferencias del usuario**: almacenar los ajustes del módulo que los usuarios configuran mediante la WebUI o scripts de acción
- **Indicadores de funciones (feature flags)**: activar o desactivar funciones del módulo sin reinstalarlo
- **Estado en tiempo de ejecución**: registrar un estado temporal que deba restablecerse al reiniciar (usar la configuración temporal)
- **Ajustes de instalación**: recordar las opciones elegidas durante la instalación del módulo
- **Datos complejos**: almacenar JSON, texto multilínea, datos codificados en Base64 o cualquier contenido estructurado (hasta 1MB)

::: tip BUENAS PRÁCTICAS
- Usar configuraciones persistentes para las preferencias del usuario que deban sobrevivir a los reinicios
- Usar configuraciones temporales para el estado en tiempo de ejecución o los interruptores de funciones que deban restablecerse en el arranque
- Validar los valores de configuración en los scripts antes de usarlos
- Usar el comando `ksud module config list` para depurar problemas de configuración
:::

## Funciones avanzadas {#advanced-features}

El sistema de configuración de módulos proporciona claves de configuración especiales para casos de uso avanzados:

### Sobrescribir la descripción del módulo {#overriding-module-description}

Es posible sobrescribir dinámicamente el campo `description` de `module.prop` estableciendo la clave de configuración `override.description`:

```bash
# Sobrescribir la descripción del módulo
ksud module config set override.description "Custom description shown in the manager"
```

Cuando se obtiene la lista de módulos, si existe la configuración `override.description`, esta reemplaza la descripción original de `module.prop`. Esto resulta útil para:
- Mostrar información de estado dinámica en la descripción del módulo
- Mostrar a los usuarios detalles de la configuración en tiempo de ejecución
- Actualizar la descripción según el estado del módulo sin reinstalarlo

### Declarar funciones gestionadas {#declaring-managed-features}

Los módulos pueden declarar qué funciones de KernelSU gestionan mediante el patrón de configuración `manage.<feature>`. Las funciones admitidas corresponden al enum interno `FeatureId` de KernelSU:

**Funciones admitidas:**
- `su_compat` - Modo de compatibilidad de SU
- `kernel_umount` - Desmontaje automático por el kernel

```bash
# Declarar que este módulo gestiona la compatibilidad de SU y la activa
ksud module config set manage.su_compat true

# Declarar que este módulo gestiona el desmontaje por el kernel y lo desactiva
ksud module config set manage.kernel_umount false

# Quitar la gestión de la función (el módulo deja de controlar esta función)
ksud module config delete manage.su_compat
```

**Cómo funciona:**
- La presencia de una clave `manage.<feature>` indica que el módulo gestiona esa función
- El valor indica el estado deseado: `true`/`1` para activada, `false`/`0` (o cualquier otro valor) para desactivada
- Para dejar de gestionar una función, hay que eliminar por completo la clave de configuración

Las funciones gestionadas se exponen a través de la API de la lista de módulos como un campo `managedFeatures` (cadena separada por comas). Esto permite:
- Que el gestor de KernelSU detecte qué módulos gestionan qué funciones de KernelSU
- Prevenir conflictos cuando varios módulos intentan gestionar la misma función
- Una mejor coordinación entre los módulos y la funcionalidad principal de KernelSU

::: warning SOLO FUNCIONES ADMITIDAS
Solo deben usarse los nombres de funciones predefinidos indicados arriba (`su_compat`, `kernel_umount`). Estos corresponden a funciones internas reales de KernelSU. Usar otros nombres de funciones no provocará errores, pero no tiene ningún efecto funcional.
:::
