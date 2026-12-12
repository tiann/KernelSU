---
description: App Profile restringe el uid, el gid, los grupos, las capabilities y las reglas de SELinux de las aplicaciones root, y controla si los módulos se desmontan para las aplicaciones sin root.
---

# App Profile {#app-profile}

El App Profile es un mecanismo proporcionado por KernelSU para personalizar la configuración de las distintas aplicaciones.

Para las aplicaciones a las que se les ha concedido permiso root (es decir, que pueden usar `su`), el App Profile también puede denominarse Root Profile. Permite personalizar el `uid`, el `gid`, los `groups`, las `capabilities` y las reglas de `SELinux` del comando `su`, restringiendo así los privilegios del usuario root. Por ejemplo, puede conceder permisos de red solo a las aplicaciones de firewall y negarles los permisos de acceso a archivos, o puede conceder permisos de shell en lugar de acceso root completo a las aplicaciones de congelación: **mantener el poder acotado según el principio de mínimo privilegio.**

Para las aplicaciones normales sin permiso root, el App Profile puede controlar el comportamiento del kernel y del sistema de módulos hacia estas aplicaciones. Por ejemplo, puede determinar si deben tratarse las modificaciones derivadas de los módulos. El kernel y el sistema de módulos pueden tomar decisiones basándose en esta configuración, como realizar operaciones similares a "ocultar".

## Root Profile {#root-profile}

### UID, GID y grupos {#uid-gid-and-groups}

Los sistemas Linux tienen dos conceptos: usuarios y grupos. Cada usuario tiene un ID de usuario (UID), y un usuario puede pertenecer a varios grupos, cada uno con su propio ID de grupo (GID). Estos ID se usan para identificar a los usuarios en el sistema y determinar a qué recursos del sistema pueden acceder.

Los usuarios con UID 0 se conocen como usuarios root, y los grupos con GID 0 se conocen como grupos root. El grupo de usuarios root tiene, por lo general, los privilegios más altos del sistema.

En el caso del sistema Android, cada aplicación funciona como un usuario independiente (salvo en los casos de UID compartido) con un UID único. Por ejemplo, `0` representa al usuario root, `1000` representa a `system`, `2000` representa al shell de ADB, y los UID de `10000` a `19999` representan a las aplicaciones normales.

::: info
El UID mencionado aquí no es lo mismo que el concepto de múltiples usuarios o perfiles de trabajo del sistema Android. Los perfiles de trabajo en realidad se implementan particionando el rango de UID. Por ejemplo, 10000-19999 representa al usuario principal, mientras que 110000-119999 representa un perfil de trabajo. Cada aplicación normal dentro de ellos tiene su propio UID único.
:::

Cada aplicación puede tener varios grupos; el GID representa el grupo principal, que normalmente coincide con el UID. Los demás grupos se conocen como grupos suplementarios. Ciertos permisos se controlan mediante grupos, como los permisos de acceso a la red o el acceso a Bluetooth.

Por ejemplo, si se ejecuta el comando `id` en el shell de ADB, la salida podría ser similar a esta:

```sh
oriole:/ $ id
uid=2000(shell) gid=2000(shell) groups=2000(shell),1004(input),1007(log),1011(adb),1015(sdcard_rw),1028(sdcard_r),1078(ext_data_rw),1079(ext_obb_rw),3001(net_bt_admin),3002(net_bt),3003(inet),3006(net_bw_stats),3009(readproc),3011(uhid),3012(readtracefs) context=u:r:shell:s0
```

Aquí, el UID es `2000` y el GID (ID del grupo principal) también es `2000`. Además, pertenece a varios grupos suplementarios, como `inet` (que indica la capacidad de crear sockets `AF_INET` y `AF_INET6`) y `sdcard_rw` (que indica permisos de lectura y escritura en la tarjeta SD).

El Root Profile de KernelSU permite personalizar el UID, el GID y los grupos del proceso root tras ejecutar `su`. Por ejemplo, el Root Profile de una aplicación root puede establecer su UID en `2000`, lo que significa que, al usar `su`, los permisos reales de la aplicación son los del nivel del shell de ADB. Además, se puede quitar el grupo `inet`, lo que impide que el comando `su` acceda a la red.

