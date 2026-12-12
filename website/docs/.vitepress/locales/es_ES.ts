import { createRequire } from 'module'
import { defineConfig } from 'vitepress'

const require = createRequire(import.meta.url)
const pkg = require('vitepress/package.json')

export default defineConfig({
  lang: 'es',
  description: 'Una solución root basada en el kernel para dispositivos Android GKI.',

  themeConfig: {
    nav: nav(),

    lastUpdatedText: 'Última actualización',

    sidebar: {
      '/es_ES/guide/': sidebarGuide()
    },

    socialLinks: [
      { icon: 'github', link: 'https://github.com/tiann/KernelSU' }
    ],

    footer: {
        message: 'Publicado bajo la licencia GPL3.',
        copyright: 'Copyright © 2022-presente Desarrolladores de KernelSU.'
    },

    editLink: {
        pattern: 'https://github.com/tiann/KernelSU/edit/main/website/docs/:path',
        text: 'Editar esta página en GitHub'
    }
  }
})

function nav() {
  return [
    { text: 'Guía', link: '/es_ES/guide/what-is-kernelsu' },
  ]
}

function sidebarGuide() {
  return [
    {
        text: 'Guía',
        items: [
          { text: '¿Qué es KernelSU?', link: '/es_ES/guide/what-is-kernelsu' },
          { text: 'Diferencias con Magisk', link: '/es_ES/guide/difference-with-magisk' },
          { text: 'Instalación', link: '/es_ES/guide/installation' },
          { text: 'Cómo compilar', link: '/es_ES/guide/how-to-build' },
          { text: 'Integración en dispositivos no GKI', link: '/es_ES/guide/how-to-integrate-for-non-gki'},
          { text: 'Dispositivos con soporte no oficial', link: '/es_ES/guide/unofficially-support-devices.md' },
          { text: 'Guía de módulos', link: '/es_ES/guide/module.md' },
          { text: 'Metamódulo', link: '/es_ES/guide/metamodule.md' },
          { text: 'WebUI de módulos', link: '/es_ES/guide/module-webui.md' },
          { text: 'Configuración de módulos', link: '/es_ES/guide/module-config.md' },
          { text: 'Scripts de un solo uso', link: '/es_ES/guide/module-script.md' },
          { text: 'App Profile', link: '/es_ES/guide/app-profile.md' },
          { text: 'Recuperación de un bootloop', link: '/es_ES/guide/rescue-from-bootloop.md' },
          { text: 'Soporte para x86_64', link: '/es_ES/guide/x86_64-support' },
          { text: 'Preguntas frecuentes', link: '/es_ES/guide/faq' },
          { text: 'Funciones ocultas', link: '/es_ES/guide/hidden-features' },
        ]
    }
  ]
}
