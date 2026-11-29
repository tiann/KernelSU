---
layout: home
title: Inicio

hero:
  name: KernelSU
  text: Una solución root basada en el kernel para Android
  tagline: ""
  image:
    src: /logo.png
    alt: KernelSU
  actions:
    - theme: brand
      text: Primeros pasos
      link: /es_ES/guide/what-is-kernelsu
    - theme: alt
      text: Ver en GitHub
      link: https://github.com/tiann/KernelSU

features:
  - title: Basado en el kernel
    details: Como su nombre indica, KernelSU se ejecuta dentro del kernel de Linux, lo que le da más control sobre las aplicaciones del espacio de usuario.
  - title: Control de acceso root
    details: Solo las aplicaciones autorizadas pueden acceder a su o verlo; todas las demás aplicaciones ignoran su existencia.
  - title: Privilegios root personalizables
    details: KernelSU permite personalizar el uid, el gid, los grupos, las capabilities y las reglas de SELinux de su, lo que refuerza la seguridad de los privilegios root.
  - title: Sistema de metamódulos
    details: Una infraestructura de módulos conectable que permite modificaciones systemless de /system. Instala un metamódulo como meta-overlayfs para habilitar el montaje de módulos.
