---
description: Lista archivada de fuentes de kernel no GKI con soporte para KernelSU mantenidas por la comunidad. No ha sido revisada por los desarrolladores de KernelSU; su uso es bajo responsabilidad propia.
---

# Dispositivos con soporte no oficial {#unofficially-supported-devices}

::: warning
Este documento se conserva únicamente como referencia de archivo y ya no se mantiene.
Desde KernelSU v1.0 se abandonó el soporte oficial para dispositivos no GKI.
:::

::: warning
En esta página se listan kernels para dispositivos no GKI con soporte para KernelSU mantenidos por otros desarrolladores.
:::

::: warning
Esta página solo tiene como finalidad ayudar a encontrar el código fuente correspondiente a cada dispositivo. **NO** significa que el código fuente haya sido revisado por los desarrolladores de KernelSU. Su uso es bajo responsabilidad propia.
:::

<script setup>
import data from '../../repos.json'
</script>

<table>
   <thead>
      <tr>
         <th>Mantenedor</th>
         <th>Repositorio</th>
         <th>Dispositivos compatibles</th>
      </tr>
   </thead>
   <tbody>
    <tr v-for="repo in data" :key="repo.devices">
        <td><a :href="repo.maintainer_link" target="_blank" rel="noreferrer">{{ repo.maintainer }}</a></td>
        <td><a :href="repo.kernel_link" target="_blank" rel="noreferrer">{{ repo.kernel_name }}</a></td>
        <td>{{ repo.devices }}</td>
    </tr>
   </tbody>
</table>
