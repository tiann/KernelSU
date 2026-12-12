---
description: Cómo crear una interfaz web para un módulo de KernelSU con HTML, CSS y JavaScript, usando el directorio webroot y la API de JavaScript que expone el gestor.
---

# WebUI de módulos {#module-webui}

Además de ejecutar scripts de arranque y modificar archivos del sistema, los módulos de KernelSU pueden mostrar interfaces de usuario e interactuar directamente con los usuarios.

Los módulos pueden definir páginas HTML + CSS + JavaScript con cualquier tecnología web. El gestor de KernelSU muestra estas páginas mediante WebView y expone API para interactuar con el sistema, como la ejecución de comandos de shell.

## Directorio `webroot` {#webroot-directory}

Los archivos de recursos web deben colocarse en el subdirectorio `webroot` del directorio raíz del módulo, y **DEBE** existir un archivo llamado `index.html`, que es el punto de entrada de la página del módulo. La estructura de módulo más simple que contiene una interfaz web es la siguiente:

```txt
❯ tree .
.
|-- module.prop
`-- webroot
    `-- index.html
```

::: warning
Al instalar el módulo, KernelSU establece automáticamente los permisos y el contexto de SELinux de este directorio. Si no se sabe con certeza lo que se está haciendo, no se deben establecer manualmente los permisos de este directorio.
:::

Si la página contiene CSS y JavaScript, estos también deben colocarse en este directorio.

## API de JavaScript {#javascript-api}

Si se trata solo de una página de visualización, funcionará como una página web normal. Sin embargo, lo más importante es que KernelSU proporciona una serie de API del sistema que permiten implementar funciones específicas del módulo.

KernelSU proporciona una biblioteca de JavaScript, publicada en [npm](https://www.npmjs.com/package/kernelsu), que puede usarse en el código JavaScript de las páginas web.

Por ejemplo, se puede ejecutar un comando de shell para obtener una configuración concreta o modificar una propiedad:

```JavaScript
import { exec } from 'kernelsu';

const { errno, stdout } = exec("getprop ro.product.model");
```

También es posible mostrar la página en pantalla completa o mostrar un toast.

[Documentación de la API](https://www.npmjs.com/package/kernelsu)

Si la API existente no cubre alguna necesidad o resulta incómoda de usar, las sugerencias son bienvenidas [aquí](https://github.com/tiann/KernelSU/issues).

## Algunos consejos {#some-tips}

1. Se puede usar `localStorage` de la forma habitual para almacenar algunos datos, pero hay que tener en cuenta que se perderán si se desinstala el gestor. Si se necesita almacenamiento persistente, los datos deben guardarse manualmente en un directorio específico.
2. Para páginas sencillas se recomienda usar [parceljs](https://parceljs.org/) para el empaquetado. No requiere configuración inicial y es extremadamente fácil de usar. No obstante, quien tenga experiencia en front-end o sus propias preferencias puede usar la herramienta que prefiera.
