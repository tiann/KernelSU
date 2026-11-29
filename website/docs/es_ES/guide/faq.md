---
description: Respuestas a preguntas frecuentes sobre KernelSU acerca de la compatibilidad con dispositivos, el desbloqueo del bootloader, los módulos, Zygisk y Xposed, la compatibilidad con Magisk y los kernels antiguos.
---

# Preguntas frecuentes {#faq}

## ¿KernelSU es compatible con mi dispositivo? {#does-kernelsu-support-my-device}

KernelSU es compatible con dispositivos Android que tengan el bootloader desbloqueado. Sin embargo, el soporte oficial solo cubre los kernels Linux GKI 5.10+ (en la práctica, esto significa que el dispositivo debe haber salido de fábrica con Android 12 para ser compatible).

Se puede comprobar fácilmente la compatibilidad del dispositivo mediante el gestor de KernelSU, disponible [aquí](https://github.com/tiann/KernelSU/releases).

Si la aplicación muestra `Not installed`, significa que el dispositivo es compatible oficialmente con KernelSU.

Si la aplicación muestra `Unsupported`, significa que el dispositivo no es compatible oficialmente por el momento. No obstante, se puede compilar el código fuente del kernel e integrar KernelSU para que funcione, o bien usar los [Dispositivos con soporte no oficial](unofficially-support-devices).

## ¿Es necesario desbloquear el bootloader para usar KernelSU? {#do-i-need-to-unlock-the-bootloader-to-use-kernelsu}

Sí. KernelSU requiere un bootloader desbloqueado.

## ¿KernelSU admite módulos? {#does-kernelsu-support-modules}

Sí, la mayoría de los módulos de Magisk funcionan en KernelSU. Sin embargo, si un módulo necesita modificar archivos de `/system`, es necesario instalar un [metamódulo](metamodule.md) (como `meta-overlayfs`). El resto de las funciones de los módulos funcionan sin un metamódulo. Consultar la [Guía de módulos](module.md) para más información.

## ¿KernelSU es compatible con Xposed? {#does-kernelsu-support-xposed}

Sí, se puede usar LSPosed (u otro derivado moderno de Xposed) con [ZygiskNext](https://github.com/Dr-TSNG/ZygiskNext).

## ¿KernelSU es compatible con Zygisk? {#does-kernelsu-support-zygisk}

KernelSU no tiene soporte integrado para Zygisk, pero se puede usar un módulo como [ZygiskNext](https://github.com/Dr-TSNG/ZygiskNext) para disponer de él.

## ¿KernelSU es compatible con Magisk? {#is-kernelsu-compatible-with-magisk}

El sistema de módulos de KernelSU entra en conflicto con el magic mount de Magisk. Si hay algún módulo habilitado en KernelSU, Magisk dejará de funcionar por completo.

Sin embargo, si solo se usa el `su` de KernelSU, este funcionará bien junto con Magisk. KernelSU modifica el `kernel`, mientras que Magisk modifica el `ramdisk`, lo que permite que ambos funcionen juntos.

## ¿KernelSU sustituirá a Magisk? {#will-kernelsu-substitute-magisk}

No. Reemplazar a Magisk no es nuestro objetivo. Magisk ya es una excelente solución root en espacio de usuario. KernelSU se centra en exponer interfaces del kernel a los usuarios, no en suplantar a Magisk.

## ¿KernelSU puede funcionar en dispositivos no GKI? {#can-kernelsu-support-non-gki-devices}

Es posible. Pero hay que descargar el código fuente del kernel, integrar KernelSU en el árbol de fuentes y compilar el kernel por cuenta propia.

## ¿KernelSU puede funcionar en dispositivos con una versión inferior a Android 12? {#can-kernelsu-support-devices-below-android-12}

Lo que determina la compatibilidad con KernelSU es el kernel del dispositivo, y no tiene nada que ver con la versión de Android. La única restricción es que los dispositivos lanzados con Android 12 deben tener un kernel de versión 5.10+ (dispositivos GKI). Por lo tanto:

1. Los dispositivos lanzados con Android 12 son necesariamente compatibles.
2. Los dispositivos con un kernel más antiguo (algunos dispositivos con Android 12 también tienen el kernel antiguo) son compatibles (hay que compilar el kernel por cuenta propia).

## ¿KernelSU puede funcionar con un kernel antiguo? {#can-kernelsu-support-old-kernel}

Es posible. Actualmente KernelSU está adaptado (backport) hasta el kernel 4.14. Para kernels más antiguos, es necesario adaptarlo manualmente, ¡y los PR siempre son bienvenidos!

## ¿Cómo integrar KernelSU en un kernel antiguo? {#how-to-integrate-kernelsu-for-an-older-kernel}

Consultar la guía [Integración en dispositivos no GKI](how-to-integrate-for-non-gki).

## ¿Por qué mi versión de Android es 13 y el kernel muestra "android12-5.10"? {#why-my-android-version-is-13-and-the-kernel-shows-android12-5-10}

La versión del kernel no tiene nada que ver con la versión de Android. Si es necesario flashear un kernel, siempre hay que guiarse por la versión del kernel; la versión de Android no es tan importante.

## Tengo GKI 1.0, ¿puedo usarlo? {#i-m-gki-1-0-can-i-use-this}

GKI 1.0 es completamente diferente de GKI 2.0; es necesario compilar el kernel por cuenta propia.

## ¿Cómo hacer que `/system` sea RW? {#how-can-i-make-system-rw}

No se recomienda modificar la partición del sistema directamente. Consultar la [Guía de módulos](module.md) para modificarla de forma systemless. Si aun así se insiste en hacerlo, ver [magisk_overlayfs](https://github.com/HuskyDG/magic_overlayfs).

## ¿KernelSU puede modificar hosts? ¿Cómo usar AdAway? {#can-kernelsu-modify-hosts-how-can-i-use-adaway}

Por supuesto. Pero KernelSU no tiene soporte integrado para hosts; se puede instalar un módulo como [systemless-hosts](https://github.com/symbuzzer/systemless-hosts-KernelSU-module) para lograrlo.

## ¿Por qué mis módulos no funcionan después de una instalación limpia? {#why-aren-t-my-modules-working-after-fresh-install}

Si los módulos necesitan modificar archivos de `/system`, es necesario instalar un [metamódulo](metamodule.md) para montar el directorio `system`. El resto de las funciones de los módulos (scripts, sepolicy, system.prop) funcionan sin un metamódulo.

**Solución**: consultar la [Guía de metamódulos](metamodule.md) para ver las instrucciones de instalación.

## ¿Qué es un metamódulo y por qué se necesita uno? {#what-is-a-metamodule-and-why-do-i-need-one}

Un metamódulo es un módulo especial que proporciona la infraestructura para montar los módulos normales. Consultar la [Guía de metamódulos](metamodule.md) para una explicación completa.
