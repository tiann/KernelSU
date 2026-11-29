---
description: Cómo ejecutar KernelSU en kernels x86_64 en los que el endurecimiento de la tabla de syscalls rompe el hook de syscalls de KernelSU, y cómo elegir entre las soluciones admitidas.
---

# Soporte para x86_64 {#x86-64-support}

KernelSU es totalmente compatible con la arquitectura `x86_64`. Sin embargo, debido a cambios de seguridad recientes en el kernel upstream, integrar KernelSU en kernels `x86_64` modernos requiere un tratamiento adicional para que el despachador unificado de syscalls pueda funcionar correctamente.

## ¿Por qué dejó de funcionar? {#why-did-it-break}

En las versiones más recientes del kernel se introdujo un [commit](https://git.kernel.org/pub/scm/linux/kernel/git/stable/linux.git/commit/?id=1e3ad78334a69b36e107232e337f9d693dcc9df2) para endurecer la tabla de syscalls. Este cambio convirtió los saltos indirectos de la ruta de las llamadas al sistema en una serie de saltos condicionales directos.

El mecanismo `syscall_hook` de KernelSU se basa en modificar entradas de la tabla de syscalls para que las llamadas al sistema interceptadas se redirijan al despachador unificado. Como el nuevo endurecimiento cambia la ruta de las syscalls, el kernel ignora esas modificaciones de la tabla. Si KernelSU intenta cargarse y enganchar la tabla de syscalls sin tratar correctamente esta limitación, no logrará redirigir las llamadas y abortará limpiamente la inicialización para evitar un kernel panic.

## ¿Cómo solucionarlo? {#how-to-fix-it}

Existen dos formas admitidas de resolver este problema del hook de syscalls en `x86_64`:

1. Activar la opción de compilación del kernel `KSU_X86_PATCH_SYSCALL_DISPATCHER`.
2. Seguir usando el método original de parches al código fuente del kernel.

Solo es necesario usar una de ellas. No deben aplicarse ambas al mismo tiempo.

### Opción 1: activar `KSU_X86_PATCH_SYSCALL_DISPATCHER` {#option-1-enable-ksu-x86-patch-syscall-dispatcher}

KernelSU 3.3.0 introdujo un mecanismo oficial para `x86_64`: la opción de compilación `KSU_X86_PATCH_SYSCALL_DISPATCHER`.

Cuando esta opción está activada, KernelSU parchea dinámicamente, en tiempo de ejecución, el despachador de syscalls endurecido, de modo que el hook de syscalls pueda funcionar sin necesidad del conjunto anterior de parches al código fuente del kernel. Este es el enfoque recomendado si se compila un kernel con KernelSU 3.3.0 o posterior.

### Opción 2: aplicar los parches originales al código fuente del kernel {#option-2-apply-the-original-kernel-source-patches}

Si no se desea activar `KSU_X86_PATCH_SYSCALL_DISPATCHER`, se puede seguir usando el enfoque original de parches al kernel.

Para que KernelSU funcione en estos kernels más recientes, hay que aplicar un parche que permita omitir este endurecimiento específico de las syscalls.

::: danger ADVERTENCIA DE SEGURIDAD
Al usar cualquiera de estas dos soluciones, se está omitiendo o debilitando intencionalmente una mitigación diseñada para proteger contra vulnerabilidades de ejecución especulativa.

Esto vuelve a abrir la superficie de ataque de saltos indirectos en las llamadas al sistema. **No debe usarse ninguna de las dos soluciones en un servidor de producción ni en un sistema donde la seguridad estricta frente a canales laterales sea crítica.** Estos enfoques están pensados para entornos de prueba en los que el acceso root mediante KernelSU tiene prioridad sobre esta mitigación específica de vulnerabilidades de hardware.
:::

A continuación, hay que elegir y aplicar los parches que correspondan a la versión del kernel. Estos parches crean una característica llamada `X86_FEATURE_INDIRECT_SAFE`, que puede activarse mediante el parámetro de la línea de comandos del kernel `syscall_hardening=off`.

```
For kernel 6.6:
https://github.com/android-generic/kernel_common/commit/fe9a9b4c320577c30e1f22d04039e414c6a3cdec
https://github.com/android-generic/kernel_common/commit/df772e99e392f24b395ceaf7b26974e3e4828ee9

For kernel 6.12:
https://github.com/android-generic/kernel-zenith/commit/dd2c602268fdc81f4d3b662f6a15142ac0ec7bcd
https://github.com/android-generic/kernel-zenith/commit/7d99237ae5da61c19447138da3282ae37d43857b

For kernel 6.18:
https://github.com/android-generic/kernel-zenith/commit/40b1c323d1ad29c86e041d665c7f089b9a3ccfb5
https://github.com/android-generic/kernel-zenith/commit/f5813e10b7630e1ccd86fc2c4cf30eef60b64a82
```

## ¿Qué método elegir? {#which-method-should-i-choose}

- Si se usa KernelSU 3.3.0 o posterior y es posible cambiar la configuración de compilación de KernelSU, conviene activar `KSU_X86_PATCH_SYSCALL_DISPATCHER`.
- Si se prefiere mantener el flujo de trabajo actual de parches en el lado del kernel, se pueden seguir usando los parches originales al código fuente indicados arriba.
