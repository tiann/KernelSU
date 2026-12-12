---
description: Cómo recuperar un dispositivo Android de un bootloop causado por flashear una imagen boot de KernelSU o por instalar un módulo defectuoso.
---

# Recuperación de un bootloop {#rescue-from-bootloop}

Al actualizar un dispositivo pueden darse situaciones en las que este quede "brickeado". En teoría, si solo se usa fastboot para flashear la partición boot, o si se instalan módulos incompatibles que hacen que el dispositivo falle durante el arranque, es posible restaurarlo mediante las operaciones adecuadas. Este documento ofrece métodos de emergencia para ayudar a recuperar un dispositivo "brickeado".

## Brick por flashear la partición boot {#brick-by-flashing-boot-partition}

En KernelSU, las siguientes situaciones pueden provocar un brick de arranque al flashear la partición boot:

1. Se flasheó una imagen boot con un formato incorrecto. Por ejemplo, si el formato de boot del dispositivo es `gz` pero se flasheó una imagen en formato `lz4`, el dispositivo no arrancará.
2. El dispositivo necesita desactivar la verificación AVB para arrancar correctamente, lo que normalmente requiere borrar todos los datos del dispositivo.
3. El kernel contiene errores o no es compatible con el firmware del dispositivo.

En cualquiera de estos casos, es posible recuperarse **flasheando la imagen boot de fábrica**. Por eso, al principio de la guía de instalación se recomienda encarecidamente hacer una copia de seguridad del boot de fábrica antes de flashear. Si no se hizo la copia, se puede obtener el boot original de fábrica de otros usuarios con el mismo dispositivo o del firmware oficial.

## Brick por módulos {#brick-by-modules}

La instalación de módulos puede ser una de las causas más comunes de brick, y por ello hay que advertirlo con toda seriedad: **¡NO SE DEBEN INSTALAR MÓDULOS DE FUENTES DESCONOCIDAS!** Dado que los módulos tienen privilegios root, pueden causar daños irreversibles en el dispositivo.

### Módulos normales {#normal-modules}

Si se flasheó un módulo de seguridad comprobada pero que impide que el dispositivo arranque, en KernelSU esta situación se puede recuperar fácilmente y sin preocupaciones. KernelSU incorpora mecanismos para rescatar el dispositivo, entre ellos los siguientes:

#### Rescate pulsando el botón de bajar volumen {#volume-down}

Se puede intentar usar el **Modo seguro** para rescatar el dispositivo. Al entrar en el Modo seguro, todos los módulos quedan deshabilitados.

Hay dos formas de entrar en el Modo seguro:

1. El Modo seguro integrado de algunos sistemas: algunos sistemas incorporan un Modo seguro al que se accede manteniendo pulsado el botón de bajar volumen. En otros sistemas (como MIUI/HyperOS), el Modo seguro se puede activar desde el Recovery. Al entrar en el Modo seguro del sistema, KernelSU también entra en este modo y deshabilita automáticamente los módulos.
2. El Modo seguro integrado de KernelSU: en este caso, el método consiste en **pulsar la tecla de bajar volumen más de tres veces seguidas** después de la primera pantalla de arranque. Hay que tener en cuenta que se trata de pulsar y soltar, pulsar y soltar, pulsar y soltar, no de mantener pulsado.

Tras entrar en el Modo seguro, todos los módulos de la página Módulos del gestor de KernelSU estarán deshabilitados. No obstante, sigue siendo posible realizar la operación de "desinstalar" para eliminar cualquier módulo que pueda estar causando problemas.

El Modo seguro integrado está implementado en el kernel, por lo que no existe la posibilidad de perder eventos importantes debido a una intercepción. Sin embargo, en los kernels no GKI puede ser necesario integrar el código manualmente. Para ello, consultar la documentación oficial.

::: warning
KernelSU registra el listener de las teclas de volumen durante la inicialización del módulo del kernel (que en modo LKM se carga cuando el kernel ejecuta el proceso init) y lo da de baja en la etapa `on_post_fs_data` (antes de la animación de arranque). Hay que acertar con el momento y pulsar rápidamente tres veces la tecla de bajar volumen después de la primera pantalla de arranque. Si el dispositivo arranca rápido o la operación no se hace a tiempo, es posible que el modo seguro no se active.

Si el módulo escribe código inadecuado en initrc que impide que el dispositivo arranque, ese código se seguirá ejecutando incluso en modo seguro.
:::

#### Rescate manual {#manual-rescue}

Cuando el modo seguro no resuelve el problema, se puede intentar un rescate manual. Hay que elegir uno de los siguientes métodos según el estado del dispositivo.

**Método 1: usar ksud para gestionar los módulos mediante ADB**

Si el dispositivo permite obtener un shell root mediante ADB, se puede usar directamente la línea de comandos de `ksud` para deshabilitar o desinstalar el módulo problemático:

::: tip
Después de montar las particiones `metadata` y `data`, se puede ejecutar el comando `/data/adb/ksud` en modo Recovery para gestionar los módulos.

Como los dispositivos GKI comparten `init`, el módulo del kernel de KernelSU también se carga en modo Recovery, por lo que debería ser posible usar con normalidad la mayoría de las funciones de `ksud` (como la configuración de características).
:::

```
adb shell
su
ksud module list          # Listar todos los módulos
ksud module disable <id>  # Deshabilitar el módulo problemático
ksud module uninstall <id> # O desinstalarlo directamente
reboot
```

**Método 2: limpieza manual desde el Recovery**

Si no es posible entrar en el sistema (ni siquiera conectar por ADB), se necesita un Recovery de terceros (como TWRP) en el dispositivo.

La carga de módulos de KernelSU depende del archivo de inyección de init.rc en el lado del kernel y del proceso ksud en el espacio de usuario. Tras eliminar estos archivos y reiniciar, KernelSU no cargará ningún módulo.

**Pasos a seguir:**

1. Entrar en el Recovery (como TWRP).
2. Montar la partición data:
   ```
   mount /data
   ```
   (Puede ser necesario descifrar primero la partición data. La operación concreta depende del dispositivo y del método de descifrado.)
3. Eliminar ksud para impedir la carga de módulos:
   ```
   rm -f /data/adb/ksud
   ```
4. (Opcional) Montar la partición metadata y eliminar el archivo de inyección de init.rc generado por el módulo:
   ```
   mount /metadata
   rm -f /metadata/ksu/modules.rc
   rm -f /metadata/watchdog/ksu/modules.rc
   ```
5. Reiniciar el dispositivo:
   ```
   reboot
   ```

Tras el reinicio, KernelSU omitirá la carga de todos los módulos. Una vez dentro del sistema, se puede volver a abrir el gestor de KernelSU para solucionar los problemas con los módulos.

### Formateo de datos u otros módulos maliciosos {#format-data-or-other-malicious-modules}

Si los métodos anteriores no logran rescatar el dispositivo, es muy probable que el módulo instalado realice operaciones maliciosas o haya dañado el dispositivo de alguna otra forma. En este caso, solo hay dos sugerencias:

1. Borrar los datos y flashear por completo el sistema oficial.
2. Acudir al servicio posventa.
