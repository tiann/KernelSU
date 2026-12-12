---
description: Referencia archivada para compilar un kernel GKI de Android con KernelSU integrado. Ya no se mantiene; compila el LKM con Ylarod/ddk en su lugar.
---

# Cómo compilar {#how-to-build}

::: warning
Este documento se conserva únicamente como referencia de archivo y ya no se mantiene.
Desde KernelSU v3.0 hemos abandonado el soporte oficial del modo de imagen GKI para agilizar la iteración y la compilación. Se recomienda usar `Ylarod/ddk` para compilar el LKM.
:::

En primer lugar, conviene leer la documentación oficial de Android sobre la compilación de kernels:

1. [Compilar kernels](https://source.android.com/docs/setup/build/building-kernels)
2. [Compilaciones de versiones de GKI](https://source.android.com/docs/core/architecture/kernel/gki-release-builds)

::: warning
Esta página está dirigida a dispositivos GKI; si usas un kernel más antiguo, consulta [Integración en dispositivos no GKI](how-to-integrate-for-non-gki).
:::

## Compilar el kernel {#build-kernel}

### Sincronizar el código fuente del kernel {#sync-the-kernel-source-code}

```sh
repo init -u https://android.googlesource.com/kernel/manifest
mv <kernel_manifest.xml> .repo/manifests
repo init -m manifest.xml
repo sync
```

El archivo `<kernel_manifest.xml>` es un manifiesto que identifica de forma única una compilación y permite que sea reproducible. Para ello, descarga el archivo de manifiesto desde [Compilaciones de versiones de GKI](https://source.android.com/docs/core/architecture/kernel/gki-release-builds).

### Compilar {#build}

Consulta primero [Compilar kernels](https://source.android.com/docs/setup/build/building-kernels).

Por ejemplo, para compilar una imagen de kernel `aarch64`:

```sh
LTO=thin BUILD_CONFIG=common/build.config.gki.aarch64 build/build.sh
```

No olvides añadir la opción `LTO=thin`; de lo contrario, la compilación puede fallar si tu equipo tiene menos de 24 GB de memoria.

A partir de Android 13, el kernel se compila con `bazel`:

```sh
tools/bazel build --config=fast //common:kernel_aarch64_dist
```

::: info
En algunos kernels de Android 14, para que funcionen el Wi-Fi y el Bluetooth puede ser necesario eliminar todas las exportaciones protegidas de GKI:

```sh
rm common/android/abi_gki_protected_exports_*
```
:::

## Compilar el kernel con KernelSU {#build-kernel-with-kernelsu}

Si consigues compilar el kernel correctamente, añadir soporte para KernelSU será relativamente sencillo. En la raíz del directorio del código fuente del kernel, ejecuta cualquiera de las opciones siguientes:

::: code-group

```sh[Última etiqueta (estable)]
curl -LSs "https://raw.githubusercontent.com/tiann/KernelSU/main/kernel/setup.sh" | bash -
```

```sh[Rama main (desarrollo)]
curl -LSs "https://raw.githubusercontent.com/tiann/KernelSU/main/kernel/setup.sh" | bash -s main
```

```sh[Elegir una etiqueta (por ejemplo, v0.5.2)]
curl -LSs "https://raw.githubusercontent.com/tiann/KernelSU/main/kernel/setup.sh" | bash -s v0.5.2
```

:::

Después, vuelve a compilar el kernel y obtendrás una imagen de kernel con KernelSU.
