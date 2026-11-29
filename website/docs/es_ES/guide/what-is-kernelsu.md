---
description: KernelSU es una solución root de código abierto basada en el kernel para dispositivos Android GKI. Concede root a las aplicaciones autorizadas desde el espacio del kernel y admite módulos al estilo de Magisk.
---

# ¿Qué es KernelSU? {#what-is-kernelsu}

KernelSU es una solución root para dispositivos Android GKI. Funciona en modo kernel y concede el permiso root a las aplicaciones del espacio de usuario directamente desde el espacio del kernel.

## Características {#features}

La característica principal de KernelSU es que está **basado en el kernel**. KernelSU funciona en modo kernel, lo que le permite ofrecer una interfaz de kernel que nunca antes habíamos tenido. Por ejemplo, es posible añadir puntos de interrupción de hardware a cualquier proceso en modo kernel, acceder a la memoria física de cualquier proceso de forma invisible o interceptar cualquier llamada al sistema (syscall) dentro del espacio del kernel, entre otras funcionalidades.

Además, KernelSU ofrece un [sistema de metamódulos](metamodule.md), una arquitectura conectable para la gestión de módulos. A diferencia de las soluciones root tradicionales, que integran la lógica de montaje en su núcleo, KernelSU la delega en los metamódulos. Esto permite instalar metamódulos como [meta-overlayfs](https://github.com/tiann/KernelSU/tree/main/userspace/meta-overlayfs) para aplicar modificaciones systemless a la partición `/system` y a otras particiones.

## ¿Cómo usar KernelSU? {#how-to-use-kernelsu}

Consulta [Instalación](installation.md).

## ¿Cómo compilar KernelSU? {#how-to-build-kernelsu}

Consulta [Cómo compilar](how-to-build.md).

## Discusión {#discussion}

- Telegram: [@KernelSU](https://t.me/KernelSU)