::: tip NOTA
El App Profile solo controla los permisos del proceso root tras usar `su`; no controla los permisos propios de la aplicación. Si una aplicación ha solicitado el permiso de acceso a la red, podrá seguir accediendo a ella incluso sin usar `su`. Quitar el grupo `inet` de `su` solo impide que `su` acceda a la red.
:::

El Root Profile se aplica de forma obligatoria en el kernel y no depende del comportamiento voluntario de las aplicaciones root, a diferencia del cambio de usuario o de grupo mediante `su`. La concesión de permisos de `su` está controlada por completo por el usuario, no por el desarrollador.

### Capabilities {#capabilities}

Las capabilities son un mecanismo de separación de privilegios en Linux.

A efectos de las comprobaciones de permisos, las implementaciones tradicionales de `UNIX` distinguen dos categorías de procesos: los procesos privilegiados (cuyo ID de usuario efectivo es `0`, denominado superusuario o root) y los procesos no privilegiados (cuyo UID efectivo es distinto de cero). Los procesos privilegiados omiten todas las comprobaciones de permisos del kernel, mientras que los procesos no privilegiados están sujetos a la comprobación completa de permisos según las credenciales del proceso (normalmente: UID efectivo, GID efectivo y lista de grupos suplementarios).

A partir de Linux 2.2, Linux divide los privilegios tradicionalmente asociados al superusuario en unidades diferenciadas, conocidas como capabilities, que pueden activarse y desactivarse de forma independiente.

Cada capability representa uno o más privilegios. Por ejemplo, `CAP_DAC_READ_SEARCH` representa la capacidad de omitir las comprobaciones de permisos de lectura de archivos, así como de los permisos de lectura y ejecución de directorios. Si un usuario con UID efectivo `0` (usuario root) no tiene la capability `CAP_DAC_READ_SEARCH` u otra superior, significa que, aun siendo root, no puede leer archivos libremente.

El Root Profile de KernelSU permite personalizar las capabilities del proceso root tras ejecutar `su`, concediendo así "privilegios root" parciales. A diferencia del UID y el GID mencionados antes, ciertas aplicaciones root requieren un UID `0` después de usar `su`. En estos casos, limitar las capabilities de este usuario root con UID `0` permite restringir las operaciones que puede realizar.

