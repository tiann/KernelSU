---
description: Funciones poco conocidas de KernelSU, como cargar un archivo rc de shell personalizado para su desde /data/adb/ksu/.ksurc.
---

# Funciones ocultas {#hidden-features}

## .ksurc {#ksurc}

De forma predeterminada, `/system/bin/sh` carga `/system/etc/mkshrc`.

Puedes hacer que su cargue un archivo rc personalizado creando el archivo `/data/adb/ksu/.ksurc`.