::: tip RECOMENDACIÓN ENCARECIDA
La [documentación oficial](https://man7.org/linux/man-pages/man7/capabilities.7.html) de las capabilities de Linux explica en detalle las capacidades que representa cada capability. Si se pretende personalizar las capabilities, se recomienda encarecidamente leer primero ese documento.
:::

### SELinux {#selinux}

SELinux es un potente mecanismo de control de acceso obligatorio (MAC, Mandatory Access Control). Funciona según el principio de **denegación por defecto**. Toda acción que no esté permitida explícitamente se deniega.

SELinux puede funcionar en dos modos globales:

1. Modo Permissive: los eventos de denegación se registran, pero no se aplican.
2. Modo Enforcing: los eventos de denegación se registran y se aplican.

::: warning
Los sistemas Android modernos dependen en gran medida de SELinux para garantizar la seguridad general del sistema. Se recomienda encarecidamente no usar ningún sistema personalizado que funcione en "modo Permissive", ya que no ofrece ventajas significativas frente a un sistema completamente abierto.
:::

Explicar el concepto completo de SELinux es complejo y queda fuera del alcance de este documento. Se recomienda comprender primero su funcionamiento mediante los siguientes recursos:

1. [Wikipedia](https://en.wikipedia.org/wiki/Security-Enhanced_Linux)
2. [Red Hat: What Is SELinux?](https://www.redhat.com/en/topics/linux/what-is-selinux)
3. [ArchLinux: SELinux](https://wiki.archlinux.org/title/SELinux)

El Root Profile de KernelSU permite personalizar el contexto de SELinux del proceso root tras ejecutar `su`. Se pueden establecer reglas de control de acceso específicas para este contexto, lo que permite un control detallado de los permisos root.

En los escenarios habituales, cuando una aplicación ejecuta `su`, el proceso cambia a un dominio de SELinux con **acceso sin restricciones**, como `u:r:ksu:s0`. Mediante el Root Profile, este dominio puede cambiarse por un dominio personalizado, como `u:r:app1:s0`, y se puede definir una serie de reglas para dicho dominio:

```sh
type app1
enforce app1
typeattribute app1 mlstrustedsubject
allow app1 * * *
```

Hay que tener en cuenta que la regla `allow app1 * * *` se usa solo con fines de demostración. En la práctica, esta regla no debería usarse de forma generalizada, ya que no difiere mucho del modo Permissive.

### Escalada {#escalation}

Si la configuración del Root Profile no es la adecuada, puede producirse una escalada de privilegios. Las restricciones impuestas por el Root Profile pueden fallar de forma involuntaria.

Por ejemplo, si se concede permiso root al usuario del shell de ADB (un caso habitual) y luego se concede permiso root a una aplicación normal, pero su Root Profile se configura con el UID 2000 (que es el UID del usuario del shell de ADB), la aplicación puede obtener acceso root completo ejecutando el comando `su` dos veces:

1. La primera ejecución de `su` estará sujeta al App Profile y cambiará al UID `2000` (shell de ADB) en lugar de `0` (root).
2. En la segunda ejecución de `su`, como el UID es `2000` y en la configuración se ha concedido acceso root al UID `2000` (shell de ADB), la aplicación obtendrá privilegios root completos.

:::tip consejo
Se puede activar el indicador `NO_NEW_PRIVS` en el `App Profile` personalizado.
Esto impide que el proceso escape y vuelva a escalar privilegios mediante el comando `su`.

Sin embargo, este indicador **solo** impide que KernelSU escale privilegios para el proceso; este aún puede escapar mediante otros mecanismos de Linux.

Por lo tanto, hay que ser muy cuidadoso con la configuración de permisos.
:::

## Perfil sin root {#non-root-profile}

### Desmontar módulos {#umount-modules}

KernelSU proporciona un mecanismo systemless para modificar las particiones del sistema, que se logra mediante el montaje de OverlayFS. Sin embargo, algunas aplicaciones pueden ser sensibles a este comportamiento. En ese caso, se pueden desmontar los módulos montados en estas aplicaciones activando la opción "Desmontar módulos".

Además, la interfaz de ajustes del gestor de KernelSU ofrece la opción "Desmontar módulos por defecto". Por defecto, esta opción está **activada**, lo que significa que KernelSU o algunos módulos desmontarán los módulos para la aplicación, salvo que se apliquen ajustes adicionales. Si no se prefiere este ajuste o si afecta a ciertas aplicaciones, existen las siguientes opciones:

1. Mantener activada la opción "Desmontar módulos por defecto" y desactivar individualmente la opción "Desmontar módulos" en el App Profile de las aplicaciones que requieran la carga de módulos (funciona como una "lista blanca").
2. Desactivar la opción "Desmontar módulos por defecto" y activar individualmente la opción "Desmontar módulos" en el App Profile de las aplicaciones que requieran el desmontaje de módulos (funciona como una "lista negra").

::: info
En los dispositivos con kernel 5.10 o superior, el kernel realiza el desmontaje de los módulos sin necesidad de ninguna acción adicional. Sin embargo, en los dispositivos con versiones del kernel inferiores a 5.10, esta opción es simplemente un ajuste de configuración y KernelSU por sí mismo no realiza ninguna acción. Para usar la opción "Desmontar módulos" en versiones del kernel anteriores a 5.10, es necesario hacer el backport de la función `path_umount` en `fs/namespace.c`. Se puede obtener más información al final de la página [Integración en dispositivos no GKI](https://kernelsu.org/guide/how-to-integrate-for-non-gki.html#how-to-backport-path_umount). Algunos módulos, como Zygisksu, también pueden usar esta opción para determinar si es necesario desmontar los módulos.
:::
